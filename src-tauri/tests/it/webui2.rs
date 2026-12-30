//! Web-UI routes, batch 2: search, page order actions, Action Center and
//! Semi-Auto routing, sandbox pages, analyzer log, P&L tracker, chart test,
//! watchlists, the alert log and the dashboard funds. Driven in-process
//! against the full router with the mock broker connected.
//!
//! Self-contained (no shared support module) so it can be folded into the
//! consolidated integration crate unchanged.

use axum::body::Body;
use axum::extract::ConnectInfo;
use axum::http::{header, HeaderMap, Method, Request, StatusCode};
use chrono::{DateTime, TimeZone, Utc};
use chrono_tz::Asia::Kolkata;
use http_body_util::BodyExt;
use openalgo_desktop_lib::brokers::common::symbols::{SymToken, SymbolResolver};
use openalgo_desktop_lib::brokers::mock::{MockBroker, MockCall};
use openalgo_desktop_lib::brokers::types::{
    Candle, ExactRow, Order, Position, Quote, Trade, Traded,
};
use openalgo_desktop_lib::brokers::{Broker, BrokerRegistry};
use openalgo_desktop_lib::clock::ManualClock;
use openalgo_desktop_lib::db::sqlite::action_center;
use openalgo_desktop_lib::events::subscribers::socketio::translate;
use openalgo_desktop_lib::events::{Event, Lane, Subscriber, Topic};
use openalgo_desktop_lib::security::keystore::MemoryKeyStore;
use openalgo_desktop_lib::services::action_center_service;
use openalgo_desktop_lib::services::apikey_service::ApiKeyService;
use openalgo_desktop_lib::services::auth_service::AuthService;
use openalgo_desktop_lib::services::broker_auth_service::BrokerAuthService;
use openalgo_desktop_lib::state::{AppState, BrokerSession, OpenOptions};
use parking_lot::Mutex;
use serde_json::{json, Value};
use std::collections::BTreeSet;
use std::net::SocketAddr;
use std::sync::Arc;
use tower::ServiceExt;

const USER: &str = "trader";

fn now() -> DateTime<Utc> {
    Kolkata
        .with_ymd_and_hms(2026, 10, 5, 10, 0, 0)
        .single()
        .unwrap()
        .with_timezone(&Utc)
}

fn sym(symbol: &str, exchange: &str, name: &str, expiry: &str, strike: f64, it: &str) -> SymToken {
    SymToken {
        symbol: symbol.into(),
        brsymbol: symbol.into(),
        name: name.into(),
        exchange: exchange.into(),
        brexchange: exchange.into(),
        token: format!("{}:{}", exchange, symbol),
        expiry: expiry.into(),
        strike,
        lot_size: if exchange == "NFO" { 65 } else { 1 },
        instrument_type: it.into(),
        tick_size: 0.05,
    }
}

fn master() -> Vec<SymToken> {
    vec![
        sym("SBIN", "NSE", "STATE BANK OF INDIA", "", 0.0, "EQ"),
        sym("INFY", "NSE", "INFOSYS", "", 0.0, "EQ"),
        sym("SBIN", "BSE", "STATE BANK OF INDIA", "", 0.0, "EQ"),
        sym("NIFTY", "NSE_INDEX", "NIFTY 50", "", 0.0, "EQ"),
        sym("NIFTY27OCT26FUT", "NFO", "NIFTY", "27-OCT-26", 0.0, "FUT"),
        sym(
            "NIFTY27OCT2622000CE",
            "NFO",
            "NIFTY",
            "27-OCT-26",
            22000.0,
            "CE",
        ),
        sym(
            "NIFTY27OCT2622000PE",
            "NFO",
            "NIFTY",
            "27-OCT-26",
            22000.0,
            "PE",
        ),
        sym(
            "NIFTY03NOV2622000CE",
            "NFO",
            "NIFTY",
            "03-NOV-26",
            22000.0,
            "CE",
        ),
        sym(
            "NIFTY29SEP2622000CE",
            "NFO",
            "NIFTY",
            "29-SEP-26",
            22000.0,
            "CE",
        ),
        sym(
            "CRUDEOIL19NOV26FUT",
            "MCX",
            "CRUDEOIL",
            "19-NOV-26",
            0.0,
            "FUT",
        ),
        sym(
            "011NSETEST27OCT26100CE",
            "NFO",
            "011NSETEST",
            "27-OCT-26",
            100.0,
            "CE",
        ),
    ]
}

#[derive(Default)]
struct Recorder {
    events: Mutex<Vec<Arc<Event>>>,
}

#[async_trait::async_trait]
impl Subscriber for Recorder {
    fn name(&self) -> &'static str {
        "webui2-recorder"
    }
    fn topics(&self) -> Vec<Topic> {
        vec![
            Topic::OrderPlaced,
            Topic::OrderFailed,
            Topic::OrderModified,
            Topic::OrderModifyFailed,
            Topic::OrderCancelled,
            Topic::OrderCancelFailed,
            Topic::AllOrdersCancelled,
            Topic::PositionClosed,
            Topic::GttCancelled,
            Topic::PendingOrderCreated,
            Topic::PendingOrderUpdated,
        ]
    }
    async fn handle(&self, event: Arc<Event>) {
        self.events.lock().push(event);
    }
}

impl Recorder {
    async fn wait(&self, topic: &str, n: usize) -> Vec<Arc<Event>> {
        for _ in 0..400 {
            let got: Vec<Arc<Event>> = self
                .events
                .lock()
                .iter()
                .filter(|e| e.topic().as_str() == topic)
                .cloned()
                .collect();
            if got.len() >= n {
                return got;
            }
            tokio::time::sleep(std::time::Duration::from_millis(5)).await;
        }
        self.events
            .lock()
            .iter()
            .filter(|e| e.topic().as_str() == topic)
            .cloned()
            .collect()
    }

    fn count(&self, topic: &str) -> usize {
        self.events
            .lock()
            .iter()
            .filter(|e| e.topic().as_str() == topic)
            .count()
    }
}

struct H {
    ctx: Arc<AppState>,
    mock: Arc<MockBroker>,
    key: String,
    cookie: String,
    csrf: String,
    rec: Arc<Recorder>,
    _dir: tempfile::TempDir,
}

impl H {
    /// Signed in, API key made, mock broker connected unless `broker` is false.
    async fn new(broker: bool) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let symbols = SymbolResolver::new();
        let mock = Arc::new(MockBroker::with_symbols("zerodha", symbols.clone()));
        let ctx = AppState::open(
            dir.path(),
            OpenOptions {
                keystore: Arc::new(MemoryKeyStore::new()),
                clock: ManualClock::new(now()),
                brokers: Arc::new(BrokerRegistry::with_symbols(
                    symbols,
                    vec![mock.clone() as Arc<dyn Broker>],
                )),
            },
        )
        .unwrap();
        let rows = master();
        for r in &rows {
            mock.set_quote(Quote {
                symbol: r.symbol.clone(),
                exchange: r.exchange.clone(),
                ltp: 100.0,
                close: 100.0,
                ..Default::default()
            });
        }
        ctx.load_symbol_cache(rows);
        AuthService::setup(&ctx, USER, "trader@example.com", "Secret@123").unwrap();
        let key = ApiKeyService::current(&ctx)
            .unwrap()
            .unwrap()
            .expose()
            .to_string();
        if broker {
            BrokerAuthService::persist(
                &ctx,
                &BrokerSession {
                    broker_id: "zerodha".into(),
                    auth_token: "mock-access-token".into(),
                    feed_token: None,
                    user_id: "AB1234".into(),
                    user_name: None,
                    authenticated_at: ctx.now(),
                },
            )
            .unwrap();
        }
        let s = ctx.sessions.create(ctx.now());
        ctx.sessions.update(&s.id, |x| x.user = Some(USER.into()));
        let rec = Arc::new(Recorder::default());
        ctx.bus.subscribe(rec.clone(), Lane::Critical);
        H {
            ctx,
            mock,
            key,
            cookie: format!("session={}", s.id),
            csrf: s.csrf_token,
            rec,
            _dir: dir,
        }
    }

    fn semi_auto(&self) {
        ApiKeyService::set_order_mode(&self.ctx, "semi_auto").unwrap();
    }

    fn analyze(&self, on: bool) {
        self.ctx.sqlite.set_analyze_mode(on).unwrap();
    }

    async fn raw(&self, mut req: Request<Body>) -> (StatusCode, HeaderMap, Vec<u8>) {
        req.extensions_mut()
            .insert(ConnectInfo(SocketAddr::from(([127, 0, 0, 1], 40000))));
        crate::with_host(&mut req, &self.ctx);
        let resp = openalgo_desktop_lib::server::app(self.ctx.clone())
            .oneshot(req)
            .await
            .unwrap();
        let status = resp.status();
        let headers = resp.headers().clone();
        let body = resp
            .into_body()
            .collect()
            .await
            .unwrap()
            .to_bytes()
            .to_vec();
        (status, headers, body)
    }

    fn build(
        &self,
        m: Method,
        path: &str,
        body: Option<Value>,
        cookie: Option<&str>,
        csrf: Option<&str>,
    ) -> Request<Body> {
        let mut b = Request::builder()
            .method(m)
            .uri(path)
            .header(header::ACCEPT, "application/json");
        if let Some(c) = cookie {
            b = b.header(header::COOKIE, c);
        }
        if let Some(t) = csrf {
            b = b.header("x-csrftoken", t);
        }
        let body = match body {
            Some(v) => {
                b = b.header(header::CONTENT_TYPE, "application/json");
                Body::from(v.to_string())
            }
            None => Body::empty(),
        };
        b.body(body).unwrap()
    }

    /// As the signed-in trader, with the CSRF token.
    async fn call(&self, m: Method, path: &str, body: Option<Value>) -> (StatusCode, Value) {
        let req = self.build(m, path, body, Some(&self.cookie), Some(&self.csrf));
        let (s, _, b) = self.raw(req).await;
        (s, serde_json::from_slice(&b).unwrap_or(Value::Null))
    }

    async fn get(&self, path: &str) -> (StatusCode, Value) {
        self.call(Method::GET, path, None).await
    }

    async fn post(&self, path: &str, body: Value) -> (StatusCode, Value) {
        self.call(Method::POST, path, Some(body)).await
    }

    async fn api(&self, path: &str, mut body: Value) -> (StatusCode, Value) {
        body.as_object_mut()
            .unwrap()
            .insert("apikey".into(), json!(self.key));
        let req = self.build(Method::POST, path, Some(body), None, None);
        let (s, _, b) = self.raw(req).await;
        (s, serde_json::from_slice(&b).unwrap_or(Value::Null))
    }

    fn places(&self) -> usize {
        self.mock
            .calls()
            .iter()
            .filter(|c| matches!(c, MockCall::PlaceOrder(_)))
            .count()
    }
}

fn keys(v: &Value) -> BTreeSet<String> {
    v.as_object().unwrap().keys().cloned().collect()
}

fn set(k: &[&str]) -> BTreeSet<String> {
    k.iter().map(|s| s.to_string()).collect()
}

fn position(symbol: &str, qty: i32, avg: f64, pnl: f64) -> Position {
    Position {
        symbol: symbol.into(),
        exchange: "NSE".into(),
        product: "MIS".into(),
        quantity: qty,
        average_price_basis: None,
        overnight_quantity: 0,
        average_price: avg,
        ltp: 100.0,
        pnl,
        realized_pnl: 0.0,
        unrealized_pnl: pnl,
        buy_quantity: 0,
        buy_value: 0.0,
        sell_quantity: 0,
        sell_value: 0.0,
    }
}

fn order_row(id: &str, status: &str) -> Order {
    Order {
        order_tag: None,
        reported_filled_quantity: None,
        order_id: id.into(),
        exchange_order_id: None,
        symbol: "SBIN".into(),
        exchange: "NSE".into(),
        side: "BUY".into(),
        quantity: 1,
        filled_quantity: 0,
        pending_quantity: 1,
        price: 99.0,
        trigger_price: 0.0,
        average_price: 0.0,
        order_type: "LIMIT".into(),
        product: "MIS".into(),
        status: status.into(),
        validity: "DAY".into(),
        order_timestamp: "2026-10-05 09:30:00".into(),
        exchange_timestamp: None,
        rejection_reason: None,
    }
}

const PLACE: &str = r#"{"strategy": "test", "symbol": "SBIN", "exchange": "NSE", "action": "BUY",
    "quantity": 1, "pricetype": "MARKET", "product": "MIS"}"#;

fn place_body() -> Value {
    serde_json::from_str(PLACE).unwrap()
}

// ------------------------------------------------------------------ access

const ROUTES: &[(&str, &str)] = &[
    ("GET", "/search/api/search?q=SBIN"),
    ("GET", "/search/api/expiries"),
    ("GET", "/search/api/underlyings"),
    ("POST", "/close_position"),
    ("POST", "/close_all_positions"),
    ("GET", "/positions/strategies"),
    ("GET", "/positions/running"),
    ("POST", "/positions/strategies/undecided"),
    ("POST", "/orders/strategies"),
    ("POST", "/cancel_all_orders"),
    ("POST", "/cancel_order"),
    ("GET", "/order_prices?orderid=1"),
    ("POST", "/modify_order"),
    ("POST", "/modify_gtt_order"),
    ("POST", "/cancel_gtt_order"),
    ("POST", "/action-center/approve/1"),
    ("POST", "/action-center/reject/1"),
    ("DELETE", "/action-center/delete/1"),
    ("GET", "/action-center/count"),
    ("POST", "/action-center/approve-all"),
    ("GET", "/action-center/api/data"),
    ("GET", "/sandbox/api/configs"),
    ("POST", "/sandbox/update"),
    ("POST", "/sandbox/reset"),
    ("POST", "/sandbox/reload-squareoff"),
    ("GET", "/sandbox/squareoff-status"),
    ("GET", "/sandbox/mypnl/api/data"),
    ("GET", "/sandbox/mypnl/export/daily"),
    ("GET", "/sandbox/mypnl/export/positions"),
    ("GET", "/sandbox/mypnl/export/holdings"),
    ("GET", "/sandbox/mypnl/export/trades"),
    ("GET", "/analyzer/api/data"),
    ("GET", "/analyzer/export"),
    ("POST", "/pnltracker/api/pnl"),
    ("GET", "/chart/test/api/history?symbol=SBIN&exchange=NSE"),
    ("GET", "/watchlist/api/lists"),
    ("POST", "/watchlist/api/lists"),
    ("PATCH", "/watchlist/api/lists/1"),
    ("DELETE", "/watchlist/api/lists/1"),
    ("POST", "/watchlist/api/lists/1/clear"),
    ("POST", "/watchlist/api/lists/1/items"),
    ("DELETE", "/watchlist/api/lists/1/items/2"),
    ("PUT", "/watchlist/api/lists/1/items/order"),
    ("POST", "/alerts/fired"),
    ("GET", "/alerts/log"),
    ("DELETE", "/alerts/log"),
];

#[tokio::test]
async fn every_route_needs_the_user_and_writes_need_csrf() {
    let h = H::new(true).await;
    let anon = h.ctx.sessions.create(h.ctx.now());
    let anon_cookie = format!("session={}", anon.id);
    for (m, p) in ROUTES {
        let m = Method::from_bytes(m.as_bytes()).unwrap();
        let req = h.build(
            m.clone(),
            p,
            Some(json!({})),
            Some(&anon_cookie),
            Some(&anon.csrf_token),
        );
        let (s, _, b) = h.raw(req).await;
        assert_eq!(s, StatusCode::UNAUTHORIZED, "{} {}", m, p);
        let v: Value = serde_json::from_slice(&b).unwrap();
        assert_eq!(v["message"], "Not authenticated", "{} {}", m, p);
        if m != Method::GET {
            let req = h.build(m.clone(), p, Some(json!({})), Some(&h.cookie), None);
            let (s, _, b) = h.raw(req).await;
            assert_eq!(s, StatusCode::BAD_REQUEST, "{} {}", m, p);
            let v: Value = serde_json::from_slice(&b).unwrap();
            assert!(
                v["message"]
                    .as_str()
                    .unwrap()
                    .contains("session has expired"),
                "{} {}",
                m,
                p
            );
        }
    }
    assert_eq!(h.places(), 0, "no refused request reached the broker");
}

// ------------------------------------------------------------------ search

#[tokio::test]
async fn search_expiries_and_underlyings_have_the_web_shapes() {
    let h = H::new(true).await;
    let (s, v) = h.get("/search/api/search?q=sbin").await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(v["total"], 2);
    assert_eq!(
        keys(&v["results"][0]),
        set(&[
            "symbol",
            "brsymbol",
            "name",
            "exchange",
            "brexchange",
            "token",
            "expiry",
            "strike",
            "lotsize",
            "contract_value",
            "instrumenttype",
            "freeze_qty"
        ])
    );
    let (_, v) = h.get("/search/api/search?q=sbin&exchange=NSE,BSE").await;
    assert_eq!(v["total"], 2);
    let (_, v) = h.get("/search/api/search").await;
    assert_eq!(v, json!({"results": [], "total": 0}));
    let (_, v) = h
        .get("/search/api/search?exchange=NFO&instrumenttype=CE&underlying=nifty")
        .await;
    let syms: Vec<&str> = v["results"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r["symbol"].as_str().unwrap())
        .collect();
    assert_eq!(
        syms,
        [
            "NIFTY03NOV2622000CE",
            "NIFTY27OCT2622000CE",
            "NIFTY29SEP2622000CE"
        ]
    );
    let (_, v) = h.get("/search/api/search?q=22000&exchange=NFO").await;
    assert_eq!(v["total"], 4);
    let (_, v) = h
        .get("/search/api/expiries?exchange=NFO&underlying=NIFTY")
        .await;
    assert_eq!(
        v,
        json!({"status": "success", "expiries": ["27-OCT-26", "03-NOV-26"]})
    );
    // The September option expired before this clock (5 October): a live
    // dropdown never offers it, typed or not (TOOLS-03).
    let (_, v) = h
        .get("/search/api/expiries?exchange=NFO&underlying=NIFTY&instrumenttype=options")
        .await;
    assert_eq!(
        v,
        json!({"status": "success", "expiries": ["27-OCT-26", "03-NOV-26"]})
    );
    let (_, v) = h.get("/search/api/underlyings?exchange=NFO").await;
    assert_eq!(v, json!({"status": "success", "underlyings": ["NIFTY"]}));
    let (_, v) = h
        .get("/search/api/underlyings?exchange=MCX&include_futures=true")
        .await;
    assert_eq!(v["underlyings"], json!(["CRUDEOIL"]));
    let (_, v) = h.get("/search/api/underlyings?exchange=MCX").await;
    assert_eq!(v["underlyings"], json!([]));
}

// ------------------------------------------------------------------ page order actions

#[tokio::test]
async fn page_order_actions_validate_and_need_the_broker() {
    let h = H::new(false).await;
    for p in [
        "/close_all_positions",
        "/cancel_all_orders",
        "/cancel_order",
        "/modify_order",
        "/modify_gtt_order",
        "/cancel_gtt_order",
    ] {
        let (s, v) = h.post(p, json!({"orderid": "1", "trigger_id": "1"})).await;
        assert_eq!(s, StatusCode::UNAUTHORIZED, "{}", p);
        assert_eq!(
            v,
            json!({"status": "error", "message": "Authentication error"})
        );
    }
    let h = H::new(true).await;
    let (s, v) = h.post("/close_position", json!({"symbol": "SBIN"})).await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    assert_eq!(
        v["message"],
        "Missing required parameters (symbol, exchange, product)"
    );
    let (s, v) = h.post("/cancel_order", json!({})).await;
    assert_eq!(
        (s, v["message"].as_str()),
        (StatusCode::BAD_REQUEST, Some("Order ID is required"))
    );
    let (s, v) = h.post("/modify_order", json!({"symbol": "SBIN"})).await;
    assert_eq!(
        (s, v["message"].as_str()),
        (StatusCode::BAD_REQUEST, Some("Order ID is required"))
    );
    let (s, v) = h.post("/modify_gtt_order", json!({})).await;
    assert_eq!(
        (s, v["message"].as_str()),
        (StatusCode::BAD_REQUEST, Some("trigger_id is required"))
    );
    let (s, v) = h.post("/cancel_gtt_order", json!({"trigger_id": ""})).await;
    assert_eq!(
        (s, v["message"].as_str()),
        (StatusCode::BAD_REQUEST, Some("trigger_id is required"))
    );
}

#[tokio::test]
async fn page_order_actions_run_live_with_the_api_results_and_events() {
    let h = H::new(true).await;
    // Semi-Auto blocks these for API clients, never for the trader's own page.
    h.semi_auto();
    *h.mock.positions.lock() = Some(Ok(vec![position("SBIN", 5, 100.0, 10.0)]));
    let (s, v) = h
        .post(
            "/close_position",
            json!({"symbol": "SBIN", "exchange": "NSE", "product": "MIS"}),
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{}", v);
    assert_eq!(keys(&v), set(&["status", "message", "orderid"]));
    assert_eq!(v["message"], "Position close order placed successfully.");
    let placed = h.mock.calls().into_iter().find_map(|c| match c {
        MockCall::PlaceOrder(o) => Some(o),
        _ => None,
    });
    let placed = placed.unwrap();
    assert_eq!(placed.action.as_str(), "SELL");
    assert_eq!(placed.quantity, 5);
    let ev = h.rec.wait("position.closed", 1).await;
    let (name, payload) = translate(&ev[0]).unwrap();
    assert_eq!(name, "close_position_event");
    assert_eq!(
        payload["message"],
        "Position close order placed successfully."
    );

    // Flat: nothing to exit.
    *h.mock.positions.lock() = Some(Ok(vec![]));
    let (s, v) = h
        .post(
            "/close_position",
            json!({"symbol": "SBIN", "exchange": "NSE", "product": "MIS"}),
        )
        .await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    assert_eq!(
        v["message"],
        "No OpenPosition Found. Not placing Exit order."
    );

    let (s, v) = h.post("/cancel_order", json!({"orderid": "42"})).await;
    assert_eq!(
        (s, &v),
        (
            StatusCode::OK,
            &json!({"status": "success", "orderid": "42"})
        )
    );
    h.rec.wait("order.cancelled", 1).await;

    let (s, v) = h
        .post("/modify_order", json!({"orderid": "42", "symbol": "SBIN", "exchange": "NSE",
            "action": "BUY", "product": "MIS", "pricetype": "LIMIT", "price": "101.5", "quantity": "2"}))
        .await;
    assert_eq!(s, StatusCode::OK, "{}", v);
    assert_eq!(v["orderid"], "42");
    let modified = h.mock.calls().into_iter().find_map(|c| match c {
        MockCall::ModifyOrder(m) => Some(m),
        _ => None,
    });
    let m = format!("{:?}", modified.unwrap());
    assert!(m.contains("101.5") && m.contains("quantity: 2"), "{}", m);
    h.rec.wait("order.modified", 1).await;

    *h.mock.order_book.lock() = Some(Ok(vec![order_row("1", "open"), order_row("2", "complete")]));
    let (s, v) = h.post("/cancel_all_orders", json!({})).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(v["message"], "Successfully canceled 1 orders");
    assert_eq!(v["canceled_orders"], json!(["1"]));
    *h.mock.order_book.lock() = Some(Ok(vec![]));
    let (_, v) = h.post("/cancel_all_orders", json!({})).await;
    assert_eq!(
        v,
        json!({"status": "success", "message": "Successfully canceled 0 orders",
        "canceled_orders": [], "failed_cancellations": []})
    );

    *h.mock.positions.lock() = Some(Ok(vec![position("INFY", -3, 100.0, 0.0)]));
    let (s, v) = h.post("/close_all_positions", json!({})).await;
    assert_eq!(
        (s, &v),
        (
            StatusCode::OK,
            &json!({"status": "success", "message": "All Open Positions Squared Off"})
        )
    );

    let (s, v) = h.post("/cancel_gtt_order", json!({"trigger_id": 77})).await;
    assert_eq!(s, StatusCode::OK, "{}", v);
    assert_eq!(v["trigger_id"], "77");
    let (s, _) = h
        .post(
            "/modify_gtt_order",
            json!({"trigger_id": "77", "symbol": "SBIN", "exchange": "NSE",
            "trigger_type": "SINGLE", "action": "SELL", "product": "CNC", "quantity": "1",
            "price": "120", "triggerprice_sl": 0, "triggerprice_tg": "121"}),
        )
        .await;
    assert_eq!(s, StatusCode::OK);
    // No page action was queued.
    assert_eq!(h.rec.count("action_center.pending_order_created"), 0);
}

/// Modify sends the form's price back, so the form starts from the price the
/// order was placed at. The order book rounds it to two decimals, as the
/// web's does: a currency order at 84.3525 came back as 84.35, and changing
/// only its quantity moved its price.
#[tokio::test]
async fn the_modify_form_gets_the_prices_the_order_was_placed_at() {
    let h = H::new(true).await;
    *h.mock.order_book.lock() = Some(Ok(vec![Order {
        price: 84.3525,
        trigger_price: 84.3475,
        order_type: "SL".into(),
        ..order_row("77", "trigger pending")
    }]));
    let (_, book) = h.api("/api/v1/orderbook", json!({})).await;
    assert_eq!(book["data"]["orders"][0]["price"], json!(84.35));
    let (s, v) = h.get("/order_prices?orderid=77").await;
    assert_eq!(
        (s, v),
        (
            StatusCode::OK,
            json!({"status": "success",
                "data": {"price": 84.3525, "trigger_price": 84.3475}})
        )
    );
    let (s, v) = h.get("/order_prices?orderid=78").await;
    assert_eq!(s, StatusCode::NOT_FOUND, "{v}");
    let (s, _) = h.get("/order_prices").await;
    assert_eq!(s, StatusCode::BAD_REQUEST);

    // The sandbox's own order, and never the broker's.
    h.analyze(true);
    let mut order = place_body();
    order["pricetype"] = json!("LIMIT");
    order["price"] = json!(84.3525);
    let (s, v) = h.api("/api/v1/placeorder", order).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    let id = v["orderid"].as_str().unwrap().to_string();
    let (s, v) = h.get(&format!("/order_prices?orderid={id}")).await;
    assert_eq!(
        (s, &v["data"]),
        (
            StatusCode::OK,
            &json!({"price": 84.3525, "trigger_price": 0.0})
        )
    );
    let (s, _) = h.get("/order_prices?orderid=77").await;
    assert_eq!(s, StatusCode::NOT_FOUND);
}

/// `/api/v1/orderstatus` reads the same exact sizes as `/orderbook`: an
/// order for 0.5 of a coin read 0, and its fraction filled was left out.
#[tokio::test]
async fn order_status_and_book_carry_a_fractional_crypto_size() {
    let h = H::new(true).await;
    let half = |filled: &str| ExactRow {
        row: Order {
            symbol: "BTCUSDT".into(),
            exchange: "CRYPTO".into(),
            quantity: 0,
            reported_filled_quantity: None,
            ..order_row("91", "open")
        },
        quantity: "0.5".parse().unwrap(),
        filled: Some(filled.parse().unwrap()),
    };
    *h.mock.exact_orders.lock() = Some(vec![half("0.125")]);
    let (s, v) = h
        .api(
            "/api/v1/orderstatus",
            json!({"strategy": "t", "orderid": "91"}),
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(v["data"]["quantity"], json!(0.5));
    assert_eq!(v["data"]["filled_quantity"], json!(0.125));
    *h.mock.exact_orders.lock() = Some(vec![half("0")]);
    let (_, v) = h
        .api(
            "/api/v1/orderstatus",
            json!({"strategy": "t", "orderid": "91"}),
        )
        .await;
    assert_eq!(v["data"]["filled_quantity"], json!(0));
}

/// The reconciler compares an unconfirmed order's price with the book's, so
/// it reads the broker's own price: at 84.35 a currency order sent at
/// 84.3525 was never found, and stayed held for the trader.
#[tokio::test]
async fn the_reconcilers_book_keeps_the_brokers_own_prices() {
    use openalgo_desktop_lib::strategy::dispatch::{AppGateway, OrderGateway, RunMode};
    let h = H::new(true).await;
    let at = |order_type: &str| Order {
        price: 84.3525,
        trigger_price: 84.3475,
        order_type: order_type.into(),
        ..order_row(order_type, "open")
    };
    *h.mock.order_book.lock() = Some(Ok(vec![at("SL"), at("MARKET")]));
    let rows = AppGateway::new(Arc::downgrade(&h.ctx))
        .order_book_rows(RunMode::Live)
        .await
        .unwrap();
    assert_eq!((rows[0].price, rows[0].trigger_price), (84.3525, 84.3475));
    assert_eq!(rows[1].price, 0.0, "a MARKET order carries no price");
}

#[tokio::test]
async fn page_order_actions_go_to_the_sandbox_in_analyzer_mode() {
    let h = H::new(true).await;
    h.analyze(true);
    let (s, v) = h.post("/close_all_positions", json!({})).await;
    assert_eq!(s, StatusCode::OK, "{}", v);
    assert_eq!(v["status"], "success");
    let (s, v) = h.post("/cancel_order", json!({"orderid": "nope"})).await;
    assert_eq!(s, StatusCode::NOT_FOUND, "{}", v);
    assert_eq!(v["mode"], "analyze");
    let (s, v) = h
        .post(
            "/close_position",
            json!({"symbol": "SBIN", "exchange": "NSE", "product": "MIS"}),
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{}", v);
    assert_eq!(v["mode"], "analyze");
    assert_eq!(h.places(), 0, "nothing reached the live broker");
}

// ------------------------------------------------------------------ Semi-Auto and the Action Center

#[tokio::test]
async fn semi_auto_queues_then_approve_executes_once() {
    let h = H::new(true).await;
    h.semi_auto();
    let (s, v) = h.api("/api/v1/placeorder", place_body()).await;
    assert_eq!(s, StatusCode::OK, "{}", v);
    assert_eq!(
        v,
        json!({"status": "success", "message": "Order queued for approval in Action Center",
            "mode": "semi_auto", "pending_order_id": 1})
    );
    assert_eq!(h.places(), 0, "queued, not executed");
    let ev = h.rec.wait("action_center.pending_order_created", 1).await;
    let (name, payload) = translate(&ev[0]).unwrap();
    assert_eq!(name, "pending_order_created");
    assert_eq!(
        payload,
        json!({"pending_order_id": 1, "user_id": USER, "api_type": "placeorder",
            "message": "New placeorder order queued for approval"})
    );

    let (s, v) = h.get("/action-center/api/data").await;
    assert_eq!(s, StatusCode::OK);
    let o = &v["data"]["orders"][0];
    assert_eq!(o["symbol"], "SBIN");
    assert_eq!(o["status"], "pending");
    assert!(o["raw_order_data"].get("apikey").is_none());
    assert_eq!(
        keys(o),
        set(&[
            "id",
            "user_id",
            "api_type",
            "status",
            "created_at_ist",
            "approved_at_ist",
            "approved_age_seconds",
            "approved_by",
            "rejected_at_ist",
            "rejected_by",
            "rejected_reason",
            "broker_order_id",
            "broker_status",
            "strategy",
            "raw_order_data",
            "symbol",
            "exchange",
            "action",
            "quantity",
            "price",
            "trigger_price",
            "price_type",
            "product_type"
        ])
    );
    assert_eq!(v["data"]["statistics"]["total_pending"], 1);
    assert_eq!(v["data"]["statistics"]["total_placeorder"], 1);
    let (_, c) = h.get("/action-center/count").await;
    assert_eq!(c, json!({"count": 1}));

    let (s, v) = h.post("/action-center/approve/1", json!({})).await;
    assert_eq!(s, StatusCode::OK, "{}", v);
    assert_eq!(v["status"], "success");
    assert_eq!(v["message"], "Order approved and executed successfully");
    assert_eq!(v["broker_order_id"], "MOCK-1");
    assert_eq!(h.places(), 1);
    let ev = h.rec.wait("action_center.pending_order_updated", 1).await;
    let (name, payload) = translate(&ev[0]).unwrap();
    assert_eq!(name, "pending_order_updated");
    assert_eq!(
        payload,
        json!({"action": "approved", "order_id": 1, "user_id": USER})
    );
    h.rec.wait("order.placed", 1).await;

    // A second approval is refused and sends nothing.
    let (s, v) = h.post("/action-center/approve/1", json!({})).await;
    assert_eq!(s, StatusCode::CONFLICT);
    assert_eq!(v["message"], action_center_service::ALREADY_HANDLED_MESSAGE);
    assert_eq!(h.places(), 1);
    let row = action_center::get(&h.ctx.sqlite.conn().unwrap(), 1)
        .unwrap()
        .unwrap();
    assert_eq!(row.status, "approved");
    assert_eq!(row.broker_order_id.as_deref(), Some("MOCK-1"));
    assert_eq!(row.broker_status.as_deref(), Some("open"));
    let (_, v) = h.get("/action-center/api/data?status=approved").await;
    assert_eq!(v["data"]["orders"][0]["broker_status"], "open");
    assert!(v["data"]["orders"][0]["approved_age_seconds"].is_number());
    // Not pending any more, so it can be deleted.
    let (s, _) = h
        .call(Method::DELETE, "/action-center/delete/1", None)
        .await;
    assert_eq!(s, StatusCode::OK);
}

#[tokio::test]
async fn racing_approvals_dispatch_once() {
    let h = H::new(true).await;
    h.semi_auto();
    h.api("/api/v1/placeorder", place_body()).await;
    let (a, b) = tokio::join!(
        h.post("/action-center/approve/1", json!({})),
        h.post("/action-center/approve/1", json!({}))
    );
    let mut statuses = vec![a.0, b.0];
    statuses.sort();
    assert_eq!(statuses, vec![StatusCode::OK, StatusCode::CONFLICT]);
    assert_eq!(h.places(), 1);

    // The execution claim on its own: two executors of one approved row.
    h.api("/api/v1/placeorder", place_body()).await;
    {
        let c = h.ctx.sqlite.conn().unwrap();
        assert!(action_center::approve(&c, 2, USER, USER, h.ctx.now()).unwrap());
    }
    let (x, y) = tokio::join!(
        action_center_service::execute_approved(&h.ctx, 2),
        action_center_service::execute_approved(&h.ctx, 2)
    );
    let wins = [x.success, y.success].iter().filter(|w| **w).count();
    assert_eq!(wins, 1);
    let loser = if x.success { &y } else { &x };
    assert_eq!(
        loser.status,
        action_center_service::ALREADY_SUBMITTING_STATUS
    );
    assert_eq!(h.places(), 2);
}

/// LOG-08 P1-5: an approved order whose answer was lost on the way back may
/// be at the broker. It stays unconfirmed (never marked rejected, never
/// sent again), unlike a refusal.
#[tokio::test]
async fn an_approved_order_with_a_lost_answer_stays_unconfirmed() {
    use openalgo_desktop_lib::brokers::mock::AfterSend;
    let h = H::new(true).await;
    h.semi_auto();
    h.api("/api/v1/placeorder", place_body()).await;
    h.mock
        .after_send
        .lock()
        .push_back((AfterSend::Dropped, "open"));
    let _ = h.post("/action-center/approve/1", json!({})).await;
    assert_eq!(h.places(), 1);
    let row = action_center::get(&h.ctx.sqlite.conn().unwrap(), 1)
        .unwrap()
        .unwrap();
    assert_eq!(
        row.broker_status.as_deref(),
        Some(action_center::SUBMITTING),
        "{:?}",
        row
    );
    assert!(action_center_service::is_unconfirmed(&row));
    // It is not sent again.
    let ex = action_center_service::execute_approved(&h.ctx, 1).await;
    assert!(!ex.success);
    assert_eq!(h.places(), 1);
}

#[tokio::test]
async fn rejected_orders_never_execute() {
    let h = H::new(true).await;
    h.semi_auto();
    h.api("/api/v1/placeorder", place_body()).await;
    let (s, v) = h
        .call(Method::DELETE, "/action-center/delete/1", None)
        .await;
    assert_eq!(
        (s, v["message"].as_str()),
        (StatusCode::BAD_REQUEST, Some("Failed to delete order"))
    );
    let (s, v) = h
        .post("/action-center/reject/1", json!({"reason": "not today"}))
        .await;
    assert_eq!(
        (s, &v),
        (
            StatusCode::OK,
            &json!({"status": "success", "message": "Order rejected successfully"})
        )
    );
    let ev = h.rec.wait("action_center.pending_order_updated", 1).await;
    assert_eq!(translate(&ev[0]).unwrap().1["action"], "rejected");
    let (s, _) = h.post("/action-center/approve/1", json!({})).await;
    assert_eq!(s, StatusCode::CONFLICT);
    let (s, _) = h.post("/action-center/reject/1", json!({})).await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    assert_eq!(h.places(), 0);
    let (_, v) = h.get("/action-center/api/data?status=rejected").await;
    assert_eq!(v["data"]["orders"][0]["rejected_reason"], "not today");
    assert_eq!(v["data"]["statistics"]["total_rejected"], 1);
    let (s, _) = h.post("/action-center/approve/abc", json!({})).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    let (s, _) = h.post("/action-center/approve/99", json!({})).await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    let (s, _) = h
        .call(Method::DELETE, "/action-center/delete/1", None)
        .await;
    assert_eq!(s, StatusCode::OK);
    let ev = h.rec.wait("action_center.pending_order_updated", 2).await;
    assert_eq!(translate(&ev[1]).unwrap().1["action"], "deleted");
}

#[tokio::test]
async fn approve_all_and_other_queueable_types() {
    let h = H::new(true).await;
    let (s, v) = h.post("/action-center/approve-all", json!({})).await;
    assert_eq!(
        (s, &v),
        (
            StatusCode::OK,
            &json!({"status": "info", "message": "No pending orders to approve"})
        )
    );
    h.semi_auto();
    h.api("/api/v1/placeorder", place_body()).await;
    let (s, v) = h
        .api("/api/v1/placesmartorder", json!({"strategy": "t", "symbol": "SBIN", "exchange": "NSE",
            "action": "BUY", "quantity": 1, "position_size": 1, "pricetype": "MARKET", "product": "MIS"}))
        .await;
    assert_eq!((s, v["mode"].as_str()), (StatusCode::OK, Some("semi_auto")));
    // Modify and cancel are refused in Semi-Auto for API clients, not queued.
    let (s, _) = h
        .api(
            "/api/v1/cancelorder",
            json!({"strategy": "t", "orderid": "1"}),
        )
        .await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    assert_eq!(
        h.rec
            .wait("action_center.pending_order_created", 2)
            .await
            .len(),
        2
    );
    let (s, v) = h.post("/action-center/approve-all", json!({})).await;
    assert_eq!(s, StatusCode::OK, "{}", v);
    assert_eq!(
        keys(&v),
        set(&[
            "status",
            "message",
            "approved_count",
            "executed_count",
            "failed_executions",
            "already_handled"
        ])
    );
    assert_eq!(v["approved_count"], 2);
    assert_eq!(v["executed_count"], 2);
    assert_eq!(
        v["message"],
        "Successfully approved and executed all 2 orders"
    );
    assert_eq!(h.places(), 2);
    let ev = h.rec.wait("action_center.pending_order_updated", 1).await;
    assert_eq!(
        translate(ev.last().unwrap()).unwrap().1,
        json!({"action": "batch_approved", "user_id": USER, "count": 2})
    );
    let rows = action_center::list(&h.ctx.sqlite.conn().unwrap(), USER, Some("approved")).unwrap();
    assert!(rows
        .iter()
        .all(|r| r.broker_status.as_deref() != Some("submitting")));
}

/// Every API-client request Semi-Auto governs: the seven that queue and the
/// six it refuses.
fn semi_auto_paths() -> Vec<(&'static str, Value)> {
    let leg = json!({"symbol": "SBIN", "exchange": "NSE", "action": "BUY", "quantity": 1,
        "pricetype": "MARKET", "product": "MIS"});
    let mut split = place_body();
    split["quantity"] = json!(5);
    split["splitsize"] = json!(2);
    let gtt = json!({"strategy": "t", "trigger_type": "SINGLE", "exchange": "NSE",
        "symbol": "SBIN", "action": "BUY", "product": "CNC", "quantity": 1, "price": 900,
        "triggerprice_sl": 905});
    let mut gtt_modify = gtt.clone();
    gtt_modify["trigger_id"] = json!("GTT-1");
    vec![
        ("/api/v1/placeorder", place_body()),
        (
            "/api/v1/placesmartorder",
            json!({"strategy": "t", "symbol": "SBIN", "exchange": "NSE", "action": "BUY",
                "quantity": 1, "position_size": 1, "pricetype": "MARKET", "product": "MIS"}),
        ),
        (
            "/api/v1/basketorder",
            json!({"strategy": "t", "orders": [leg]}),
        ),
        ("/api/v1/splitorder", split),
        ("/api/v1/placegttorder", gtt),
        (
            "/api/v1/modifyorder",
            json!({"strategy": "t", "symbol": "SBIN", "exchange": "NSE", "action": "BUY",
                "orderid": "1", "product": "MIS", "pricetype": "LIMIT", "price": 100,
                "quantity": 2, "disclosed_quantity": 0, "trigger_price": 0}),
        ),
        (
            "/api/v1/cancelorder",
            json!({"strategy": "t", "orderid": "1"}),
        ),
        ("/api/v1/cancelallorder", json!({"strategy": "t"})),
        ("/api/v1/closeposition", json!({"strategy": "t"})),
        ("/api/v1/modifygttorder", gtt_modify),
        (
            "/api/v1/cancelgttorder",
            json!({"strategy": "t", "trigger_id": "GTT-1"}),
        ),
    ]
}

/// The calls to the broker that would act on an order.
fn broker_writes(h: &H) -> usize {
    h.mock
        .calls()
        .iter()
        .filter(|c| {
            matches!(
                c,
                MockCall::PlaceOrder(_)
                    | MockCall::ModifyOrder(_)
                    | MockCall::CancelOrder(_)
                    | MockCall::CancelAll
                    | MockCall::CloseAll
                    | MockCall::PlaceGtt
                    | MockCall::ModifyGtt(_)
                    | MockCall::CancelGtt(_)
            )
        })
        .count()
}

/// The order log, oldest first: `(api_type, response_data)`.
fn order_log(h: &H) -> Vec<(String, Value)> {
    let mut rows: Vec<(String, Value)> = h
        .ctx
        .logs
        .recent_order_logs(i64::MAX)
        .unwrap()
        .into_iter()
        .map(|(api_type, _, response)| (api_type, serde_json::from_str(&response).unwrap()))
        .collect();
    rows.reverse();
    rows
}

/// Every request Semi-Auto governs answers the web's 503 with its sentence,
/// sends nothing to the broker and queues nothing (openalgo#2702). The six
/// it refuses rather than queues each write that refusal to the order log,
/// as the web's `refuse_unless_auto` publishes it; the seven that would
/// queue write nothing, as the web's `hold_for_approval`.
async fn assert_every_path_refused(h: &H, why: &str) {
    const ORDER_MODE_UNREADABLE: &str = "OpenAlgo could not read whether this account needs your approval for orders, so nothing was sent. Try again in a moment.";
    let logged_before = order_log(h).len();
    for (path, body) in semi_auto_paths() {
        let (s, v) = h.api(path, body).await;
        assert_eq!(
            (s, v),
            (
                StatusCode::SERVICE_UNAVAILABLE,
                json!({"status": "error", "message": ORDER_MODE_UNREADABLE})
            ),
            "{why}: {path}"
        );
    }
    assert_eq!(broker_writes(h), 0, "{why}: nothing reached the broker");
    let queued = action_center::list(&h.ctx.sqlite.conn().unwrap(), USER, None).unwrap();
    assert!(
        queued.is_empty(),
        "{why}: nothing queued as if approved later"
    );
    let refusal = json!({"status": "error", "message": ORDER_MODE_UNREADABLE});
    let expected: Vec<(String, Value)> = [
        "modifyorder",
        "cancelorder",
        "cancelallorder",
        "closeposition",
        "modifygttorder",
        "cancelgttorder",
    ]
    .into_iter()
    .map(|api_type| (api_type.to_string(), refusal.clone()))
    .collect();
    // The log subscriber writes off the request path; wait for the six,
    // then give a seventh time to show up.
    for _ in 0..400 {
        if order_log(h).len() >= logged_before + expected.len() {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(5)).await;
    }
    tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    let logged = order_log(h).split_off(logged_before);
    assert_eq!(logged, expected, "{why}: the order log holds each refusal");
}

/// Re-audit NEW-TR-05, which the web adopted in openalgo#2702: Semi-Auto is
/// on and the order mode cannot be read, while the API key is still
/// verified from its cache. Every queueable order, and every call Semi-Auto
/// refuses an API client, answers the web's 503 and sends nothing to the
/// broker. The app's own orders for the trader (a protective exit) still
/// go. Readable again, the same order queues.
#[tokio::test]
async fn an_unreadable_order_mode_sends_nothing_for_an_api_client() {
    use openalgo_desktop_lib::services::order_service::{place_order, Route};
    let h = H::new(true).await;
    h.semi_auto();
    let (s, v) = h.api("/api/v1/funds", json!({})).await;
    assert_eq!(s, StatusCode::OK, "the key is verified and cached: {}", v);
    let column = |from: &str, to: &str| {
        h.ctx
            .sqlite
            .conn()
            .unwrap()
            .execute_batch(&format!(
                "ALTER TABLE api_keys RENAME COLUMN {} TO {}",
                from, to
            ))
            .unwrap()
    };
    column("order_mode", "order_mode_unreadable");
    assert_every_path_refused(&h, "a read that fails").await;

    // A protective exit the app places for the trader is never held by it.
    let exit = json!({"strategy": "t", "symbol": "SBIN", "exchange": "NSE", "action": "SELL",
        "quantity": 1, "pricetype": "MARKET", "product": "MIS"});
    let r = place_order(
        &h.ctx,
        &exit,
        Route {
            force_live: true,
            internal: true,
        },
    )
    .await;
    assert!(r.is_success(), "{:?}", r.body);
    assert_eq!(h.places(), 1);

    column("order_mode_unreadable", "order_mode");
    let (s, v) = h.api("/api/v1/placeorder", place_body()).await;
    assert_eq!(
        (s, v["mode"].as_str()),
        (StatusCode::OK, Some("semi_auto")),
        "{}",
        v
    );
    assert_eq!(h.places(), 1, "queued, not sent");
}

/// Web `test_order_mode_fails_closed.py` (openalgo#2702): a stored mode that
/// is neither `auto` nor `semi_auto`, and no API key row at all, is
/// unknown, never Auto: every governed request is refused and nothing is
/// sent. Unknown is never cached, so the mode written next applies to the
/// very next order. The key stays verified from its cache throughout.
#[tokio::test]
async fn a_stored_mode_that_is_neither_or_no_key_row_sends_nothing() {
    let h = H::new(true).await;
    let (s, v) = h.api("/api/v1/funds", json!({})).await;
    assert_eq!(s, StatusCode::OK, "the key is verified and cached: {}", v);
    let exec = |sql: &str| h.ctx.sqlite.conn().unwrap().execute_batch(sql).unwrap();
    for stored in ["SEMI_AUTO", "", "semi-auto"] {
        exec(&format!("UPDATE api_keys SET order_mode = '{stored}'"));
        assert_every_path_refused(&h, &format!("stored {stored:?}")).await;
    }
    exec("CREATE TABLE api_keys_kept AS SELECT * FROM api_keys; DELETE FROM api_keys;");
    assert_every_path_refused(&h, "no API key row").await;
    exec("INSERT INTO api_keys SELECT * FROM api_keys_kept; UPDATE api_keys SET order_mode = 'semi_auto';");
    let (s, v) = h.api("/api/v1/placeorder", place_body()).await;
    assert_eq!(
        (s, v["mode"].as_str()),
        (StatusCode::OK, Some("semi_auto")),
        "read again at once, not answered from a cache: {}",
        v
    );
    assert_eq!(broker_writes(&h), 0, "queued, not sent");
}

#[tokio::test]
async fn auto_mode_executes_immediately() {
    let h = H::new(true).await;
    let (s, v) = h.api("/api/v1/placeorder", place_body()).await;
    assert_eq!(
        (s, &v),
        (
            StatusCode::OK,
            &json!({"status": "success", "orderid": "MOCK-1"})
        )
    );
    assert_eq!(h.places(), 1);
    let (_, c) = h.get("/action-center/count").await;
    assert_eq!(c["count"], 0);
}

// ------------------------------------------------------------------ sandbox pages

#[tokio::test]
async fn sandbox_settings_reset_and_pnl() {
    let h = H::new(true).await;
    let (s, v) = h.get("/sandbox/api/configs").await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(v["status"], "success");
    assert_eq!(
        keys(&v["configs"]),
        set(&["capital", "leverage", "square_off", "intervals", "expiry"])
    );
    let (s, v) = h
        .post("/sandbox/update", json!({"config_key": "starting_capital"}))
        .await;
    assert_eq!(
        (s, v["message"].as_str()),
        (
            StatusCode::BAD_REQUEST,
            Some("Missing config_key or config_value")
        )
    );
    let (s, v) = h
        .post(
            "/sandbox/update",
            json!({"config_key": "futures_leverage", "config_value": 99}),
        )
        .await;
    assert_eq!(
        (s, v["message"].as_str()),
        (StatusCode::BAD_REQUEST, Some("Leverage cannot exceed 50x"))
    );
    let (s, v) = h
        .post(
            "/sandbox/update",
            json!({"config_key": "futures_leverage", "config_value": "12"}),
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{}", v);
    assert_eq!(
        v,
        json!({"status": "success", "message": "Configuration futures_leverage updated successfully"})
    );
    let (s, v) = h.get("/sandbox/squareoff-status").await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(keys(&v), set(&["status", "data", "mode"]));
    let (s, v) = h.post("/sandbox/reload-squareoff", json!({})).await;
    assert_eq!((s, v["status"].as_str()), (StatusCode::OK, Some("success")));
    for kind in ["daily", "positions", "holdings", "trades"] {
        let (s, v) = h.get(&format!("/sandbox/mypnl/export/{kind}")).await;
        assert_eq!(s, StatusCode::NOT_FOUND, "{}", kind);
        assert_eq!(v["status"], "error");
    }
    let (s, _) = h.get("/sandbox/mypnl/export/other").await;
    assert_eq!(s, StatusCode::NOT_FOUND);

    // One sandbox trade, then the P&L page and the exports have rows.
    h.analyze(true);
    let (s, v) = h.api("/api/v1/placeorder", place_body()).await;
    assert_eq!(s, StatusCode::OK, "{}", v);
    let (s, v) = h.get("/sandbox/mypnl/api/data").await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(
        keys(&v["data"]),
        set(&["summary", "daily_pnl", "positions", "holdings", "trades"])
    );
    assert_eq!(v["data"]["trades"].as_array().unwrap().len(), 1);
    let req = h.build(
        Method::GET,
        "/sandbox/mypnl/export/trades",
        None,
        Some(&h.cookie),
        None,
    );
    let (s, hd, b) = h.raw(req).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(hd[header::CONTENT_TYPE], "text/csv");
    assert!(hd[header::CONTENT_DISPOSITION]
        .to_str()
        .unwrap()
        .contains("sandbox_trades_"));
    let csv = String::from_utf8(b).unwrap();
    // The web's trade export ends in the fill's charges (openalgo#2496).
    assert!(csv.starts_with(
        "Trade ID,Order ID,Symbol,Exchange,Action,Quantity,Price,Product,Strategy,Timestamp,Charges\r\n"
    ));
    assert!(csv.contains(",SBIN,NSE,BUY,1,100.0,MIS,test,"), "{}", csv);
    let (s, _) = h.get("/sandbox/mypnl/export/positions").await;
    assert_eq!(s, StatusCode::OK);

    let (s, v) = h.post("/sandbox/reset", json!({})).await;
    assert_eq!(s, StatusCode::OK);
    assert!(v["message"]
        .as_str()
        .unwrap()
        .starts_with("Configuration and data reset to defaults"));
    let (_, v) = h.get("/sandbox/mypnl/api/data").await;
    assert_eq!(v["data"]["trades"], json!([]));
}

// ------------------------------------------------------------------ analyzer log

#[tokio::test]
async fn analyzer_data_and_export() {
    let h = H::new(true).await;
    h.ctx
        .logs
        .insert_analyzer_log(
            "placeorder",
            &json!({"apikey": "secret", "symbol": "SBIN", "exchange": "NSE", "strategy": "s1",
                "action": "BUY", "quantity": 1, "pricetype": "MARKET", "product": "MIS"}),
            &json!({"status": "error", "message": "Invalid symbol", "mode": "analyze"}),
        )
        .unwrap();
    // Logs are stamped with the wall clock; ask for the real date.
    let today = Utc::now()
        .with_timezone(&Kolkata)
        .format("%Y-%m-%d")
        .to_string();
    let q = format!("start_date={}&end_date={}", today, today);
    let (s, v) = h.get(&format!("/analyzer/api/data?{}", q)).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(keys(&v["data"]), set(&["stats", "requests"]));
    assert_eq!(
        keys(&v["data"]["stats"]),
        set(&["total_requests", "issues", "symbols", "sources"])
    );
    let r = &v["data"]["requests"][0];
    assert_eq!(r["symbol"], "SBIN");
    assert_eq!(r["source"], "s1");
    assert_eq!(r["analysis"]["issues"], true);
    assert!(r["request_data"].get("apikey").is_none());
    let (s, _) = h.get("/analyzer/api/data?start_date=05-10-2026").await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    let req = h.build(
        Method::GET,
        &format!("/analyzer/export?{}", q),
        None,
        Some(&h.cookie),
        None,
    );
    let (s, hd, b) = h.raw(req).await;
    assert_eq!(s, StatusCode::OK);
    assert!(hd[header::CONTENT_DISPOSITION]
        .to_str()
        .unwrap()
        .contains("analyzer_logs_"));
    let csv = String::from_utf8(b).unwrap();
    assert!(
        csv.contains("placeorder,s1,SBIN,NSE,BUY,1,MARKET,MIS,Error,Invalid symbol\r\n"),
        "{}",
        csv
    );
    assert!(!csv.contains("secret"));
}

// ------------------------------------------------------------------ P&L tracker and chart test

fn candles(day: (i32, u32, u32), from: (u32, u32), n: u32, start: f64) -> Vec<Candle> {
    let t0 = Kolkata
        .with_ymd_and_hms(day.0, day.1, day.2, from.0, from.1, 0)
        .unwrap()
        .timestamp();
    (0..n)
        .map(|i| Candle {
            timestamp: t0 + i64::from(i) * 60,
            open: start,
            high: start + 1.0,
            low: start - 1.0,
            close: start + f64::from(i),
            volume: 10,
            oi: 0,
        })
        .collect()
}

#[tokio::test]
async fn pnl_tracker_shapes() {
    let h = H::new(false).await;
    let (s, v) = h.post("/pnltracker/api/pnl", json!({})).await;
    assert_eq!(
        (s, v["message"].as_str()),
        (StatusCode::UNAUTHORIZED, Some("Authentication required"))
    );
    let h = H::new(true).await;
    let (s, v) = h.post("/pnltracker/api/pnl", json!({})).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(v["data"]["current_mtm"], 0);
    assert_eq!(
        keys(&v["data"]),
        set(&[
            "current_mtm",
            "max_mtm",
            "max_mtm_time",
            "min_mtm",
            "min_mtm_time",
            "max_drawdown",
            "pnl_series",
            "drawdown_series",
            "capital",
            "capital_basis",
            "positions_read",
            "symbols_left_out"
        ])
    );
    *h.mock.trade_book.lock() = Some(Ok(vec![Trade {
        order_tag: None,
        order_id: "1".into(),
        trade_id: "T1".into(),
        symbol: "SBIN".into(),
        exchange: "NSE".into(),
        product: "MIS".into(),
        side: "BUY".into(),
        quantity: 10,
        traded: Traded::Fill(10),
        average_price: 100.0,
        trade_value: 1000.0,
        timestamp: "2026-10-05 09:16:00".into(),
    }]));
    *h.mock.history.lock() = Some(Ok(candles((2026, 10, 5), (9, 16), 5, 100.0)));
    let (s, v) = h.post("/pnltracker/api/pnl", json!({})).await;
    assert_eq!(s, StatusCode::OK, "{}", v);
    let d = &v["data"];
    assert_eq!(d["current_mtm"], 40.0);
    assert_eq!(d["max_mtm_time"], "09:20");
    assert_eq!(d["pnl_series"][0]["value"], 0.0, "09:15 is zero-filled");
    assert_eq!(keys(&d["pnl_series"][0]), set(&["time", "value"]));
}

/// A position book or a contract's candles that cannot be read do not stop
/// the tracker, and the reply says what its figures leave out (the web
/// leaves it out silently).
#[tokio::test]
async fn pnl_tracker_says_what_it_could_not_read() {
    let h = H::new(true).await;
    let (s, v) = h.post("/pnltracker/api/pnl", json!({})).await;
    assert_eq!(s, StatusCode::OK, "{}", v);
    assert_eq!(v["data"]["positions_read"], true);
    assert_eq!(v["data"]["symbols_left_out"], json!([]));

    *h.mock.trade_book.lock() = Some(Ok(vec![Trade {
        order_tag: None,
        order_id: "1".into(),
        trade_id: "T1".into(),
        symbol: "SBIN".into(),
        exchange: "NSE".into(),
        product: "MIS".into(),
        side: "BUY".into(),
        quantity: 10,
        traded: Traded::Fill(10),
        average_price: 100.0,
        trade_value: 1000.0,
        timestamp: "2026-10-05 09:16:00".into(),
    }]));
    *h.mock.positions.lock() = Some(Err("The broker did not answer".into()));
    *h.mock.history.lock() = Some(Err("Too many requests".into()));
    let (s, v) = h.post("/pnltracker/api/pnl", json!({})).await;
    assert_eq!(s, StatusCode::OK, "the page still loads: {}", v);
    assert_eq!(v["data"]["positions_read"], false);
    assert_eq!(
        v["data"]["symbols_left_out"],
        json!([{"symbol": "SBIN", "exchange": "NSE"}])
    );
}

/// docs-49, a deliberate deviation: the web shows the MTM as a percentage
/// of a fixed 1,00,000. The tracker sends the capital the percentage is
/// read against: live, the account's margin (the Dashboard's Available
/// Balance plus Utilised); in analyzer mode, the sandbox's capital; none
/// when it cannot be read.
#[tokio::test]
async fn pnl_tracker_sends_the_capital_its_percentage_is_read_against() {
    let h = H::new(true).await;
    // The mock's funds: 125,000.50 available, 2,500.25 utilised.
    let (s, v) = h.post("/pnltracker/api/pnl", json!({})).await;
    assert_eq!(s, StatusCode::OK, "{}", v);
    assert_eq!(v["data"]["capital"], 127500.75);
    assert_eq!(v["data"]["capital_basis"], "account");

    *h.mock.funds_ok.lock() = false;
    let (s, v) = h.post("/pnltracker/api/pnl", json!({})).await;
    assert_eq!(s, StatusCode::OK, "the chart still loads: {}", v);
    assert_eq!(v["data"]["capital"], Value::Null);
    assert_eq!(v["data"]["capital_basis"], Value::Null);

    // Analyzer mode: the sandbox's capital, 1 crore by default, whatever
    // the broker's funds say.
    h.analyze(true);
    let (s, v) = h.post("/pnltracker/api/pnl", json!({})).await;
    assert_eq!(s, StatusCode::OK, "{}", v);
    assert_eq!(v["data"]["capital"], 10_000_000.0);
    assert_eq!(v["data"]["capital_basis"], "sandbox");
}

#[tokio::test]
async fn chart_test_history() {
    let h = H::new(true).await;
    let (s, v) = h.get("/chart/test/api/history?symbol=sbin").await;
    assert_eq!(
        (s, v["message"].as_str()),
        (
            StatusCode::BAD_REQUEST,
            Some("symbol and exchange are required")
        )
    );
    let mut bars = candles((2026, 10, 2), (9, 15), 2, 100.0);
    bars.extend(candles((2026, 10, 5), (9, 15), 3, 200.0));
    *h.mock.history.lock() = Some(Ok(bars));
    let (s, v) = h
        .get("/chart/test/api/history?symbol=sbin&exchange=nse&interval=1m")
        .await;
    assert_eq!(s, StatusCode::OK, "{}", v);
    assert_eq!(
        keys(&v),
        set(&["status", "symbol", "exchange", "interval", "date", "candles"])
    );
    assert_eq!(v["symbol"], "SBIN");
    assert_eq!(v["date"], "2026-10-05");
    assert_eq!(v["candles"].as_array().unwrap().len(), 3);
    assert_eq!(
        keys(&v["candles"][0]),
        set(&["time", "open", "high", "low", "close", "volume"])
    );
    let (_, v) = h
        .get("/chart/test/api/history?symbol=SBIN&exchange=NSE&interval=5m")
        .await;
    assert_eq!(v["candles"].as_array().unwrap().len(), 5);
    *h.mock.history.lock() = Some(Err("no data".into()));
    let (s, v) = h
        .get("/chart/test/api/history?symbol=SBIN&exchange=NSE")
        .await;
    assert_eq!(s, StatusCode::INTERNAL_SERVER_ERROR);
    assert_eq!(v["status"], "error");
}

// ------------------------------------------------------------------ watchlists and alerts

#[tokio::test]
async fn watchlist_crud() {
    let h = H::new(true).await;
    let (s, v) = h.post("/watchlist/api/lists", json!({"name": " "})).await;
    assert_eq!(
        (s, v["message"].as_str()),
        (StatusCode::BAD_REQUEST, Some("Name is required"))
    );
    let (s, v) = h
        .post("/watchlist/api/lists", json!({"name": "x".repeat(65)}))
        .await;
    assert_eq!(
        (s, v["message"].as_str()),
        (
            StatusCode::BAD_REQUEST,
            Some("Name must be 64 characters or fewer")
        )
    );
    let (s, v) = h
        .post(
            "/watchlist/api/lists",
            json!({"name": "Main", "items": "nope"}),
        )
        .await;
    assert_eq!(
        (s, v["message"].as_str()),
        (StatusCode::BAD_REQUEST, Some("items must be a list"))
    );
    let (s, v) = h
        .post(
            "/watchlist/api/lists",
            json!({"name": "Main", "items": [{"symbol": "sbin", "exchange": "nse"}]}),
        )
        .await;
    assert_eq!(s, StatusCode::CREATED);
    assert_eq!(
        v["data"]["items"][0],
        json!({"id": 1, "symbol": "SBIN", "exchange": "NSE", "position": 0})
    );
    assert_eq!(keys(&v["data"]), set(&["id", "name", "position", "items"]));
    let (s, v) = h
        .post("/watchlist/api/lists", json!({"name": "Main"}))
        .await;
    assert_eq!(
        (s, v["message"].as_str()),
        (
            StatusCode::CONFLICT,
            Some("A list named \"Main\" already exists")
        )
    );
    let (s, v) = h
        .post(
            "/watchlist/api/lists/1/items",
            json!({"symbol": "INFY", "exchange": "NSE"}),
        )
        .await;
    assert_eq!(s, StatusCode::CREATED);
    assert_eq!(v["data"]["position"], 1);
    let (s, _) = h
        .post("/watchlist/api/lists/1/items", json!({"symbol": "INFY"}))
        .await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    let (s, _) = h
        .post(
            "/watchlist/api/lists/9/items",
            json!({"symbol": "INFY", "exchange": "NSE"}),
        )
        .await;
    assert_eq!(s, StatusCode::CONFLICT);
    let (s, _) = h
        .call(
            Method::PUT,
            "/watchlist/api/lists/1/items/order",
            Some(json!({"order": [2, 1]})),
        )
        .await;
    assert_eq!(s, StatusCode::OK);
    let (s, _) = h
        .call(
            Method::PUT,
            "/watchlist/api/lists/1/items/order",
            Some(json!({"order": 2})),
        )
        .await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    let (_, v) = h.get("/watchlist/api/lists").await;
    assert_eq!(v["data"][0]["items"][0]["symbol"], "INFY");
    let (s, _) = h
        .call(
            Method::PATCH,
            "/watchlist/api/lists/1",
            Some(json!({"name": "Renamed"})),
        )
        .await;
    assert_eq!(s, StatusCode::OK);
    let (s, _) = h
        .call(Method::DELETE, "/watchlist/api/lists/1/items/2", None)
        .await;
    assert_eq!(s, StatusCode::OK);
    let (s, v) = h
        .call(Method::DELETE, "/watchlist/api/lists/1/items/2", None)
        .await;
    assert_eq!(
        (s, v["message"].as_str()),
        (StatusCode::NOT_FOUND, Some("Instrument not found"))
    );
    let (s, _) = h.post("/watchlist/api/lists/1/clear", json!({})).await;
    assert_eq!(s, StatusCode::OK);
    let (s, _) = h.call(Method::DELETE, "/watchlist/api/lists/1", None).await;
    assert_eq!(s, StatusCode::OK);
    let (s, v) = h.call(Method::DELETE, "/watchlist/api/lists/1", None).await;
    assert_eq!(
        (s, v["message"].as_str()),
        (StatusCode::NOT_FOUND, Some("List not found"))
    );
    let (_, v) = h.get("/watchlist/api/lists").await;
    assert_eq!(v, json!({"status": "success", "data": []}));
}

#[tokio::test]
async fn alert_log_records_lists_and_clears() {
    let h = H::new(true).await;
    let (s, v) = h.post("/alerts/fired", json!({"title": "x"})).await;
    assert_eq!(
        (s, v["message"].as_str()),
        (
            StatusCode::BAD_REQUEST,
            Some("That alert could not be identified")
        )
    );
    let (s, v) = h
        .post(
            "/alerts/fired",
            json!({"alertId": "a1", "title": "SBIN above 100", "price": 101.25,
            "symbol": "SBIN", "exchange": "NSE", "delivered": ["telegram"]}),
        )
        .await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(
        keys(&v["fire"]),
        set(&[
            "id",
            "alertId",
            "title",
            "kind",
            "condition",
            "symbol",
            "exchange",
            "interval",
            "price",
            "message",
            "delivered",
            "firedAt"
        ])
    );
    assert_eq!(v["fire"]["delivered"], json!(["telegram"]));
    assert_eq!(v["fire"]["firedAt"], json!(now().timestamp() as f64));
    h.post("/alerts/fired", json!({"alertId": "a2"})).await;
    let (_, v) = h.get("/alerts/log?limit=1").await;
    assert_eq!(v["fires"].as_array().unwrap().len(), 1);
    let (_, v) = h.get("/alerts/log").await;
    assert_eq!(v["fires"].as_array().unwrap().len(), 2);
    let (s, v) = h.call(Method::DELETE, "/alerts/log?alertId=a1", None).await;
    assert_eq!(
        (s, &v),
        (StatusCode::OK, &json!({"status": "success", "removed": 1}))
    );
    let (_, v) = h.call(Method::DELETE, "/alerts/log", None).await;
    assert_eq!(v["removed"], 1);
}

// ------------------------------------------------------------------ dashboard

#[tokio::test]
async fn dashboard_funds() {
    let h = H::new(false).await;
    let (s, v) = h.get("/auth/dashboard-data").await;
    assert_eq!(s, StatusCode::UNAUTHORIZED);
    assert_eq!(v["code"], "BROKER_SESSION_EXPIRED");
    let h = H::new(true).await;
    let (s, v) = h.get("/auth/dashboard-data").await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(v["status"], "success");
    assert_eq!(v["data"]["availablecash"], "125000.50");
    *h.mock.funds_ok.lock() = false;
    let (s, v) = h.get("/auth/dashboard-data").await;
    assert_eq!(s, StatusCode::INTERNAL_SERVER_ERROR);
    assert_eq!(v["status"], "error");
    h.analyze(true);
    let (s, v) = h.get("/auth/dashboard-data").await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(v["data"]["availablecash"], 10000000.0);
}

// ------------------------------------------------------------------ sandbox charges

/// The routes behind /sandbox/commissions and /sandbox/calculator, with
/// the web's codes, envelopes and sentences (web blueprints/sandbox.py,
/// test_sandbox_charges_api.py; openalgo#2496).
#[tokio::test]
async fn sandbox_charge_pages_answer_as_the_web() {
    let h = H::new(true).await;
    let (s, v) = h.get("/sandbox/commissions/api/settings").await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(keys(&v), set(&["status", "data"]));
    assert_eq!(v["data"]["market"], "indian");
    assert_eq!(v["data"]["segments"].as_array().unwrap().len(), 8);

    let bad = json!({"segments": {"equity_intraday": {"flat": "20", "percent": "20"}}});
    let (s, v) = h.post("/sandbox/commissions/api/settings", bad).await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    assert_eq!(
        v,
        json!({"status": "error", "message":
            "Equity Intraday: the percentage cannot be more than 5. Enter 0.03 for 0.03%, not 3."})
    );
    let mut req = h.build(
        Method::POST,
        "/sandbox/commissions/api/settings",
        None,
        Some(&h.cookie),
        Some(&h.csrf),
    );
    *req.body_mut() = Body::from("not json");
    let (s, _, b) = h.raw(req).await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    let v: Value = serde_json::from_slice(&b).unwrap();
    assert_eq!(
        v["message"],
        "Nothing was saved: the settings could not be read."
    );
    let good =
        json!({"enabled": true, "segments": {"equity_intraday": {"flat": "10", "percent": "0.1"}}});
    let (s, v) = h.post("/sandbox/commissions/api/settings", good).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(
        v["message"],
        "Charges saved. They apply from the next trade."
    );
    assert_eq!(v["data"]["segments"][1]["flat"], "10");
    let (s, v) = h.post("/sandbox/commissions/api/reset", json!({})).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(
        v["message"],
        "Charges are back to the defaults. They apply from the next trade."
    );
    assert_eq!(v["data"]["segments"][1]["flat"], "20");

    let trade = json!({"segment": "equity_intraday", "exchange": "NSE", "buy_price": "1000",
        "sell_price": "1100", "quantity": "400", "flat": "20", "percent": "0.03"});
    let (s, v) = h.post("/sandbox/calculator/api/estimate", trade).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(v["data"]["total"]["total_charges"], 200.62);
    let crypto = json!({"segment": "crypto_futures", "exchange": "CRYPTO", "buy_price": "1",
        "sell_price": "2", "quantity": "1"});
    let (s, v) = h.post("/sandbox/calculator/api/estimate", crypto).await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    assert_eq!(
        v["message"],
        "Crypto Futures and Spot is not traded with the broker you are logged in to."
    );

    let (s, v) = h.get("/sandbox/commissions/api/report").await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(v["data"]["trades_total"], 0);
    assert_eq!(v["data"]["to"], "2026-10-05");
    let (s, v) = h.get("/sandbox/commissions/api/report?from=5-Oct").await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    assert_eq!(
        v["message"],
        "Dates must look like 2026-11-23 (year, month, day)."
    );
    let (s, v) = h.get("/sandbox/commissions/export").await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    assert_eq!(
        v,
        json!({"status": "error", "message": "There are no trades between those dates."})
    );

    // One sandbox fill: SBIN MIS 1 at 100 pays brokerage 0.10 (0.1% is
    // lower than 20) and GST 0.02 on it; every other line rounds to nothing.
    h.analyze(true);
    let (s, v) = h.api("/api/v1/placeorder", place_body()).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    let (_, v) = h.get("/sandbox/commissions/api/report").await;
    assert_eq!(v["data"]["trades_total"], 1);
    assert_eq!(v["data"]["totals"]["total_charges"], 0.12);
    assert_eq!(v["data"]["by_segment"][0]["segment"], "equity_intraday");
    let (_, v) = h.api("/api/v1/funds", json!({})).await;
    assert_eq!(v["data"]["today_charges"], 0.12);
    assert_eq!(v["data"]["total_charges"], 0.12);
    let req = h.build(
        Method::GET,
        "/sandbox/commissions/export",
        None,
        Some(&h.cookie),
        None,
    );
    let (s, hd, b) = h.raw(req).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(hd[header::CONTENT_TYPE], "text/csv");
    assert!(hd[header::CONTENT_DISPOSITION]
        .to_str()
        .unwrap()
        .ends_with("filename=sandbox_transaction_costs_2026-09-06_to_2026-10-05.csv"));
    let csv = String::from_utf8(b).unwrap();
    assert!(
        csv.starts_with("Timestamp,Trade ID,Order ID,Symbol,"),
        "{csv}"
    );
    assert!(
        csv.contains(",SBIN,NSE,MIS,Equity Intraday,BUY,1,100.0,100.0,0.1,0.0,0.0,0.0,0.0,0.02,0.12,test\r\n"),
        "{csv}"
    );
}

fn charges_order(changes: Value) -> Value {
    let mut body = json!({"symbol": "SBIN", "exchange": "NSE", "action": "BUY",
        "product": "CNC", "quantity": 50, "price": 2500});
    for (k, v) in changes.as_object().unwrap() {
        body[k] = v.clone();
    }
    body
}

/// POST /api/v1/charges refuses a price times quantity too large to price
/// (integration review of 1.0.10, security lens). The schema bounds the
/// price only from below, so 10^20 at 10^9 reached rust_decimal's
/// multiplication, which panics past about 7.9 x 10^28; the release build
/// aborts on a panic, so one request from any key holder, through the
/// tunnel too, ended the app. A test build unwinds, and the route answered
/// 500. The web prices any size.
#[tokio::test]
async fn api_v1_charges_refuses_a_trade_too_large_to_price() {
    let h = H::new(true).await;
    let (s, v) = h
        .api(
            "/api/v1/charges",
            charges_order(json!({"quantity": 1000000000, "price": 1e20})),
        )
        .await;
    assert_eq!(s, StatusCode::BAD_REQUEST, "{v}");
    assert_eq!(
        v,
        json!({"status": "error", "message":
            "The trade value is too large to calculate charges. Check the price and the quantity."})
    );
    let (s, _) = h.api("/api/v1/charges", charges_order(json!({}))).await;
    assert_eq!(s, StatusCode::OK, "the app still answers");
}

/// POST /api/v1/charges field for field with the web (restx_api/charges.py,
/// services/charges_service.py; web test/test_charges_api.py).
#[tokio::test]
async fn api_v1_charges_answers_as_the_web() {
    let h = H::new(true).await;
    // Web test_charges_api.py::test_a_delivery_buy_line_by_line
    let (s, v) = h.api("/api/v1/charges", charges_order(json!({}))).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(
        v,
        json!({"status": "success", "data": {
            "symbol": "SBIN", "exchange": "NSE", "product": "CNC", "action": "BUY",
            "quantity": 50, "price": 2500.0, "segment": "Equity Delivery",
            "trade_value": 125000.0,
            "charges": {
                "total": 172.28, "brokerage": 20.0,
                "taxes": {"gst": 4.31, "stt": 125.0, "stamp_duty": 19.0},
                "other_charges": {"transaction": 3.71, "clearing": 0.0, "ipft": 0.13,
                                  "sebi_turnover": 0.13}
            }
        }})
    );
    // ::test_the_exchange_levy_is_listed_apart_and_not_charged_twice
    let (_, v) = h
        .api(
            "/api/v1/charges",
            charges_order(json!({"symbol": "NIFTY27OCT2622000CE", "exchange": "NFO",
                "product": "NRML", "action": "sell", "quantity": 10000, "price": 100})),
        )
        .await;
    assert_eq!(v["data"]["action"], "SELL");
    assert_eq!(v["data"]["segment"], "F&O Options");
    assert_eq!(v["data"]["charges"]["other_charges"]["transaction"], 350.3);
    assert_eq!(v["data"]["charges"]["other_charges"]["ipft"], 5.0);
    // ::test_an_exchange_with_no_levy_reports_none
    let (_, v) = h
        .api("/api/v1/charges", charges_order(json!({"exchange": "BSE"})))
        .await;
    assert_eq!(v["data"]["charges"]["other_charges"]["ipft"], 0.0);
    assert_eq!(v["data"]["charges"]["other_charges"]["transaction"], 4.69);
    // ::test_intraday_and_delivery_are_told_apart_by_the_product
    let (_, v) = h
        .api("/api/v1/charges", charges_order(json!({"product": "MIS"})))
        .await;
    assert_eq!(v["data"]["segment"], "Equity Intraday");
    assert_eq!(v["data"]["charges"]["taxes"]["stt"], 0.0);
    assert_eq!(v["data"]["charges"]["taxes"]["stamp_duty"], 4.0);

    // ::test_the_endpoint_refuses_a_malformed_request (the schema's shape)
    let (s, v) = h
        .api("/api/v1/charges", charges_order(json!({"price": 0})))
        .await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    assert_eq!(
        v,
        json!({"status": "error", "message": "{'price': ['Price must be a positive number.']}"})
    );
    for (change, fragment) in [
        (json!({"quantity": 1.5}), "Fractional quantity"),
        (json!({"exchange": "LSE"}), "exchange"),
        (
            json!({"symbol": "X".repeat(51)}),
            "Symbol must be between 1 and 50 characters.",
        ),
    ] {
        let (s, v) = h
            .api("/api/v1/charges", charges_order(change.clone()))
            .await;
        assert_eq!(s, StatusCode::BAD_REQUEST, "{change}");
        assert!(v["message"].as_str().unwrap().contains(fragment), "{v}");
    }
    let req = h.build(
        Method::POST,
        "/api/v1/charges",
        Some(charges_order(json!({}))),
        None,
        None,
    );
    let (s, _, b) = h.raw(req).await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    assert!(String::from_utf8(b).unwrap().contains("apikey"));
    // ::test_a_request_that_cannot_be_priced_is_refused_with_the_reason
    let (s, v) = h
        .api("/api/v1/charges", charges_order(json!({"symbol": "  "})))
        .await;
    assert_eq!(
        (s, v["message"].as_str()),
        (
            StatusCode::BAD_REQUEST,
            Some("Symbol must be between 1 and 50 characters")
        )
    );
    // ::test_a_symbol_that_is_not_in_the_master_contract_is_refused
    let (s, v) = h
        .api(
            "/api/v1/charges",
            charges_order(json!({"symbol": "NOSUCHSCRIP"})),
        )
        .await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    assert_eq!(
        v,
        json!({"status": "error", "message": "Symbol NOSUCHSCRIP not found on NSE"})
    );
    // ::test_an_index_cannot_be_ordered_so_it_has_no_charges
    let (_, v) = h
        .api(
            "/api/v1/charges",
            charges_order(json!({"symbol": "NIFTY", "exchange": "NSE_INDEX", "product": "MIS"})),
        )
        .await;
    assert_eq!(
        v["message"],
        "Orders cannot be placed on NSE_INDEX, so no charges apply to it"
    );
    // ::test_the_endpoint_passes_on_a_refused_key
    let mut body = charges_order(json!({}));
    body["apikey"] = json!("not-a-key");
    let req = h.build(Method::POST, "/api/v1/charges", Some(body), None, None);
    let (s, _, b) = h.raw(req).await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    assert_eq!(
        serde_json::from_slice::<Value>(&b).unwrap(),
        json!({"status": "error", "message": "Invalid openalgo apikey"})
    );
}

/// The charges of an order need a valid key and no broker: the web's
/// `verify_api_key` path, the same in live and analyzer mode.
#[tokio::test]
async fn api_v1_charges_needs_no_broker_session() {
    let h = H::new(false).await;
    let (s, v) = h.api("/api/v1/charges", charges_order(json!({}))).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(v["data"]["charges"]["total"], 172.28);
    h.analyze(true);
    let (_, w) = h.api("/api/v1/charges", charges_order(json!({}))).await;
    assert_eq!(w, v);
}
