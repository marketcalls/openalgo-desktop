use super::*;
use crate::device_auth::tests::Fx;
use crate::device_auth::tokens::{self, TokenError, TokenFor};

fn token(ctx: &AppState) -> String {
    tokens::issue(
        ctx,
        &TokenFor {
            username: "trader",
            client_id: "openalgo-mobile",
            device_id: "d",
            scope: "read:market",
            not_after: None,
        },
    )
    .unwrap()
    .token
}

fn rows(ctx: &AppState) -> Vec<(String, i64)> {
    let c = ctx.sqlite.conn().unwrap();
    let mut st = c
        .prepare("SELECT kid, is_active FROM device_signing_keys ORDER BY id")
        .unwrap();
    st.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
        .unwrap()
        .collect::<rusqlite::Result<Vec<_>>>()
        .unwrap()
}

/// Web test/test_device_auth_tokens.py::test_the_signing_key_is_created_with_mcp_off:
/// the key is made at its first use after an unlock, stored only
/// encrypted, and reused after it leaves memory.
#[tokio::test]
async fn the_key_is_made_once_stored_encrypted_and_reused() {
    let fx = Fx::off();
    assert!(rows(fx.ctx()).is_empty());
    let first = ensure_active(fx.ctx()).unwrap();
    let stored = signing_keys::active(&fx.conn()).unwrap().unwrap();
    assert_eq!(stored.kid, first.kid);
    assert_eq!(stored.algorithm, "EdDSA");
    assert_eq!(rows(fx.ctx()), vec![(first.kid.clone(), 1)]);
    // The seed is nowhere in the clear.
    let plain = fx
        .ctx()
        .security
        .decrypt(&stored.ciphertext, &stored.nonce, &aad(&stored.kid))
        .unwrap();
    assert!(!stored.ciphertext.contains(plain.expose()));
    fx.ctx().device_auth.clear();
    assert_eq!(ensure_active(fx.ctx()).unwrap().kid, first.kid);
    assert_eq!(rows(fx.ctx()).len(), 1);
}

/// Two first uses at once make one key (the generation runs under a mutex).
#[tokio::test]
async fn two_first_uses_make_one_key() {
    let fx = Fx::off();
    let ctx = fx.t.ctx.clone();
    let kids: Vec<String> = std::thread::scope(|s| {
        let a = s.spawn(|| ensure_active(&ctx).unwrap().kid.clone());
        let b = s.spawn(|| ensure_active(&ctx).unwrap().kid.clone());
        vec![a.join().unwrap(), b.join().unwrap()]
    });
    assert_eq!(kids[0], kids[1]);
    assert_eq!(rows(fx.ctx()).len(), 1);
}

/// Web test/test_device_auth_tokens.py::test_a_planted_key_outside_the_keys_dir_is_refused
/// and test_a_rewritten_public_jwk_on_the_real_row_is_refused, done with the
/// vault (I-7): a row a database writer planted, a ciphertext moved to
/// another `kid`, or a row from another install does not open under the
/// data key, so nothing it signs verifies.
#[tokio::test]
async fn a_planted_or_moved_key_row_is_not_trusted() {
    let fx = Fx::new();
    let good = token(fx.ctx());
    let real = signing_keys::active(&fx.conn()).unwrap().unwrap();
    // The real ciphertext under another kid: its associated data no longer
    // matches.
    fx.conn()
        .execute("UPDATE device_signing_keys SET kid = 'planted'", [])
        .unwrap();
    fx.ctx().device_auth.clear();
    assert_eq!(
        tokens::verify(fx.ctx(), &good),
        Err(TokenError::BadSignature)
    );
    // A row whose ciphertext is not ours.
    fx.conn()
        .execute(
            "UPDATE device_signing_keys SET kid = ?1, private_key_encrypted = 'AAAA'",
            [&real.kid],
        )
        .unwrap();
    fx.ctx().device_auth.clear();
    assert_eq!(
        tokens::verify(fx.ctx(), &good),
        Err(TokenError::BadSignature)
    );
}

/// Design revision m12: an active row that does not open is replaced in one
/// transaction (every row deleted, one new active key), and announced.
#[tokio::test]
async fn an_untrusted_active_row_is_replaced_in_one_transaction() {
    let fx = Fx::new();
    let old = ensure_active(fx.ctx()).unwrap().kid.clone();
    fx.conn()
        .execute(
            "UPDATE device_signing_keys SET private_key_encrypted = 'AAAA'",
            [],
        )
        .unwrap();
    fx.ctx().device_auth.clear();
    let mut rx = fx.ctx().device_auth.changes();
    rx.mark_unchanged();
    let new = ensure_active(fx.ctx()).unwrap().kid.clone();
    assert_ne!(new, old);
    assert_eq!(rows(fx.ctx()), vec![(new, 1)]);
    assert!(rx.has_changed().unwrap());
}

/// Web test/test_device_auth_tokens.py::test_unknown_kid_reloads_are_throttled
#[tokio::test]
async fn unknown_kid_reloads_are_throttled() {
    let fx = Fx::new();
    let before = token(fx.ctx());
    // Another key is stored behind the one in memory (as "Also replace the
    // signing key" from another start would leave it).
    let (fresh, row) = generate(fx.ctx()).unwrap();
    signing_keys::replace_all(&fx.conn(), &row).unwrap();
    let after = fresh.kid.clone();
    // A token naming an unknown kid reloads once ...
    assert!(matches!(
        trusted(fx.ctx(), "nobody"),
        Err(KeyRefusal::Unknown)
    ));
    assert_eq!(
        ctx_kid(fx.ctx()),
        Some(after.clone()),
        "the reload took the stored key"
    );
    // ... and within 10 s another kid the memory does not hold does not.
    *fx.ctx().device_auth.signing.write() =
        Some(Arc::new(ActiveKey::from_seed("old".into(), &[9u8; 32])));
    assert!(matches!(
        trusted(fx.ctx(), &after),
        Err(KeyRefusal::Unknown)
    ));
    // After 10 s it may reload again.
    *fx.ctx().device_auth.last_unknown_kid_reload.lock() =
        Some(Instant::now() - UNKNOWN_KID_RELOAD - Duration::from_secs(1));
    assert_eq!(trusted(fx.ctx(), &after).unwrap().kid, after);
    assert_eq!(
        tokens::verify(fx.ctx(), &before),
        Err(TokenError::BadSignature)
    );
}

fn ctx_kid(ctx: &AppState) -> Option<String> {
    ctx.device_auth
        .signing
        .read()
        .as_ref()
        .map(|k| k.kid.clone())
}

/// Web test/test_device_auth_tokens.py::test_replace_signing_key_now_ends_every_old_token_at_once
#[tokio::test]
async fn replace_now_ends_every_old_token_at_once() {
    let fx = Fx::new();
    let old_kid = ensure_active(fx.ctx()).unwrap().kid.clone();
    let old = token(fx.ctx());
    assert!(tokens::verify(fx.ctx(), &old).is_ok());
    let new_kid = replace_now(fx.ctx()).unwrap();
    assert_ne!(new_kid, old_kid);
    assert_eq!(
        tokens::verify(fx.ctx(), &old),
        Err(TokenError::BadSignature)
    );
    assert_eq!(rows(fx.ctx()), vec![(new_kid, 1)]);
    let fresh = token(fx.ctx());
    assert_eq!(tokens::verify(fx.ctx(), &fresh).unwrap().sub, "trader");
}

/// A reload for a token's `kid` waits while a replacement holds the
/// generation lock, so it cannot put the replaced key back in memory after
/// the replacement (it would keep the old tokens verifying).
#[tokio::test]
async fn a_reload_waits_for_a_replacement_in_progress() {
    let fx = Fx::new();
    let old_kid = ensure_active(fx.ctx()).unwrap().kid.clone();
    fx.ctx().device_auth.clear();
    let ctx = fx.t.ctx.clone();
    std::thread::scope(|s| {
        let replacing = ctx.device_auth.key_gen.lock();
        let reload = s.spawn(|| trusted(&ctx, &old_kid).map(|k| k.kid.clone()));
        std::thread::sleep(Duration::from_millis(300));
        assert!(
            !reload.is_finished(),
            "the reload ran while a replacement held the lock"
        );
        drop(replacing);
        assert_eq!(reload.join().unwrap(), Ok(old_kid.clone()));
    });
}

/// KEY-01: nothing is made or opened while OpenAlgo is locked.
#[tokio::test]
async fn nothing_is_made_while_locked() {
    let fx = Fx::off();
    fx.ctx().security.lock();
    assert!(matches!(ensure_active(fx.ctx()), Err(AppError::Locked)));
    assert!(rows(fx.ctx()).is_empty());
}
