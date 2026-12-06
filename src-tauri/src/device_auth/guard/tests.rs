use super::*;
use crate::device_auth::testing::signed_in_device;
use crate::device_auth::tests::Fx;

fn headers(value: &str) -> HeaderMap {
    let mut h = HeaderMap::new();
    h.insert(header::AUTHORIZATION, value.parse().unwrap());
    h
}

/// Web test_device_auth_guard.py::test_a_basic_authorization_header_is_not_a_device_request
/// and ::test_an_empty_bearer_is_invalid_request: only the Bearer scheme,
/// any case; an empty one is a token of "".
#[test]
fn only_a_bearer_header_carries_a_token() {
    assert_eq!(bearer_token(&HeaderMap::new()), None);
    assert_eq!(bearer_token(&headers("Basic dXNlcjpwdw==")), None);
    assert_eq!(bearer_token(&headers("bearer abc.def")), Some("abc.def"));
    assert_eq!(bearer_token(&headers("  BEARER   abc  ")), Some("abc"));
    assert_eq!(bearer_token(&headers("Bearer")), Some(""));
    assert!(is_b64token("a-b_c.d~e+f/g=="));
    assert!(!is_b64token("") && !is_b64token("==") && !is_b64token("a b") && !is_b64token("a=b"));
}

/// Web test_device_auth_guard.py::test_a_missing_scope_is_403_with_the_scope_named,
/// ::test_trading_with_writes_off_is_403, ::test_any_scope_needs_one_granted_scope
/// and ::test_a_view_not_for_devices_is_403.
#[test]
fn each_scope_refusal_has_the_webs_sentence() {
    let market: BTreeSet<Scope> = [Scope::ReadMarket].into();
    let check = |r: Required, g: &BTreeSet<Scope>, w: bool| check_scope(r, g, w, "dev").err();
    assert!(check(Required::Scope(Scope::ReadMarket), &market, true).is_none());
    assert!(check(Required::Any, &market, true).is_none());
    let none = check(Required::Any, &BTreeSet::new(), true).unwrap();
    assert_eq!((none.message.as_ref(), none.scope), (NOTHING_GRANTED, None));
    let barred = check(Required::NotForDevices, &market, true).unwrap();
    assert_eq!(
        (barred.message.as_ref(), barred.audited),
        (NOT_FOR_DEVICES, Some("not_for_devices"))
    );
    let off = check(Required::Scope(Scope::WriteOrders), &market, false).unwrap();
    assert_eq!(
        (off.message.as_ref(), off.scope),
        (TRADING_OFF, Some(Scope::WriteOrders))
    );
    let charts = check(Required::Scope(Scope::ReadCharts), &market, true).unwrap();
    assert_eq!(
        charts.message,
        "This device was not allowed to read charts. Sign it out and sign it in again with Charts ticked."
    );
    assert_eq!(
        (charts.status, charts.error),
        (StatusCode::FORBIDDEN, "insufficient_scope")
    );
}

/// Web test_device_auth_guard.py::test_a_bad_signature_counts_toward_the_ban,
/// ::test_junk_counts_toward_the_ban and ::test_an_expired_genuine_token_does_not_count.
#[test]
fn only_junk_counts_and_a_lost_key_is_never_signed_out() {
    for e in [TokenError::Malformed, TokenError::BadSignature] {
        assert!(token_refusal(e).junk, "{:?}", e);
    }
    for (e, message) in [
        (TokenError::Expired, EXPIRED),
        (TokenError::WrongToken, NOT_VALID),
        (TokenError::Locked, NOT_READY_LOCKED),
        (TokenError::Unavailable, CHECK_FAILED),
    ] {
        let r = token_refusal(e);
        assert!(!r.junk, "{:?}", e);
        assert_eq!(r.message, message);
    }
    assert_eq!(
        token_refusal(TokenError::Unavailable).status,
        StatusCode::INTERNAL_SERVER_ERROR
    );
}

/// Web test_device_auth_guard.py::test_a_grant_narrowed_by_a_refresh_refuses_the_old_token_scope
/// and ::test_the_token_path_sets_the_identity: the identity holds what
/// the token, the grant and the server allow together.
#[tokio::test]
async fn a_narrowed_grant_refuses_the_old_tokens_scope() {
    let fx = Fx::new();
    let ctx = fx.ctx();
    let d = signed_in_device(ctx, &[Scope::ReadMarket, Scope::ReadAccount]).unwrap();
    let account = Required::Scope(Scope::ReadAccount);
    let me = authenticate(ctx, account, Some(&d.access_token)).unwrap();
    assert_eq!(me.username, "trader");
    assert_eq!(me.grant_id, d.device_id);
    assert_eq!(me.scopes, [Scope::ReadMarket, Scope::ReadAccount].into());
    fx.conn()
        .execute("UPDATE device_grants SET scopes = 'read:market'", [])
        .unwrap();
    ctx.device_auth.clear();
    let r = authenticate(ctx, account, Some(&d.access_token)).unwrap_err();
    assert_eq!(
        (r.status, r.scope),
        (StatusCode::FORBIDDEN, Some(Scope::ReadAccount))
    );
    let me = authenticate(ctx, Required::Any, Some(&d.access_token)).unwrap();
    assert_eq!(me.scopes, [Scope::ReadMarket].into());
}

/// Web test_device_auth_guard.py::test_an_expired_genuine_token_does_not_count
/// and ::test_the_switch_off_is_401_with_the_sentence: an expired token is
/// told so, uncounted; the switch is checked before the token.
#[tokio::test]
async fn an_expired_token_is_told_so_and_the_switch_comes_first() {
    let fx = Fx::new();
    let ctx = fx.ctx();
    let d = signed_in_device(ctx, &[Scope::ReadMarket]).unwrap();
    fx.advance(16 * 60);
    let r = authenticate(ctx, Required::Any, Some(&d.access_token)).unwrap_err();
    assert_eq!((r.message.as_ref(), r.junk), (EXPIRED, false));
    settings::change(ctx, &json!({"enabled": false}), "trader").unwrap();
    let r = authenticate(ctx, Required::Any, Some("junk")).unwrap_err();
    assert_eq!(
        (r.status, r.message.as_ref(), r.junk),
        (StatusCode::UNAUTHORIZED, TURNED_OFF, false)
    );
}

/// Web test_device_auth_guard.py::test_the_error_response_keeps_the_api_shape.
#[tokio::test]
async fn the_refusal_keeps_the_api_shape_and_tells_the_monitor() {
    let junk = DeviceRefusal {
        junk: true,
        ..DeviceRefusal::unauthorized("invalid_token", NOT_VALID)
    };
    let resp = refusal_response(&junk);
    assert_eq!(resp.status(), StatusCode::UNAUTHORIZED);
    assert_eq!(
        resp.headers()[header::WWW_AUTHENTICATE],
        r#"Bearer realm="openalgo", error="invalid_token""#
    );
    assert_eq!(resp.headers()[header::CACHE_CONTROL], "no-store");
    assert!(resp.extensions().get::<InvalidCredential>().is_some());
    assert!(resp.extensions().get::<NotAnInvalidKey>().is_none());
    let body = axum::body::to_bytes(resp.into_body(), 4096).await.unwrap();
    let v: Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(
        v,
        json!({"status": "error", "message": NOT_VALID, "error": "invalid_token"})
    );
    let genuine = refusal_response(&DeviceRefusal::unauthorized("invalid_token", EXPIRED));
    assert!(genuine.extensions().get::<NotAnInvalidKey>().is_some());
}
