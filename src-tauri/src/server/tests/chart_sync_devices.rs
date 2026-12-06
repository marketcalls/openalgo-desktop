//! Chart sync's and the watchlists' device reads through the full router:
//! a signed-in device with Charts (`read:charts`) on its token alone (web
//! `test/test_chart_sync_read_routes.py`, the device cases,
//! `test_chart_sync_instrument_route.py`, `test_device_watchlists.py` and
//! `test_chart_sync_devices_reading.py::test_the_summary_and_the_save_reply_carry_it`).
//! Every device refusal is device sign-in's guard's (`device_auth::guard`);
//! a session keeps its own reads.

use super::*;
use crate::db::sqlite::watchlist as lists_store;
use crate::device_auth::guard::{NO_SIGN_IN, SIGNED_OUT};
use crate::device_auth::testing::signed_in_device;
use crate::device_auth::Scope;
use crate::server::routes::chart_sync::RATE_LIMITED_MESSAGE;
use crate::server::routes::watchlist::{DEVICE_RATE_LIMITED_MESSAGE, DEVICE_READ_FAILED_MESSAGE};
use crate::server::routes::Access;
use crate::trading::chart_sync::canonical::sha256_hex;
use crate::trading::chart_sync::READ_HEADERS;

const STATE: &str = "/chart-sync/api/state";
const SUMMARY: &str = "/chart-sync/api/summary";
const MODULES: &str = "/chart-sync/api/modules/";
const INSTRUMENT: &str = "/chart-sync/api/instrument";
const LISTS: &str = "/watchlist/api/device/lists";
const LAN: &str = "192.168.1.78";
const INDICATOR: &[u8] = b"export default 1;\n";
const SCRIPT: &[u8] = b"// rsi\n";
const CHARTS_REFUSED: &str = "This device was not allowed to read charts. Sign it out and sign it in again with Charts ticked.";
const CHARTS: &[Scope] = &[Scope::ReadMarket, Scope::ReadCharts];

/// An account with its API key, a signed-in browser session, and a device
/// signed in with the scopes given.
struct D {
    h: H,
    key: String,
    cookie: String,
    csrf: String,
    token: String,
    device_id: String,
}

impl D {
    fn new(scopes: &[Scope]) -> Self {
        let h = H::new();
        let key = h.setup();
        let (cookie, csrf) = h.session(true);
        let device = signed_in_device(h.ctx(), scopes).unwrap();
        D {
            h,
            key,
            cookie,
            csrf,
            token: device.access_token,
            device_id: device.device_id,
        }
    }

    /// The first save of /trading, through the session.
    async fn save_setup(&self) {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures/chart_sync/put_first_run.json");
        let r = Request::builder()
            .method(Method::PUT)
            .uri(STATE)
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(std::fs::read(path).unwrap()))
            .unwrap();
        let (s, _, b) = self
            .h
            .send(with_session(r, &self.cookie, Some(&self.csrf)))
            .await;
        assert_eq!(s, StatusCode::OK, "{}", String::from_utf8_lossy(&b));
    }

    /// A custom JavaScript indicator and an OpenScript study on disk.
    fn modules(&self) {
        let indicators = self.h.ctx().trading.indicators_dir.clone();
        let scripts = self.h.ctx().trading.scripts.dir().to_path_buf();
        std::fs::create_dir_all(&indicators).unwrap();
        std::fs::create_dir_all(&scripts).unwrap();
        std::fs::write(indicators.join("vwap_bands.js"), INDICATOR).unwrap();
        std::fs::write(scripts.join("rsi_div.oscript"), SCRIPT).unwrap();
    }

    fn device(&self, path: &str) -> Request<Body> {
        bearer(read(path), &self.token)
    }

    fn session(&self, path: &str) -> Request<Body> {
        with_session(read(path), &self.cookie, None)
    }
}

fn read(path: &str) -> Request<Body> {
    Request::builder()
        .uri(path)
        .header(header::ACCEPT, "application/json")
        .body(Body::empty())
        .unwrap()
}

fn bearer(mut r: Request<Body>, token: &str) -> Request<Body> {
    r.headers_mut().insert(
        header::AUTHORIZATION,
        format!("Bearer {}", token).parse().unwrap(),
    );
    r
}

fn with_header(mut r: Request<Body>, name: header::HeaderName, value: &str) -> Request<Body> {
    r.headers_mut().insert(name, value.parse().unwrap());
    r
}

/// The request as if it came over a socket from a device on the network.
fn from_lan(h: &H, mut r: Request<Body>) -> Request<Body> {
    r.extensions_mut()
        .insert(axum::extract::ConnectInfo(std::net::SocketAddr::new(
            LAN.parse().unwrap(),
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

/// Through a tunnel on this computer (ngrok, cloudflared).
fn tunnelled(mut r: Request<Body>) -> Request<Body> {
    r.headers_mut()
        .insert("x-forwarded-for", "203.0.113.9".parse().unwrap());
    r
}

fn text(headers: &axum::http::HeaderMap, name: header::HeaderName) -> &str {
    headers
        .get(name)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
}

/// The guard's refusal: status, OAuth error, `WWW-Authenticate` and
/// `no-store`, with nothing of what it guards in the body.
fn guard_refusal(
    (s, headers, b): &(StatusCode, axum::http::HeaderMap, Vec<u8>),
    status: StatusCode,
    error: &str,
) -> Value {
    let body = String::from_utf8_lossy(b);
    assert_eq!(*s, status, "{}", body);
    let v: Value = serde_json::from_slice(b).unwrap();
    assert_eq!(
        (v["status"].as_str(), v["error"].as_str()),
        (Some("error"), Some(error))
    );
    assert!(text(headers, header::WWW_AUTHENTICATE).starts_with("Bearer realm=\"openalgo\""));
    assert_eq!(text(headers, header::CACHE_CONTROL), "no-store");
    assert!(headers.get(header::ETAG).is_none());
    for held in ["rsi", "export default", "HDFCBANK", "revision"] {
        assert!(!body.contains(held), "{} leaked: {}", held, body);
    }
    v
}

fn data(b: &[u8]) -> Value {
    serde_json::from_slice::<Value>(b).unwrap()["data"].clone()
}

// ------------------------------------------------------------------ the switch

/// Web test_the_read_routes_use_device_sign_ins_guard_for_charts,
/// test_device_watchlists.py::test_the_device_route_is_the_device_only_guard_for_charts
/// and design revision R2.2: Charts is offered (grantable, in discovery)
/// exactly when the four device reads are registered with a device access
/// level, so no device is approved for a scope the server cannot serve.
#[test]
fn charts_are_offered_exactly_when_the_device_reads_are_registered() {
    let table = crate::server::routes::table();
    let access = |path: &str| {
        table
            .iter()
            .find(|r| r.method == Method::GET && r.path == path)
            .map(|r| r.access)
    };
    let offered = crate::device_auth::charts::offered();
    let registered = [
        (STATE, Access::SessionOrDevice(Scope::ReadCharts)),
        (
            "/chart-sync/api/modules/{sha256}",
            Access::SessionOrDevice(Scope::ReadCharts),
        ),
        (INSTRUMENT, Access::DeviceOnly(Scope::ReadCharts)),
        (LISTS, Access::DeviceOnly(Scope::ReadCharts)),
    ];
    for (path, level) in registered {
        assert_eq!(access(path) == Some(level), offered, "{}", path);
    }
    let blocks = crate::device_auth::charts::discovery_blocks("http://192.168.1.5:5000");
    assert_eq!(!blocks.is_empty(), offered);
    assert!(offered, "this build serves chart sync's device reads");
    // Every other watchlist and chart sync route keeps the session alone.
    for r in &table {
        if (r.path.starts_with("/watchlist/") || r.path.starts_with("/chart-sync/"))
            && !registered.iter().any(|(p, _)| *p == r.path)
        {
            assert!(
                matches!(r.access, Access::User | Access::UserJson),
                "{} {}",
                r.method,
                r.path
            );
        }
    }
}

// ------------------------------------------------------------------ the setup

/// Web test_a_device_with_charts_reads_the_setup_without_the_web_session,
/// test_a_device_revalidates_with_its_etag and
/// test_a_device_reply_is_gzipped_when_it_asks.
#[tokio::test]
async fn a_device_with_charts_reads_the_setup_with_an_etag_a_304_and_gzip() {
    let d = D::new(CHARTS);
    d.save_setup().await;

    let (s, headers, plain) = d.h.send(d.device(STATE)).await;

    assert_eq!(s, StatusCode::OK, "{}", String::from_utf8_lossy(&plain));
    assert_eq!(data(&plain)["revision"], 1);
    assert!(headers.get(header::SET_COOKIE).is_none());
    for (name, value) in READ_HEADERS {
        assert_eq!(headers.get(name).unwrap(), value, "{}", name);
    }
    let etag = text(&headers, header::ETAG).to_string();
    for tag in [
        etag.clone(),
        format!("W/{}", etag),
        format!("\"other\", {}", etag),
        "*".into(),
    ] {
        let again = with_header(d.device(STATE), header::IF_NONE_MATCH, &tag);
        let (s, headers, b) = d.h.send(again).await;
        assert_eq!(s, StatusCode::NOT_MODIFIED, "{}", tag);
        assert!(b.is_empty());
        assert_eq!(text(&headers, header::ETAG), etag);
    }
    let stale = with_header(d.device(STATE), header::IF_NONE_MATCH, "\"cs1-0\"");
    assert_eq!(d.h.send(stale).await.0, StatusCode::OK);

    let asks = with_header(d.device(STATE), header::ACCEPT_ENCODING, "gzip");
    let (s, headers, packed) = d.h.send(asks).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(text(&headers, header::CONTENT_ENCODING), "gzip");
    assert_eq!(text(&headers, header::ETAG), etag);
    let mut unpacked = Vec::new();
    std::io::Read::read_to_end(
        &mut flate2::read::GzDecoder::new(&packed[..]),
        &mut unpacked,
    )
    .unwrap();
    assert_eq!(unpacked, plain);
}

/// Web test_a_device_gets_openscript_and_no_custom_javascript_indicator and
/// test_a_stale_or_malformed_hash_is_a_json_404_never_counted: a device's
/// manifest lists no custom JavaScript indicator, its OpenScript comes as
/// plain text, an indicator's hash is a 404 that says why, and none of
/// those 404s counts toward the monitor's ban.
#[tokio::test]
async fn a_device_gets_openscript_and_never_a_custom_javascript_indicator() {
    let d = D::new(CHARTS);
    d.save_setup().await;
    d.modules();

    let (_, _, b) = d.h.send(d.device(STATE)).await;
    assert_eq!(
        data(&b)["modules"],
        json!({
            "indicators": [],
            "openscript": [{"file": "rsi_div.oscript", "id": "openscript:rsi_div",
                            "sha256": sha256_hex(SCRIPT), "bytes": SCRIPT.len()}],
            "skipped": [{"file": "vwap_bands.js", "reason": "not_on_devices"}],
        })
    );
    let script = format!("{}{}", MODULES, sha256_hex(SCRIPT));
    let (s, headers, b) = d.h.send(d.device(&script)).await;
    assert_eq!((s, &b[..]), (StatusCode::OK, SCRIPT));
    assert_eq!(
        text(&headers, header::CONTENT_TYPE),
        "text/plain; charset=utf-8"
    );
    assert_eq!(
        text(&headers, header::ETAG),
        format!("\"{}\"", sha256_hex(SCRIPT))
    );

    {
        let conn = d.h.ctx().sqlite.conn().unwrap();
        let mut st = crate::db::sqlite::webui::security_settings(&conn).unwrap();
        st.auto_ban_enabled = true;
        st.threshold_404 = 5;
        crate::db::sqlite::webui::set_security_settings(&conn, &st).unwrap();
    }
    d.h.ctx().monitor.invalidate_settings();
    let indicator = format!("{}{}", MODULES, sha256_hex(INDICATOR));
    for _ in 0..10 {
        let (s, headers, b) = d.h.send(from_lan(&d.h, d.device(&indicator))).await;
        assert_eq!(s, StatusCode::NOT_FOUND, "{}", String::from_utf8_lossy(&b));
        assert_eq!(text(&headers, header::CACHE_CONTROL), "no-store");
        let v: Value = serde_json::from_slice(&b).unwrap();
        assert_eq!(v["reason"], "not_on_devices");
        assert!(!String::from_utf8_lossy(&b).contains("export default"));
    }
    d.h.ctx().monitor.drain_now(d.h.ctx());
    assert!(
        !d.h.ctx().monitor.is_banned(LAN, d.h.ctx().now()),
        "a device's own 404s banned it"
    );
    // The session still gets the indicator.
    let (s, headers, _) = d.h.send(d.session(&indicator)).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(
        text(&headers, header::CONTENT_TYPE),
        "text/javascript; charset=utf-8"
    );
}

/// Web test_editing_an_indicator_leaves_a_devices_etag_and_moves_the_sessions.
#[tokio::test]
async fn editing_an_indicator_leaves_a_devices_etag_and_moves_the_sessions() {
    let d = D::new(CHARTS);
    d.save_setup().await;
    d.modules();
    let device_etag = text(&d.h.send(d.device(STATE)).await.1, header::ETAG).to_string();
    let session_etag = text(&d.h.send(d.session(STATE)).await.1, header::ETAG).to_string();
    assert_ne!(device_etag, session_etag);

    let indicators = d.h.ctx().trading.indicators_dir.clone();
    std::fs::write(indicators.join("vwap_bands.js"), b"export default 2;\n").unwrap();

    let device = with_header(d.device(STATE), header::IF_NONE_MATCH, &device_etag);
    assert_eq!(d.h.send(device).await.0, StatusCode::NOT_MODIFIED);
    let session = with_header(d.session(STATE), header::IF_NONE_MATCH, &session_etag);
    assert_eq!(d.h.send(session).await.0, StatusCode::OK);

    let scripts = d.h.ctx().trading.scripts.dir().to_path_buf();
    std::fs::write(scripts.join("rsi_div.oscript"), b"// rsi, tuned\n").unwrap();
    let device = with_header(d.device(STATE), header::IF_NONE_MATCH, &device_etag);
    assert_eq!(d.h.send(device).await.0, StatusCode::OK);
}

/// Web test_a_device_without_charts_is_refused_on_both_routes,
/// test_a_signed_out_device_is_refused_on_both_routes,
/// test_a_bearer_token_decides_even_next_to_a_valid_session and
/// test_an_api_key_gets_nothing.
#[tokio::test]
async fn only_a_device_with_charts_or_the_session_reads_the_setup() {
    let d = D::new(CHARTS);
    d.save_setup().await;
    d.modules();
    let script = format!("{}{}", MODULES, sha256_hex(SCRIPT));
    let market_only = signed_in_device(d.h.ctx(), &[Scope::ReadMarket, Scope::ReadAccount])
        .unwrap()
        .access_token;
    for path in [STATE, script.as_str()] {
        let r = d.h.send(bearer(read(path), &market_only)).await;
        let v = guard_refusal(&r, StatusCode::FORBIDDEN, "insufficient_scope");
        assert_eq!(v["message"], CHARTS_REFUSED);
        assert!(text(&r.1, header::WWW_AUTHENTICATE).contains("scope=\"read:charts\""));

        // A Bearer header decides, the valid session beside it ignored.
        let junk = with_session(bearer(read(path), "not.a.token"), &d.cookie, None);
        guard_refusal(
            &d.h.send(junk).await,
            StatusCode::UNAUTHORIZED,
            "invalid_token",
        );
    }
    // An API key is no way in, in the query or a header.
    for r in [
        read(&format!("{}?apikey={}", STATE, d.key)),
        with_header(read(&script), "x-api-key".parse().unwrap(), &d.key),
    ] {
        let (s, _, b) = d.h.send(r).await;
        assert_eq!(s, StatusCode::UNAUTHORIZED);
        let body = String::from_utf8_lossy(&b);
        assert!(!body.contains(&d.key) && !body.contains("rsi"), "{}", body);
    }
    assert!(
        crate::device_auth::service::sign_out::sign_out(d.h.ctx(), &d.device_id, "test").unwrap()
    );
    for path in [STATE, script.as_str()] {
        let v = guard_refusal(
            &d.h.send(d.device(path)).await,
            StatusCode::UNAUTHORIZED,
            "invalid_token",
        );
        assert_eq!(v["message"], SIGNED_OUT);
    }
}

/// Design revision R2.3: through a tunnel no session path exists, so a
/// cookie alone is the guard's 401 there; a device's token reads as
/// anywhere else.
#[tokio::test]
async fn through_a_tunnel_only_a_devices_token_reads_the_setup() {
    let d = D::new(CHARTS);
    d.save_setup().await;

    let v = guard_refusal(
        &d.h.send(tunnelled(d.session(STATE))).await,
        StatusCode::UNAUTHORIZED,
        "invalid_request",
    );
    assert_eq!(v["message"], NO_SIGN_IN);
    assert_eq!(d.h.send(tunnelled(d.device(STATE))).await.0, StatusCode::OK);
    assert_eq!(d.h.send(d.session(STATE)).await.0, StatusCode::OK);
}

/// Web test_the_61st_state_read_of_one_device_in_a_minute_is_a_json_429:
/// the device's window is its grant's, and the session keeps its own.
#[tokio::test]
async fn the_61st_state_read_of_one_device_in_a_minute_is_a_json_429() {
    let d = D::new(CHARTS);
    for _ in 0..60 {
        assert_eq!(d.h.send(d.device(STATE)).await.0, StatusCode::OK);
    }
    let (s, headers, b) = d.h.send(d.device(STATE)).await;
    assert_eq!(s, StatusCode::TOO_MANY_REQUESTS);
    assert_eq!(text(&headers, header::RETRY_AFTER), "60");
    let v: Value = serde_json::from_slice(&b).unwrap();
    assert_eq!(
        v,
        json!({"status": "error", "message": RATE_LIMITED_MESSAGE, "reason": "rate_limited"})
    );
    assert_eq!(d.h.send(d.session(STATE)).await.0, StatusCode::OK);
}

/// The summary's `devices_reading`, read with the session `cookie`.
async fn reading(d: &D, cookie: &str) -> bool {
    let (s, _, b) = d.h.send(with_session(read(SUMMARY), cookie, None)).await;
    assert_eq!(s, StatusCode::OK, "{}", String::from_utf8_lossy(&b));
    data(&b)["devices_reading"].as_bool().unwrap()
}

/// Web test_the_summary_and_the_save_reply_carry_it, with
/// test_chart_sync_devices_reading.py's sign-out and password cases:
/// whether a device reads the charts, at once after each change.
#[tokio::test]
async fn the_summary_says_whether_a_device_reads_the_charts() {
    let d = D::new(&[Scope::ReadMarket]);
    assert!(!reading(&d, &d.cookie).await, "a device without Charts");

    let charts = signed_in_device(d.h.ctx(), CHARTS).unwrap();
    assert!(reading(&d, &d.cookie).await);
    crate::device_auth::service::sign_out::sign_out(d.h.ctx(), &charts.device_id, "test").unwrap();
    assert!(!reading(&d, &d.cookie).await, "after its sign-out");

    signed_in_device(d.h.ctx(), CHARTS).unwrap();
    assert!(reading(&d, &d.cookie).await);
    AuthService::change_password(d.h.ctx(), USER, PASSWORD, "Changed@123", "Changed@123").unwrap();
    let (cookie, _) = d.h.session(true);
    assert!(!reading(&d, &cookie).await, "after a password change");
}

// ------------------------------------------------------------ instrument facts

/// Web test_a_device_with_charts_gets_the_facts_the_web_route_would and
/// test_the_exchange_is_read_in_capitals_and_the_symbol_trimmed.
#[tokio::test]
async fn a_device_with_charts_gets_the_facts_the_session_route_gives() {
    let d = D::new(CHARTS);

    let query = "?symbol=%20INFY%20&exchange=nse";
    let (s, headers, b) =
        d.h.send(d.device(&format!("{}{}", INSTRUMENT, query)))
            .await;

    assert_eq!(s, StatusCode::OK, "{}", String::from_utf8_lossy(&b));
    let device: Value = serde_json::from_slice(&b).unwrap();
    let (s, session) =
        d.h.json(d.session(&format!("/openscript/instrument{}", query)))
            .await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(device, session);
    assert_eq!(
        (&device["status"], &device["symbol"]),
        (&json!("success"), &json!("INFY"))
    );
    assert_eq!(text(&headers, header::CONTENT_TYPE), "application/json");
    for (name, value) in READ_HEADERS {
        assert_eq!(headers.get(name).unwrap(), value, "{}", name);
    }
    assert!(headers.get(header::SET_COOKIE).is_none());
}

/// Web test_a_bad_symbol_or_exchange_is_a_json_400 and
/// test_a_reply_holding_a_credential_is_never_sent /
/// test_a_symbol_that_is_a_credential_is_not_echoed_back.
#[tokio::test]
async fn a_bad_query_is_a_400_and_a_credential_is_never_echoed() {
    let d = D::new(CHARTS);
    let symbol = "Pick a symbol from the search to read its details.";
    let exchange = "Pick the symbol again from the search, so its exchange comes with it.";
    for (query, sentence) in [
        ("?exchange=NSE".to_string(), symbol),
        (format!("?symbol={}&exchange=NSE", "X".repeat(65)), symbol),
        ("?symbol=INFY&exchange=nse!".to_string(), exchange),
        ("?symbol=INFY".to_string(), exchange),
    ] {
        let (s, v) =
            d.h.json(d.device(&format!("{}{}", INSTRUMENT, query)))
                .await;
        assert_eq!(s, StatusCode::BAD_REQUEST, "{}", query);
        assert_eq!(
            v,
            json!({"status": "error", "message": sentence, "reason": "malformed"})
        );
    }

    let leaky = format!("{}?symbol={}&exchange=NSE", INSTRUMENT, d.key);
    let (s, _, b) = d.h.send(d.device(&leaky)).await;
    assert_eq!(s, StatusCode::SERVICE_UNAVAILABLE);
    let body = String::from_utf8_lossy(&b);
    assert!(!body.contains(&d.key), "{}", body);
    assert_eq!(
        serde_json::from_slice::<Value>(&b).unwrap()["reason"],
        "check_unavailable"
    );
}

/// Web test_a_device_without_charts_is_refused_with_the_scope_named,
/// test_a_session_cookie_alone_is_refused, test_no_sign_in_at_all_is_a_401
/// and test_a_signed_out_device_is_refused.
#[tokio::test]
async fn only_a_device_with_charts_reads_instrument_facts() {
    let d = D::new(CHARTS);
    let path = format!("{}?symbol=INFY&exchange=NSE", INSTRUMENT);
    let market_only = signed_in_device(d.h.ctx(), &[Scope::ReadMarket])
        .unwrap()
        .access_token;

    let v = guard_refusal(
        &d.h.send(bearer(read(&path), &market_only)).await,
        StatusCode::FORBIDDEN,
        "insufficient_scope",
    );
    assert_eq!(v["message"], CHARTS_REFUSED);
    for r in [d.session(&path), read(&path)] {
        let v = guard_refusal(
            &d.h.send(r).await,
            StatusCode::UNAUTHORIZED,
            "invalid_request",
        );
        assert_eq!(v["message"], NO_SIGN_IN);
    }
    crate::device_auth::service::sign_out::sign_out(d.h.ctx(), &d.device_id, "test").unwrap();
    guard_refusal(
        &d.h.send(d.device(&path)).await,
        StatusCode::UNAUTHORIZED,
        "invalid_token",
    );
}

/// Web test_the_121st_request_of_one_device_in_a_minute_is_a_json_429.
#[tokio::test]
async fn the_121st_instrument_read_of_one_device_in_a_minute_is_a_json_429() {
    let d = D::new(CHARTS);
    let path = format!("{}?symbol=INFY&exchange=NSE", INSTRUMENT);
    for _ in 0..120 {
        assert_eq!(d.h.send(d.device(&path)).await.0, StatusCode::OK);
    }
    let (s, v) = d.h.json(d.device(&path)).await;
    assert_eq!(s, StatusCode::TOO_MANY_REQUESTS);
    assert_eq!(v["reason"], "rate_limited");
}

// ------------------------------------------------------------------ watchlists

/// Two lists of the account and one of another account.
fn seed_lists(h: &H) -> (i64, i64) {
    let conn = h.ctx().sqlite.conn().unwrap();
    let pairs = |p: &[(&str, &str)]| -> Vec<(String, String)> {
        p.iter()
            .map(|(s, e)| (s.to_string(), e.to_string()))
            .collect()
    };
    let id = |v: Option<Value>| v.unwrap()["id"].as_i64().unwrap();
    let banks = id(lists_store::create(
        &conn,
        USER,
        "Banks",
        &pairs(&[("HDFCBANK", "NSE"), ("ICICIBANK", "NSE")]),
    )
    .unwrap());
    let it = id(lists_store::create(&conn, USER, "IT", &pairs(&[("INFY", "NSE")])).unwrap());
    lists_store::create(
        &conn,
        "another",
        "Not yours",
        &pairs(&[("SECRETCO", "BSE")]),
    )
    .unwrap();
    (banks, it)
}

/// Web test_a_device_with_charts_reads_its_lists_in_display_order,
/// test_another_accounts_lists_never_reach_the_device,
/// test_the_reply_carries_chart_syncs_read_headers and
/// test_the_etag_is_strong_and_derived_from_the_body.
#[tokio::test]
async fn a_device_with_charts_reads_its_lists_in_display_order() {
    let d = D::new(CHARTS);
    let (banks, it) = seed_lists(&d.h);

    let (s, headers, b) = d.h.send(d.device(LISTS)).await;

    assert_eq!(s, StatusCode::OK, "{}", String::from_utf8_lossy(&b));
    let want = format!(
        concat!(
            r#"{{"version":1,"lists":[{{"id":{},"name":"Banks","items":["#,
            r#"{{"symbol":"HDFCBANK","exchange":"NSE"}},{{"symbol":"ICICIBANK","exchange":"NSE"}}]}},"#,
            r#"{{"id":{},"name":"IT","items":[{{"symbol":"INFY","exchange":"NSE"}}]}}]}}"#
        ),
        banks, it
    );
    assert_eq!(String::from_utf8(b.clone()).unwrap(), want);
    assert_eq!(text(&headers, header::CONTENT_TYPE), "application/json");
    assert!(headers.get(header::SET_COOKIE).is_none());
    for (name, value) in READ_HEADERS {
        assert_eq!(headers.get(name).unwrap(), value, "{}", name);
    }
    assert_eq!(
        text(&headers, header::ETAG),
        format!("\"wl1-{}\"", &sha256_hex(&b)[..32])
    );
}

/// Web test_if_none_match_answers_304_with_no_body,
/// test_a_stale_etag_gets_the_lists,
/// test_the_etag_changes_when_an_instrument_is_added and
/// test_another_accounts_change_leaves_the_etag_as_it_was.
#[tokio::test]
async fn a_device_revalidates_its_lists_with_the_etag() {
    let d = D::new(CHARTS);
    let (banks, _) = seed_lists(&d.h);
    let etag = text(&d.h.send(d.device(LISTS)).await.1, header::ETAG).to_string();

    for tag in [
        etag.clone(),
        format!("W/{}", etag),
        format!("\"wl1-other\", {}", etag),
        "*".into(),
    ] {
        let r = with_header(d.device(LISTS), header::IF_NONE_MATCH, &tag);
        let (s, headers, b) = d.h.send(r).await;
        assert_eq!(s, StatusCode::NOT_MODIFIED, "{}", tag);
        assert!(b.is_empty());
        assert_eq!(text(&headers, header::ETAG), etag);
        assert_eq!(text(&headers, header::CACHE_CONTROL), "private, no-cache");
        assert!(headers.get(header::CONTENT_TYPE).is_none());
    }
    let stale = with_header(d.device(LISTS), header::IF_NONE_MATCH, "\"wl1-stale\"");
    assert_eq!(d.h.send(stale).await.0, StatusCode::OK);

    {
        let conn = d.h.ctx().sqlite.conn().unwrap();
        let other: i64 = conn
            .query_row(
                "SELECT id FROM watchlists WHERE user_id = 'another'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        lists_store::add_item(&conn, "another", other, "ANOTHER", "NSE").unwrap();
    }
    let r = with_header(d.device(LISTS), header::IF_NONE_MATCH, &etag);
    assert_eq!(d.h.send(r).await.0, StatusCode::NOT_MODIFIED);

    {
        let conn = d.h.ctx().sqlite.conn().unwrap();
        lists_store::add_item(&conn, USER, banks, "SBIN", "NSE").unwrap();
    }
    let r = with_header(d.device(LISTS), header::IF_NONE_MATCH, &etag);
    let (s, headers, b) = d.h.send(r).await;
    assert_eq!(s, StatusCode::OK);
    assert_ne!(text(&headers, header::ETAG), etag);
    let v: Value = serde_json::from_slice(&b).unwrap();
    assert_eq!(
        v["lists"][0]["items"][2],
        json!({"symbol": "SBIN", "exchange": "NSE"})
    );
}

/// Web test_no_sign_in_at_all_is_a_401, test_an_api_key_alone_is_a_401,
/// test_a_web_session_alone_is_a_401,
/// test_a_device_without_charts_is_refused_with_the_scope_named,
/// test_a_signed_out_device_is_refused and
/// test_a_device_token_on_the_web_lists_route_is_still_refused.
#[tokio::test]
async fn only_a_device_with_charts_reads_the_lists() {
    let d = D::new(CHARTS);
    seed_lists(&d.h);
    let market_only = signed_in_device(d.h.ctx(), &[Scope::ReadMarket])
        .unwrap()
        .access_token;

    for r in [
        read(LISTS),
        with_header(read(LISTS), "x-api-key".parse().unwrap(), &d.key),
        read(&format!("{}?apikey={}", LISTS, d.key)),
        d.session(LISTS),
    ] {
        let v = guard_refusal(
            &d.h.send(r).await,
            StatusCode::UNAUTHORIZED,
            "invalid_request",
        );
        assert_eq!(v["message"], NO_SIGN_IN);
    }
    let r = d.h.send(bearer(read(LISTS), &market_only)).await;
    let v = guard_refusal(&r, StatusCode::FORBIDDEN, "insufficient_scope");
    assert_eq!(v["message"], CHARTS_REFUSED);

    // The session's own lists route takes no device token.
    let (s, _, b) = d.h.send(d.device("/watchlist/api/lists")).await;
    assert_eq!(s, StatusCode::UNAUTHORIZED);
    assert!(!String::from_utf8_lossy(&b).contains("HDFCBANK"));

    crate::device_auth::service::sign_out::sign_out(d.h.ctx(), &d.device_id, "test").unwrap();
    guard_refusal(
        &d.h.send(d.device(LISTS)).await,
        StatusCode::UNAUTHORIZED,
        "invalid_token",
    );
}

/// Web test_a_failed_read_is_a_json_500_that_lists_nothing and
/// test_the_61st_read_of_one_device_in_a_minute_is_a_json_429.
#[tokio::test]
async fn a_failed_read_is_a_500_and_the_61st_read_a_429() {
    let d = D::new(CHARTS);
    seed_lists(&d.h);
    for _ in 0..59 {
        assert_eq!(d.h.send(d.device(LISTS)).await.0, StatusCode::OK);
    }
    d.h.ctx()
        .sqlite
        .conn()
        .unwrap()
        .execute_batch("DROP TABLE watchlist_items")
        .unwrap();

    let (s, v) = d.h.json(d.device(LISTS)).await;
    assert_eq!(s, StatusCode::INTERNAL_SERVER_ERROR);
    assert_eq!(
        v,
        json!({"status": "error", "message": DEVICE_READ_FAILED_MESSAGE})
    );

    let (s, headers, b) = d.h.send(d.device(LISTS)).await;
    assert_eq!(s, StatusCode::TOO_MANY_REQUESTS);
    assert_eq!(text(&headers, header::RETRY_AFTER), "60");
    assert_eq!(
        serde_json::from_slice::<Value>(&b).unwrap(),
        json!({"status": "error", "message": DEVICE_RATE_LIMITED_MESSAGE, "reason": "rate_limited"})
    );
}

// ------------------------------------------------------ the resource guard

/// Review finding (availability guarantee G2): strangers through the tunnel
/// spent the resource guard every tunnel caller shares. A device's read
/// with a valid token is still served, as an `/api/v1` call with a valid
/// key is; a junk, empty or locked-out token, or none, is answered 429, so invalid
/// traffic stays bounded (G4).
#[tokio::test]
async fn a_device_read_passes_a_resource_guard_strangers_spent() {
    let d = D::new(CHARTS);
    d.save_setup().await;
    d.modules();
    let proxied = crate::server::source::PROXIED_CALLER;
    // The clock pinned, so the one-second window cannot roll over before
    // the last request.
    let limiter = &d.h.ctx().limiter;
    limiter.freeze(Some(limiter.now()));
    let mut spent = false;
    for _ in 0..5000 {
        if !crate::server::middleware::within_guard(d.h.ctx(), proxied) {
            spent = true;
            break;
        }
    }
    assert!(spent, "the tunnel's resource guard was not spent");
    let script = format!("{}{}", MODULES, sha256_hex(SCRIPT));
    let instrument = format!("{}?symbol=INFY&exchange=NSE", INSTRUMENT);
    for path in [STATE, script.as_str(), instrument.as_str(), LISTS] {
        let (s, _, b) = d.h.send(tunnelled(d.device(path))).await;
        assert!(
            !matches!(
                s,
                StatusCode::TOO_MANY_REQUESTS | StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN
            ),
            "{} with a valid token: {} {}",
            path,
            s,
            String::from_utf8_lossy(&b)
        );
        let (s, _, _) =
            d.h.send(tunnelled(bearer(read(path), "e30.e30.stranger")))
                .await;
        assert_eq!(
            s,
            StatusCode::TOO_MANY_REQUESTS,
            "{} with a junk token",
            path
        );
        let (s, _, _) = d.h.send(tunnelled(read(path))).await;
        assert_eq!(s, StatusCode::TOO_MANY_REQUESTS, "{} with no token", path);
        let empty = with_header(read(path), header::AUTHORIZATION, "Bearer");
        let (s, _, _) = d.h.send(tunnelled(empty)).await;
        assert_eq!(
            s,
            StatusCode::TOO_MANY_REQUESTS,
            "{} with an empty Bearer",
            path
        );
    }
    // A refusal that needs no genuine token (OpenAlgo locked) is answered
    // as over the limit too: only a valid token passes a spent guard.
    d.h.ctx().security.lock();
    for path in [STATE, LISTS] {
        let (s, _, _) = d.h.send(tunnelled(d.device(path))).await;
        assert_eq!(s, StatusCode::TOO_MANY_REQUESTS, "{} while locked", path);
    }
}

/// The resource guard's credential routes name every route a device reads
/// with its token (`middleware::device_read_route`), so a device read added
/// later cannot be refused by a window strangers share.
#[test]
fn every_device_read_is_a_credential_route_with_a_bearer_header() {
    let devices: Vec<String> = crate::server::routes::table()
        .into_iter()
        .filter(|r| matches!(r.access, Access::SessionOrDevice(_) | Access::DeviceOnly(_)))
        .map(|r| r.path.replace("{sha256}", "0123abcd"))
        .collect();
    if crate::device_auth::charts::offered() {
        assert_eq!(devices.len(), 4, "{:?}", devices);
    }
    for path in devices {
        assert!(
            crate::server::middleware::device_read_route(&path),
            "{} is not a credential route",
            path
        );
    }
}
