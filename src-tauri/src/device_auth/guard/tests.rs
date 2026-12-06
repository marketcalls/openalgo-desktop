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

/// The route guards' probe: who the handler sees.
async fn probe(caller: Caller) -> String {
    let kind = caller.device().map_or("session", |_| "device");
    format!("{} {}", caller.username(), kind)
}

/// `/probe` behind one of the route guards, with the session layer in
/// front as in the app.
fn guarded(ctx: &std::sync::Arc<AppState>, only_devices: bool) -> axum::Router {
    use axum::middleware::from_fn_with_state;
    let state = (ctx.clone(), Scope::ReadMarket);
    let route = if only_devices {
        axum::routing::get(probe).route_layer(from_fn_with_state(state, device_only))
    } else {
        axum::routing::get(probe).route_layer(from_fn_with_state(state, session_or_device))
    };
    axum::Router::new()
        .route("/probe", route)
        .layer(from_fn_with_state(
            ctx.clone(),
            crate::server::middleware::session_layer,
        ))
        .with_state(ctx.clone())
}

async fn call(
    app: axum::Router,
    cookie: Option<&str>,
    token: Option<&str>,
    through_tunnel: bool,
) -> (StatusCode, String) {
    use tower::ServiceExt;
    let mut r = axum::http::Request::builder().uri("/probe");
    if let Some(c) = cookie {
        r = r.header(header::COOKIE, c);
    }
    if let Some(t) = token {
        r = r.header(header::AUTHORIZATION, format!("Bearer {}", t));
    }
    let mut req = r.body(axum::body::Body::empty()).unwrap();
    if through_tunnel {
        req.extensions_mut()
            .insert(crate::server::source::ThroughBuiltInTunnel);
    }
    let resp = app.oneshot(req).await.unwrap();
    let status = resp.status();
    let body = axum::body::to_bytes(resp.into_body(), 1 << 16)
        .await
        .unwrap();
    (status, String::from_utf8_lossy(&body).into_owned())
}

/// Web test_device_auth_guard.py::test_a_browser_without_a_bearer_header_goes_through_check_session_validity,
/// ::test_a_valid_token_passes_and_never_touches_the_web_session,
/// ::test_a_session_cookie_next_to_a_bad_token_is_401 and
/// ::test_current_username_is_the_session_user_for_a_browser.
#[tokio::test]
async fn session_or_device_decides_by_the_token_when_there_is_one() {
    let fx = Fx::new();
    let ctx = &fx.t.ctx;
    let d = signed_in_device(ctx, &[Scope::ReadMarket]).unwrap();
    let s = ctx.sessions.create(ctx.now());
    ctx.sessions
        .update(&s.id, |x| x.user = Some("trader".into()));
    let cookie = format!("session={}", s.id);
    let app = || guarded(ctx, false);
    assert_eq!(
        call(app(), None, None, false).await.0,
        StatusCode::UNAUTHORIZED
    );
    let ok = (StatusCode::OK, "trader session".to_string());
    assert_eq!(call(app(), Some(&cookie), None, false).await, ok);
    let device = (StatusCode::OK, "trader device".to_string());
    assert_eq!(
        call(app(), None, Some(&d.access_token), false).await,
        device
    );
    let (status, body) = call(app(), Some(&cookie), Some("junk"), false).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert!(
        body.contains("invalid_token") && body.contains(NOT_VALID),
        "{}",
        body
    );
    // Through a tunnel there is no session path.
    let (status, body) = call(app(), Some(&cookie), None, true).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert!(body.contains(NO_SIGN_IN), "{}", body);
}

/// Web test_device_watchlists.py::test_a_web_session_alone_is_a_401 and
/// ::test_a_signed_out_device_is_refused: only a device's token reaches a
/// device-only route, and only with the route's permission.
#[tokio::test]
async fn device_only_takes_a_device_token_and_nothing_else() {
    let fx = Fx::new();
    let ctx = &fx.t.ctx;
    let market = signed_in_device(ctx, &[Scope::ReadMarket]).unwrap();
    let account = signed_in_device(ctx, &[Scope::ReadAccount]).unwrap();
    let s = ctx.sessions.create(ctx.now());
    ctx.sessions
        .update(&s.id, |x| x.user = Some("trader".into()));
    let cookie = format!("session={}", s.id);
    let app = || guarded(ctx, true);
    let (status, body) = call(app(), Some(&cookie), None, false).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert!(
        body.contains("invalid_request") && body.contains(NO_SIGN_IN),
        "{}",
        body
    );
    let device = (StatusCode::OK, "trader device".to_string());
    assert_eq!(
        call(app(), None, Some(&market.access_token), false).await,
        device
    );
    let (status, body) = call(app(), None, Some(&account.access_token), false).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert!(body.contains("to read market data"), "{}", body);
    crate::device_auth::service::sign_out::sign_out(ctx, &market.device_id, "test").unwrap();
    let (status, body) = call(app(), None, Some(&market.access_token), false).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert!(body.contains(SIGNED_OUT), "{}", body);
}

/// Design revision R2.5 step 2: a header that is no RFC 6750 token counts
/// as junk; an empty one is only told to sign in.
#[tokio::test]
async fn a_malformed_header_is_junk_and_an_empty_one_is_not() {
    let fx = Fx::new();
    let r = authenticate(fx.ctx(), Required::Any, Some("a b")).unwrap_err();
    assert_eq!((r.message.as_ref(), r.junk), (NO_SIGN_IN, true));
    let r = authenticate(fx.ctx(), Required::Any, Some("")).unwrap_err();
    assert_eq!((r.message.as_ref(), r.junk), (NO_SIGN_IN, false));
}
