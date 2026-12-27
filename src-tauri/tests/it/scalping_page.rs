//! What the scalping page and the server agree on about the mode: a request
//! acts only in the mode its page showed, an entry's answer names the side it
//! went to, so that its stop can go to the same one, and a list names the mode
//! it is for.

use crate::api_v1_support::H;
use axum::body::Body;
use axum::http::{Method, Request, StatusCode};
use openalgo_desktop_lib::brokers::mock::{MockCall, PlaceGate};
use openalgo_desktop_lib::brokers::types::Position;
use serde_json::{json, Value};
use std::net::{IpAddr, Ipv4Addr};
use std::sync::Arc;

const OPT: &str = "NIFTY06OCT2622000CE";

/// A signed-in page: the app with the mock broker, and the page's cookie
/// and CSRF token.
struct Page {
    h: H,
    cookie: String,
    csrf: String,
}

impl Page {
    async fn open() -> Self {
        let h = H::new().await;
        let s = h.ctx.sessions.create(h.ctx.now());
        h.ctx
            .sessions
            .update(&s.id, |x| x.user = Some("trader".into()));
        Self {
            cookie: format!("session={}", s.id),
            csrf: s.csrf_token,
            h,
        }
    }

    async fn send(&self, method: Method, path: &str, body: Option<Value>) -> (StatusCode, Value) {
        let r = Request::builder()
            .method(method)
            .uri(path)
            .header("accept", "application/json")
            .header("content-type", "application/json")
            .header("cookie", &self.cookie)
            .header("x-csrftoken", &self.csrf)
            .body(body.map_or_else(Body::empty, |b| Body::from(b.to_string())))
            .unwrap();
        let (s, _, b) = self.h.send_from(r, IpAddr::V4(Ipv4Addr::LOCALHOST)).await;
        (s, serde_json::from_slice(&b).unwrap_or(Value::Null))
    }

    async fn post(&self, path: &str, body: Value) -> (StatusCode, Value) {
        self.send(Method::POST, path, Some(body)).await
    }

    /// The stops the page lists in the mode the server is in.
    async fn stops(&self) -> Vec<Value> {
        let (_, b) = self.send(Method::GET, "/scalping/api/sl", None).await;
        b["data"].as_array().cloned().unwrap_or_default()
    }

    /// The quantities sent to the broker, in order.
    fn sent(&self) -> Vec<i64> {
        self.h
            .mock
            .calls()
            .into_iter()
            .filter_map(|c| match c {
                MockCall::PlaceOrder(o) => Some(o.quantity),
                _ => None,
            })
            .collect()
    }

    /// How often every open order at the broker was cancelled.
    fn cancel_alls(&self) -> usize {
        let calls = self.h.mock.calls();
        calls
            .iter()
            .filter(|c| matches!(c, MockCall::CancelAll))
            .count()
    }
}

fn long(quantity: i32) -> Position {
    Position {
        symbol: OPT.into(),
        exchange: "NFO".into(),
        product: "NRML".into(),
        quantity,
        average_price_basis: None,
        overnight_quantity: 0,
        average_price: 100.0,
        ltp: 100.0,
        pnl: 0.0,
        realized_pnl: 0.0,
        unrealized_pnl: 0.0,
        buy_quantity: quantity,
        buy_value: 0.0,
        sell_quantity: 0,
        sell_value: 0.0,
    }
}

/// `fields` on the test contract, as the page sends them.
fn leg(fields: Value) -> Value {
    let mut body = json!({"symbol": OPT, "exchange": "NFO", "product": "NRML"});
    for (k, v) in fields.as_object().unwrap() {
        body[k] = v.clone();
    }
    body
}

fn with_mode(mut body: Value, mode: &str) -> Value {
    body["mode"] = json!(mode);
    body
}

/// The mode can be switched elsewhere (Telegram, the API, an AI client)
/// while a page still shows the other one. Its Close would then be a real
/// SELL for a sandbox position the broker never held, so nothing is sent or
/// saved and the page is told which mode OpenAlgo is in.
#[tokio::test]
async fn a_request_from_a_page_showing_the_other_mode_sends_and_saves_nothing() {
    const LIVE_NOW: &str = "OpenAlgo is in Live mode now, and this page still showed Analyzer. Nothing was sent. Check the page and try again.";
    const ANALYZER_NOW: &str = "OpenAlgo is in Analyzer mode now, and this page still showed Live. Nothing was sent. Check the page and try again.";
    let p = Page::open().await;
    let store = &p.h.ctx.scalping.store;
    for mode in ["live", "analyze"] {
        store.track(OPT, "NFO", "NRML", mode).unwrap();
    }
    *p.h.mock.positions.lock() = Some(Ok(vec![long(65)]));
    let stop = leg(json!({"side": "BUY", "quantity": 65, "entry_price": 100, "initial_sl": 95}));
    let (s, b) = p.post("/scalping/api/sl", stop.clone()).await;
    assert_eq!(s, StatusCode::OK, "{}", b);

    let order = leg(json!({"action": "BUY", "quantity": 65}));
    let exit = leg(json!({"action": "SELL", "quantity": 65}));
    let moved = leg(json!({"side": "BUY", "quantity": 65, "initial_sl": 90}));
    let requests = [
        (Method::POST, "/scalping/api/order", order),
        (Method::POST, "/scalping/api/close_leg", exit),
        (Method::POST, "/scalping/api/close_all", json!({})),
        (Method::POST, "/scalping/api/cancel_all", json!({})),
        (Method::POST, "/scalping/api/sl", moved),
        (Method::DELETE, "/scalping/api/sl", leg(json!({}))),
    ];
    let mut carried_out = Vec::new();
    for (analyzing, shown, stored, told) in [
        (false, "analyze", "live", LIVE_NOW),
        (true, "live", "analyze", ANALYZER_NOW),
    ] {
        p.h.analyze(analyzing);
        let refusal = json!({"status": "error", "message": told, "mode": stored});
        for (method, path, body) in &requests {
            let body = with_mode(body.clone(), shown);
            let (s, b) = p.send(method.clone(), path, Some(body)).await;
            let mut refusal = refusal.clone();
            if !path.ends_with("/sl") {
                refusal["unannounced"] = json!(true);
            }
            if s != StatusCode::CONFLICT || b != refusal {
                carried_out.push(format!("{} {} in {}: {} {}", method, path, stored, s, b));
            }
        }
    }
    assert!(carried_out.is_empty(), "{:#?}", carried_out);
    assert!(p.sent().is_empty(), "no order left for the broker");
    assert_eq!(p.cancel_alls(), 0, "no order was cancelled");
    assert!(p.stops().await.is_empty(), "no sandbox stop was saved");
    p.h.analyze(false);
    let stops = p.stops().await;
    assert_eq!(stops.len(), 1, "the Live stop was not removed");
    assert_eq!(stops[0]["initial_sl"], 95.0, "nor moved");
    p.h.shutdown().await;
}

/// A page in the right mode, and a caller that names none or sends no body,
/// act as before.
#[tokio::test]
async fn a_request_in_the_stored_mode_or_without_one_is_carried_out() {
    let p = Page::open().await;
    *p.h.mock.positions.lock() = Some(Ok(vec![long(130)]));
    let entry = leg(json!({"action": "BUY", "quantity": 130}));
    let exit = leg(json!({"action": "SELL", "quantity": 65}));
    for (path, body) in [
        ("/scalping/api/order", entry),
        ("/scalping/api/close_leg", with_mode(exit.clone(), "live")),
    ] {
        let (s, b) = p.post(path, body).await;
        assert_eq!(s, StatusCode::OK, "{}", b);
    }
    assert_eq!(p.sent(), vec![130, 65]);
    for body in [None, Some(json!({})), Some(json!({"mode": "live"}))] {
        for path in ["/scalping/api/close_all", "/scalping/api/cancel_all"] {
            let (s, b) = p.send(Method::POST, path, body.clone()).await;
            assert_eq!(s, StatusCode::OK, "{} {:?}: {}", path, body, b);
        }
    }
    assert_eq!(p.cancel_alls(), 3);
    let sent = p.sent();
    let (s, b) = p
        .post("/scalping/api/close_leg", with_mode(exit, "paper"))
        .await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    assert_eq!(b["message"], "Invalid mode: paper");
    assert_eq!(p.sent(), sent);
    p.h.shutdown().await;
}

/// The predefined stop is saved only after its entry was answered. Saved
/// for the mode stored at that moment, a Live entry's stop went to the
/// sandbox when the mode was switched in between, was answered as saved, and
/// the real position had none.
#[tokio::test]
async fn the_stop_of_a_live_entry_is_never_saved_for_the_sandbox() {
    let p = Page::open().await;
    let gate = Arc::new(PlaceGate::default());
    *p.h.mock.place_gate.lock() = Some(gate.clone());
    let entry = with_mode(leg(json!({"action": "BUY", "quantity": 65})), "live");
    let switch = async {
        gate.entered.notified().await;
        p.h.analyze(true);
        gate.release.notify_one();
    };
    let ((s, b), ()) = tokio::join!(p.post("/scalping/api/order", entry), switch);
    assert_eq!(s, StatusCode::OK, "{}", b);
    assert_eq!(b["mode"], "live", "the side the entry went to: {}", b);

    let went_to = b["mode"].as_str().unwrap_or_default();
    let stop = leg(json!({"side": "BUY", "quantity": 65, "entry_price": 100, "initial_sl": 95}));
    let (s, b) = p
        .post("/scalping/api/sl", with_mode(stop.clone(), went_to))
        .await;
    assert_eq!(s, StatusCode::CONFLICT, "{}", b);
    assert!(p.stops().await.is_empty(), "nothing saved for the sandbox");
    // Only the entry's mode prevents it: a save that names none goes to the
    // stored mode.
    let (s, b) = p.post("/scalping/api/sl", stop).await;
    assert_eq!(s, StatusCode::OK, "{}", b);
    assert_eq!(p.stops().await[0]["mode"], "analyze");
    p.h.shutdown().await;
}

#[tokio::test]
async fn a_sandbox_entrys_answer_names_the_sandbox() {
    let p = Page::open().await;
    p.h.analyze(true);
    let entry = with_mode(leg(json!({"action": "BUY", "quantity": 65})), "analyze");
    let (s, b) = p.post("/scalping/api/order", entry).await;
    assert_eq!(s, StatusCode::OK, "{}", b);
    assert_eq!(b["mode"], "analyze", "{}", b);
    assert!(p.sent().is_empty(), "nothing went to the broker");
    p.h.shutdown().await;
}

/// The page keeps each list under the mode it shows. One it asked for just as
/// the mode was switched has to say whose it is, an empty one too, or the
/// sandbox's list is taken for the Live one.
#[tokio::test]
async fn the_scalping_list_and_the_stops_name_their_mode() {
    let p = Page::open().await;
    for (analyzing, stored) in [(false, "live"), (true, "analyze")] {
        p.h.analyze(analyzing);
        for path in ["/scalping/api/tracked", "/scalping/api/sl"] {
            let (s, b) = p.send(Method::GET, path, None).await;
            assert_eq!(s, StatusCode::OK, "{}", b);
            let want = json!({"status": "success", "data": [], "mode": stored});
            assert_eq!(b, want, "{}", path);
        }
    }
    p.h.shutdown().await;
}
