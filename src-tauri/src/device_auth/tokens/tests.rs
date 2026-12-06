use super::*;
use crate::device_auth::tests::Fx;
use serde_json::json;

fn issue_for(ctx: &AppState, not_after: Option<i64>) -> Issued {
    issue(
        ctx,
        &TokenFor {
            username: "trader",
            client_id: "openalgo-mobile",
            device_id: "dev-public-id-22chars",
            scope: "read:market read:account",
            not_after,
        },
    )
    .unwrap()
}

fn b64(v: &serde_json::Value) -> String {
    B64URL.encode(v.to_string())
}

fn claims(ctx: &AppState) -> serde_json::Value {
    let now = ctx.now().timestamp();
    json!({
        "iss": ISSUER, "aud": AUDIENCE, "sub": "trader", "client_id": "openalgo-mobile",
        "did": "dev", "scope": "read:market", "iat": now, "exp": now + ACCESS_TTL, "jti": "j",
    })
}

/// A token signed with the active key over any header and claims.
fn signed_with_active(
    ctx: &AppState,
    header: serde_json::Value,
    claims: &serde_json::Value,
) -> String {
    let key = signing_key::ensure_active(ctx).unwrap();
    let input = format!("{}.{}", b64(&header), b64(claims));
    let sig = key.sign(input.as_bytes());
    format!("{}.{}", input, B64URL.encode(sig))
}

fn header(ctx: &AppState) -> serde_json::Value {
    let kid = signing_key::ensure_active(ctx).unwrap().kid.clone();
    json!({"alg": "EdDSA", "kid": kid, "typ": "at+jwt"})
}

/// Web test/test_device_auth_tokens.py::test_an_issued_token_verifies_and_carries_every_claim
#[tokio::test]
async fn an_issued_token_verifies_and_carries_every_claim() {
    let fx = Fx::new();
    let t = issue_for(fx.ctx(), None);
    assert_eq!(t.expires_in, ACCESS_TTL);
    let c = verify(fx.ctx(), &t.token).unwrap();
    let now = fx.now();
    assert_eq!(
        c,
        Claims {
            sub: "trader".into(),
            client_id: "openalgo-mobile".into(),
            did: "dev-public-id-22chars".into(),
            scope: "read:market read:account".into(),
            iat: now,
            exp: now + ACCESS_TTL,
            jti: t.jti.clone(),
        }
    );
    let head: serde_json::Value =
        serde_json::from_slice(&B64URL.decode(t.token.split('.').next().unwrap()).unwrap())
            .unwrap();
    assert_eq!(head["alg"], "EdDSA");
    assert_eq!(head["typ"], "at+jwt");
    assert!(head["kid"].as_str().is_some_and(|k| !k.is_empty()));
}

/// Web test/test_device_auth_tokens.py::test_exp_never_passes_not_after
#[tokio::test]
async fn exp_never_passes_not_after() {
    let fx = Fx::new();
    let t = issue_for(fx.ctx(), Some(fx.now() + 100));
    assert_eq!(t.expires_in, 100);
    assert_eq!(verify(fx.ctx(), &t.token).unwrap().exp, fx.now() + 100);
}

/// Web test/test_device_auth_tokens.py::test_a_not_after_in_the_past_issues_nothing
#[tokio::test]
async fn a_not_after_in_the_past_issues_nothing() {
    let fx = Fx::new();
    let t = issue(
        fx.ctx(),
        &TokenFor {
            username: "trader",
            client_id: "openalgo-mobile",
            device_id: "d",
            scope: "",
            not_after: Some(fx.now()),
        },
    );
    assert!(t.is_err());
}

/// Web test/test_device_auth_tokens.py::test_a_token_missing_a_claim_is_refused
#[tokio::test]
async fn a_token_missing_a_claim_is_refused() {
    let fx = Fx::new();
    for missing in ["sub", "did", "exp", "client_id", "scope", "jti", "iat"] {
        let mut c = claims(fx.ctx());
        c.as_object_mut().unwrap().remove(missing);
        let token = signed_with_active(fx.ctx(), header(fx.ctx()), &c);
        assert_eq!(
            verify(fx.ctx(), &token),
            Err(TokenError::WrongToken),
            "{}",
            missing
        );
    }
}

/// Web test/test_device_auth_tokens.py::test_mcp_audience_typ_jwt_and_wrong_issuer_are_refused
#[tokio::test]
async fn another_audience_type_or_issuer_is_the_wrong_token() {
    let fx = Fx::new();
    let ctx = fx.ctx();
    let mut wrong_aud = claims(ctx);
    wrong_aud["aud"] = json!("urn:openalgo:mcp");
    let mut wrong_iss = claims(ctx);
    wrong_iss["iss"] = json!("someone");
    let mut typ_jwt = header(ctx);
    typ_jwt["typ"] = json!("JWT");
    let mut future = claims(ctx);
    future["iat"] = json!(fx.now() + 31);
    let mut text_exp = claims(ctx);
    text_exp["exp"] = json!("9999999999");
    for token in [
        signed_with_active(ctx, header(ctx), &wrong_aud),
        signed_with_active(ctx, header(ctx), &wrong_iss),
        signed_with_active(ctx, typ_jwt, &claims(ctx)),
        signed_with_active(ctx, header(ctx), &future),
        signed_with_active(ctx, header(ctx), &text_exp),
    ] {
        assert_eq!(verify(ctx, &token), Err(TokenError::WrongToken));
    }
    let mut empty_scope = claims(ctx);
    empty_scope["scope"] = json!("");
    assert!(verify(ctx, &signed_with_active(ctx, header(ctx), &empty_scope)).is_ok());
}

/// Web test/test_device_auth_tokens.py::test_alg_none_is_refused_as_a_bad_signature
#[tokio::test]
async fn alg_none_is_refused_as_a_bad_signature() {
    let fx = Fx::new();
    let mut h = header(fx.ctx());
    h["alg"] = json!("none");
    let token = format!("{}.{}.", b64(&h), b64(&claims(fx.ctx())));
    assert_eq!(verify(fx.ctx(), &token), Err(TokenError::BadSignature));
}

/// Web test/test_device_auth_tokens.py::test_hs256_signed_with_the_public_key_is_refused
/// (Desktop: any algorithm but EdDSA is a bad signature, whatever it signs).
#[tokio::test]
async fn another_algorithm_is_a_bad_signature() {
    let fx = Fx::new();
    for alg in ["HS256", "RS256", "ES256", "eddsa"] {
        let mut h = header(fx.ctx());
        h["alg"] = json!(alg);
        let token = signed_with_active(fx.ctx(), h, &claims(fx.ctx()));
        assert_eq!(
            verify(fx.ctx(), &token),
            Err(TokenError::BadSignature),
            "{}",
            alg
        );
    }
}

/// Web test/test_device_auth_tokens.py::test_junk_is_malformed_or_a_bad_signature,
/// and Desktop's Remote MCP token (`oamcp_...`, opaque) is junk here.
#[tokio::test]
async fn junk_is_malformed_or_a_bad_signature() {
    let fx = Fx::new();
    let long = "x".repeat(10_000);
    let mcp = format!("oamcp_{}", "A".repeat(43));
    for junk in [
        "",
        "abc",
        "a.b.c",
        long.as_str(),
        "eyJhbGciOiJSUzI1NiJ9.e30.sig",
        "a.b.c.d",
        mcp.as_str(),
    ] {
        let e = verify(fx.ctx(), junk).unwrap_err();
        assert!(e.is_junk(), "{:?}: {:?}", junk, e);
    }
}

/// Web test/test_device_auth_tokens.py::test_a_flipped_signature_is_a_bad_signature,
/// and a padded or extra segment.
#[tokio::test]
async fn a_flipped_signature_is_a_bad_signature() {
    let fx = Fx::new();
    let t = issue_for(fx.ctx(), None).token;
    let (input, sig) = t.rsplit_once('.').unwrap();
    let mut raw = B64URL.decode(sig).unwrap();
    raw[10] ^= 1;
    let flipped = format!("{}.{}", input, B64URL.encode(raw));
    assert_eq!(verify(fx.ctx(), &flipped), Err(TokenError::BadSignature));
    assert!(verify(fx.ctx(), &format!("{}=", t)).unwrap_err().is_junk());
    assert!(verify(fx.ctx(), &format!("{}.x", t)).unwrap_err().is_junk());
}

/// Web test/test_device_auth_tokens.py::test_expiry_and_leeway
#[tokio::test]
async fn expiry_and_leeway() {
    let fx = Fx::new();
    let t = issue_for(fx.ctx(), None).token;
    fx.advance(ACCESS_TTL + 29);
    assert_eq!(verify(fx.ctx(), &t).unwrap().sub, "trader");
    fx.advance(2);
    assert_eq!(verify(fx.ctx(), &t), Err(TokenError::Expired));
    assert!(!TokenError::Expired.is_junk());
    assert!(!TokenError::WrongToken.is_junk());
}

/// Design revision M3: while OpenAlgo is locked a token cannot be checked,
/// and that is never a bad signature (which would be counted as junk).
#[tokio::test]
async fn a_token_checked_while_locked_is_locked_not_a_bad_signature() {
    let fx = Fx::new();
    let t = issue_for(fx.ctx(), None).token;
    fx.ctx().security.lock();
    fx.ctx().device_auth.clear();
    assert_eq!(verify(fx.ctx(), &t), Err(TokenError::Locked));
    assert!(!TokenError::Locked.is_junk());
    assert!(!TokenError::Unavailable.is_junk());
}

/// A key row that cannot be read is "try again", never "signed out".
#[tokio::test]
async fn an_unreadable_key_is_unavailable() {
    let fx = Fx::new();
    let t = issue_for(fx.ctx(), None).token;
    fx.ctx().device_auth.clear();
    fx.conn()
        .execute_batch("ALTER TABLE device_signing_keys RENAME TO gone")
        .unwrap();
    assert_eq!(verify(fx.ctx(), &t), Err(TokenError::Unavailable));
}
