//! RMoney order updates on the XTS Interactive socket (web
//! test/test_rmoney_order_adapter.py, openalgo#2849): the address, the
//! Engine.IO v3 ping, the `order` event in OpenAlgo's words, the session
//! refusal, and the account read from the profile when the login stored
//! none.

use super::order_feed::{order_update, XtsOrderFeed};
use crate::brokers::common::streaming::{BrokerFeed, FeedEvent, Message, PrepareError};
use crate::brokers::common::symbols::SymbolResolver;
use crate::security::Secret;
use axum::http::StatusCode;
use axum::{routing::get, Json, Router};
use serde_json::{json, Value};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

/// The order event of the XTS Interactive doc ("Socket Streaming" ->
/// "Orders"), as the web test carries it.
fn doc_order() -> Value {
    json!({
        "LoginID": "SYMP1",
        "ClientID": "SYMP1",
        "AppOrderID": 648468730,
        "ExchangeOrderID": "1005239196374108",
        "ExchangeSegment": "NSECM",
        "ExchangeInstrumentID": 16921,
        "OrderSide": "BUY",
        "OrderType": "LIMIT",
        "ProductType": "NRML",
        "TimeInForce": "DAY",
        "OrderPrice": 0,
        "OrderQuantity": 1,
        "OrderStatus": "New",
        "OrderAverageTradedPrice": 2615.8,
        "LeavesQuantity": 1,
        "CumulativeQuantity": 0,
        "CancelRejectReason": "",
        "MessageCode": 4,
    })
}

fn feed(base: &str, user: Option<&str>) -> XtsOrderFeed {
    XtsOrderFeed::new(
        &crate::brokers::rmoney::CONFIG,
        reqwest::Client::new(),
        base.to_string(),
        None,
        Secret::new("tok.en"),
        user.map(str::to_string),
        SymbolResolver::new(),
    )
}

/// A Socket.IO event as XTS sends it: the data as JSON text.
fn event(name: &str, payload: &Value) -> Message {
    let data = Value::String(payload.to_string());
    Message::Text(format!("42{}", json!([name, data])))
}

fn updates(events: Vec<FeedEvent>) -> Vec<crate::brokers::common::streaming::OrderUpdate> {
    events
        .into_iter()
        .filter_map(|e| match e {
            FeedEvent::OrderUpdate(u) => Some(u),
            _ => None,
        })
        .collect()
}

fn is_auth_failed(events: &[FeedEvent]) -> bool {
    matches!(events, [FeedEvent::AuthFailed(m)] if m.contains("Log in to RMoney again"))
}

fn is_close(events: &[FeedEvent]) -> bool {
    matches!(events, [FeedEvent::Reply(Message::Close(None))])
}

#[tokio::test]
async fn the_address_follows_the_interactive_socket_doc() {
    let mut f = feed("https://xts.rmoneyindia.co.in", Some("SYMP1"));
    f.prepare().await.ok().unwrap();
    let url = f.ws_request().unwrap().uri().to_string();
    assert!(
        url.starts_with("wss://xts.rmoneyindia.co.in/interactive/socket.io/?"),
        "{}",
        url
    );
    for part in [
        "token=tok.en",
        "userID=SYMP1",
        "apiType=INTERACTIVE",
        "EIO=3",
        "transport=websocket",
    ] {
        assert!(url.contains(part), "{} in {}", part, url);
    }
}

#[test]
fn the_client_pings_engine_io_v3() {
    let f = feed("https://x", Some("SYMP1"));
    let (every, frame) = f.heartbeat().unwrap();
    assert!(every.as_secs() > 0 && every.as_secs() < 25);
    assert_eq!(frame, Message::Text("2".into()));
}

#[test]
fn the_order_event_maps_to_openalgo_words() {
    let mut f = feed("https://x", Some("SYMP1"));
    let u = updates(f.parse(&event("order", &doc_order())));
    assert_eq!(u.len(), 1);
    let u = &u[0];
    assert_eq!(u.orderid, "648468730");
    // The master does not know the token here: the broker's symbol (none
    // in the doc's event) is kept, as the web's lookup falls back.
    assert_eq!(u.symbol, "");
    assert_eq!(u.exchange, "NSE");
    assert_eq!(u.action, "BUY");
    assert_eq!(u.quantity, 1);
    assert_eq!(u.price, 0.0);
    assert_eq!(u.trigger_price, 0.0);
    assert_eq!(u.pricetype, "LIMIT");
    assert_eq!(u.product, "NRML");
    assert_eq!(u.order_status, "open");
    assert_eq!(u.filled_quantity, 0);
    assert_eq!(u.pending_quantity, 1);
    assert_eq!(u.average_price, 2615.8);
    assert_eq!(u.rejection_reason, "");
}

#[test]
fn a_payload_already_decoded_is_accepted() {
    let mut f = feed("https://x", Some("SYMP1"));
    let frame = Message::Text(format!("42{}", json!(["order", doc_order()])));
    assert_eq!(updates(f.parse(&frame))[0].orderid, "648468730");
}

#[test]
fn every_working_state_is_open() {
    let s = SymbolResolver::new();
    for (status, expected) in [
        ("New", "open"),
        ("PendingNew", "open"),
        ("Open", "open"),
        ("PartiallyFilled", "open"),
        ("Replaced", "open"),
        ("PendingReplace", "open"),
        ("PendingCancel", "open"),
        ("Filled", "complete"),
        ("Rejected", "rejected"),
        ("Cancelled", "cancelled"),
    ] {
        let mut o = doc_order();
        o["OrderStatus"] = json!(status);
        assert_eq!(
            order_update(&o, &s).unwrap().order_status,
            expected,
            "{}",
            status
        );
    }
}

#[test]
fn a_filled_stop_order_on_nfo() {
    let mut o = doc_order();
    for (k, v) in [
        ("ExchangeSegment", json!("NSEFO")),
        ("OrderSide", json!("SELL")),
        ("OrderType", json!("StopLimit")),
        ("ProductType", json!("MIS")),
        ("OrderPrice", json!("101.5")),
        ("OrderStopPrice", json!(100)),
        ("OrderQuantity", json!(75)),
        ("CumulativeQuantity", json!(75)),
        ("LeavesQuantity", json!(0)),
        ("OrderAverageTradedPrice", json!("101.45")),
        ("OrderStatus", json!("Filled")),
        ("TradingSymbol", json!("NIFTY 25NOV2025 CE 26000")),
    ] {
        o[k] = v;
    }
    let u = order_update(&o, &SymbolResolver::new()).unwrap();
    assert_eq!(u.exchange, "NFO");
    assert_eq!(u.action, "SELL");
    assert_eq!(u.pricetype, "SL");
    assert_eq!(u.product, "MIS");
    assert_eq!(u.price, 101.5);
    assert_eq!(u.trigger_price, 100.0);
    assert_eq!(u.filled_quantity, 75);
    assert_eq!(u.pending_quantity, 0);
    assert_eq!(u.average_price, 101.45);
    assert_eq!(u.order_status, "complete");
}

#[test]
fn the_rejection_reason_only_on_a_rejection() {
    let s = SymbolResolver::new();
    let mut o = doc_order();
    o["OrderStatus"] = json!("Rejected");
    o["CancelRejectReason"] = json!("RMS: margin");
    assert_eq!(
        order_update(&o, &s).unwrap().rejection_reason,
        "RMS: margin"
    );
    o["OrderStatus"] = json!("Cancelled");
    o["CancelRejectReason"] = json!("user");
    assert_eq!(order_update(&o, &s).unwrap().rejection_reason, "");
}

#[test]
fn empty_broker_fields_are_not_filled_in() {
    let o =
        json!({"AppOrderID": "5", "ExchangeSegment": "BSECD", "OrderType": "", "OrderStatus": ""});
    let u = order_update(&o, &SymbolResolver::new()).unwrap();
    assert_eq!(u.exchange, "BSECD");
    assert_eq!(u.pricetype, "");
    assert_eq!(u.product, "");
    assert_eq!(u.order_status, "");
    assert_eq!(u.average_price, 0.0);
}

#[test]
fn other_frames_publish_nothing() {
    let mut f = feed("https://x", Some("SYMP1"));
    let frames = vec![
        Message::Text(
            r#"0{"sid":"abc","upgrades":[],"pingInterval":25000,"pingTimeout":20000}"#.into(),
        ),
        Message::Text("40".into()),
        Message::Text("3".into()),
        event("joined", &json!("Socket joined")),
        event("trade", &doc_order()),
        event("position", &json!({"x": 1})),
        Message::Text(format!("42{}", json!(["order", "not json"]))),
        event("order", &json!({"OrderStatus": "New"})),
        Message::Text("42not json".into()),
    ];
    for frame in frames {
        assert!(f.parse(&frame).is_empty(), "{:?}", frame);
    }
}

#[test]
fn a_refused_session_stops_until_the_next_login() {
    let mut f = feed("https://x", Some("SYMP1"));
    // The frame every reachable XTS host sent for a dead token.
    let frame = Message::Text(
        r#"42["socketError","{\"type\":\"error\",\"code\":\"e-socket-0003\",\"description\":\"Your session has been expired\"}"]"#
            .into(),
    );
    assert!(is_auth_failed(&f.parse(&frame)));
    assert!(is_auth_failed(&f.parse(&event("logout", &json!("")))));
}

#[test]
fn another_socket_error_or_a_server_close_reconnects() {
    let mut f = feed("https://x", Some("SYMP1"));
    let busy = event(
        "socketError",
        &json!({"type": "error", "code": "e-x", "description": "busy"}),
    );
    assert!(is_close(&f.parse(&busy)));
    assert!(is_close(&f.parse(&Message::Text("1".into()))));
    assert!(is_close(&f.parse(&Message::Text("41".into()))));
}

/// A fake `/interactive/user/profile` answering `status` and `body`,
/// counting its calls.
async fn profile_server(status: StatusCode, body: Value) -> (String, Arc<AtomicUsize>) {
    let calls = Arc::new(AtomicUsize::new(0));
    let seen = calls.clone();
    let app = Router::new().route(
        "/interactive/user/profile",
        get(move |headers: axum::http::HeaderMap| {
            let seen = seen.clone();
            let body = body.clone();
            async move {
                seen.fetch_add(1, Ordering::SeqCst);
                assert_eq!(headers.get("authorization").unwrap(), "tok.en");
                (status, Json(body))
            }
        }),
    );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });
    (base, calls)
}

#[tokio::test]
async fn the_account_comes_from_the_profile_when_the_login_stored_none() {
    let (base, calls) = profile_server(
        StatusCode::OK,
        json!({"type": "success", "result": {"ClientId": "AB123"}}),
    )
    .await;
    let mut f = feed(&base, None);
    f.prepare().await.ok().unwrap();
    f.prepare().await.ok().unwrap();
    assert!(f
        .ws_request()
        .unwrap()
        .uri()
        .to_string()
        .contains("userID=AB123"));
    assert_eq!(calls.load(Ordering::SeqCst), 1, "read once");
}

#[tokio::test]
async fn a_profile_refusing_the_token_stops_the_feed() {
    let (base, _) = profile_server(
        StatusCode::BAD_REQUEST,
        json!({"type": "error", "code": "e-token-0001", "description": "Invalid Token"}),
    )
    .await;
    let mut f = feed(&base, None);
    assert!(matches!(
        f.prepare().await,
        Err(PrepareError::AuthFailed(_))
    ));
}

#[tokio::test]
async fn a_profile_outage_is_tried_again() {
    let (base, _) = profile_server(StatusCode::BAD_GATEWAY, json!("not an object")).await;
    let mut f = feed(&base, None);
    assert!(matches!(f.prepare().await, Err(PrepareError::Unavailable)));
}
