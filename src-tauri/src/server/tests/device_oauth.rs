//! Device sign-in's discovery and machine endpoints over the full router
//! (`routes::devices::machine`; web test/test_device_oauth_endpoints.py,
//! design 6.1 to 6.4, 8 and 11).

use super::*;
use crate::device_auth::reply::UNREADABLE;
use crate::device_auth::service::{INCOMPLETE, NOT_A_CLIENT, NOT_READY_LOCKED, TOO_MANY_REQUESTS};
use crate::server::ratelimit::Bucket;

pub(super) const MOBILE: &str = "openalgo-mobile";

/// The account with its API key, device sign-in on.
pub(super) fn on(h: &H) {
    h.setup();
    crate::device_auth::settings::change(h.ctx(), &json!({"enabled": true}), USER).unwrap();
}

/// The address the app is opened at, as a phone on this computer names it.
pub(super) fn host(h: &H) -> String {
    format!("127.0.0.1:{}", h.ctx().server_config().http_port)
}

/// A machine endpoint's form POST naming the app's own address.
pub(super) fn machine(h: &H, path: &str, fields: &[(&str, &str)]) -> Request<Body> {
    let mut r = form(path, fields);
    r.headers_mut()
        .insert(header::HOST, host(h).parse().unwrap());
    r
}

/// The same request from a device on the network at `ip`.
pub(super) fn from_device(h: &H, mut r: Request<Body>, ip: &str) -> Request<Body> {
    r.extensions_mut()
        .insert(axum::extract::ConnectInfo(std::net::SocketAddr::new(
            ip.parse().unwrap(),
            50000,
        )));
    r.headers_mut()
        .insert(header::HOST, host(h).parse().unwrap());
    r
}

/// A new sign-in request from this computer: the code endpoint's answer.
pub(super) async fn start(h: &H) -> Value {
    let (s, v) = h
        .json(machine(h, "/oauth/device/code", &[("client_id", MOBILE)]))
        .await;
    assert_eq!(s, StatusCode::OK, "{}", v);
    v
}

/// A signed-in browser session whose password was just confirmed.
pub(super) fn fresh_session(h: &H) -> (String, String) {
    let (cookie, csrf) = h.session(true);
    let id = cookie.trim_start_matches("session=").to_string();
    let now = h.ctx().now();
    h.ctx()
        .sessions
        .update(&id, |s| s.password_verified_at = Some(now));
    (cookie, csrf)
}

/// Approve `user_code` for `scopes` through the session API.
pub(super) async fn approve(h: &H, user_code: &str, scopes: &[&str]) {
    let (cookie, csrf) = fresh_session(h);
    let r = with_session(
        post_json(
            "/devices/api/request/approve",
            json!({"user_code": user_code, "scopes": scopes}),
        ),
        &cookie,
        Some(&csrf),
    );
    let (s, v) = h.json(r).await;
    assert_eq!(s, StatusCode::OK, "{}", v);
}

pub(super) async fn poll(h: &H, device_code: &str) -> (StatusCode, Value) {
    h.json(machine(
        h,
        "/oauth/device/token",
        &[
            ("grant_type", "urn:ietf:params:oauth:grant-type:device_code"),
            ("device_code", device_code),
            ("client_id", MOBILE),
        ],
    ))
    .await
}

pub(super) async fn refresh(h: &H, token: &str) -> (StatusCode, Value) {
    h.json(machine(
        h,
        "/oauth/device/token",
        &[
            ("grant_type", "refresh_token"),
            ("refresh_token", token),
            ("client_id", MOBILE),
        ],
    ))
    .await
}

/// A signed-in device (code, approval, poll) with `scopes`: its tokens.
pub(super) async fn signed_in(h: &H, scopes: &[&str]) -> Value {
    let started = start(h).await;
    approve(h, started["user_code"].as_str().unwrap(), scopes).await;
    let (s, v) = poll(h, started["device_code"].as_str().unwrap()).await;
    assert_eq!(s, StatusCode::OK, "{}", v);
    v
}

/// Web ::test_code_returns_the_rfc_8628_fields: the fields, links built
/// from the address the device used, never cached, no cookie.
#[tokio::test]
async fn code_returns_the_rfc_8628_fields() {
    let h = H::new();
    on(&h);
    let (s, headers, body) = h
        .send(machine(&h, "/oauth/device/code", &[("client_id", MOBILE)]))
        .await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(headers[header::CACHE_CONTROL], "no-store");
    assert_eq!(headers[header::PRAGMA], "no-cache");
    assert!(headers.get(header::SET_COOKIE).is_none());
    let v: Value = serde_json::from_slice(&body).unwrap();
    let code = v["user_code"].as_str().unwrap();
    assert_eq!(code.len(), 9, "{}", v);
    assert_eq!(v["device_code"].as_str().unwrap().len(), 43);
    let uri = format!("http://{}/device", host(&h));
    assert_eq!(v["verification_uri"], uri);
    assert_eq!(
        v["verification_uri_complete"],
        format!("{}?user_code={}", uri, code)
    );
    assert_eq!(
        (v["expires_in"].as_i64(), v["interval"].as_i64()),
        (Some(600), Some(5))
    );
}

/// Web ::test_code_with_an_unknown_client_is_invalid_client,
/// ::test_code_without_a_client_is_invalid_request,
/// ::test_missing_parameters_are_invalid_request and
/// ::test_another_grant_type_is_unsupported_grant_type.
#[tokio::test]
async fn incomplete_or_foreign_requests_are_refused_in_the_rfc_shape() {
    // A machine endpoint, its form, and the refusal's code and sentence.
    type Case<'a> = (&'a str, &'a [(&'a str, &'a str)], &'a str, &'a str);
    let h = H::new();
    on(&h);
    let cases: [Case; 5] = [
        ("/oauth/device/code", &[], "invalid_request", INCOMPLETE),
        (
            "/oauth/device/code",
            &[("client_id", "openalgo-desktop")],
            "invalid_client",
            NOT_A_CLIENT,
        ),
        (
            "/oauth/device/token",
            &[("client_id", MOBILE)],
            "invalid_request",
            INCOMPLETE,
        ),
        (
            "/oauth/device/token",
            &[("grant_type", "password"), ("client_id", MOBILE)],
            "unsupported_grant_type",
            "This server signs devices in with a code only.",
        ),
        (
            "/oauth/device/token",
            &[("grant_type", "refresh_token"), ("client_id", "nope")],
            "invalid_client",
            NOT_A_CLIENT,
        ),
    ];
    for (path, fields, error, description) in cases {
        let (s, v) = h.json(machine(&h, path, fields)).await;
        assert_eq!(s, StatusCode::BAD_REQUEST, "{} {:?}", path, fields);
        assert_eq!(
            v,
            json!({"error": error, "error_description": description}),
            "{} {:?}",
            path,
            fields
        );
    }
}

/// Web ::test_a_json_body_is_invalid_request: every machine endpoint reads a
/// form only.
#[tokio::test]
async fn a_json_body_is_invalid_request() {
    let h = H::new();
    on(&h);
    for path in [
        "/oauth/device/code",
        "/oauth/device/token",
        "/oauth/device/revoke",
    ] {
        let mut r = post_json(path, json!({"client_id": MOBILE}));
        r.headers_mut()
            .insert(header::HOST, host(&h).parse().unwrap());
        let (s, v) = h.json(r).await;
        assert_eq!(s, StatusCode::BAD_REQUEST, "{}", path);
        assert_eq!(v["error"], "invalid_request", "{}", path);
        assert_eq!(v["error_description"], UNREADABLE, "{}", path);
    }
}

/// Web ::test_code_approve_token_refresh_and_revoke: the whole flow over
/// HTTP, and a revoked device's refresh is refused.
#[tokio::test]
async fn code_approve_token_refresh_and_revoke() {
    let h = H::new();
    on(&h);
    let started = start(&h).await;
    let device_code = started["device_code"].as_str().unwrap();
    let (s, v) = poll(&h, device_code).await;
    assert_eq!(
        (s, v["error"].as_str()),
        (StatusCode::BAD_REQUEST, Some("authorization_pending"))
    );
    approve(&h, started["user_code"].as_str().unwrap(), &["read:market"]).await;
    h.t.clock.advance(chrono::Duration::seconds(6));
    let (s, tokens) = poll(&h, device_code).await;
    assert_eq!(s, StatusCode::OK, "{}", tokens);
    assert_eq!(tokens["token_type"], "Bearer");
    assert_eq!(tokens["scope"], "read:market");
    assert_eq!(tokens["expires_in"], 900);
    let (s, again) = poll(&h, device_code).await;
    assert_eq!(
        (s, again["error"].as_str()),
        (StatusCode::BAD_REQUEST, Some("invalid_grant"))
    );
    let (s, renewed) = refresh(&h, tokens["refresh_token"].as_str().unwrap()).await;
    assert_eq!(s, StatusCode::OK, "{}", renewed);
    assert_eq!(renewed["device_id"], tokens["device_id"]);
    let latest = renewed["refresh_token"].as_str().unwrap();
    let (s, v) = h
        .json(machine(
            &h,
            "/oauth/device/revoke",
            &[("token", latest), ("client_id", MOBILE)],
        ))
        .await;
    assert_eq!((s, v), (StatusCode::OK, json!({})));
    let (s, v) = refresh(&h, latest).await;
    assert_eq!(
        (s, v["error"].as_str()),
        (StatusCode::BAD_REQUEST, Some("invalid_grant"))
    );
}

/// Web ::test_while_off_no_sign_in_starts_or_finishes_and_none_is_refreshed
/// and ::test_while_off_a_device_still_signs_itself_out.
#[tokio::test]
async fn while_off_nothing_starts_or_refreshes_but_a_device_signs_itself_out() {
    let h = H::new();
    on(&h);
    let tokens = signed_in(&h, &["read:market"]).await;
    crate::device_auth::settings::change(h.ctx(), &json!({"enabled": false}), USER).unwrap();
    let (s, v) = h
        .json(machine(&h, "/oauth/device/code", &[("client_id", MOBILE)]))
        .await;
    assert_eq!(
        (s, v["error"].as_str()),
        (StatusCode::NOT_FOUND, Some("turned_off"))
    );
    let rt = tokens["refresh_token"].as_str().unwrap();
    let (s, v) = refresh(&h, rt).await;
    assert_eq!(
        (s, v["error"].as_str()),
        (StatusCode::NOT_FOUND, Some("turned_off"))
    );
    let (s, v) = h
        .json(get_with_host(&h, "/.well-known/openalgo-device"))
        .await;
    assert_eq!(
        (s, v["reason"].as_str()),
        (StatusCode::OK, Some("turned_off"))
    );
    let (s, v) = h
        .json(machine(
            &h,
            "/oauth/device/revoke",
            &[("token", rt), ("client_id", MOBILE)],
        ))
        .await;
    assert_eq!((s, v), (StatusCode::OK, json!({})));
    crate::device_auth::settings::change(h.ctx(), &json!({"enabled": true}), USER).unwrap();
    let (s, v) = refresh(&h, rt).await;
    assert_eq!(
        (s, v["error"].as_str()),
        (StatusCode::BAD_REQUEST, Some("invalid_grant"))
    );
}

fn get_with_host(h: &H, path: &str) -> Request<Body> {
    let mut r = get(path);
    r.headers_mut()
        .insert(header::HOST, host(h).parse().unwrap());
    r
}

/// Web ::test_not_ready_refuses_the_sign_out_too; design revision R6.3:
/// while OpenAlgo is locked every machine endpoint answers 404
/// `server_not_ready` and discovery says so; nobody is signed out. The app
/// keeps its refresh token on that 404 (docs/mobile.md section 3): the same
/// revoke sent again once the trader signed in signs the device out.
#[tokio::test]
async fn while_locked_every_machine_endpoint_is_not_ready() {
    let h = H::new();
    on(&h);
    let tokens = signed_in(&h, &["read:market"]).await;
    h.ctx().security.lock();
    let rt = tokens["refresh_token"].as_str().unwrap();
    for r in [
        machine(&h, "/oauth/device/code", &[("client_id", MOBILE)]),
        machine(
            &h,
            "/oauth/device/revoke",
            &[("token", rt), ("client_id", MOBILE)],
        ),
    ] {
        let (s, v) = h.json(r).await;
        assert_eq!(s, StatusCode::NOT_FOUND, "{}", v);
        assert_eq!(
            v,
            json!({"error": "server_not_ready", "error_description": NOT_READY_LOCKED})
        );
    }
    let (s, v) = refresh(&h, rt).await;
    assert_eq!(
        (s, v["error"].as_str()),
        (StatusCode::NOT_FOUND, Some("server_not_ready"))
    );
    let (_, v) = h
        .json(get_with_host(&h, "/.well-known/openalgo-device"))
        .await;
    assert_eq!(v["reason"], "server_not_ready");
    let live = || {
        crate::device_auth::service::devices::live_grant(
            h.ctx(),
            tokens["device_id"].as_str().unwrap(),
        )
        .unwrap()
        .is_some()
    };
    assert!(live());
    let login = multipart("/auth/login", &[("username", USER), ("password", PASSWORD)]);
    let (s, v) = h.json(from_the_app_window(h.ctx(), login)).await;
    assert_eq!(s, StatusCode::OK, "{}", v);
    let again = machine(
        &h,
        "/oauth/device/revoke",
        &[("token", rt), ("client_id", MOBILE)],
    );
    let (s, v) = h.json(again).await;
    assert_eq!((s, v), (StatusCode::OK, json!({})));
    assert!(!live(), "the revoke sent again signed the device out");
}

/// Web ::test_revoke_with_an_unknown_token_is_200: 200 `{}`, and the unknown
/// token counts on the caller's failure budget.
#[tokio::test]
async fn revoke_with_an_unknown_token_is_200_and_counted() {
    let h = H::new();
    on(&h);
    let ip: std::net::IpAddr = "192.168.1.30".parse().unwrap();
    for i in 0..10 {
        let fake = format!("oadr_{}", "x".repeat(40 + i));
        let r = machine(
            &h,
            "/oauth/device/revoke",
            &[("token", &fake), ("client_id", MOBILE)],
        );
        let (s, v) = h.json(from_device(&h, r, "192.168.1.30")).await;
        assert_eq!((s, v), (StatusCode::OK, json!({})));
    }
    assert!(crate::server::middleware::failures_exhausted(
        h.ctx(),
        ip,
        Bucket::ApiKeyFail
    ));
}

/// Web ::test_plain_http_from_the_internet_is_refused_on_code_and_token,
/// ::test_plain_http_from_the_lan_works,
/// ::test_a_client_the_server_cannot_place_needs_tls_on_code_and_token and
/// ::test_a_sign_out_over_plain_http_from_the_internet_still_signs_the_device_out;
/// design 11: TLS only through the built-in tunnel.
#[tokio::test]
async fn plain_http_is_for_the_local_network_and_the_built_in_tunnel() {
    use crate::device_auth::network::{HTTPS_REQUIRED, UNPLACED};
    let h = H::new();
    on(&h);
    let code = || machine(&h, "/oauth/device/code", &[("client_id", MOBILE)]);
    let (s, _) = h.json(from_device(&h, code(), "192.168.1.30")).await;
    assert_eq!(s, StatusCode::OK);
    let (s, v) = h.json(from_device(&h, code(), "8.8.8.8")).await;
    assert_eq!(
        (s, v["error_description"].as_str()),
        (StatusCode::BAD_REQUEST, Some(HTTPS_REQUIRED))
    );
    let mut foreign_tunnel = code();
    foreign_tunnel
        .headers_mut()
        .insert("x-forwarded-for", "203.0.113.7".parse().unwrap());
    let (_, v) = h.json(foreign_tunnel).await;
    assert_eq!(v["error_description"], UNPLACED);
    let mut ours = code();
    ours.extensions_mut()
        .insert(crate::server::source::ThroughBuiltInTunnel);
    let (s, v) = h.json(ours).await;
    assert_eq!(s, StatusCode::OK, "{}", v);
    assert!(v["verification_uri"]
        .as_str()
        .unwrap()
        .starts_with("https://"));
    let tokens = signed_in(&h, &["read:market"]).await;
    let rt = tokens["refresh_token"].as_str().unwrap();
    let r = machine(
        &h,
        "/oauth/device/revoke",
        &[("token", rt), ("client_id", MOBILE)],
    );
    let (s, _) = h.json(from_device(&h, r, "8.8.8.8")).await;
    assert_eq!(s, StatusCode::OK);
    let (_, v) = refresh(&h, rt).await;
    assert_eq!(v["error"], "invalid_grant");
}

/// Web ::test_the_eleventh_code_request_in_a_minute_from_one_address_is_429:
/// the window is charged before the form is read.
#[tokio::test]
async fn the_eleventh_code_request_in_a_minute_from_one_address_is_429() {
    let h = H::new();
    on(&h);
    let unreadable = || {
        let mut r = post_json("/oauth/device/code", json!({}));
        r.headers_mut()
            .insert(header::HOST, host(&h).parse().unwrap());
        from_device(&h, r, "192.168.1.30")
    };
    for _ in 0..10 {
        let (s, _) = h.json(unreadable()).await;
        assert_eq!(s, StatusCode::BAD_REQUEST);
    }
    let (s, headers, body) = h.send(unreadable()).await;
    assert_eq!(s, StatusCode::TOO_MANY_REQUESTS);
    assert_eq!(headers[header::RETRY_AFTER], "60");
    let v: Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(
        v,
        json!({"error": "temporarily_unavailable", "error_description": TOO_MANY_REQUESTS})
    );
    // Another device is not affected.
    let r = machine(&h, "/oauth/device/code", &[("client_id", MOBILE)]);
    let (s, _) = h.json(from_device(&h, r, "192.168.1.31")).await;
    assert_eq!(s, StatusCode::OK);
}

/// Web ::test_one_device_code_polled_too_often_is_limited_alone: 20 polls a
/// minute per device code, under its own key; another code polls on.
#[tokio::test]
async fn one_device_code_polled_too_often_is_limited_alone() {
    let h = H::new();
    on(&h);
    let first = start(&h).await;
    let second = start(&h).await;
    let code = first["device_code"].as_str().unwrap();
    for _ in 0..20 {
        let (s, _) = poll(&h, code).await;
        assert_eq!(s, StatusCode::BAD_REQUEST);
    }
    let (s, v) = poll(&h, code).await;
    assert_eq!(
        (s, v["error"].as_str()),
        (
            StatusCode::TOO_MANY_REQUESTS,
            Some("temporarily_unavailable")
        )
    );
    let (s, v) = poll(&h, second["device_code"].as_str().unwrap()).await;
    assert_eq!(
        (s, v["error"].as_str()),
        (StatusCode::BAD_REQUEST, Some("authorization_pending"))
    );
}

/// Web ::test_floods_never_cause_a_429_for_a_valid_refresh: a flood of
/// invented refresh tokens from the same address spends only its failure
/// budget; the device's own refresh still works.
#[tokio::test]
async fn floods_never_cause_a_429_for_a_valid_refresh() {
    let h = H::new();
    on(&h);
    let tokens = signed_in(&h, &["read:market"]).await;
    for i in 0..40 {
        let fake = format!("oadr_{}", "y".repeat(40 + i % 3));
        let (s, v) = refresh(&h, &fake).await;
        assert_eq!(
            (s, v["error"].as_str()),
            (StatusCode::BAD_REQUEST, Some("invalid_grant"))
        );
    }
    let (s, v) = refresh(&h, tokens["refresh_token"].as_str().unwrap()).await;
    assert_eq!(s, StatusCode::OK, "{}", v);
}

/// Design 6.2 step 1 and revision m7: a cross-site browser request is
/// refused before anything is counted.
#[tokio::test]
async fn a_cross_site_request_is_refused_before_any_window() {
    let h = H::new();
    on(&h);
    for path in [
        "/oauth/device/code",
        "/oauth/device/token",
        "/oauth/device/revoke",
    ] {
        for _ in 0..12 {
            let mut r = machine(&h, path, &[("client_id", MOBILE)]);
            r.headers_mut()
                .insert(header::ORIGIN, "http://evil.example".parse().unwrap());
            let (s, v) = h.json(r).await;
            assert_eq!(s, StatusCode::FORBIDDEN, "{}", path);
            assert_eq!(
                v,
                json!({"error": "invalid_request", "error_description": "This request was blocked."})
            );
        }
    }
    let (s, _) = h
        .json(machine(&h, "/oauth/device/code", &[("client_id", MOBILE)]))
        .await;
    assert_eq!(s, StatusCode::OK);
}

/// Web ::test_the_machine_views_work_with_csrf_on_once_exempted and
/// ::test_no_view_reads_the_session: no CSRF token is asked for and a
/// session cookie changes nothing; the session API keeps its CSRF check.
#[tokio::test]
async fn machine_endpoints_skip_csrf_and_the_session_api_keeps_it() {
    let h = H::new();
    on(&h);
    let (cookie, _) = h.session(true);
    let r = with_session(
        machine(&h, "/oauth/device/code", &[("client_id", MOBILE)]),
        &cookie,
        None,
    );
    let (s, v) = h.json(r).await;
    assert_eq!(s, StatusCode::OK, "{}", v);
    let r = with_session(
        post_json(
            "/devices/api/request/deny",
            json!({"user_code": "ABCD-EFGH"}),
        ),
        &cookie,
        None,
    );
    let (s, _) = h.json(r).await;
    assert_eq!(
        s,
        StatusCode::BAD_REQUEST,
        "the session API needs its CSRF token"
    );
}

/// Design 6.1: discovery is never cached, varies by Host, and its links
/// follow the address the device used.
#[tokio::test]
async fn discovery_follows_the_host_and_is_never_cached() {
    let h = H::new();
    on(&h);
    let (s, headers, body) = h
        .send(get_with_host(&h, "/.well-known/openalgo-device"))
        .await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(headers[header::CACHE_CONTROL], "no-store");
    assert_eq!(headers[header::VARY], "Host");
    let v: Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(
        v["token_endpoint"],
        format!("http://{}/oauth/device/token", host(&h))
    );
    assert_eq!(v["product"], "desktop");
}

/// Design revision R2.6 and guarantee G3: a machine endpoint's 404
/// (`turned_off`, `server_not_ready`) is an answer, never a sign of a
/// scanner, so a phone that keeps refreshing while device sign-in is off is
/// not banned; a routing miss from the same address still counts.
#[tokio::test]
async fn a_phone_refreshing_while_off_is_never_banned() {
    let h = H::new();
    on(&h);
    {
        let c = h.ctx().sqlite.conn().unwrap();
        let mut st = crate::db::sqlite::webui::security_settings(&c).unwrap();
        st.auto_ban_enabled = true;
        st.threshold_404 = 5;
        crate::db::sqlite::webui::set_security_settings(&c, &st).unwrap();
    }
    h.ctx().monitor.invalidate_settings();
    let tokens = signed_in(&h, &["read:market"]).await;
    crate::device_auth::settings::change(h.ctx(), &json!({"enabled": false}), USER).unwrap();
    let phone = "192.168.1.30";
    let rt = tokens["refresh_token"].as_str().unwrap();
    for _ in 0..20 {
        let r = machine(
            &h,
            "/oauth/device/token",
            &[
                ("grant_type", "refresh_token"),
                ("refresh_token", rt),
                ("client_id", MOBILE),
            ],
        );
        let (s, _) = h.json(from_device(&h, r, phone)).await;
        assert_eq!(s, StatusCode::NOT_FOUND);
    }
    h.ctx().monitor.drain_now(h.ctx());
    assert!(!h.ctx().monitor.is_banned(phone, h.ctx().now()));
    for i in 0..10 {
        let r = get(&format!("/no-such-page-{}.php", i));
        let _ = h.send(from_device(&h, r, phone)).await;
    }
    h.ctx().monitor.drain_now(h.ctx());
    assert!(h.ctx().monitor.is_banned(phone, h.ctx().now()));
}

/// Availability guarantees G2 and G4 for the app's own sign-out: strangers
/// who spend the revoke window through the built-in tunnel (one identity)
/// or the aggregate of this machine's own IPv6 network (link-local here)
/// get a 429 on their next revoke, and a phone's real refresh token still
/// signs it out from either (a known token is charged to its own window).
#[tokio::test]
async fn strangers_cannot_keep_a_phone_from_signing_itself_out() {
    use crate::device_auth::service::devices::live_grant;
    use crate::device_auth::Scope;
    let h = H::new();
    on(&h);
    let revoke = |token: &str| {
        machine(
            &h,
            "/oauth/device/revoke",
            &[("token", token), ("client_id", MOBILE)],
        )
    };
    let junk = |n: usize| format!("oadr_{}", "q".repeat(40 + n));
    let ours = |mut r: Request<Body>| {
        r.extensions_mut()
            .insert(crate::server::source::ThroughBuiltInTunnel);
        r
    };
    let rotated = |n: usize| format!("fe80::7:{:x}", n + 1);
    let limit = crate::device_auth::limits::DeviceLimit::Revoke.limit().0;
    let aggregate = limit * crate::server::ratelimit::AGGREGATE_FACTOR;
    // How a source's n-th request is sent, and how many revokes spend it.
    type Via<'a> = Box<dyn Fn(Request<Body>, usize) -> Request<Body> + 'a>;
    let sources: [(&str, Via<'_>, usize); 2] = [
        ("the built-in tunnel", Box::new(|r, _| ours(r)), limit),
        (
            "this machine's own network",
            Box::new(|r, n| from_device(&h, r, &rotated(n))),
            aggregate,
        ),
    ];
    for (name, via, spend) in &sources {
        let phone =
            crate::device_auth::testing::signed_in_device(h.ctx(), &[Scope::ReadMarket]).unwrap();
        for n in 0..*spend {
            let (s, v) = h.json(via(revoke(&junk(n)), n)).await;
            assert_eq!(
                (s, v),
                (StatusCode::OK, json!({})),
                "{} stranger {}",
                name,
                n
            );
        }
        let (s, _) = h.json(via(revoke(&junk(*spend)), *spend)).await;
        assert_eq!(
            s,
            StatusCode::TOO_MANY_REQUESTS,
            "{}: the next stranger",
            name
        );
        let (s, v) = h.json(via(revoke(&phone.refresh_token), 9_999)).await;
        assert_eq!((s, v), (StatusCode::OK, json!({})), "{}: the phone", name);
        assert!(
            live_grant(h.ctx(), &phone.device_id).unwrap().is_none(),
            "{}: the phone is signed out",
            name
        );
    }
}

/// Pins a known residual (docs/security/known-residuals.md, "Device
/// sign-in's start caps behind the tunnel"): every caller through the
/// built-in tunnel is one address, so they share the web's per-address cap
/// of three requests waiting for approval; the fourth through the tunnel
/// is told to wait, while a device on the network still starts. The
/// install-wide cap (20) is not handed to the tunnel on purpose.
#[tokio::test]
async fn the_tunnel_shares_the_per_address_cap_on_waiting_requests() {
    use crate::device_auth::service::{MAX_PENDING_PER_ADDRESS, TOO_MANY_PENDING};
    let h = H::new();
    on(&h);
    let through_tunnel = || {
        let mut r = machine(&h, "/oauth/device/code", &[("client_id", MOBILE)]);
        r.extensions_mut()
            .insert(crate::server::source::ThroughBuiltInTunnel);
        r
    };
    for n in 0..MAX_PENDING_PER_ADDRESS {
        let (s, v) = h.json(through_tunnel()).await;
        assert_eq!(s, StatusCode::OK, "tunnel request {}: {}", n, v);
    }
    let (s, v) = h.json(through_tunnel()).await;
    assert_eq!(
        (s, v["error_description"].as_str()),
        (StatusCode::TOO_MANY_REQUESTS, Some(TOO_MANY_PENDING))
    );
    let r = machine(&h, "/oauth/device/code", &[("client_id", MOBILE)]);
    let (s, v) = h.json(from_device(&h, r, "192.168.1.30")).await;
    assert_eq!(s, StatusCode::OK, "a device on the network: {}", v);
}

const TV: &str = "openalgo-tv";

/// A token endpoint form naming `client_id`.
fn token_as(h: &H, client_id: &str, fields: &[(&str, &str)]) -> Request<Body> {
    let mut all = fields.to_vec();
    all.push(("client_id", client_id));
    machine(h, "/oauth/device/token", &all)
}

/// Web test_device_auth_catalogue.py::test_first_party_clients,
/// test_device_auth_grants.py::test_revoked_grant_and_client_mismatch_are_invalid_grant
/// and ::test_another_client_cannot_use_the_grace, over the router: the TV
/// app signs in with its own defaults (no trading unless it asks), the
/// approval page names it, and neither app can use the other's tokens.
#[tokio::test]
async fn the_tv_app_signs_in_with_its_own_defaults_and_not_with_a_phones_tokens() {
    let h = H::new();
    on(&h);
    let (s, v) = h
        .json(machine(&h, "/oauth/device/code", &[("client_id", TV)]))
        .await;
    assert_eq!(s, StatusCode::OK, "{}", v);
    let code = v["user_code"].as_str().unwrap().to_string();
    let device_code = v["device_code"].as_str().unwrap().to_string();

    let (cookie, csrf) = fresh_session(&h);
    let lookup = with_session(
        post_json("/devices/api/request/lookup", json!({ "user_code": code })),
        &cookie,
        Some(&csrf),
    );
    let (s, v) = h.json(lookup).await;
    assert_eq!(s, StatusCode::OK, "{}", v);
    assert_eq!(v["request"]["client_id"], TV);
    assert_eq!(v["request"]["client_name"], "OpenAlgo TV");
    let asked: Vec<&str> = v["request"]["scopes"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| s["name"].as_str().unwrap())
        .collect();
    assert!(!asked.contains(&"write:orders"), "{}", v);
    assert!(asked.starts_with(&["read:market", "read:account"]), "{}", v);

    // Trading was not asked for, so it cannot be granted.
    let approve = |scopes: &[&str]| {
        with_session(
            post_json(
                "/devices/api/request/approve",
                json!({"user_code": code, "scopes": scopes}),
            ),
            &cookie,
            Some(&csrf),
        )
    };
    let (s, v) = h.json(approve(&["read:market", "write:orders"])).await;
    assert_ne!(s, StatusCode::OK, "{}", v);
    let (s, v) = h.json(approve(&["read:market", "read:account"])).await;
    assert_eq!(s, StatusCode::OK, "{}", v);

    let grant = [
        ("grant_type", "urn:ietf:params:oauth:grant-type:device_code"),
        ("device_code", device_code.as_str()),
    ];
    let (s, v) = h.json(token_as(&h, MOBILE, &grant)).await;
    assert_eq!(
        (s, v["error"].as_str()),
        (StatusCode::BAD_REQUEST, Some("invalid_grant")),
        "{}",
        v
    );
    let (s, tv) = h.json(token_as(&h, TV, &grant)).await;
    assert_eq!(s, StatusCode::OK, "{}", tv);
    assert_eq!(tv["scope"], "read:market read:account");

    // Each app's refresh token is its own.
    let phone = signed_in(&h, &["read:market"]).await;
    for (token, other) in [(&tv, MOBILE), (&phone, TV)] {
        let rt = token["refresh_token"].as_str().unwrap();
        let (s, v) = h
            .json(token_as(
                &h,
                other,
                &[("grant_type", "refresh_token"), ("refresh_token", rt)],
            ))
            .await;
        assert_eq!(
            (s, v["error"].as_str()),
            (StatusCode::BAD_REQUEST, Some("invalid_grant")),
            "{}",
            v
        );
    }
    let rt = tv["refresh_token"].as_str().unwrap();
    let (s, v) = h
        .json(token_as(
            &h,
            TV,
            &[("grant_type", "refresh_token"), ("refresh_token", rt)],
        ))
        .await;
    assert_eq!(s, StatusCode::OK, "{}", v);
    let (s, v) = h
        .json(token_as(
            &h,
            "nobody",
            &[("grant_type", "refresh_token"), ("refresh_token", rt)],
        ))
        .await;
    assert_eq!(
        (s, v["error"].as_str()),
        (StatusCode::BAD_REQUEST, Some("invalid_client")),
        "{}",
        v
    );
}
