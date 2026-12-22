//! Chart sync's session routes through the full router (web
//! `test/test_chart_sync_web_routes.py` and the session cases of
//! `test/test_chart_sync_read_routes.py`): the signed-in session, the
//! global CSRF check with its `csrf` reason, the size limits, the rate
//! windows, and every error in the API's shape.

use super::*;
use crate::device_auth::Scope;

const STATE: &str = "/chart-sync/api/state";
const SUMMARY: &str = "/chart-sync/api/summary";
const LAN: &str = "192.168.1.77";

fn fixture_bytes(name: &str) -> Vec<u8> {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/chart_sync")
        .join(name);
    std::fs::read(path).unwrap()
}

fn first_run_body() -> Value {
    serde_json::from_slice(&fixture_bytes("put_first_run.json")).unwrap()
}

struct C {
    h: H,
    api_key: String,
    cookie: String,
    csrf: String,
}

impl C {
    fn new() -> Self {
        let h = H::new();
        let api_key = h.setup();
        let (cookie, csrf) = h.session(true);
        C {
            h,
            api_key,
            cookie,
            csrf,
        }
    }

    fn put_raw(&self, body: Vec<u8>, csrf: Option<&str>) -> Request<Body> {
        let r = Request::builder()
            .method(Method::PUT)
            .uri(STATE)
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(body))
            .unwrap();
        with_session(r, &self.cookie, csrf)
    }

    async fn put(&self, body: &Value) -> (StatusCode, axum::http::HeaderMap, Value) {
        let req = self.put_raw(serde_json::to_vec(body).unwrap(), Some(&self.csrf));
        let (s, h, b) = self.h.send(req).await;
        (s, h, serde_json::from_slice(&b).unwrap_or(Value::Null))
    }

    fn get(&self, path: &str) -> Request<Body> {
        let r = Request::builder()
            .uri(path)
            .header(header::ACCEPT, "application/json")
            .body(Body::empty())
            .unwrap();
        with_session(r, &self.cookie, None)
    }

    fn stored(&self) -> i64 {
        let conn = self.h.ctx().sqlite.conn().unwrap();
        conn.query_row("SELECT COUNT(*) FROM chart_sync_drawings", [], |r| r.get(0))
            .unwrap()
    }
}

/// The API's error shape: a sentence a trader reads, and the reason.
fn error_shape(status: StatusCode, want: StatusCode, body: &Value, reason: Option<&str>) {
    assert_eq!(status, want, "{}", body);
    assert_eq!(body["status"], "error", "{}", body);
    let message = body["message"].as_str().unwrap();
    assert!(
        message.ends_with('.') && message.chars().next().unwrap().is_uppercase(),
        "{}",
        message
    );
    assert_eq!(
        body.get("reason").and_then(Value::as_str),
        reason,
        "{}",
        body
    );
}

fn body(parts: Value) -> Value {
    let mut b = json!({"mode": "replace", "writer": "q2Jx0bE1n9wYxk3a", "library": "2.7.5"});
    for (k, v) in parts.as_object().unwrap() {
        b[k] = v.clone();
    }
    b
}

/// Web test_a_signed_in_save_stores_and_answers_per_part
#[tokio::test]
async fn a_signed_in_save_stores_and_answers_per_part() {
    let c = C::new();

    let (s, headers, v) = c.put(&first_run_body()).await;

    assert_eq!(s, StatusCode::OK, "{}", v);
    assert_eq!(v["status"], "success");
    let d = &v["data"];
    assert_eq!(d["revision"], 1);
    assert_eq!(d["store_id"].as_str().unwrap().len(), 16);
    assert!(d["saved_at"].as_str().unwrap().ends_with('Z'));
    assert_eq!(d["workspace"], "taken");
    let mut taken: Vec<Value> = d["taken"].as_array().unwrap().clone();
    taken.sort_by_key(|t| t.to_string());
    assert_eq!(
        taken,
        [
            json!(["grid", "p0", "NSE:INFY"]),
            json!(["grid", "p0", "NSE_INDEX:NIFTY"]),
            json!(["grid", "p1", "NSE:M%26M"])
        ]
    );
    assert_eq!(d["devices_reading"], false);
    assert_eq!(
        (
            d["removed_private"].as_i64(),
            d["removed_credentials"].as_i64()
        ),
        (Some(0), Some(0))
    );
    assert_eq!(c.stored(), 3);
    assert_eq!(
        headers.get(header::CONTENT_TYPE).unwrap(),
        "application/json"
    );
}

/// Web test_the_routes_are_the_designs, with each route's access: the
/// save and the summary take the session alone, the two reads the session
/// or a device with Charts, the instrument facts a device alone.
#[test]
fn the_routes_are_the_designs() {
    let mut rules: Vec<(String, &str, Access)> = routes::table()
        .into_iter()
        .filter(|r| r.path.starts_with("/chart-sync/"))
        .map(|r| (r.method.to_string(), r.path, r.access))
        .collect();
    rules.sort_by(|a, b| (a.1, &a.0).cmp(&(b.1, &b.0)));
    assert_eq!(
        rules,
        [
            (
                "GET".to_string(),
                "/chart-sync/api/instrument",
                Access::DeviceOnly(Scope::ReadCharts)
            ),
            (
                "GET".to_string(),
                "/chart-sync/api/modules/{sha256}",
                Access::SessionOrDevice(Scope::ReadCharts)
            ),
            (
                "GET".to_string(),
                STATE,
                Access::SessionOrDevice(Scope::ReadCharts)
            ),
            ("PUT".to_string(), STATE, Access::User),
            ("GET".to_string(), SUMMARY, Access::User),
        ]
    );
}

/// Web test_now_is_server_time_in_the_reply
#[tokio::test]
async fn now_is_server_time_in_the_reply() {
    let c = C::new();
    let before = c.h.ctx().now().timestamp();

    let (_, _, v) = c.put(&first_run_body()).await;

    let saved = v["data"]["saved_at"].as_str().unwrap();
    let saved = chrono::NaiveDateTime::parse_from_str(saved, "%Y-%m-%dT%H:%M:%SZ")
        .unwrap()
        .and_utc()
        .timestamp();
    assert!(saved >= before, "{} is before {}", saved, before);
}

/// Web test_the_summary_returns_the_stores_identity
#[tokio::test]
async fn the_summary_returns_the_stores_identity() {
    let c = C::new();
    let saved = c.put(&first_run_body()).await.2["data"].clone();

    let (s, v) = c.h.json(c.get(SUMMARY)).await;

    assert_eq!(s, StatusCode::OK);
    let d = &v["data"];
    assert_eq!(d["store_id"], saved["store_id"]);
    assert_eq!(d["revision"], 1);
    assert_eq!(d["saved_at"], saved["saved_at"]);
    assert_eq!(d["writer_id"], "q2Jx0bE1n9wYxk3a");
    assert_eq!(d["devices_reading"], false);
    assert_eq!(d["pruned_contexts"], json!({}));
}

/// Web test_without_a_session_both_routes_are_a_json_401. Desktop: the
/// save meets the global CSRF check first, which a request without a
/// session cannot pass, so it is the chart sync CSRF refusal; either way
/// nothing is stored.
#[tokio::test]
async fn without_a_session_nothing_is_read_or_stored() {
    let c = C::new();
    let (s, v) = c.h.json(get(SUMMARY)).await;
    assert_eq!(
        (s, v["message"].as_str()),
        (StatusCode::UNAUTHORIZED, Some("Not authenticated"))
    );
    let (s, v) = c.h.json(get(STATE)).await;
    assert_eq!(s, StatusCode::UNAUTHORIZED, "{}", v);

    let (anon_cookie, anon_csrf) = c.h.session(false);
    let req = with_session(
        Request::builder()
            .method(Method::PUT)
            .uri(STATE)
            .body(Body::from(fixture_bytes("put_first_run.json")))
            .unwrap(),
        &anon_cookie,
        Some(&anon_csrf),
    );
    let (s, v) = c.h.json(req).await;
    assert_eq!(s, StatusCode::UNAUTHORIZED, "{}", v);
    let req = Request::builder()
        .method(Method::PUT)
        .uri(STATE)
        .body(Body::from(fixture_bytes("put_first_run.json")))
        .unwrap();
    let (s, v) = c.h.json(req).await;
    error_shape(s, StatusCode::BAD_REQUEST, &v, Some("csrf"));
    assert_eq!(c.stored(), 0);
}

/// Web test_an_authorization_header_is_neither_read_nor_refused
#[tokio::test]
async fn an_authorization_header_is_neither_read_nor_refused() {
    let c = C::new();
    let mut req = c.put_raw(fixture_bytes("put_first_run.json"), Some(&c.csrf));
    req.headers_mut()
        .insert(header::AUTHORIZATION, "Bearer junk".parse().unwrap());

    let (s, _, b) = c.h.send(req).await;

    assert_eq!(s, StatusCode::OK, "{}", String::from_utf8_lossy(&b));
    assert_eq!(c.stored(), 3);
}

/// Web test_a_missing_or_expired_csrf_token_is_a_json_400_with_reason_csrf
#[tokio::test]
async fn a_missing_or_expired_csrf_token_is_a_json_400_with_reason_csrf() {
    let c = C::new();
    for token in [None, Some("not-a-token")] {
        let (s, v) =
            c.h.json(c.put_raw(fixture_bytes("put_first_run.json"), token))
                .await;
        error_shape(s, StatusCode::BAD_REQUEST, &v, Some("csrf"));
        assert_eq!(
            v["message"],
            "Your session's form token expired. The chart setup will be saved again in a moment."
        );
        assert!(v.get("error").is_none());
    }
    assert_eq!(c.stored(), 0);
    let (s, _) =
        c.h.json(c.put_raw(fixture_bytes("put_first_run.json"), Some(&c.csrf)))
            .await;
    assert_eq!(s, StatusCode::OK);
    // Other session routes keep the desktop's own CSRF answer.
    let req = with_session(
        post_json("/watchlist/api/lists", json!({"name": "x"})),
        &c.cookie,
        None,
    );
    let (s, v) = c.h.json(req).await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    assert!(v.get("reason").is_none(), "{}", v);
}

/// Web test_a_body_over_a_mebibyte_is_a_413_before_it_is_read and
/// test_a_body_without_a_length_is_read_to_a_mebibyte_and_one_byte
#[tokio::test]
async fn a_body_over_a_mebibyte_is_a_413_with_or_without_a_length() {
    let c = C::new();
    let mut declared = c.put_raw(b"{}".to_vec(), Some(&c.csrf));
    declared
        .headers_mut()
        .insert(header::CONTENT_LENGTH, "1048577".parse().unwrap());
    let (s, v) = c.h.json(declared).await;
    error_shape(
        s,
        StatusCode::PAYLOAD_TOO_LARGE,
        &v,
        Some("request_too_large"),
    );
    assert_eq!(
        v["message"],
        "This change is too large to save at once. It will be saved in parts."
    );

    let (s, v) =
        c.h.json(c.put_raw(vec![b' '; 1_048_577], Some(&c.csrf)))
            .await;
    error_shape(
        s,
        StatusCode::PAYLOAD_TOO_LARGE,
        &v,
        Some("request_too_large"),
    );
}

/// Web test_more_than_a_thousand_entries_is_a_413
#[tokio::test]
async fn more_than_a_thousand_entries_is_a_413() {
    let c = C::new();
    let mut pane = serde_json::Map::new();
    for i in 0..1_001 {
        pane.insert(format!("NSE:S{}", i), Value::Null);
    }
    let (s, _, v) = c
        .put(&body(json!({"drawings": {"grid": {"p0": pane}}})))
        .await;
    error_shape(
        s,
        StatusCode::PAYLOAD_TOO_LARGE,
        &v,
        Some("request_too_large"),
    );
}

/// Web test_a_malformed_envelope_is_a_json_400_malformed
#[tokio::test]
async fn a_malformed_envelope_is_a_json_400_malformed() {
    let c = C::new();
    for raw in [&b"{\"mode\": \"merge\"}"[..], b"not json", b"[1]"] {
        let (s, v) = c.h.json(c.put_raw(raw.to_vec(), Some(&c.csrf))).await;
        error_shape(s, StatusCode::BAD_REQUEST, &v, Some("malformed"));
        assert_eq!(
            v["message"],
            "The chart setup could not be read. Reload the page and try again."
        );
    }
}

/// Web test_one_bad_entry_is_skipped_and_the_rest_stores
#[tokio::test]
async fn one_bad_entry_is_skipped_and_the_rest_stores() {
    let c = C::new();
    let mut b = first_run_body();
    b["drawings"]["grid"]["p0"]["NSE:V4"] = json!({"version": 4, "drawings": []});

    let (s, _, v) = c.put(&b).await;

    assert_eq!(s, StatusCode::OK);
    assert_eq!(
        v["data"]["skipped"],
        json!([{"context": "grid", "pane": "p0", "instrument": "NSE:V4", "reason": "unsupported_version"}])
    );
    assert_eq!(c.stored(), 3);
}

/// Web test_credentials_that_cannot_be_read_pause_the_save: a stored value
/// that does not open (copied to another row) pauses every route.
#[tokio::test]
async fn credentials_that_cannot_be_read_pause_the_save_and_the_reads() {
    let c = C::new();
    c.h.connect_broker();
    c.h.ctx()
        .sqlite
        .conn()
        .unwrap()
        .execute_batch(
            "INSERT INTO auth (broker_id, auth_token_encrypted, auth_token_nonce)
             SELECT 'upstox', auth_token_encrypted, auth_token_nonce FROM auth",
        )
        .unwrap();

    let (s, _, v) = c.put(&first_run_body()).await;
    error_shape(
        s,
        StatusCode::SERVICE_UNAVAILABLE,
        &v,
        Some("check_unavailable"),
    );
    assert_eq!(
        v["message"],
        "Chart sync is paused: a saved key or token could not be read. Generate the API key again or log in to the broker again."
    );
    let (s, v) = c.h.json(c.get(STATE)).await;
    error_shape(
        s,
        StatusCode::SERVICE_UNAVAILABLE,
        &v,
        Some("check_unavailable"),
    );
    let (s, v) =
        c.h.json(c.get(&format!("/chart-sync/api/modules/{}", "a".repeat(64))))
            .await;
    error_shape(
        s,
        StatusCode::SERVICE_UNAVAILABLE,
        &v,
        Some("check_unavailable"),
    );
    assert_eq!(c.stored(), 0);
}

/// Web test_a_credential_in_the_body_is_removed_and_logged_as_a_count
#[tokio::test]
async fn a_credential_in_the_body_is_removed_and_counted() {
    let c = C::new();
    let mut b = first_run_body();
    b["workspace"]["panes"][0]["settings"]["feed"] =
        json!(format!("https://x/?apikey={}", c.api_key));
    b["workspace"]["panes"][0]["settings"]["botToken"] = json!("123:abc");

    let (s, _, v) = c.put(&b).await;

    assert_eq!(s, StatusCode::OK, "{}", v);
    assert_eq!(
        (
            v["data"]["removed_private"].as_i64(),
            v["data"]["removed_credentials"].as_i64()
        ),
        (Some(1), Some(1))
    );
    let conn = c.h.ctx().sqlite.conn().unwrap();
    let ws: String = conn
        .query_row("SELECT workspace FROM chart_sync_state", [], |r| r.get(0))
        .unwrap();
    assert!(!ws.contains(&c.api_key) && !ws.contains("botToken"));
}

/// Web test_missing_tables_are_a_json_503_logged_once
#[tokio::test]
async fn missing_tables_are_a_json_503() {
    let c = C::new();
    c.h.ctx()
        .sqlite
        .conn()
        .unwrap()
        .execute_batch("DROP TABLE chart_sync_drawings; DROP TABLE chart_sync_state")
        .unwrap();
    for _ in 0..2 {
        let (s, _, v) = c.put(&first_run_body()).await;
        error_shape(s, StatusCode::SERVICE_UNAVAILABLE, &v, Some("unavailable"));
        assert_eq!(
            v["message"],
            "Chart setup cannot be saved yet. Restart OpenAlgo to finish its update."
        );
    }
    let (s, v) = c.h.json(c.get(SUMMARY)).await;
    error_shape(s, StatusCode::SERVICE_UNAVAILABLE, &v, Some("unavailable"));
}

/// Web test_the_sixty_first_save_in_a_minute_is_a_json_429 and
/// test_the_thirty_first_summary_in_a_minute_is_a_json_429. Desktop: the
/// window is the browser session's (design review m4), so another session
/// of the account keeps its own.
#[tokio::test]
async fn the_sixty_first_save_and_the_thirty_first_summary_in_a_minute_are_a_json_429() {
    let c = C::new();
    let small = body(json!({"drawings": {"grid": {"p0": {"NSE:INFY": null}}}}));
    for _ in 0..60 {
        assert_eq!(c.put(&small).await.0, StatusCode::OK);
    }
    let (s, headers, v) = c.put(&small).await;
    error_shape(s, StatusCode::TOO_MANY_REQUESTS, &v, Some("rate_limited"));
    assert_eq!(
        v["message"],
        "Too many chart setup requests. Try again in a minute."
    );
    assert_eq!(headers.get(header::RETRY_AFTER).unwrap(), "60");
    assert!(headers.get(header::LOCATION).is_none());

    for _ in 0..30 {
        assert_eq!(c.h.json(c.get(SUMMARY)).await.0, StatusCode::OK);
    }
    let (s, v) = c.h.json(c.get(SUMMARY)).await;
    error_shape(s, StatusCode::TOO_MANY_REQUESTS, &v, Some("rate_limited"));

    let (cookie, csrf) = c.h.session(true);
    let mut req = c.put_raw(serde_json::to_vec(&small).unwrap(), None);
    req.headers_mut().remove(header::COOKIE);
    let req = with_session(req, &cookie, Some(&csrf));
    assert_eq!(
        c.h.send(req).await.0,
        StatusCode::OK,
        "another session keeps its own window"
    );
}

/// Web test_a_failure_is_a_json_500_after_the_exception_is_logged
#[tokio::test]
async fn a_failure_is_a_json_500() {
    let c = C::new();
    c.h.ctx()
        .sqlite
        .conn()
        .unwrap()
        .execute_batch(
            "CREATE TRIGGER chart_sync_breaks BEFORE INSERT ON chart_sync_drawings
             BEGIN SELECT RAISE(ABORT, 'boom'); END;",
        )
        .unwrap();

    let (s, headers, v) = c.put(&first_run_body()).await;

    error_shape(s, StatusCode::INTERNAL_SERVER_ERROR, &v, None);
    assert_eq!(
        v["message"],
        "The chart setup could not be saved or read. Try again in a minute."
    );
    assert!(!v.to_string().contains("boom"));
    assert!(headers.get(header::LOCATION).is_none());
}

/// Web test_app_py_registers_the_blueprint_and_answers_its_404s_in_json
/// (design review m2): an unknown path under the namespace is the app's
/// JSON 404; a wrong method is a JSON 405 with `Allow` (the web answers
/// Werkzeug's HTML there: a recorded deviation).
#[tokio::test]
async fn unknown_paths_and_methods_are_answered_in_json() {
    let c = C::new();
    let (s, v) = c.h.json(c.get("/chart-sync/api/nothing")).await;
    assert_eq!(
        (s, v["message"].as_str()),
        (StatusCode::NOT_FOUND, Some("Not found"))
    );

    let req = with_session(
        Request::builder()
            .method(Method::DELETE)
            .uri(SUMMARY)
            .body(Body::empty())
            .unwrap(),
        &c.cookie,
        Some(&c.csrf),
    );
    let (s, headers, b) = c.h.send(req).await;
    let v: Value = serde_json::from_slice(&b).unwrap();
    error_shape(
        s,
        StatusCode::METHOD_NOT_ALLOWED,
        &v,
        Some("method_not_allowed"),
    );
    assert_eq!(
        v["message"],
        "This chart setup address does not take that kind of request."
    );
    assert!(headers
        .get(header::ALLOW)
        .is_some_and(|a| a.to_str().unwrap().contains("GET")));
}

/// Web test_no_message_names_a_code_a_field_or_an_exception
#[test]
fn no_message_names_a_code_a_field_or_an_exception() {
    use crate::server::routes::chart_sync as routes;
    use crate::trading::chart_sync as cs;
    for message in [
        routes::CSRF_MESSAGE,
        routes::RATE_LIMITED_MESSAGE,
        routes::METHOD_MESSAGE,
        cs::MALFORMED_MESSAGE,
        cs::TOO_LARGE_MESSAGE,
        cs::VERSION_MESSAGE,
        cs::CONFLICT_MESSAGE,
        cs::UNAVAILABLE_MESSAGE,
        cs::CHECK_UNAVAILABLE_MESSAGE,
        cs::LOCKED_MESSAGE,
        cs::SERVER_MESSAGE,
        cs::modules::CHANGED_MESSAGE,
        cs::modules::NOT_ON_OPENALGO_MESSAGE,
    ] {
        assert!(
            !message.contains('_') && !message.contains('{'),
            "{}",
            message
        );
        assert!(
            ![
                "Error",
                "Exception",
                "400",
                "404",
                "409",
                "413",
                "429",
                "500",
                "503"
            ]
            .iter()
            .any(|w| message.contains(w)),
            "{}",
            message
        );
        assert!(message.ends_with('.'), "{}", message);
    }
}

/// Web test_a_session_reads_the_setup_with_an_etag_and_a_304
#[tokio::test]
async fn a_session_reads_the_setup_with_an_etag_and_a_304() {
    let c = C::new();
    c.put(&first_run_body()).await;

    let (s, headers, b) = c.h.send(c.get(STATE)).await;

    assert_eq!(s, StatusCode::OK);
    let v: Value = serde_json::from_slice(&b).unwrap();
    assert_eq!(v["data"]["revision"], 1);
    assert_eq!(v["data"]["writer"]["openalgo"], env!("CARGO_PKG_VERSION"));
    let tag = headers
        .get(header::ETAG)
        .unwrap()
        .to_str()
        .unwrap()
        .to_string();
    assert_eq!(
        headers.get(header::CACHE_CONTROL).unwrap(),
        "private, no-cache"
    );

    let mut again = c.get(STATE);
    again
        .headers_mut()
        .insert(header::IF_NONE_MATCH, tag.parse().unwrap());
    let (s, headers, b) = c.h.send(again).await;
    assert_eq!(s, StatusCode::NOT_MODIFIED);
    assert!(b.is_empty());
    assert_eq!(headers.get(header::ETAG).unwrap().to_str().unwrap(), tag);
    assert!(headers.get(header::CONTENT_TYPE).is_none());
}

/// Web test_a_session_gets_module_bytes_of_either_kind
#[tokio::test]
async fn a_session_gets_module_bytes_of_either_kind() {
    let c = C::new();
    let indicators = c.h.ctx().trading.indicators_dir.clone();
    let scripts = c.h.ctx().trading.scripts.dir().to_path_buf();
    std::fs::create_dir_all(&indicators).unwrap();
    std::fs::create_dir_all(&scripts).unwrap();
    std::fs::write(indicators.join("vwap_bands.js"), b"export default 1;\n").unwrap();
    std::fs::write(scripts.join("gap.oscript"), b"version 1\n").unwrap();

    let (_, _, b) = c.h.send(c.get(STATE)).await;
    let modules = serde_json::from_slice::<Value>(&b).unwrap()["data"]["modules"].clone();
    let js = modules["indicators"][0]["sha256"]
        .as_str()
        .unwrap()
        .to_string();
    let os = modules["openscript"][0]["sha256"]
        .as_str()
        .unwrap()
        .to_string();
    assert_eq!(modules["openscript"][0]["id"], "openscript:gap");

    for (sha, kind, bytes) in [
        (
            js,
            "text/javascript; charset=utf-8",
            &b"export default 1;\n"[..],
        ),
        (os, "text/plain; charset=utf-8", b"version 1\n"),
    ] {
        let (s, headers, b) =
            c.h.send(c.get(&format!("/chart-sync/api/modules/{}", sha)))
                .await;
        assert_eq!(s, StatusCode::OK);
        assert_eq!(b, bytes);
        assert_eq!(headers.get(header::CONTENT_TYPE).unwrap(), kind);
        assert_eq!(
            headers.get(header::CACHE_CONTROL).unwrap(),
            "private, max-age=31536000, immutable"
        );
        assert_eq!(
            headers.get(header::ETAG).unwrap().to_str().unwrap(),
            format!("\"{}\"", sha)
        );
    }
}

/// Web test_v1_and_no_v_give_version_1_and_a_bad_v_is_a_json_400
#[tokio::test]
async fn a_bad_version_or_budget_is_a_json_400() {
    let c = C::new();
    for q in ["?v=1", "", "?v=1&budget=0"] {
        let (s, v) = c.h.json(c.get(&format!("{}{}", STATE, q))).await;
        assert_eq!(
            (s, v["data"]["version"].as_i64()),
            (StatusCode::OK, Some(1)),
            "{}",
            q
        );
    }
    for q in ["?v=0", "?v=x", "?budget=8388609", "?budget=-1", "?v=%ZZ"] {
        let (s, v) = c.h.json(c.get(&format!("{}{}", STATE, q))).await;
        error_shape(s, StatusCode::BAD_REQUEST, &v, Some("malformed"));
        assert_eq!(
            v["message"],
            "The chart setup could not be read. Update the app and try again."
        );
    }
}

/// The request as if it came over a socket from a device on the network.
fn from_lan(mut r: Request<Body>) -> Request<Body> {
    r.extensions_mut()
        .insert(axum::extract::ConnectInfo(std::net::SocketAddr::new(
            LAN.parse().unwrap(),
            50000,
        )));
    let port = if cfg!(debug_assertions) {
        crate::config::DEV_HTTP_PORT
    } else {
        crate::config::DEFAULT_HTTP_PORT
    };
    r.headers_mut()
        .insert(header::HOST, format!("127.0.0.1:{}", port).parse().unwrap());
    r
}

/// Web test_a_stale_or_malformed_hash_is_a_json_404_never_counted and
/// test_a_views_own_404_is_json_and_never_counted (design review M1): a
/// reader asking for stale module hashes is never banned for it; the same
/// number of unknown addresses bans a visitor who is not signed in (a
/// signed-in session is no scanner, `auto_ban`). A device's reads, which
/// carry no session, are in `chart_sync_devices`.
#[tokio::test]
async fn a_stale_or_malformed_hash_is_a_json_404_never_counted() {
    let c = C::new();
    {
        let conn = c.h.ctx().sqlite.conn().unwrap();
        let mut st = crate::db::sqlite::webui::security_settings(&conn).unwrap();
        st.auto_ban_enabled = true;
        st.threshold_404 = 5;
        crate::db::sqlite::webui::set_security_settings(&conn, &st).unwrap();
    }
    c.h.ctx().monitor.invalidate_settings();
    for i in 0..10 {
        let path = if i % 2 == 0 {
            format!("/chart-sync/api/modules/{:064x}", i)
        } else {
            "/chart-sync/api/modules/nothex".into()
        };
        let (s, headers, b) = c.h.send(from_lan(c.get(&path))).await;
        assert_eq!(s, StatusCode::NOT_FOUND, "{}", String::from_utf8_lossy(&b));
        assert_eq!(headers.get(header::CACHE_CONTROL).unwrap(), "no-store");
        let v: Value = serde_json::from_slice(&b).unwrap();
        assert_eq!(v["status"], "error");
        assert!(
            v["message"] == "This indicator is not on OpenAlgo."
                || v["message"]
                    == "This indicator changed on OpenAlgo. Open the chart again to fetch it."
        );
    }
    c.h.ctx().monitor.drain_now(c.h.ctx());
    assert!(
        !c.h.ctx().monitor.is_banned(LAN, c.h.ctx().now()),
        "a reader's own 404s banned it"
    );

    for i in 0..10 {
        let unknown = get(&format!("/chart-sync/api/nothing-{}", i));
        let _ = c.h.send(from_lan(unknown)).await;
    }
    c.h.ctx().monitor.drain_now(c.h.ctx());
    assert!(
        c.h.ctx().monitor.is_banned(LAN, c.h.ctx().now()),
        "routing 404s still count"
    );
}
