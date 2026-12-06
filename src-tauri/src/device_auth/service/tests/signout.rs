//! Sign-outs and the account events (web test_device_auth_grants.py
//! sign-out cases and test_device_auth_password_signout.py, at service
//! level; Desktop's sign-out matrix, design 10 and revision R4 M3).

use super::*;
use crate::device_auth::service::devices::{live_grant, reads_charts};
use crate::device_auth::service::sign_out::{sign_out_all, sign_out_by_refresh, Revoked};
use crate::device_auth::tests::{lan, PASSWORD, USER};
use crate::device_auth::{codes, store, tokens};
use crate::services::auth_service::AuthService;

const NEW_PASSWORD: &str = "Changed@456";

fn request(fx: &Fx, device_code: &str) -> store::requests::RequestRow {
    let digest = codes::digest(fx.ctx(), device_code).unwrap();
    store::requests::by_device_code(&fx.conn(), &digest)
        .unwrap()
        .unwrap()
}

fn live_tokens(fx: &Fx) -> i64 {
    fx.conn()
        .query_row(
            "SELECT COUNT(*) FROM device_refresh_tokens WHERE revoked_at IS NULL",
            [],
            |r| r.get(0),
        )
        .unwrap()
}

fn denied_audits(fx: &Fx, reason: &str) -> Vec<i64> {
    let c = fx.ctx().logs.conn().unwrap();
    let mut st = c
        .prepare("SELECT fields FROM device_auth_audit WHERE event = 'request.denied'")
        .unwrap();
    let mut ids: Vec<i64> = st
        .query_map([], |r| r.get::<_, String>(0))
        .unwrap()
        .map(|f| serde_json::from_str::<serde_json::Value>(&f.unwrap()).unwrap())
        .filter(|v| v["reason"] == reason)
        .map(|v| v["request_id"].as_i64().unwrap())
        .collect();
    ids.sort();
    ids
}

fn password_hash(fx: &Fx) -> String {
    fx.conn()
        .query_row("SELECT password_hash FROM users", [], |r| r.get(0))
        .unwrap()
}

/// Web test/test_device_auth_grants.py::test_sign_out_revokes_the_grant_and_its_tokens
/// and test_sign_out_invalidates_strictly_after_the_commit
#[tokio::test]
async fn sign_out_revokes_the_device_and_its_tokens_and_the_cache() {
    let fx = Fx::new();
    let d = fx.device(&["read:market"]);
    assert!(
        live_grant(fx.ctx(), &d.device_id).unwrap().is_some(),
        "cached"
    );
    assert!(sign_out::sign_out(fx.ctx(), &d.device_id, "signed_out").unwrap());
    let g = fx.grant(&d.device_id);
    assert_eq!(g.revoke_reason.as_deref(), Some("signed_out"));
    assert_eq!(live_tokens(&fx), 0);
    assert_eq!(
        live_grant(fx.ctx(), &d.device_id).unwrap(),
        None,
        "no stale cache"
    );
    assert!(
        !sign_out::sign_out(fx.ctx(), &d.device_id, "signed_out").unwrap(),
        "once"
    );
}

/// Web test/test_device_auth_password_signout.py::test_signing_out_every_device_refuses_every_request_not_yet_collected
/// and test_device_auth_grants.py::test_sign_out_all
#[tokio::test]
async fn sign_out_all_refuses_every_request_not_yet_collected() {
    let fx = Fx::new();
    let collected = fx.start(&local(), Some("read:market"));
    fx.approve(&collected.user_code, &["read:market"]);
    fx.poll(&collected.device_code).unwrap();
    let turned_down = fx.start(&local(), None);
    approval::deny_request(fx.ctx(), &turned_down.user_code, &local()).unwrap();
    let approved = fx.start(&lan("10.0.0.2"), Some("read:market"));
    fx.approve(&approved.user_code, &["read:market"]);
    let approved_at = request(&fx, &approved.device_code).decided_at;
    let waiting = fx.start(&lan("10.0.0.3"), None);
    fx.advance(5);

    let out = sign_out_all(fx.ctx(), USER, "signed_out", false).unwrap();
    assert_eq!((out.signed_out, out.signing_key_replaced), (1, false));
    let a = request(&fx, &approved.device_code);
    assert_eq!(
        (a.status.as_str(), a.decided_at),
        ("denied", approved_at),
        "keeps when"
    );
    assert_eq!(a.deny_reason.as_deref(), Some("signed_out"));
    let w = request(&fx, &waiting.device_code);
    assert_eq!(w.status, "denied");
    assert_eq!(w.decided_at, Some(fx.now()));
    assert_eq!(request(&fx, &collected.device_code).status, "consumed");
    let t = request(&fx, &turned_down.device_code);
    assert_eq!(
        (t.status.as_str(), t.deny_reason.as_deref()),
        ("denied", Some("trader"))
    );
    assert_eq!(denied_audits(&fx, "signed_out"), {
        let mut ids = vec![a.id, w.id];
        ids.sort();
        ids
    });
    assert_eq!(
        fx.poll(&approved.device_code).unwrap_err().error,
        "access_denied"
    );
}

/// Web test/test_device_auth_password_signout.py::test_another_accounts_approved_request_is_left_alone
#[tokio::test]
async fn another_accounts_approved_request_is_left_alone() {
    let fx = Fx::new();
    let s = fx.start(&local(), Some("read:market"));
    fx.approve(&s.user_code, &["read:market"]);
    assert_eq!(
        sign_out_all(fx.ctx(), "someone-else", "password_changed", false)
            .unwrap()
            .signed_out,
        0
    );
    assert!(fx.poll(&s.device_code).is_ok());
}

/// Web test/test_device_auth_grants.py::test_sign_out_all_can_replace_the_signing_key
#[tokio::test]
async fn sign_out_all_can_replace_the_signing_key() {
    let fx = Fx::new();
    let d = fx.device(&["read:market"]);
    let out = sign_out_all(fx.ctx(), USER, "signed_out", true).unwrap();
    assert!(out.signing_key_replaced);
    assert_eq!(
        tokens::verify(fx.ctx(), &d.access_token),
        Err(tokens::TokenError::BadSignature)
    );
}

/// Web test/test_device_auth_grants.py::test_sign_out_by_refresh (RFC 7009)
#[tokio::test]
async fn sign_out_by_refresh_token() {
    let fx = Fx::new();
    let a = fx.device(&["read:market"]);
    assert_eq!(
        sign_out_by_refresh(fx.ctx(), &a.refresh_token, "openalgo-tv", &mut |_| true),
        Revoked::Known
    );
    assert!(
        fx.grant(&a.device_id).revoked_at.is_none(),
        "another client's token"
    );
    // A rotated token still names its device.
    fx.refresh(&a.refresh_token, None).unwrap();
    assert_eq!(
        sign_out_by_refresh(fx.ctx(), &a.refresh_token, MOBILE, &mut |_| true),
        Revoked::Known
    );
    assert_eq!(
        fx.grant(&a.device_id).revoke_reason.as_deref(),
        Some("device_signed_out")
    );
    assert_eq!(
        sign_out_by_refresh(fx.ctx(), "oadr_nothing", MOBILE, &mut |_| true),
        Revoked::Unknown
    );
    assert_eq!(
        sign_out_by_refresh(fx.ctx(), "", MOBILE, &mut |_| true),
        Revoked::Ignored
    );
    fx.ctx().security.lock();
    assert_eq!(
        sign_out_by_refresh(fx.ctx(), &a.refresh_token, MOBILE, &mut |_| true),
        Revoked::Locked
    );
}

/// A known token is charged to its own window, keyed by its digest, only
/// once it was found: a spent window changes nothing, and an unknown token
/// never touches a window (the route charges those to the caller).
#[tokio::test]
async fn a_revoke_is_charged_to_its_own_tokens_window() {
    let fx = Fx::new();
    let a = fx.device(&["read:market"]);
    let mut asked = Vec::new();
    let mut spent = |w: CredentialWindow<'_>| {
        asked.push((w.kind.to_string(), w.digest.to_string()));
        false
    };
    assert_eq!(
        sign_out_by_refresh(fx.ctx(), &a.refresh_token, MOBILE, &mut spent),
        Revoked::Busy
    );
    let digest = codes::digest(fx.ctx(), &a.refresh_token).unwrap();
    assert_eq!(asked, vec![("revoke".to_string(), digest)]);
    assert!(fx.grant(&a.device_id).revoked_at.is_none());
    let mut never = |_: CredentialWindow<'_>| -> bool { panic!("an unknown token has no window") };
    assert_eq!(
        sign_out_by_refresh(fx.ctx(), "oadr_nothing", MOBILE, &mut never),
        Revoked::Unknown
    );
    assert_eq!(
        sign_out_by_refresh(fx.ctx(), &a.refresh_token, MOBILE, &mut |_| true),
        Revoked::Known
    );
    assert!(fx.grant(&a.device_id).revoked_at.is_some());
}

/// Web test/test_device_auth_password_signout.py::test_storing_a_new_password_signs_every_device_out
/// and test_a_request_not_yet_collected_is_refused_after_the_change.
#[tokio::test]
async fn a_password_change_signs_every_device_out() {
    let fx = Fx::new();
    let a = fx.device(&["read:market"]);
    let b = fx.device(&["read:market", "write:orders"]);
    let approved = fx.start(&lan("10.0.0.2"), Some("read:market"));
    fx.approve(&approved.user_code, &["read:market"]);
    let waiting = fx.start(&lan("10.0.0.3"), None);
    let mut rx = fx.ctx().device_auth.changes();
    rx.mark_unchanged();
    AuthService::change_password(fx.ctx(), USER, PASSWORD, NEW_PASSWORD, NEW_PASSWORD).unwrap();
    for d in [&a, &b] {
        assert_eq!(
            fx.grant(&d.device_id).revoke_reason.as_deref(),
            Some("password_changed")
        );
        assert_eq!(live_grant(fx.ctx(), &d.device_id).unwrap(), None);
    }
    assert_eq!(live_tokens(&fx), 0);
    assert!(rx.has_changed().unwrap());
    for r in [&approved, &waiting] {
        let row = request(&fx, &r.device_code);
        assert_eq!(
            (row.status.as_str(), row.deny_reason.as_deref()),
            ("denied", Some("password_changed"))
        );
    }
    assert_eq!(
        fx.poll(&approved.device_code).unwrap_err().error,
        "access_denied"
    );
    assert_eq!(
        fx.refresh(&a.refresh_token, None).unwrap_err().error,
        "invalid_grant"
    );
}

/// Desktop (design revision R4 M3): the sign-out is part of the password's
/// own transaction. A sign-out that fails refuses the change and changes
/// nothing (the web completes the change and logs the failure); a change
/// refused for its own reasons signs nobody out.
#[tokio::test]
async fn a_device_sign_out_that_fails_refuses_the_password_change() {
    let fx = Fx::new();
    let d = fx.device(&["read:market"]);
    let before = password_hash(&fx);
    assert!(
        AuthService::change_password(fx.ctx(), USER, "Wrong@999", NEW_PASSWORD, NEW_PASSWORD)
            .is_err()
    );
    assert!(
        fx.grant(&d.device_id).revoked_at.is_none(),
        "a refused change signs nobody out"
    );
    fx.conn()
        .execute_batch(
            "CREATE TRIGGER no_device_sign_out BEFORE UPDATE ON device_grants
             BEGIN SELECT RAISE(ABORT, 'test'); END;",
        )
        .unwrap();
    assert!(
        AuthService::change_password(fx.ctx(), USER, PASSWORD, NEW_PASSWORD, NEW_PASSWORD).is_err()
    );
    assert_eq!(password_hash(&fx), before, "the password did not change");
    fx.conn()
        .execute_batch("DROP TRIGGER no_device_sign_out")
        .unwrap();
    assert!(fx.grant(&d.device_id).revoked_at.is_none());
}

/// Web test/test_device_auth_password_signout.py::test_devices_are_signed_out_while_device_sign_in_is_turned_off
#[tokio::test]
async fn devices_are_signed_out_while_device_sign_in_is_turned_off() {
    let fx = Fx::new();
    let d = fx.device(&["read:market"]);
    crate::device_auth::settings::change(fx.ctx(), &serde_json::json!({"enabled": false}), USER)
        .unwrap();
    AuthService::change_password(fx.ctx(), USER, PASSWORD, NEW_PASSWORD, NEW_PASSWORD).unwrap();
    assert!(fx.grant(&d.device_id).revoked_at.is_some());
}

/// Design 10 and revision R4 M3: a fresh start ends every device in its
/// own transaction, with the signing key; chart sync's `reads_charts` is
/// false at once.
#[tokio::test]
async fn a_fresh_start_signs_every_device_out_and_drops_the_key() {
    let fx = Fx::new();
    let d = fx.device(&["read:market"]);
    AuthService::start_fresh(fx.ctx(), NEW_PASSWORD, NEW_PASSWORD).unwrap();
    let g = fx.grant(&d.device_id);
    assert_eq!(g.revoke_reason.as_deref(), Some("password_changed"));
    assert_eq!(live_tokens(&fx), 0);
    let keys: i64 = fx
        .conn()
        .query_row("SELECT COUNT(*) FROM device_signing_keys", [], |r| r.get(0))
        .unwrap();
    assert_eq!(keys, 0);
    assert!(!reads_charts(fx.ctx(), USER));
}

/// Design 10: an account reset deletes every device row; device sign-in is
/// off again.
#[tokio::test]
async fn an_account_reset_wipes_every_device() {
    let fx = Fx::new();
    fx.device(&["read:market"]);
    AuthService::reset_account(fx.ctx()).unwrap();
    let n: i64 = fx
        .conn()
        .query_row(
            "SELECT (SELECT COUNT(*) FROM device_grants) + (SELECT COUNT(*) FROM device_auth_settings)",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(n, 0);
    assert!(!crate::device_auth::settings::current(fx.ctx()).enabled);
}

/// Web test/test_device_auth_password_signout.py::test_logging_out_leaves_every_device_signed_in
/// (Desktop: a logout locks OpenAlgo, KEY-01; devices stop and nobody is
/// signed out) and test_regenerating_the_api_key_leaves_every_device_signed_in.
#[tokio::test]
async fn a_logout_or_a_new_api_key_leaves_every_device_signed_in() {
    let fx = Fx::new();
    let d = fx.device(&["read:market"]);
    crate::services::apikey_service::ApiKeyService::regenerate(fx.ctx(), USER).unwrap();
    assert!(fx.grant(&d.device_id).revoked_at.is_none());
    AuthService::lock_everything(&fx.t.ctx).await;
    assert!(fx.grant(&d.device_id).revoked_at.is_none());
    assert_eq!(
        crate::device_auth::readiness(fx.ctx()),
        crate::device_auth::Readiness::NotReady(crate::device_auth::NotReady::Locked)
    );
}
