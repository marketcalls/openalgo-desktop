//! CoinDCX adapter against a local fake CoinDCX (ephemeral port): every
//! signed call is checked server-side (the HMAC of the exact body, the
//! timestamp inside it), then the web plugin's stubbed-broker cases
//! (`test/test_coindcx_plugin.py`): sign-in reply shapes, orders, cancel
//! routing, modify, close-all, cancel-all, positions, option quotes and
//! depth, candles, funds, and the 429 handling. Payloads are hand-written
//! in the shapes CoinDCX documents (no account data).

use crate::broker_support::held::marks_a_lost_buy;
use axum::body::Bytes;
use axum::extract::State;
use axum::http::{HeaderMap, Method, StatusCode, Uri};
use axum::response::{IntoResponse, Response};
use axum::Router;
use chrono::NaiveDate;
use openalgo_desktop_lib::brokers::coindcx::client::{sign, Rest};
use openalgo_desktop_lib::brokers::coindcx::master_contract as mc;
use openalgo_desktop_lib::brokers::coindcx::ratelimit::Pacing;
use openalgo_desktop_lib::brokers::coindcx::stream_relay::Endpoints;
use openalgo_desktop_lib::brokers::coindcx::CoinDcxBroker;
use openalgo_desktop_lib::brokers::common::mapping::{Exchange, Product};
use openalgo_desktop_lib::brokers::common::order_markets::{OrderMarket, OrderMarketStore};
use openalgo_desktop_lib::brokers::common::outcome::{self, PlaceOutcome};
use openalgo_desktop_lib::brokers::common::sizes;
use openalgo_desktop_lib::brokers::common::symbols::SymbolResolver;
use openalgo_desktop_lib::brokers::types::*;
use openalgo_desktop_lib::brokers::{Broker, BrokerCredentials, BrokerRegistry};
use openalgo_desktop_lib::clock::ManualClock;
use openalgo_desktop_lib::error::AppError;
use openalgo_desktop_lib::security::keystore::MemoryKeyStore;
use openalgo_desktop_lib::services::auth_service::AuthService;
use openalgo_desktop_lib::services::broker_auth_service::BrokerAuthService;
use openalgo_desktop_lib::services::market_data_service as market;
use openalgo_desktop_lib::services::options_service::option_chain;
use openalgo_desktop_lib::state::{AppState, BrokerSession, OpenOptions};
use parking_lot::Mutex;
use serde_json::{json, Value};
use std::collections::{HashMap, VecDeque};
use std::sync::Arc;
use std::time::Duration;

const KEY: &str = "test-key-abcdef";
const SECRET: &str = "test-secret-0123456789";
/// 2026-12-18 09:30 IST.
const NOW_MS: i64 = 1_797_566_400_000;
const OPTION: &str = "BTC-17DEC26-44250-C-USDT";
const UUID: &str = "714d2080-1fe3-4c6e-ba81-9d2ac9a46003";

fn clock() -> i64 {
    NOW_MS
}

// ---------------------------------------------------------------------------
// A scriptable fake CoinDCX
// ---------------------------------------------------------------------------

#[derive(Debug, Clone)]
struct Seen {
    path: String,
    query: String,
    headers: HashMap<String, String>,
    body: String,
}

impl Seen {
    fn json(&self) -> Value {
        serde_json::from_str(&self.body).unwrap_or(Value::Null)
    }
    fn signed_ok(&self) -> bool {
        self.headers.get("x-auth-apikey").map(String::as_str) == Some(KEY)
            && self.headers.get("x-auth-signature") == Some(&sign(SECRET, &self.body))
            && self.json()["timestamp"] == json!(NOW_MS)
            && !self.body.contains(' ')
    }
}

type Answers = HashMap<String, VecDeque<(u16, String)>>;

#[derive(Clone, Default)]
struct Mock {
    routes: Arc<Mutex<Answers>>,
    seen: Arc<Mutex<Vec<Seen>>>,
}

impl Mock {
    fn on(&self, method: &str, path: &str, status: u16, body: impl Into<String>) {
        self.routes
            .lock()
            .entry(format!("{} {}", method, path))
            .or_default()
            .push_back((status, body.into()));
    }

    fn json(&self, method: &str, path: &str, status: u16, body: Value) {
        self.on(method, path, status, body.to_string());
    }

    fn calls(&self, path: &str) -> Vec<Seen> {
        self.seen
            .lock()
            .iter()
            .filter(|s| s.path == path)
            .cloned()
            .collect()
    }

    fn all(&self) -> Vec<Seen> {
        self.seen.lock().clone()
    }
}

async fn handle(
    State(m): State<Mock>,
    method: Method,
    uri: Uri,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    m.seen.lock().push(Seen {
        path: uri.path().to_string(),
        query: uri.query().unwrap_or("").to_string(),
        headers: headers
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_str().unwrap_or("").to_string()))
            .collect(),
        body: String::from_utf8_lossy(&body).to_string(),
    });
    let answer = {
        let mut r = m.routes.lock();
        match r.get_mut(&format!("{} {}", method, uri.path())) {
            Some(q) if q.len() > 1 => q.pop_front(),
            Some(q) => q.front().cloned(),
            None => None,
        }
    };
    match answer {
        Some((status, body)) => (
            StatusCode::from_u16(status).unwrap(),
            [("content-type", "application/json")],
            body,
        )
            .into_response(),
        None => (StatusCode::NOT_FOUND, "{}").into_response(),
    }
}

struct Server {
    url: String,
    task: tokio::task::JoinHandle<()>,
}

impl Drop for Server {
    fn drop(&mut self) {
        self.task.abort();
    }
}

async fn serve(m: &Mock) -> Server {
    let app = Router::new().fallback(handle).with_state(m.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let task = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });
    Server {
        url: format!("http://{}", addr),
        task,
    }
}

// ---------------------------------------------------------------------------
// The adapter under test
// ---------------------------------------------------------------------------

fn spot_market(name: &str, pair: &str, coin: &str) -> Value {
    json!({
        "coindcx_name": name, "pair": pair, "status": "active",
        "target_currency_short_name": coin, "step": 1e-05, "min_quantity": 1e-05,
        "base_currency_precision": 1,
    })
}

fn futures_instrument(pair: &str) -> Value {
    json!({
        "pair": pair, "status": "active", "price_increment": 0.1,
        "quantity_increment": 0.001, "min_quantity": 0.001, "unit_contract_value": 1.0,
    })
}

fn option_instrument() -> Value {
    json!({
        "symbol": OPTION, "isActive": true, "baseCoin": "BTC", "optionsType": "Call",
        "expiryTime": "1797494400000", "strikePrice": "44250",
        "priceFilter": {"tickSize": "5"}, "lotSizeFilter": {"qtyStep": "0.01"},
    })
}

fn master() -> SymbolResolver {
    let r = SymbolResolver::new();
    load_contracts(&r);
    r
}

fn load_contracts(symbols: &SymbolResolver) {
    symbols.load_master(mc::assemble([
        mc::spot_rows(&[
            spot_market("BTCINR", "I-BTC_INR", "BTC"),
            spot_market("BTCUSDT", "B-BTC_USDT", "BTC"),
            spot_market("USDTINR", "I-USDT_INR", "USDT"),
        ]),
        mc::futures_rows(&[
            futures_instrument("B-BTC_USDT"),
            futures_instrument("B-ETH_USDT"),
        ]),
        mc::option_rows(&[option_instrument()]),
    ]));
}

fn broker_with(s: &Server, cooldowns: [Duration; 3]) -> CoinDcxBroker {
    let rest = Rest::new(reqwest::Client::new(), s.url.clone(), s.url.clone())
        .with_clock(clock)
        .with_pacing(Pacing::unpaced(cooldowns));
    CoinDcxBroker::from_rest(rest, master(), Endpoints::default())
}

fn broker(s: &Server) -> CoinDcxBroker {
    broker_with(s, [Duration::from_millis(1); 3])
}

fn auth() -> AuthToken {
    AuthToken::new(format!("{}:{}", KEY, SECRET))
}

fn order(symbol: &str, pricetype: &str, price: f64) -> ResolvedOrder {
    let req = OrderRequest {
        symbol: symbol.into(),
        exchange: "CRYPTO".into(),
        side: "BUY".into(),
        quantity: 1,
        price,
        order_type: pricetype.into(),
        product: "NRML".into(),
        validity: "DAY".into(),
        trigger_price: None,
        disclosed_quantity: None,
        amo: false,
    };
    ResolvedOrder::resolve(&req, &master()).unwrap()
}

fn modify(order_id: &str, symbol: &str, pricetype: &str, price: f64) -> ResolvedModify {
    let m = ModifyOrderRequest {
        symbol: symbol.into(),
        exchange: "CRYPTO".into(),
        action: "BUY".into(),
        product: "NRML".into(),
        pricetype: pricetype.into(),
        price,
        quantity: 3,
        disclosed_quantity: 0,
        trigger_price: 0.0,
    };
    ResolvedModify::resolve(order_id, &m, &master()).unwrap()
}

fn qty(s: &str) -> CryptoQuantity {
    CryptoQuantity::parse(Exchange::Crypto, &json!(s)).unwrap()
}

fn key(symbol: &str) -> QuoteKey {
    QuoteKey::new("CRYPTO", symbol)
}

// ---------------------------------------------------------------------------
// Sign-in
// ---------------------------------------------------------------------------

fn creds() -> BrokerCredentials {
    BrokerCredentials {
        api_key: KEY.into(),
        api_secret: Some(SECRET.into()),
        ..Default::default()
    }
}

#[tokio::test]
async fn sign_in_accepts_every_reply_shape_with_an_account_id() {
    for reply in [
        json!([{"coindcx_id": "x"}]),
        json!({"coindcx_id": "x"}),
        json!({"data": {"coindcx_id": "x"}}),
    ] {
        let m = Mock::default();
        m.json("POST", "/exchange/v1/users/info", 200, reply);
        let s = serve(&m).await;
        let r = broker(&s).authenticate(creds()).await.unwrap();
        assert_eq!(r.auth_token, format!("{}:{}", KEY, SECRET));
        let call = &m.calls("/exchange/v1/users/info")[0];
        assert!(call.signed_ok(), "{call:?}");
        assert!(!call.body.contains(SECRET));
    }
}

#[tokio::test]
async fn sign_in_refuses_a_reply_without_an_account_id_and_bad_keys() {
    for (status, reply) in [
        (200, json!({"status": "error", "message": "nope"})),
        (200, json!([])),
        (200, json!({})),
        (401, json!({"message": "Invalid credentials"})),
    ] {
        let m = Mock::default();
        m.json("POST", "/exchange/v1/users/info", status, reply.clone());
        let s = serve(&m).await;
        let e = broker(&s).authenticate(creds()).await.unwrap_err();
        assert!(
            matches!(e, AppError::Auth(_) | AppError::Broker(_)),
            "{reply}: {e:?}"
        );
    }
    // A missing secret is refused before any call.
    let m = Mock::default();
    let s = serve(&m).await;
    let e = broker(&s)
        .authenticate(BrokerCredentials {
            api_key: KEY.into(),
            ..Default::default()
        })
        .await
        .unwrap_err();
    assert!(
        e.client_message().to_lowercase().contains("secret"),
        "{e:?}"
    );
    assert!(m.all().is_empty());
}

// ---------------------------------------------------------------------------
// Orders
// ---------------------------------------------------------------------------

#[tokio::test]
async fn place_spot_returns_the_numeric_id_and_signs_the_exact_body() {
    let m = Mock::default();
    m.json(
        "POST",
        "/exchange/v1/orders/create",
        200,
        json!({"orders": [{"id": "815052513"}]}),
    );
    let s = serve(&m).await;
    let r = broker(&s)
        .place_order_exact(&auth(), &order("BTCINR", "LIMIT", 1.0), &qty("0.0001"))
        .await
        .unwrap();
    assert_eq!(r.order_id, "815052513");
    let call = &m.calls("/exchange/v1/orders/create")[0];
    assert!(call.signed_ok(), "{call:?}");
    let body = call.json();
    assert_eq!(body["market"], "BTCINR");
    assert_eq!(body["total_quantity"], "0.0001");
    assert_eq!(body["price_per_unit"], "1");
}

#[tokio::test]
async fn place_refusal_over_http_200_is_an_error() {
    let m = Mock::default();
    m.json(
        "POST",
        "/exchange/v1/orders/create",
        200,
        json!({"message": "Insufficient funds", "status": "error"}),
    );
    let s = serve(&m).await;
    let e = broker(&s)
        .place_order_exact(&auth(), &order("BTCINR", "LIMIT", 1.0), &qty("1"))
        .await
        .unwrap_err();
    assert!(e.client_message().contains("Insufficient"), "{e:?}");
    assert!(
        matches!(e, AppError::Broker(_) | AppError::Refused(_)),
        "{e:?}"
    );
}

/// An answer that says neither yes nor no may be a placed order: a 2xx
/// without an id is uncertain, and a server error stays an unmarked error,
/// which a placement treats as uncertain; neither is a refusal (CLAUDE.md,
/// three outcomes).
#[tokio::test]
async fn place_without_an_id_or_a_failure_is_never_a_refusal() {
    for (status, reply) in [(201, json!({})), (200, json!([])), (503, json!({}))] {
        let m = Mock::default();
        m.json("POST", "/exchange/v1/orders/create", status, reply.clone());
        let s = serve(&m).await;
        let e = broker(&s)
            .place_order_exact(&auth(), &order("BTCINR", "LIMIT", 1.0), &qty("1"))
            .await
            .unwrap_err();
        let unknown = if status >= 500 {
            matches!(e, AppError::Broker(_))
        } else {
            matches!(e, AppError::Uncertain(_))
        };
        assert!(unknown, "{status} {reply}: {e:?}");
    }
}

const CREATE: &str = "/exchange/v1/orders/create";
/// The page CoinDCX's hosts answer from Cloudflare.
const WEB_PAGE: &str = "<!DOCTYPE html><html><body>Service unavailable</body></html>";

/// What one BTCINR order did, answered by `m`.
async fn placed(m: &Mock) -> PlaceOutcome {
    let s = serve(m).await;
    let b = broker(&s);
    let (auth, o, q) = (auth(), order("BTCINR", "LIMIT", 1.0), qty("1"));
    outcome::classify(&outcome::placing(b.place_order_exact(&auth, &o, &q)).await)
}

/// A server error or a web page may stand for an order that was placed:
/// it is sent once, and stays unconfirmed. The web repeats both.
#[tokio::test]
async fn an_order_is_never_sent_again_after_a_server_error_or_a_web_page() {
    for (status, body) in [
        (503, WEB_PAGE),
        (403, WEB_PAGE),
        (502, WEB_PAGE),
        (500, r#"{"message": "Something went wrong"}"#),
        (504, ""),
    ] {
        let m = Mock::default();
        m.on("POST", CREATE, status, body);
        // A second send would be answered as placed.
        m.json("POST", CREATE, 200, json!({"orders": [{"id": "2"}]}));
        let done = placed(&m).await;
        assert!(done.is_uncertain(), "{status} {body}: {done:?}");
        assert_eq!(m.calls(CREATE).len(), 1, "{status} {body}");
        if let PlaceOutcome::Uncertain { reason, .. } = done {
            assert!(!reason.contains("limiting"), "{status}: {reason}");
        }
    }
}

/// A plain 429 says the order was not taken, so it is sent again.
#[tokio::test]
async fn an_order_is_sent_again_after_a_plain_429() {
    let m = Mock::default();
    m.on("POST", CREATE, 429, "");
    m.json("POST", CREATE, 200, json!({"orders": [{"id": "7"}]}));
    assert_eq!(
        placed(&m).await,
        PlaceOutcome::Accepted {
            order_id: "7".into()
        }
    );
    assert_eq!(m.calls(CREATE).len(), 2);
}

/// `{"message": "success"}` without an id may be a placed order; an error
/// status or a failure code is CoinDCX's refusal.
#[tokio::test]
async fn only_an_explicit_failure_over_http_200_is_a_refusal() {
    for (reply, refused) in [
        (
            json!({"message": "success", "status": 200, "code": 200}),
            false,
        ),
        (json!({"message": "Order received"}), false),
        (
            json!({"message": "Insufficient funds", "status": "error"}),
            true,
        ),
        (json!({"message": "Invalid price", "code": 422}), true),
        (json!({"error": "Market is closed"}), true),
    ] {
        let m = Mock::default();
        m.json("POST", CREATE, 200, reply.clone());
        let done = placed(&m).await;
        assert_eq!(done.is_uncertain(), !refused, "{reply}: {done:?}");
    }
}

/// An error that may belong to a placed order leaves it unconfirmed, and it
/// is sent once; a stated reason is a refusal (scalping review A:A1).
#[tokio::test]
async fn an_error_that_only_says_something_broke_is_never_a_refusal() {
    for (status, reply, unknown) in [
        (
            400,
            json!({"message": "Something went wrong", "code": 400}),
            true,
        ),
        (
            200,
            json!({"message": "Please try again later", "status": "error"}),
            true,
        ),
        (
            408,
            json!({"message": "Insufficient funds", "code": 408}),
            true,
        ),
        (
            400,
            json!({"message": "Insufficient funds", "code": 400}),
            false,
        ),
        (
            422,
            json!({"message": "Price is out of range", "code": 422}),
            false,
        ),
        (
            400,
            json!({"message": "Too many requests", "code": 400}),
            false,
        ),
    ] {
        let m = Mock::default();
        m.json("POST", CREATE, status, reply.clone());
        let done = placed(&m).await;
        assert_eq!(done.is_uncertain(), unknown, "{status} {reply}: {done:?}");
        assert_eq!(m.calls(CREATE).len(), 1, "{status} {reply}");
    }
}

/// A cancel, a price change or an exit that met a server error or a web
/// page is sent once and says it may have been made.
#[tokio::test]
async fn a_change_is_never_sent_again_without_a_definite_answer() {
    const CANCEL: &str = "/exchange/v1/orders/cancel";
    const EDIT: &str = "/exchange/v1/derivatives/futures/orders/edit";
    const EXIT: &str = "/exchange/v1/derivatives/futures/positions/exit";
    for status in [403, 503] {
        let m = Mock::default();
        for path in [CANCEL, EDIT, EXIT] {
            m.on("POST", path, status, WEB_PAGE);
            m.json(
                "POST",
                path,
                200,
                json!({"message": "success", "code": 200}),
            );
        }
        m.json(
            "POST",
            "/exchange/v1/derivatives/futures/positions",
            200,
            json!([{"id": "p1", "pair": "B-BTC_USDT", "active_pos": 1.0}]),
        );
        let s = serve(&m).await;
        // A host that keeps answering pages would refuse the next call.
        let b = broker(&s);
        let cancel = b.cancel_order(&auth(), "815052513").await.unwrap_err();
        let m_ = modify(UUID, "BTCUSDFUT", "LIMIT", 100.5);
        let edit = b.modify_order_exact(&auth(), &m_, &qty("1")).await;
        for e in [cancel, edit.unwrap_err()] {
            assert!(e.client_message().contains("may have been made"), "{e:?}");
        }
        let exits = b.close_all_positions(&auth()).await.unwrap();
        assert!(exits.placed.is_empty());
        assert_eq!(exits.uncertain, ["BTCUSDFUT (CRYPTO)"]);
        for path in [CANCEL, EDIT, EXIT] {
            assert_eq!(m.calls(path).len(), 1, "{status} {path}");
        }
    }
}

const LEVERAGE: &str = "/exchange/v1/derivatives/futures/positions/update_leverage";
const FUTURES_CREATE: &str = "/exchange/v1/derivatives/futures/orders/create";
const POSITIONS: &str = "/exchange/v1/derivatives/futures/positions";

/// A futures account holding `size` of BTC, where setting a leverage is
/// answered with `leverage`.
fn futures_account(size: f64, leverage: Value) -> Mock {
    let m = Mock::default();
    m.json(
        "POST",
        POSITIONS,
        200,
        json!([{"id": "p1", "pair": "B-BTC_USDT", "active_pos": size}]),
    );
    m.json("POST", LEVERAGE, 200, leverage);
    m.json("POST", FUTURES_CREATE, 200, json!([{"id": "u-1"}]));
    m
}

/// The futures order CoinDCX got for a BUY of 0.5 at a chosen leverage.
async fn order_sent(m: &Mock, leverage: Option<u32>) -> Value {
    let s = serve(m).await;
    let (b, auth, q) = (broker(&s), auth(), qty("0.5"));
    let o = order("BTCUSDFUT", "MARKET", 0.0);
    let placed = outcome::placing(b.place_order_with_leverage(&auth, &o, &q, leverage)).await;
    assert_eq!(placed.unwrap().order_id, "u-1");
    let sent = m.calls(FUTURES_CREATE);
    assert_eq!(sent.len(), 1);
    sent[0].json()["order"].clone()
}

#[tokio::test]
async fn a_futures_entry_is_wrapped_and_carries_the_leverage_it_set() {
    for held in [0.0, 1.0] {
        let m = futures_account(
            held,
            json!({"message": "success", "status": 200, "code": 200}),
        );
        let o = order_sent(&m, Some(5)).await;
        assert_eq!(o["pair"], "B-BTC_USDT");
        assert_eq!(o["leverage"], 5);
        assert_eq!(o["total_quantity"], "0.5");
        let set = &m.calls(LEVERAGE)[0];
        assert!(set.signed_ok());
        assert_eq!(set.json()["leverage"], "5");
        assert_eq!(set.json()["pair"], "B-BTC_USDT");
    }
}

/// CoinDCX refuses an order whose leverage is not the position's, so a
/// refused change is not carried into the order.
#[tokio::test]
async fn a_refused_leverage_is_left_out_of_the_order() {
    let m = futures_account(
        1.0,
        json!({"message": "Leverage too high", "status": "error"}),
    );
    let o = order_sent(&m, Some(50)).await;
    assert!(o.get("leverage").is_none(), "{o}");
    // A server error while setting it says nothing about the order.
    let m = futures_account(0.0, json!({}));
    m.routes.lock().remove(&format!("POST {LEVERAGE}"));
    m.on("POST", LEVERAGE, 503, "");
    let o = order_sent(&m, Some(5)).await;
    assert!(o.get("leverage").is_none(), "{o}");
    assert_eq!(m.calls(LEVERAGE).len(), 1);
}

/// A BUY against a short closes it: the leverage saved since the entry is
/// neither set nor sent.
#[tokio::test]
async fn an_order_against_the_position_changes_no_leverage() {
    let m = futures_account(-0.5, json!({"message": "success", "code": 200}));
    let o = order_sent(&m, Some(10)).await;
    assert!(o.get("leverage").is_none(), "{o}");
    assert!(m.calls(LEVERAGE).is_empty());
}

/// Without a position to judge by, the order goes at the pair's leverage.
#[tokio::test]
async fn an_unreadable_position_leaves_the_leverage_alone() {
    let m = futures_account(0.0, json!({"message": "success", "code": 200}));
    m.routes.lock().remove(&format!("POST {POSITIONS}"));
    m.json("POST", POSITIONS, 500, json!({"message": "down"}));
    let o = order_sent(&m, Some(10)).await;
    assert!(o.get("leverage").is_none(), "{o}");
    assert!(m.calls(LEVERAGE).is_empty());
    // No leverage chosen: nothing is read or set.
    let m = futures_account(0.0, json!({"message": "success", "code": 200}));
    let o = order_sent(&m, None).await;
    assert!(o.get("leverage").is_none(), "{o}");
    assert_eq!(m.all().len(), 1);
}

#[tokio::test]
async fn an_option_order_is_refused_with_a_way_forward_and_nothing_is_sent() {
    let m = Mock::default();
    let s = serve(&m).await;
    let e = broker(&s)
        .place_order_exact(
            &auth(),
            &order("BTC17DEC2644250CE", "MARKET", 0.0),
            &qty("0.01"),
        )
        .await
        .unwrap_err();
    assert!(e.client_message().contains("CoinDCX app"), "{e:?}");
    assert!(m.all().is_empty());
}

#[tokio::test]
async fn cancel_routes_by_the_ids_shape() {
    let m = Mock::default();
    let ok = json!({"message": "success", "status": "success", "code": 200});
    m.json("POST", "/exchange/v1/orders/cancel", 200, ok.clone());
    m.json(
        "POST",
        "/exchange/v1/derivatives/futures/orders/cancel",
        200,
        ok,
    );
    let s = serve(&m).await;
    let b = broker(&s);
    b.cancel_order(&auth(), "815052513").await.unwrap();
    b.cancel_order(&auth(), UUID).await.unwrap();
    let paths: Vec<String> = m.all().into_iter().map(|c| c.path).collect();
    assert_eq!(
        paths,
        [
            "/exchange/v1/orders/cancel",
            "/exchange/v1/derivatives/futures/orders/cancel"
        ]
    );
    let spot = &m.calls("/exchange/v1/orders/cancel")[0];
    assert_eq!(spot.json()["id"], json!(815052513));
    assert_eq!(
        m.calls("/exchange/v1/derivatives/futures/orders/cancel")[0].json()["id"],
        UUID
    );
}

#[tokio::test]
async fn a_cancel_failure_carries_the_brokers_words() {
    let m = Mock::default();
    m.json(
        "POST",
        "/exchange/v1/orders/cancel",
        400,
        json!({"message": "This order cannot be cancelled"}),
    );
    let s = serve(&m).await;
    let e = broker(&s).cancel_order(&auth(), "1").await.unwrap_err();
    assert!(e.client_message().contains("cannot be cancelled"), "{e:?}");
    assert!(
        matches!(e, AppError::Broker(_) | AppError::Refused(_)),
        "{e:?}"
    );
}

#[tokio::test]
async fn modify_spot_refuses_a_quantity_change_and_any_non_limit() {
    let m = Mock::default();
    m.json(
        "POST",
        "/exchange/v1/orders/status",
        200,
        json!({"id": "1", "total_quantity": 2}),
    );
    let s = serve(&m).await;
    let b = broker(&s);
    let e = b
        .modify_order_exact(&auth(), &modify("1", "BTCINR", "LIMIT", 10.0), &qty("3"))
        .await
        .unwrap_err();
    assert!(e.client_message().contains("price only"), "{e:?}");
    assert!(m.calls("/exchange/v1/orders/edit").is_empty());
    let e = b
        .modify_order_exact(&auth(), &modify("1", "BTCINR", "SL", 10.0), &qty("3"))
        .await
        .unwrap_err();
    assert!(
        matches!(e, AppError::Broker(_) | AppError::Refused(_)),
        "{e:?}"
    );
}

#[tokio::test]
async fn modify_futures_sends_price_and_quantity() {
    let m = Mock::default();
    m.json(
        "POST",
        "/exchange/v1/derivatives/futures/orders/edit",
        200,
        json!([{"id": UUID}]),
    );
    let s = serve(&m).await;
    let r = broker(&s)
        .modify_order_exact(
            &auth(),
            &modify(UUID, "BTCUSDFUT", "LIMIT", 100.5),
            &qty("0.25"),
        )
        .await
        .unwrap();
    assert_eq!(r.order_id, UUID);
    let body = m.calls("/exchange/v1/derivatives/futures/orders/edit")[0].json();
    assert_eq!(
        (body["price"].as_str(), body["total_quantity"].as_str()),
        (Some("100.5"), Some("0.25"))
    );
}

#[tokio::test]
async fn close_all_reports_a_read_failure() {
    let m = Mock::default();
    m.json(
        "POST",
        "/exchange/v1/derivatives/futures/positions",
        500,
        json!({"message": "boom"}),
    );
    let s = serve(&m).await;
    assert!(broker(&s).close_all_positions(&auth()).await.is_err());
}

#[tokio::test]
async fn close_all_exits_each_open_position_and_lists_failures() {
    let m = Mock::default();
    m.json(
        "POST",
        "/exchange/v1/derivatives/futures/positions",
        200,
        json!([
            {"id": "p1", "pair": "B-BTC_USDT", "active_pos": 1.0},
            {"id": "p2", "pair": "B-ETH_USDT", "active_pos": -2.0},
            {"id": "p3", "pair": "B-SOL_USDT", "active_pos": 0.0},
        ]),
    );
    m.json(
        "POST",
        "/exchange/v1/derivatives/futures/positions/exit",
        200,
        json!({"message": "success", "code": 200}),
    );
    m.json(
        "POST",
        "/exchange/v1/derivatives/futures/positions/exit",
        400,
        json!({"message": "nope"}),
    );
    let s = serve(&m).await;
    let r = broker(&s).close_all_positions(&auth()).await.unwrap();
    assert_eq!(r.placed, ["p1"]);
    assert_eq!(r.failed.len(), 1);
    assert!(r.failed[0].contains("ETHUSDFUT"), "{:?}", r.failed);
    let exited: Vec<Value> = m
        .calls("/exchange/v1/derivatives/futures/positions/exit")
        .iter()
        .map(|c| c.json()["id"].clone())
        .collect();
    assert_eq!(exited, [json!("p1"), json!("p2")]); // the flat one is skipped
}

#[tokio::test]
async fn cancel_all_fails_when_the_open_orders_cannot_be_read() {
    let m = Mock::default();
    m.json(
        "POST",
        "/exchange/v1/derivatives/futures/orders",
        500,
        json!({"message": "down"}),
    );
    let s = serve(&m).await;
    let r = broker(&s).cancel_all_orders(&auth()).await.unwrap();
    assert!(r.cancelled.is_empty() && !r.failed.is_empty());
}

const FUTURES_ORDERS: &str = "/exchange/v1/derivatives/futures/orders";
const DAY_MS: i64 = 86_400_000;
const TRADE_HISTORY: &str = "/exchange/v1/orders/trade_history";
const FUTURES_TRADES: &str = "/exchange/v1/derivatives/futures/trades";

fn futures_order(id: &str, status: &str, created_at: i64, updated_at: i64) -> Value {
    json!({
        "id": id, "pair": "B-BTC_USDT", "side": "sell", "status": status,
        "order_type": "stop_market", "total_quantity": 1.0, "remaining_quantity": 1.0,
        "stop_price": 50000.0, "created_at": created_at, "updated_at": updated_at,
    })
}

/// A stop placed days ago still works at CoinDCX, so it stays in the book.
/// An older order that ended today is there too, once, as it ended.
#[tokio::test]
async fn a_working_order_of_an_earlier_day_stays_in_the_book() {
    let m = Mock::default();
    let old = NOW_MS - 3 * DAY_MS;
    // Open buys and sells, then finished buys and sells.
    m.json("POST", FUTURES_ORDERS, 200, json!([]));
    m.json(
        "POST",
        FUTURES_ORDERS,
        200,
        json!([
            futures_order("stop", "untriggered", old, old),
            futures_order("filling", "open", old, old),
        ]),
    );
    m.json("POST", FUTURES_ORDERS, 200, json!([]));
    m.json(
        "POST",
        FUTURES_ORDERS,
        200,
        json!([
            futures_order("filling", "filled", old, NOW_MS),
            futures_order("yesterday", "cancelled", old, NOW_MS - DAY_MS),
        ]),
    );
    m.json("POST", "/exchange/v1/orders/trade_history", 200, json!([]));
    m.json("POST", BALANCES, 200, json!([]));
    let s = serve(&m).await;
    let book = broker(&s).get_order_book(&auth()).await.unwrap();
    let mut rows: Vec<(&str, &str)> = book
        .iter()
        .map(|o| (o.order_id.as_str(), o.status.as_str()))
        .collect();
    rows.sort_unstable();
    assert_eq!(rows, [("filling", "complete"), ("stop", "open")]);
}

/// The pages show what is of today in IST, as on the web. As proof the books go
/// back 24 hours: an order that filled just before midnight is not missing just
/// after it. A row whose time cannot be read may be the order too.
#[tokio::test]
async fn as_proof_the_books_go_back_a_day() {
    // From 10:00 IST: today, yesterday evening, 25 hours ago, no time.
    const HOUR_MS: i64 = 3_600_000;
    let mut orders: Vec<Value> = [("0", 1), ("1", 11), ("2", 25), ("3", 0)]
        .iter()
        .map(|(id, hours)| {
            let at = NOW_MS - hours * HOUR_MS;
            futures_order(id, "filled", at, at)
        })
        .collect();
    for key in ["created_at", "updated_at"] {
        orders[3].as_object_mut().unwrap().remove(key);
    }
    for as_proof in [false, true] {
        let m = Mock::default();
        // Open buys and sells, then finished buys and sells.
        for list in [json!([]), json!([]), json!([]), json!(orders)] {
            m.json("POST", FUTURES_ORDERS, 200, list);
        }
        m.json("POST", BALANCES, 200, json!([]));
        m.json("POST", TRADE_HISTORY, 200, json!([]));
        let s = serve(&m).await;
        let b = broker(&s);
        let rows = if as_proof {
            let proof = b.orders_as_proof(&auth()).await.unwrap().rows;
            proof.into_iter().map(|o| o.order).collect()
        } else {
            b.get_order_book(&auth()).await.unwrap()
        };
        let ids: Vec<_> = rows.into_iter().map(|o| o.order_id).collect();
        let want: &[&str] = if as_proof { &["0", "1", "3"] } else { &["0"] };
        assert_eq!(ids, want, "as proof: {as_proof}");
        let since = m.calls(TRADE_HISTORY)[0].json()["from_timestamp"].clone();
        // It is 09:30 in IST: today began nine and a half hours ago.
        let half_hours = if as_proof { 48 } else { 19 };
        let start = NOW_MS - half_hours * HOUR_MS / 2;
        assert_eq!(since, json!(start), "as proof: {as_proof}");
    }
}

/// Which days of futures trades are asked for.
#[tokio::test]
async fn as_proof_the_trades_of_yesterday_are_asked_for_too() {
    let filled = futures_order("a", "filled", NOW_MS, NOW_MS);
    for (as_proof, from) in [(false, "2026-12-18"), (true, "2026-12-17")] {
        let m = Mock::default();
        m.json("POST", FUTURES_ORDERS, 200, json!([filled]));
        m.json("POST", FUTURES_ORDERS, 200, json!([]));
        m.json("POST", FUTURES_TRADES, 200, json!([]));
        m.json("POST", TRADE_HISTORY, 200, json!([]));
        let s = serve(&m).await;
        let b = broker(&s);
        if as_proof {
            b.trades_as_proof(&auth()).await.unwrap();
        } else {
            b.get_trade_book(&auth()).await.unwrap();
        }
        let asked = m.calls(FUTURES_TRADES)[0].json();
        let days = (asked["from_date"].clone(), asked["to_date"].clone());
        assert_eq!(days, (json!(from), json!("2026-12-18")));
    }
}

/// Today's fills of an order placed yesterday are in the trade book.
#[tokio::test]
async fn todays_fills_of_an_older_order_are_in_the_trade_book() {
    let m = Mock::default();
    let filled = futures_order("a", "filled", NOW_MS - DAY_MS, NOW_MS);
    m.json("POST", FUTURES_ORDERS, 200, json!([filled]));
    m.json("POST", FUTURES_ORDERS, 200, json!([]));
    m.json(
        "POST",
        "/exchange/v1/derivatives/futures/trades",
        200,
        json!([{"order_id": "a", "pair": "B-BTC_USDT", "side": "sell", "price": 50000.0,
                "quantity": 1.0, "timestamp": NOW_MS}]),
    );
    m.json("POST", "/exchange/v1/orders/trade_history", 200, json!([]));
    let s = serve(&m).await;
    let trades = broker(&s).get_trade_book(&auth()).await.unwrap();
    assert_eq!(trades.len(), 1);
    assert_eq!(trades[0].symbol, "BTCUSDFUT");
}

/// While CoinDCX limits its price host the positions still show, without
/// a last price.
#[tokio::test]
async fn positions_show_while_the_price_host_is_limited() {
    let m = futures_account(2.0, json!({}));
    m.json("POST", BALANCES, 200, json!([]));
    m.on("GET", "/market_data/v3/current_prices/futures/rt", 429, "");
    let s = serve(&m).await;
    let cooldowns = [
        Duration::from_millis(1),
        Duration::from_secs(20),
        Duration::from_secs(60),
    ];
    let b = broker_with(&s, cooldowns);
    for _ in 0..2 {
        let rows = b.get_positions(&auth()).await.unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!((rows[0].quantity, rows[0].ltp), (2, 0.0));
    }
}

/// The order markets, kept in memory in place of the app's database.
#[derive(Default)]
struct Kept(Mutex<Vec<OrderMarket>>);

impl OrderMarketStore for Kept {
    fn load(&self) -> Result<Vec<OrderMarket>, AppError> {
        Ok(self.0.lock().clone())
    }
    fn save(&self, market: &OrderMarket) -> Result<(), AppError> {
        self.0.lock().push(market.clone());
        Ok(())
    }
    fn forget(&self, market: &str, used_at_ms: i64) -> Result<(), AppError> {
        self.0
            .lock()
            .retain(|m| m.market != market || m.used_at_ms > used_at_ms);
        Ok(())
    }
}

const ACTIVE: &str = "/exchange/v1/orders/active_orders";
const CANCEL_MARKET: &str = "/exchange/v1/orders/cancel_all";
const BALANCES: &str = "/exchange/v1/users/balances";

/// No futures orders and no spot trades today.
fn quiet_account() -> Mock {
    let m = Mock::default();
    m.json(
        "POST",
        "/exchange/v1/derivatives/futures/orders",
        200,
        json!([]),
    );
    m.json("POST", "/exchange/v1/orders/trade_history", 200, json!([]));
    m
}

fn resting_buy(id: &str) -> Value {
    json!({"orders": [{
        "id": id, "market": "BTCINR", "side": "buy", "status": "open",
        "order_type": "limit_order", "total_quantity": 1, "remaining_quantity": 1,
        "price_per_unit": 1, "created_at": NOW_MS,
    }]})
}

/// A resting spot buy locks only INR, which names no market. The market of
/// an order whose answer was lost is remembered, also by the next start.
#[tokio::test]
async fn an_unanswered_spot_buy_is_in_the_book_after_a_restart() {
    let store = Arc::new(Kept::default());
    let m = quiet_account();
    m.on("POST", CREATE, 504, "");
    m.json(
        "POST",
        BALANCES,
        200,
        json!([{"currency": "INR", "balance": "10", "locked_balance": "1"}]),
    );
    m.json("POST", ACTIVE, 200, resting_buy("815052513"));
    let s = serve(&m).await;
    let before = broker(&s);
    before.keep_order_markets(store.clone());
    let (auth, o, q) = (auth(), order("BTCINR", "LIMIT", 1.0), qty("1"));
    let sent = outcome::placing(before.place_order_exact(&auth, &o, &q)).await;
    assert!(outcome::classify(&sent).is_uncertain());
    drop(before);

    let after = broker(&s);
    after.keep_order_markets(store);
    let book = after.get_order_book(&auth).await.unwrap();
    assert_eq!(m.calls(ACTIVE)[0].json()["market"], "BTCINR");
    assert_eq!(book.len(), 1);
    assert_eq!(
        (book[0].order_id.as_str(), book[0].status.as_str()),
        ("815052513", "open")
    );
}

/// INR still locked after cancelling is a buy placed elsewhere, in a
/// market this app cannot know: never "everything cancelled".
#[tokio::test]
async fn cancel_all_says_so_when_locked_money_shows_an_order_it_cannot_list() {
    let m = quiet_account();
    m.json(
        "POST",
        BALANCES,
        200,
        json!([
            {"currency": "INR", "balance": "10", "locked_balance": "500"},
            {"currency": "USDT", "balance": "1", "locked_balance": "0"},
        ]),
    );
    let s = serve(&m).await;
    let r = broker(&s).cancel_all_orders(&auth()).await.unwrap();
    assert!(r.cancelled.is_empty());
    assert_eq!(r.failed.len(), 1, "{:?}", r.failed);
    assert!(
        r.failed[0].contains("holding INR") && r.failed[0].contains("CoinDCX app"),
        "{:?}",
        r.failed
    );
}

/// The money of the orders it did cancel is released a moment later.
#[tokio::test]
async fn cancel_all_succeeds_once_the_locked_money_is_released() {
    let m = quiet_account();
    let balances =
        |locked: &str| json!([{"currency": "INR", "balance": "10", "locked_balance": locked}]);
    m.json("POST", CREATE, 200, json!({"orders": [{"id": "5"}]}));
    m.json("POST", BALANCES, 200, balances("1"));
    m.json("POST", BALANCES, 200, balances("1"));
    m.json("POST", BALANCES, 200, balances("0"));
    m.json("POST", ACTIVE, 200, resting_buy("5"));
    m.json(
        "POST",
        CANCEL_MARKET,
        200,
        json!({"message": "success", "status": 200, "code": 200}),
    );
    let s = serve(&m).await;
    let b = broker(&s);
    b.place_order_exact(&auth(), &order("BTCINR", "LIMIT", 1.0), &qty("1"))
        .await
        .unwrap();
    let r = b.cancel_all_orders(&auth()).await.unwrap();
    assert_eq!(r.cancelled, ["5"]);
    assert!(r.failed.is_empty(), "{:?}", r.failed);
}

/// The halves are apart: futures that cannot be read do not leave the spot
/// orders working.
#[tokio::test]
async fn cancel_all_still_cancels_spot_when_futures_cannot_be_read() {
    let m = Mock::default();
    m.json(
        "POST",
        "/exchange/v1/derivatives/futures/orders",
        500,
        json!({"message": "down"}),
    );
    m.json("POST", "/exchange/v1/orders/trade_history", 200, json!([]));
    m.json(
        "POST",
        BALANCES,
        200,
        json!([{"currency": "BTC", "balance": "0", "locked_balance": "0"}]),
    );
    m.json("POST", CREATE, 200, json!({"orders": [{"id": "5"}]}));
    m.json("POST", ACTIVE, 200, resting_buy("5"));
    m.json("POST", CANCEL_MARKET, 200, json!({"message": "success"}));
    let s = serve(&m).await;
    let b = broker(&s);
    b.place_order_exact(&auth(), &order("BTCINR", "LIMIT", 1.0), &qty("1"))
        .await
        .unwrap();
    let r = b.cancel_all_orders(&auth()).await.unwrap();
    assert_eq!(r.cancelled, ["5"]);
    assert_eq!(r.failed, ["futures orders (read failed)"]);
}

#[tokio::test]
async fn a_position_read_failure_is_an_error_not_flat() {
    let m = Mock::default();
    m.json(
        "POST",
        "/exchange/v1/derivatives/futures/positions",
        500,
        json!({"message": "down"}),
    );
    let s = serve(&m).await;
    let b = broker(&s);
    assert!(b.get_positions_exact(&auth()).await.is_err());
    assert!(b
        .get_open_position_exact(&auth(), "BTCUSDFUT", Exchange::Crypto, Product::Nrml)
        .await
        .is_err());
}

/// A coin is one holding whichever market an order names, what resting
/// sells hold included; the currencies left out of the position book
/// (USDT) have a size too.
#[tokio::test]
async fn a_spot_target_is_judged_on_the_whole_coin() {
    let m = Mock::default();
    m.json(
        "POST",
        BALANCES,
        200,
        json!([
            {"currency": "BTC", "balance": "0.3", "locked_balance": "0.2"},
            {"currency": "USDT", "balance": "25.5", "locked_balance": "0"},
        ]),
    );
    let s = serve(&m).await;
    let b = broker(&s);
    let auth = auth();
    let size = |symbol: &'static str| {
        b.get_open_position_exact(&auth, symbol, Exchange::Crypto, Product::Cnc)
    };
    assert_eq!(size("BTCINR").await.unwrap().to_string(), "0.5");
    assert_eq!(size("BTCUSDT").await.unwrap().to_string(), "0.5");
    assert_eq!(size("USDTINR").await.unwrap().to_string(), "25.5");
    // One coin, one lock: two targets on it are decided one after the other.
    let key = |symbol: &str, p: Product| b.position_key(symbol, Exchange::Crypto, p);
    assert_eq!(key("BTCINR", Product::Cnc), key("BTCUSDT", Product::Nrml));
    assert_ne!(key("BTCINR", Product::Cnc), key("BTCUSDFUT", Product::Nrml));
}

/// A size CoinDCX sent in a form that cannot be read is not flat.
#[tokio::test]
async fn an_unreadable_size_is_an_error_not_flat() {
    let m = Mock::default();
    m.json(
        "POST",
        BALANCES,
        200,
        json!([{"currency": "BTC", "balance": null}]),
    );
    m.json(
        "POST",
        "/exchange/v1/derivatives/futures/positions",
        200,
        json!([{"id": "p1", "pair": "B-BTC_USDT", "active_pos": "-"}]),
    );
    let s = serve(&m).await;
    let b = broker(&s);
    for symbol in ["BTCINR", "BTCUSDFUT"] {
        let size = b
            .get_open_position_exact(&auth(), symbol, Exchange::Crypto, Product::Nrml)
            .await;
        assert!(size.is_err(), "{symbol}: {size:?}");
    }
}

// ---------------------------------------------------------------------------
// Option market data
// ---------------------------------------------------------------------------

fn ticker() -> Value {
    json!({"status": "success", "data": [{
        "symbol": OPTION, "lastPrice": "720", "highPrice24h": "920", "lowPrice24h": "695",
        "bidPrice": "725", "askPrice": "730", "volume24h": "5.27", "openInterest": "2.63",
        "change24h": "0.0714285",
    }]})
}

#[tokio::test]
async fn an_option_quote_comes_from_the_ticker() {
    let m = Mock::default();
    m.json("GET", "/api/v1/options/ticker", 200, ticker());
    let s = serve(&m).await;
    let b = broker(&s);
    let (q, sizes) = sizes::quote(&b, &auth(), &key("BTC17DEC2644250CE"))
        .await
        .unwrap();
    assert_eq!(
        (q.ltp, q.high, q.low, q.bid, q.ask),
        (720.0, 920.0, 695.0, 725.0, 730.0)
    );
    // The shared quote holds whole units, the exact coins are beside it.
    assert_eq!((q.volume, q.oi), (5, 2));
    assert_eq!((sizes.volume, sizes.oi), (Some(5.27), Some(2.63)));
    assert!((q.close - 720.0 / 1.0714285).abs() < 1e-6);
    let call = &m.calls("/api/v1/options/ticker")[0];
    assert_eq!(call.query, format!("symbol={OPTION}"));
}

#[tokio::test]
async fn option_multiquotes_keep_one_failure_from_sinking_the_rest() {
    let m = Mock::default();
    m.json("GET", "/api/v1/options/ticker", 200, ticker());
    let s = serve(&m).await;
    let out = broker(&s)
        .get_multiquotes(&auth(), &[key("BTC17DEC2644250CE"), key("NOPE")])
        .await
        .unwrap();
    assert_eq!(out[0].data.as_ref().unwrap().ltp, 720.0);
    assert!(
        out[1].error.as_deref().unwrap_or("").contains("not found"),
        "{:?}",
        out[1]
    );
}

#[tokio::test]
async fn an_option_quote_failure_is_an_error_not_zeros() {
    let m = Mock::default();
    m.json(
        "GET",
        "/api/v1/options/ticker",
        400,
        json!({"status": "error", "error": {"details": "instrument not found"}}),
    );
    let s = serve(&m).await;
    let e = broker(&s)
        .get_quote(&auth(), &key("BTC17DEC2644250CE"))
        .await
        .unwrap_err();
    assert!(e.client_message().contains("instrument not found"), "{e:?}");
}

#[tokio::test]
async fn option_depth_reads_the_book() {
    let m = Mock::default();
    m.json("GET", "/api/v1/options/ticker", 200, ticker());
    m.json(
        "GET",
        &format!("/api/v1/options/orderbook/{OPTION}"),
        200,
        json!({"status": "success", "data": {"bids": {"725": "1.08", "720": "2"}, "asks": {"730": "0.33"}}}),
    );
    let s = serve(&m).await;
    let b = broker(&s);
    let (d, sizes, book) = sizes::depth(&b, &auth(), &key("BTC17DEC2644250CE"))
        .await
        .unwrap();
    assert_eq!((d.bids[0].price, d.bids[0].quantity), (725.0, 1));
    assert_eq!(d.asks[0].price, 730.0);
    assert_eq!(d.ltp, 720.0);
    assert_eq!(
        (&book.buy[..], &book.sell[..]),
        (&[1.08, 2.0][..], &[0.33][..])
    );
    assert_eq!((book.total_buy, book.total_sell), (Some(3.08), Some(0.33)));
    assert_eq!((sizes.volume, sizes.oi), (Some(5.27), Some(2.63)));
}

/// The app with CoinDCX signed in on `s`'s fake.
fn app(s: &Server) -> (Arc<AppState>, tempfile::TempDir) {
    let dir = tempfile::tempdir().unwrap();
    let symbols = SymbolResolver::new();
    let rest = Rest::new(reqwest::Client::new(), s.url.clone(), s.url.clone())
        .with_clock(clock)
        .with_pacing(Pacing::unpaced([Duration::from_millis(1); 3]));
    let coindcx = CoinDcxBroker::from_rest(rest, symbols.clone(), Endpoints::default());
    let now = chrono::DateTime::from_timestamp_millis(NOW_MS).unwrap();
    let ctx = AppState::open(
        dir.path(),
        OpenOptions {
            keystore: Arc::new(MemoryKeyStore::new()),
            clock: ManualClock::new(now),
            brokers: Arc::new(BrokerRegistry::with_symbols(
                symbols.clone(),
                vec![Arc::new(coindcx) as Arc<dyn Broker>],
            )),
        },
    )
    .unwrap();
    load_contracts(&symbols);
    AuthService::setup(&ctx, "trader", "trader@example.com", "Secret@123").unwrap();
    let session = BrokerSession {
        broker_id: "coindcx".into(),
        auth_token: format!("{}:{}", KEY, SECRET).into(),
        feed_token: None,
        user_id: "<USER_ID>".into(),
        user_name: None,
        authenticated_at: ctx.now(),
    };
    BrokerAuthService::persist(&ctx, &session).unwrap();
    (ctx, dir)
}

/// CoinDCX's spot orders are read market by market and by their numbers, and
/// its spot trades 500 at most. Where an answer has no list, or there may be
/// more trades than one read shows, the books do not say that an order was
/// not placed.
#[tokio::test]
async fn spot_books_that_leave_something_out_do_not_say_not_placed() {
    let trade = json!({"id": 1, "order_id": 1, "symbol": "BTCUSDT", "side": "buy",
        "quantity": 1, "price": 1, "timestamp": NOW_MS});
    let done = json!({"orders": [{"id": 1, "market": "BTCUSDT", "side": "buy",
        "status": "filled", "order_type": "limit_order", "total_quantity": 1,
        "remaining_quantity": 0, "price_per_unit": 1, "created_at": NOW_MS}]});
    let none = json!({"orders": []});
    let no_list = json!({});
    let cases = [
        ("whole", 1, &none, &done, true),
        ("no list of open orders", 1, &no_list, &done, false),
        ("no list of the orders asked for", 1, &none, &no_list, false),
        ("as many trades as one read shows", 500, &none, &done, false),
    ];
    for (case, trades, active, by_ids, whole) in cases {
        let m = Mock::default();
        m.json("POST", FUTURES_ORDERS, 200, json!([]));
        m.json("POST", BALANCES, 200, json!([]));
        let trades = Value::Array(vec![trade.clone(); trades]);
        m.json("POST", "/exchange/v1/orders/trade_history", 200, trades);
        m.json("POST", ACTIVE, 200, active.clone());
        let status = "/exchange/v1/orders/status_multiple";
        m.json("POST", status, 200, by_ids.clone());
        let s = serve(&m).await;
        let (ctx, _dir) = app(&s);
        let marked = marks_a_lost_buy(&ctx, "BTCINR").await;
        if whole {
            assert_eq!(marked, Ok(()), "{case}");
        } else {
            let why = marked.expect_err(case);
            assert!(why.contains("could not read the broker's"), "{case}: {why}");
        }
        ctx.shutdown().await;
    }
}

/// A size below one coin was 0 in every answer (0.33 BTC on the ask, 0.4 BTC
/// of open interest) and a bar of three 0.5 BTC candles had no volume.
/// Every size is the exact one, as a double, as the web sends it.
#[tokio::test]
async fn sizes_below_one_coin_reach_the_api() {
    let m = Mock::default();
    let mut t = ticker();
    t["data"][0]["openInterest"] = json!("0.4");
    m.json("GET", "/api/v1/options/ticker", 200, t);
    m.json(
        "GET",
        &format!("/api/v1/options/orderbook/{OPTION}"),
        200,
        json!({"status": "success", "data": {"bids": {"725": "1.08", "720": "2"}, "asks": {"730": "0.33"}}}),
    );
    m.json(
        "GET",
        "/market_data/v3/current_prices/futures/rt",
        200,
        json!({"prices": {"B-BTC_USDT": {"ls": 44_000.0, "h": 45_000.0, "l": 43_000.0, "pc": 1.0}}}),
    );
    m.json(
        "GET",
        "/market_data/v3/orderbook/B-BTC_USDT-futures/10",
        200,
        json!({"bids": {"43990": "1"}, "asks": {"44010": "1"}}),
    );
    let start = T0 / 1000;
    m.json(
        "GET",
        "/market_data/candlesticks",
        200,
        json!({"s": "ok", "data": [candle(T0, 1.0, 1.0, 1.0, 1.0)]}),
    );
    let mut minute: Vec<Value> = (0..3)
        .map(|i| candle(T0 + i * 60_000, 1.0, 1.0, 1.0, 1.0))
        .collect();
    minute.iter_mut().for_each(|c| c["volume"] = json!(0.5));
    m.json("GET", "/market_data/candles", 200, Value::Array(minute));
    let s = serve(&m).await;
    let (ctx, _dir) = app(&s);

    let q = market::quotes(&ctx, "BTC17DEC2644250CE", "CRYPTO")
        .await
        .body;
    assert_eq!(
        (&q["data"]["volume"], &q["data"]["oi"]),
        (&json!(5.27), &json!(0.4)),
        "{q}"
    );
    let many = [("BTC17DEC2644250CE".to_string(), "CRYPTO".to_string())];
    let many = market::multiquotes(&ctx, &many).await.body;
    assert_eq!(many["results"][0]["data"]["oi"], json!(0.4), "{many}");
    let d = &market::depth(&ctx, "BTC17DEC2644250CE", "CRYPTO")
        .await
        .body["data"];
    assert_eq!(d["asks"][0], json!({"price": 730, "quantity": 0.33}), "{d}");
    assert_eq!(
        d["asks"][1],
        json!({"price": 0, "quantity": 0}),
        "padded, {d}"
    );
    assert_eq!(
        (&d["totalbuyqty"], &d["oi"]),
        (&json!(3.08), &json!(0.4)),
        "{d}"
    );
    let day = NaiveDate::from_ymd_opt(2026, 12, 16).unwrap();
    let h = market::history(&ctx, "BTCINR", "CRYPTO", "5m", day, day, "api")
        .await
        .body;
    assert_eq!(h["data"][0]["volume"], json!(1.5), "{h}");
    assert_eq!(h["data"][0]["timestamp"], json!(start));

    let chain = option_chain(&ctx, "BTC", "CRYPTO", "17DEC26", None, false, None)
        .await
        .body;
    assert_eq!(chain["chain"][0]["ce"]["oi"], json!(0.4), "{chain}");
    ctx.shutdown().await;
}

// ---------------------------------------------------------------------------
// Candles
// ---------------------------------------------------------------------------

fn history(symbol: &str, interval: &str, start: &str, end: &str) -> HistoryRequest {
    HistoryRequest {
        key: key(symbol),
        interval: interval.into(),
        start: NaiveDate::parse_from_str(start, "%Y-%m-%d").unwrap(),
        end: NaiveDate::parse_from_str(end, "%Y-%m-%d").unwrap(),
    }
}

#[tokio::test]
async fn a_futures_range_without_candles_is_empty_and_an_error_still_fails() {
    let m = Mock::default();
    m.json(
        "GET",
        "/market_data/candlesticks",
        200,
        json!({"s": "no_data", "data": []}),
    );
    let s = serve(&m).await;
    let b = broker(&s);
    let req = history("BTCUSDFUT", "D", "1996-12-16", "2015-12-16");
    assert!(b.get_history(&auth(), &req).await.unwrap().is_empty());

    let m = Mock::default();
    m.json(
        "GET",
        "/market_data/candlesticks",
        200,
        json!({"s": "error", "errmsg": "x"}),
    );
    let s = serve(&m).await;
    let req = history("BTCUSDFUT", "D", "2026-12-01", "2026-12-16");
    assert!(broker(&s).get_history(&auth(), &req).await.is_err());
}

/// 06:00 UTC on 16 Dec 2026, inside the IST day asked for.
const T0: i64 = 1_797_400_800_000;

fn candle(ms: i64, o: f64, h: f64, l: f64, c: f64) -> Value {
    json!({"time": ms, "open": o, "high": h, "low": l, "close": c})
}

#[tokio::test]
async fn option_history_reads_the_mark_price_candles() {
    let m = Mock::default();
    m.json(
        "GET",
        "/api/v1/options/candlesticks/mark-price",
        200,
        json!({"status": "success", "data": {"candles": [
            candle(T0 + 3_600_000, 1720.2, 2049.92, 1586.31, 1961.02),
            candle(T0, 2346.2, 2379.13, 1544.65, 1720.2),
        ]}}),
    );
    m.json(
        "GET",
        "/api/v1/options/candlesticks/mark-price",
        200,
        json!({"status": "success", "data": {"candles": []}}),
    );
    let s = serve(&m).await;
    let rows = broker(&s)
        .get_history(
            &auth(),
            &history("BTC17DEC2644250CE", "1h", "2026-12-16", "2026-12-16"),
        )
        .await
        .unwrap();
    let ts: Vec<i64> = rows.iter().map(|c| c.timestamp).collect();
    assert_eq!(ts, [T0 / 1000, T0 / 1000 + 3600]);
    assert_eq!((rows[0].open, rows[0].volume), (2346.2, 0));
    let call = &m.calls("/api/v1/options/candlesticks/mark-price")[0];
    assert!(
        call.query.contains(&format!("symbol={OPTION}")),
        "{}",
        call.query
    );
    assert!(call.query.contains("resolution=60m"), "{}", call.query);
}

#[tokio::test]
async fn option_history_builds_other_intervals_from_five_minutes() {
    let m = Mock::default();
    let candles: Vec<Value> = (0..6)
        .map(|i| {
            candle(
                T0 + i * 300_000,
                10.0 + i as f64,
                20.0 + i as f64,
                5.0,
                11.0 + i as f64,
            )
        })
        .collect();
    m.json(
        "GET",
        "/api/v1/options/candlesticks/mark-price",
        200,
        json!({"status": "success", "data": {"candles": candles}}),
    );
    m.json(
        "GET",
        "/api/v1/options/candlesticks/mark-price",
        200,
        json!({"status": "success", "data": {"candles": []}}),
    );
    let s = serve(&m).await;
    let rows = broker(&s)
        .get_history(
            &auth(),
            &history("BTC17DEC2644250CE", "15m", "2026-12-16", "2026-12-16"),
        )
        .await
        .unwrap();
    assert!(m.calls("/api/v1/options/candlesticks/mark-price")[0]
        .query
        .contains("resolution=5m"));
    assert_eq!(rows.len(), 2);
    assert_eq!((rows[0].open, rows[0].close), (10.0, 13.0));
}

#[tokio::test]
async fn option_history_with_no_candles_is_empty_and_a_refusal_fails() {
    let m = Mock::default();
    m.json(
        "GET",
        "/api/v1/options/candlesticks/mark-price",
        200,
        json!({"status": "success", "data": {"candles": null}}),
    );
    let s = serve(&m).await;
    let req = history("BTC17DEC2644250CE", "1h", "2026-12-16", "2026-12-16");
    assert!(broker(&s)
        .get_history(&auth(), &req)
        .await
        .unwrap()
        .is_empty());

    let m = Mock::default();
    m.json(
        "GET",
        "/api/v1/options/candlesticks/mark-price",
        400,
        json!({"status": "error", "error": {"message": "invalid query parameters"}, "data": null}),
    );
    let s = serve(&m).await;
    let e = broker(&s).get_history(&auth(), &req).await.unwrap_err();
    assert!(
        e.client_message().contains("Option candles failed"),
        "{e:?}"
    );
}

// ---------------------------------------------------------------------------
// Funds
// ---------------------------------------------------------------------------

#[tokio::test]
async fn funds_add_spot_inr_and_usdt_and_the_futures_wallet_in_inr() {
    let m = Mock::default();
    m.json(
        "GET",
        "/exchange/v1/derivatives/futures/wallets",
        200,
        json!([{"currency_short_name": "USDT", "balance": "100", "locked_balance": "10",
                "cross_order_margin": "0", "cross_user_margin": "5"}]),
    );
    m.json(
        "POST",
        "/exchange/v1/derivatives/futures/positions",
        200,
        json!([]),
    );
    m.json(
        "POST",
        "/exchange/v1/users/balances",
        200,
        json!([
            {"currency": "USDT", "balance": "42.5", "locked_balance": "7"},
            {"currency": "INR", "balance": "396.8", "locked_balance": "20"},
            {"currency": "BTC", "balance": "1"},
        ]),
    );
    m.json(
        "GET",
        "/exchange/ticker",
        200,
        json!([{"market": "USDTINR", "last_price": "100"}]),
    );
    let s = serve(&m).await;
    let f = broker(&s).get_funds(&auth()).await.unwrap();
    assert_eq!(f.available_cash, 14646.8); // (100 + 42.5) * 100 + 396.8
    assert_eq!(f.utilised_debits, 2220.0); // (10 + 5 + 7) * 100 + 20
    assert!(m.calls("/exchange/v1/derivatives/futures/wallets")[0].signed_ok());
}

#[tokio::test]
async fn funds_fail_when_the_wallet_or_spot_read_fails() {
    for (status, body) in [
        (500, Value::Null),
        (200, json!({"message": "x"})),
        (401, json!([])),
    ] {
        let m = Mock::default();
        m.json(
            "GET",
            "/exchange/v1/derivatives/futures/wallets",
            status,
            body,
        );
        m.json("POST", "/exchange/v1/users/balances", 200, json!([]));
        let s = serve(&m).await;
        assert!(broker(&s).get_funds(&auth()).await.is_err());
    }
    let m = Mock::default();
    m.json(
        "GET",
        "/exchange/v1/derivatives/futures/wallets",
        200,
        json!([]),
    );
    m.json(
        "POST",
        "/exchange/v1/users/balances",
        500,
        json!({"message": "spot read refused"}),
    );
    let s = serve(&m).await;
    assert!(broker(&s).get_funds(&auth()).await.is_err());
}

// ---------------------------------------------------------------------------
// Throttling
// ---------------------------------------------------------------------------

#[tokio::test]
async fn one_429_is_retried_after_the_cool_down_and_then_succeeds() {
    let m = Mock::default();
    m.on("GET", "/api/v1/options/ticker", 429, "");
    m.json("GET", "/api/v1/options/ticker", 200, ticker());
    let s = serve(&m).await;
    let q = broker(&s)
        .get_quote(&auth(), &key("BTC17DEC2644250CE"))
        .await
        .unwrap();
    assert_eq!(q.ltp, 720.0);
    assert_eq!(m.all().len(), 2);
}

#[tokio::test]
async fn repeated_429s_stop_instead_of_feeding_the_block() {
    let m = Mock::default();
    m.on("GET", "/api/v1/options/ticker", 429, "");
    let s = serve(&m).await;
    // The second cool-down is too long to wait, as CoinDCX's real 20 s.
    let b = broker_with(
        &s,
        [
            Duration::from_millis(1),
            Duration::from_secs(20),
            Duration::from_secs(60),
        ],
    );
    let e = b
        .get_quote(&auth(), &key("BTC17DEC2644250CE"))
        .await
        .unwrap_err();
    assert!(matches!(e, AppError::Busy(_)), "{e:?}");
    assert!(e.client_message().contains("limiting requests"));
    assert_eq!(m.all().len(), 2);
    // While the host cools down, a call is refused without being sent.
    assert!(b
        .get_quote(&auth(), &key("BTC17DEC2644250CE"))
        .await
        .is_err());
    assert_eq!(m.all().len(), 2);
}

#[tokio::test]
async fn a_cloudflare_page_is_a_limit_and_reads_as_a_sentence() {
    let m = Mock::default();
    m.on(
        "GET",
        "/api/v1/options/ticker",
        403,
        "<!doctype html><html>Error 1015 You are being rate limited</html>",
    );
    let s = serve(&m).await;
    let b = broker_with(
        &s,
        [
            Duration::from_millis(1),
            Duration::from_secs(20),
            Duration::from_secs(60),
        ],
    );
    let e = b
        .get_quote(&auth(), &key("BTC17DEC2644250CE"))
        .await
        .unwrap_err();
    assert!(e.client_message().contains("limiting requests") && !e.client_message().contains('<'));
    assert_eq!(m.all().len(), 2);
}

// ---------------------------------------------------------------------------
// Master contract
// ---------------------------------------------------------------------------

#[tokio::test]
async fn the_master_joins_spot_futures_and_options() {
    let m = Mock::default();
    m.json(
        "GET",
        "/exchange/v1/markets_details",
        200,
        json!([spot_market("BTCINR", "I-BTC_INR", "BTC")]),
    );
    m.json(
        "GET",
        "/exchange/v1/derivatives/futures/data/active_instruments",
        200,
        json!(["B-BTC_USDT"]),
    );
    m.json(
        "GET",
        "/exchange/v1/derivatives/futures/data/instrument",
        200,
        json!({"instrument": futures_instrument("B-BTC_USDT")}),
    );
    m.json(
        "GET",
        "/api/v1/options/instruments",
        200,
        json!({"status": "success", "data": [option_instrument()]}),
    );
    let s = serve(&m).await;
    let master = broker(&s).download_master(&auth()).await.unwrap();
    let mut symbols: Vec<&str> = master.rows.iter().map(|r| r.symbol.as_str()).collect();
    symbols.sort_unstable();
    assert_eq!(symbols, ["BTC17DEC2644250CE", "BTCINR", "BTCUSDFUT"]);
    assert_eq!(master.lot_sizes.get("S:I-BTC_INR"), Some(&1e-05));
}
