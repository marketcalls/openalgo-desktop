//! Bearer device tokens on `/api/v1` over the full router
//! (`device_auth::api_gate`; web test/test_device_auth_api_gate.py and
//! test_device_auth_guard.py, design 7 and revision R2.5).

use super::*;
use crate::device_auth::api_gate::{NOT_AN_OBJECT, NO_API_KEY};
use crate::device_auth::guard::{
    NOT_FOR_DEVICES, NOT_VALID, NO_SIGN_IN, SIGNED_OUT, TRADING_OFF, TURNED_OFF,
};
use crate::device_auth::testing::{signed_in_device, SignedInDevice};
use crate::device_auth::Scope;
use crate::server::ratelimit::Bucket;

fn device(h: &H, scopes: &[Scope]) -> SignedInDevice {
    signed_in_device(h.ctx(), scopes).unwrap()
}

/// A request with `Authorization: Bearer <token>`.
fn bearer(mut r: Request<Body>, token: &str) -> Request<Body> {
    r.headers_mut().insert(
        header::AUTHORIZATION,
        format!("Bearer {}", token).parse().unwrap(),
    );
    r
}

fn post_raw(path: &str, body: &str, content_type: Option<&str>) -> Request<Body> {
    let mut b = Request::builder().method(Method::POST).uri(path);
    if let Some(t) = content_type {
        b = b.header(header::CONTENT_TYPE, t);
    }
    b.body(Body::from(body.to_string())).unwrap()
}

fn from_lan(h: &H, mut r: Request<Body>, ip: &str) -> Request<Body> {
    r.extensions_mut()
        .insert(axum::extract::ConnectInfo(std::net::SocketAddr::new(
            ip.parse().unwrap(),
            50000,
        )));
    r.headers_mut().insert(
        header::HOST,
        format!("127.0.0.1:{}", h.ctx().server_config().http_port)
            .parse()
            .unwrap(),
    );
    r
}

/// Status, `WWW-Authenticate`, `Cache-Control` and body of a refusal.
async fn refused(h: &H, r: Request<Body>) -> (StatusCode, String, String, Value) {
    let (s, headers, body) = h.send(r).await;
    let text = |n: header::HeaderName| {
        headers
            .get(n)
            .and_then(|v| v.to_str().ok())
            .unwrap_or("")
            .to_string()
    };
    let v = serde_json::from_slice(&body).unwrap_or(Value::Null);
    (
        s,
        text(header::WWW_AUTHENTICATE),
        text(header::CACHE_CONTROL),
        v,
    )
}

fn audited(h: &H, event: &str) -> Vec<Value> {
    let conn = h.ctx().logs.conn().unwrap();
    let mut q = conn
        .prepare("SELECT fields FROM device_auth_audit WHERE event = ?1 ORDER BY id")
        .unwrap();
    let fields: Vec<String> = q
        .query_map([event], |r| r.get(0))
        .unwrap()
        .map(|f| f.unwrap())
        .collect();
    fields
        .iter()
        .map(|f| serde_json::from_str(f).unwrap())
        .collect()
}

/// Every value of every row of `table`, as text.
fn table_text(conn: &rusqlite::Connection, table: &str) -> String {
    let mut q = conn
        .prepare(&format!("SELECT * FROM \"{}\"", table))
        .unwrap();
    let n = q.column_count();
    let mut rows = q.query([]).unwrap();
    let mut out = String::new();
    while let Some(row) = rows.next().unwrap() {
        for i in 0..n {
            if let Ok(rusqlite::types::ValueRef::Text(t)) = row.get_ref(i) {
                out.push_str(&String::from_utf8_lossy(t));
                out.push('\n');
            }
        }
    }
    out
}

/// Web ::test_a_device_order_reaches_the_service_with_the_accounts_key,
/// ::test_a_body_with_no_content_type_is_substituted_too and
/// test_device_auth_guard.py::test_a_missing_scope_is_403_with_the_scope_named.
#[tokio::test]
async fn a_device_reaches_its_endpoint_with_the_accounts_key() {
    let h = H::new();
    h.setup();
    h.connect_broker();
    let d = device(&h, &[Scope::ReadMarket]);
    for r in [
        post_raw("/api/v1/ping", "", None),
        post_raw("/api/v1/ping", "{}", Some("text/plain")),
        post_json("/api/v1/ping", json!({})),
    ] {
        let (s, v) = h.json(bearer(r, &d.access_token)).await;
        assert_eq!(s, StatusCode::OK, "{}", v);
        assert_eq!(v["data"]["message"], "pong");
    }
    let (s, challenge, cache, v) = refused(
        &h,
        bearer(post_json("/api/v1/funds", json!({})), &d.access_token),
    )
    .await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    assert_eq!(
        challenge,
        r#"Bearer realm="openalgo", error="insufficient_scope", scope="read:account""#
    );
    assert_eq!(cache, "no-store");
    assert_eq!(
        v,
        json!({"status": "error", "error": "insufficient_scope", "message":
            "This device was not allowed to see your account. Sign it out and sign it in again with Account ticked."})
    );
}

/// Web ::test_a_device_get_reaches_its_service_with_the_key_in_args: a GET
/// is answered as for the key in its query, never as an invalid key.
#[tokio::test]
async fn a_device_get_carries_the_key_in_its_query() {
    let h = H::new();
    h.setup();
    h.connect_broker();
    let d = device(&h, &[Scope::ReadMarket]);
    // Without a key the web's field error names it; with the device's
    // token the key is in the query and checks out.
    let (s, without) = h.json(get("/api/v1/instruments?exchange=NSE")).await;
    assert_eq!(s, StatusCode::BAD_REQUEST, "{}", without);
    assert!(without["message"].get("apikey").is_some(), "{}", without);
    let r = bearer(get("/api/v1/instruments?exchange=NSE"), &d.access_token);
    let (s, v) = h.json(r).await;
    assert_ne!(s, StatusCode::FORBIDDEN, "{}", v);
    assert!(v["message"].get("apikey").is_none(), "{}", v);
    assert_ne!(v["message"], crate::services::core::INVALID_API_KEY);
}

/// Web ::test_an_api_key_request_is_answered_as_today_with_or_without_a_bearer_header,
/// ::test_a_genuine_device_token_next_to_an_api_key_is_ignored,
/// ::test_a_request_without_bearer_takes_the_quiet_path and
/// test_device_auth_guard.py::test_a_basic_authorization_header_is_not_a_device_request.
#[tokio::test]
async fn an_api_key_anywhere_wins_and_the_bearer_is_never_verified() {
    let h = H::new();
    let key = h.setup();
    h.connect_broker();
    let junk = ["not", ".a.", "token"].concat();
    let (s, headers, _) = h
        .send(bearer(
            post_json("/api/v1/ping", json!({ "apikey": key })),
            &junk,
        ))
        .await;
    assert_eq!(s, StatusCode::OK);
    assert!(headers.get(header::WWW_AUTHENTICATE).is_none());
    // The key in the query or the X-API-KEY header is today's answer: the
    // body has no key, so the web's 400 "missing field", never a 401.
    let mut by_header = bearer(post_json("/api/v1/ping", json!({})), &junk);
    by_header
        .headers_mut()
        .insert("x-api-key", key.parse().unwrap());
    let in_query = bearer(
        post_json(&format!("/api/v1/ping?apikey={}", key), json!({})),
        &junk,
    );
    for r in [by_header, in_query] {
        let (s, headers, _) = h.send(r).await;
        assert_ne!(s, StatusCode::UNAUTHORIZED);
        assert!(headers.get(header::WWW_AUTHENTICATE).is_none());
    }
    let mut basic = post_json("/api/v1/ping", json!({ "apikey": key }));
    basic
        .headers_mut()
        .insert(header::AUTHORIZATION, "Basic dXNlcjpwdw==".parse().unwrap());
    assert_eq!(h.json(basic).await.0, StatusCode::OK);
}

/// Web ::test_an_unmapped_endpoint_is_refused, ::test_head_is_refused and
/// ::test_analyzer_toggle_is_not_for_devices.
#[tokio::test]
async fn unmapped_endpoints_head_and_not_for_devices_are_refused() {
    let h = H::new();
    h.setup();
    let d = device(&h, &[Scope::ReadMarket, Scope::ReadAccount]);
    let toggle = post_json("/api/v1/analyzer/toggle", json!({"mode": true}));
    let head = Request::builder()
        .method(Method::HEAD)
        .uri("/api/v1/instruments")
        .body(Body::empty())
        .unwrap();
    for r in [toggle, head] {
        let is_head = r.method() == Method::HEAD;
        let (s, challenge, _, v) = refused(&h, bearer(r, &d.access_token)).await;
        assert_eq!(s, StatusCode::FORBIDDEN);
        assert_eq!(
            challenge,
            r#"Bearer realm="openalgo", error="insufficient_scope""#
        );
        // A HEAD answer carries no body.
        if !is_head {
            assert_eq!(v["message"], NOT_FOR_DEVICES);
        }
    }
    assert!(
        !h.ctx().sqlite.get_analyze_mode().unwrap(),
        "the toggle never ran"
    );
    let reasons: Vec<Value> = audited(&h, "api.refused")
        .iter()
        .map(|f| f["reason"].clone())
        .collect();
    assert_eq!(
        reasons,
        [json!("not_for_devices"), json!("not_for_devices")]
    );
}

/// Web ::test_a_signed_out_device_is_401, ::test_the_switch_off_is_401,
/// ::test_writes_off_refuses_an_order and
/// test_device_auth_guard.py::test_an_empty_bearer_is_invalid_request.
#[tokio::test]
async fn signed_out_turned_off_and_trading_off_have_the_webs_answers() {
    let h = H::new();
    h.setup();
    let d = device(&h, &[Scope::ReadMarket, Scope::WriteOrders]);
    let set = |v: Value| crate::device_auth::settings::change(h.ctx(), &v, USER).unwrap();
    set(json!({"write_enabled": false}));
    let order = || bearer(post_json("/api/v1/placeorder", json!({})), &d.access_token);
    let (s, challenge, _, v) = refused(&h, order()).await;
    assert_eq!(
        (s, v["message"].as_str()),
        (StatusCode::FORBIDDEN, Some(TRADING_OFF))
    );
    assert!(
        challenge.ends_with(r#"scope="write:orders""#),
        "{}",
        challenge
    );
    set(json!({"enabled": false}));
    let (s, challenge, _, v) = refused(&h, order()).await;
    assert_eq!(
        (s, v["message"].as_str()),
        (StatusCode::UNAUTHORIZED, Some(TURNED_OFF))
    );
    assert_eq!(
        challenge,
        r#"Bearer realm="openalgo", error="invalid_token""#
    );
    set(json!({"enabled": true, "write_enabled": true}));
    let (s, _, _, v) = refused(&h, bearer(post_json("/api/v1/ping", json!({})), "")).await;
    assert_eq!(
        (s, v["error"].as_str()),
        (StatusCode::UNAUTHORIZED, Some("invalid_request"))
    );
    assert_eq!(v["message"], NO_SIGN_IN);
    crate::device_auth::service::sign_out::sign_out(h.ctx(), &d.device_id, "test").unwrap();
    let (s, _, _, v) = refused(
        &h,
        bearer(post_json("/api/v1/ping", json!({})), &d.access_token),
    )
    .await;
    assert_eq!(
        (s, v["message"].as_str()),
        (StatusCode::UNAUTHORIZED, Some(SIGNED_OUT))
    );
    assert_eq!(
        audited(&h, "api.refused").last().unwrap()["reason"],
        "signed_out"
    );
}

/// Web ::test_a_json_list_body_is_invalid_request,
/// ::test_an_unparseable_body_is_invalid_request and
/// ::test_an_account_without_an_api_key_is_403.
#[tokio::test]
async fn a_body_that_is_not_an_object_and_an_account_without_a_key_are_refused() {
    let h = H::new();
    h.setup();
    let d = device(&h, &[Scope::ReadAccount]);
    for body in ["[1, 2]", "{not json", "\"text\""] {
        let r = bearer(
            post_raw("/api/v1/funds", body, Some("application/json")),
            &d.access_token,
        );
        let (s, _, _, v) = refused(&h, r).await;
        assert_eq!(s, StatusCode::BAD_REQUEST, "{}", body);
        assert_eq!(
            v,
            json!({"status": "error", "error": "invalid_request", "message": NOT_AN_OBJECT})
        );
    }
    h.ctx()
        .sqlite
        .conn()
        .unwrap()
        .execute("DELETE FROM api_keys", [])
        .unwrap();
    let (s, _, _, v) = refused(
        &h,
        bearer(post_json("/api/v1/funds", json!({})), &d.access_token),
    )
    .await;
    assert_eq!(
        (s, v["message"].as_str()),
        (StatusCode::FORBIDDEN, Some(NO_API_KEY))
    );
    assert_eq!(
        audited(&h, "api.refused").last().unwrap()["reason"],
        "no_api_key"
    );
}

/// Web ::test_a_junk_token_counts_against_the_resolved_address and
/// test_device_auth_guard.py::test_junk_counts_toward_the_ban: junk counts
/// on the device's failure budget like an invalid API key; a genuine token
/// is never refused by that budget (guarantee G2).
#[tokio::test]
async fn junk_tokens_count_like_invalid_keys_and_a_valid_token_still_works() {
    let h = H::new();
    h.setup();
    h.connect_broker();
    let d = device(&h, &[Scope::ReadMarket]);
    let lan = "192.168.1.50";
    let junk = ["oamcp_", "abcdef0123456789"].concat();
    for _ in 0..12 {
        let r = from_lan(&h, bearer(post_json("/api/v1/ping", json!({})), &junk), lan);
        let (s, _, _, v) = refused(&h, r).await;
        assert_eq!(
            (s, v["message"].as_str()),
            (StatusCode::UNAUTHORIZED, Some(NOT_VALID))
        );
    }
    let ip: std::net::IpAddr = lan.parse().unwrap();
    assert!(h
        .ctx()
        .limiter
        .is_exhausted(Bucket::ApiKeyFail, ip, h.ctx().limiter.now()));
    let r = from_lan(
        &h,
        bearer(post_json("/api/v1/ping", json!({})), &d.access_token),
        lan,
    );
    assert_eq!(h.json(r).await.0, StatusCode::OK);
    assert!(
        audited(&h, "api.refused").is_empty(),
        "junk is never audited"
    );
}

/// Web ::test_an_order_writes_one_api_write_line_and_no_body and
/// ::test_a_read_writes_no_api_write_line_and_records_last_use.
#[tokio::test]
async fn a_trading_call_writes_one_api_write_line_and_a_read_none() {
    let h = H::new();
    h.setup();
    h.connect_broker();
    let d = device(&h, &[Scope::ReadMarket, Scope::WriteOrders]);
    let r = bearer(post_json("/api/v1/ping", json!({})), &d.access_token);
    assert_eq!(h.json(r).await.0, StatusCode::OK);
    let body = json!({"symbol": "SBIN", "exchange": "NSE", "strategy": "phone"});
    let (s, _) = h
        .json(bearer(
            post_json("/api/v1/placeorder", body),
            &d.access_token,
        ))
        .await;
    let mut lines = Vec::new();
    for _ in 0..200 {
        lines = audited(&h, "api.write");
        if !lines.is_empty() {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    assert_eq!(lines.len(), 1, "{:?}", lines);
    let line = &lines[0];
    assert_eq!(line["device_id"], d.device_id.as_str());
    assert_eq!(line["endpoint"], "/api/v1/placeorder");
    assert_eq!(line["status"], s.as_u16());
    assert_eq!(line["params_hash"].as_str().unwrap().len(), 16);
    assert!(line.get("body").is_none() && line.get("apikey").is_none());
    let listed = crate::device_auth::service::devices::list_devices(h.ctx(), USER).unwrap();
    assert_eq!(
        listed.active[0].last_used_via.as_deref(),
        Some("api"),
        "the device's last use is recorded"
    );
}

/// Web ::test_the_key_never_reaches_a_response_or_an_order_log: a device's
/// order is logged without the key it was given.
#[tokio::test]
async fn the_key_never_reaches_a_response_or_an_order_log() {
    let h = H::new();
    let key = h.setup();
    h.connect_broker();
    h.ctx().sqlite.set_analyze_mode(true).unwrap();
    let d = device(
        &h,
        &[Scope::ReadMarket, Scope::ReadAccount, Scope::WriteOrders],
    );
    for (path, body) in [
        ("/api/v1/funds", json!({})),
        (
            "/api/v1/placeorder",
            json!({"symbol": "SBIN", "exchange": "NSE", "action": "BUY",
            "quantity": "1", "pricetype": "MARKET", "product": "MIS", "strategy": "phone"}),
        ),
        ("/api/v1/orderbook", json!({})),
    ] {
        let (_, _, raw) = h.send(bearer(post_json(path, body), &d.access_token)).await;
        assert!(!String::from_utf8_lossy(&raw).contains(&key), "{}", path);
    }
    for (db, all) in [
        (h.ctx().logs.conn().unwrap(), true),
        (h.ctx().sqlite.conn().unwrap(), false),
    ] {
        let tables: Vec<String> = db
            .prepare("SELECT name FROM sqlite_master WHERE type = 'table'")
            .unwrap()
            .query_map([], |r| r.get(0))
            .unwrap()
            .map(|t| t.unwrap())
            .collect();
        for t in tables.iter().filter(|t| all || t.contains("log")) {
            assert!(!table_text(&db, t).contains(&key), "the key is in {}", t);
        }
    }
}

/// Security review of the guard fix (6b9b5efdd): over a spent resource
/// guard only a valid token passes `/api/v1`. A refusal that is not junk (a
/// signed-out device's genuine token, or any token while OpenAlgo is
/// locked) is answered as over the limit too, as an invalid key is, so a
/// stranger cannot keep the server answering past the guard.
#[tokio::test]
async fn over_a_spent_guard_every_refused_token_is_429() {
    let h = H::new();
    h.setup();
    h.connect_broker();
    let gone = device(&h, &[Scope::ReadMarket]);
    let valid = device(&h, &[Scope::ReadMarket]);
    crate::device_auth::service::sign_out::sign_out(h.ctx(), &gone.device_id, "signed_out")
        .unwrap();
    let lan = "192.168.1.51";
    let ip: std::net::IpAddr = lan.parse().unwrap();
    let spend = || {
        let mut spent = false;
        for _ in 0..5000 {
            if !crate::server::middleware::within_guard(h.ctx(), ip) {
                spent = true;
                break;
            }
        }
        assert!(spent, "the resource guard was not spent");
    };
    let ping = |token: &str| from_lan(&h, bearer(post_json("/api/v1/ping", json!({})), token), lan);

    spend();
    let (s, v) = h.json(ping(&valid.access_token)).await;
    assert_eq!(s, StatusCode::OK, "a valid token passes: {}", v);
    spend();
    let (s, _, _, v) = refused(&h, ping(&gone.access_token)).await;
    assert_eq!(
        s,
        StatusCode::TOO_MANY_REQUESTS,
        "a signed-out token: {}",
        v
    );
    h.ctx().security.lock();
    spend();
    let (s, _, _, v) = refused(&h, ping(&valid.access_token)).await;
    assert_eq!(s, StatusCode::TOO_MANY_REQUESTS, "while locked: {}", v);
}
