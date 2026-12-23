//! Audit C02 through the production source: a subscribe is acknowledged
//! only once the managers took it. The room on the broker connection is
//! counted across every consumer, a batch that crosses it starts what fits
//! and refuses the rest per item, and a deep book whose socket is down or
//! refused streams the main feed's levels, as the web's adapters fall back.

use crate::feed_support;

use feed_support::{brokers, eventually, Client, API_KEY, BROKER, USER_ID};
use futures_util::{SinkExt, StreamExt};
use openalgo_desktop_lib::brokers::common::streaming::{FeedMode, FeedSubscription};
use openalgo_desktop_lib::brokers::common::symbols::{SymToken, SymbolResolver};
use openalgo_desktop_lib::brokers::fyers::FyersBroker;
use openalgo_desktop_lib::brokers::mock::MockFeed;
use openalgo_desktop_lib::brokers::Broker;
use openalgo_desktop_lib::feed::auth::StaticAuth;
use openalgo_desktop_lib::feed::bridge::{BrokerBridge, DeepFeed};
use openalgo_desktop_lib::feed::{start, FeedConfig as ServerConfig, FeedDeps, FeedHandle};
use openalgo_desktop_lib::websocket::{FeedConfig, FeedStatus, WebSocketManager};
use serde_json::{json, Value};
use std::sync::Arc;
use std::time::Duration;
use tokio::net::TcpListener;
use tokio_tungstenite::tungstenite::Message;

fn row(symbol: &str, token: &str) -> SymToken {
    SymToken {
        symbol: symbol.into(),
        brsymbol: symbol.into(),
        name: symbol.into(),
        exchange: "NSE".into(),
        brexchange: "NSE".into(),
        token: token.into(),
        expiry: String::new(),
        strike: 0.0,
        lot_size: 1,
        instrument_type: "EQ".into(),
        tick_size: 0.05,
    }
}

fn symbols() -> SymbolResolver {
    let s = SymbolResolver::new();
    s.load(vec![
        row("RELIANCE", "738561"),
        row("SBIN", "779521"),
        row("INFY", "408065"),
    ]);
    s
}

async fn serve(bridge: &Arc<BrokerBridge>) -> FeedHandle {
    serve_as(bridge, BROKER).await
}

async fn serve_as(bridge: &Arc<BrokerBridge>, broker: &str) -> FeedHandle {
    bridge.start();
    start(
        ServerConfig {
            port: 0,
            ..ServerConfig::default()
        },
        FeedDeps {
            source: bridge.clone(),
            auth: Arc::new(StaticAuth {
                api_key: API_KEY.into(),
                user_id: USER_ID.into(),
                broker: Some(broker.into()),
            }),
            orders: None,
            supported_brokers: brokers(),
        },
    )
    .await
    .expect("feed server starts on an ephemeral port")
}

async fn client(h: &FeedHandle) -> Client {
    let mut c = Client::connect(&format!("ws://{}", h.local_addr())).await;
    c.auth().await;
    c
}

fn subscribe(symbols: &[&str], mode: Value, depth: u8) -> Value {
    let items: Vec<Value> = symbols
        .iter()
        .map(|s| json!({"symbol": s, "exchange": "NSE"}))
        .collect();
    json!({"action": "subscribe", "mode": mode, "depth": depth, "symbols": items})
}

fn statuses(ack: &Value) -> Vec<String> {
    ack["subscriptions"]
        .as_array()
        .map(|a| {
            a.iter()
                .map(|i| i["status"].as_str().unwrap_or("").to_string())
                .collect()
        })
        .unwrap_or_default()
}

/// The core probe's CAP_WIRE_ACK, the other way round: with room for two
/// instruments, a request for three starts two and refuses the third in
/// the same acknowledgement (it answered every item success and streamed
/// none); another client and an internal consumer use the same room.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_room_is_shared_and_a_batch_past_it_starts_what_fits() {
    let manager = Arc::new(WebSocketManager::with_config(FeedConfig {
        max_instruments: 2,
        ..FeedConfig::default()
    }));
    let bridge = BrokerBridge::new(manager.clone(), symbols());
    let h = serve(&bridge).await;
    let mut a = client(&h).await;

    let ack = a
        .request(subscribe(&["RELIANCE", "SBIN", "INFY"], json!(1), 5))
        .await;
    assert_eq!(ack["status"], "partial", "{}", ack);
    assert_eq!(statuses(&ack), ["success", "success", "error"]);
    let refused = &ack["subscriptions"][2];
    assert_eq!(refused["symbol"], "INFY");
    assert!(
        refused["message"].as_str().is_some_and(|m| m
            == "Maximum capacity reached: 1 connections \u{d7} 2 symbols \
                = 2 symbols. Currently subscribed to 2 symbols."),
        "{}",
        refused
    );
    assert_eq!(manager.instrument_count(), 2);
    assert_eq!(h.stats().client_subscriptions, 2);

    // Another client: a held instrument fits, a new one does not.
    let mut b = client(&h).await;
    let ack = b.request(subscribe(&["INFY", "SBIN"], json!(2), 5)).await;
    assert_eq!(statuses(&ack), ["error", "success"], "{}", ack);

    // A strategy or the sandbox takes the room freed by a release.
    let ack = a
        .request(json!({"action": "unsubscribe", "mode": 1,
        "symbols": [{"symbol": "RELIANCE", "exchange": "NSE"}]}))
        .await;
    assert_eq!(ack["status"], "success", "{}", ack);
    assert!(eventually(Duration::from_secs(5), || manager.instrument_count() == 1).await);
    let internal = FeedSubscription {
        symbol: "INFY".into(),
        exchange: "NSE".into(),
        token: "408065".into(),
        brsymbol: "INFY".into(),
        brexchange: "NSE".into(),
        mode: FeedMode::Ltp,
        depth: 5,
    };
    manager
        .subscribe(vec![internal])
        .await
        .expect("room for one");
    let ack = b.request(subscribe(&["RELIANCE"], json!(1), 5)).await;
    assert_eq!(statuses(&ack), ["error"], "{}", ack);
    assert_eq!(manager.instrument_count(), 2);

    h.stop().await;
    bridge.stop().await;
}

/// A broker socket that accepts the connection and then refuses the
/// session (`{"auth": "denied"}` to `MockFeed`).
async fn refusing_broker() -> (String, tokio::task::JoinHandle<()>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("a port");
    let url = format!("ws://{}", listener.local_addr().expect("bound"));
    let task = tokio::spawn(async move {
        let Ok((tcp, _)) = listener.accept().await else {
            return;
        };
        let Ok(ws) = tokio_tungstenite::accept_async(tcp).await else {
            return;
        };
        let (mut w, mut r) = ws.split();
        let _ = w
            .send(Message::Text(json!({"auth": "denied"}).to_string()))
            .await;
        while r.next().await.is_some() {}
    });
    (url, task)
}

/// Where `symbol` is held on the main feed, at Depth: its depth.
fn main_depth(bridge: &BrokerBridge, symbol: &str) -> Option<u8> {
    bridge
        .applied()
        .iter()
        .find(|s| s.symbol == symbol && s.mode == FeedMode::Depth)
        .map(|s| s.depth)
}

/// The deep book's socket is its own (Dhan 20, Fyers 50). One that did not
/// start, or that the broker refused, serves Depth at its levels from the
/// main feed's 5 levels, acknowledged as the broker's web adapter does
/// (lead decision 2026-11-09: web Fyers falls back to the 5-level feed when
/// its TBT socket is unavailable, web Dhan through its fallback monitor),
/// and the main feed's quotes are untouched.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_deep_book_whose_socket_is_down_streams_the_main_feeds_depth() {
    let depth = Arc::new(WebSocketManager::new());
    let bridge = BrokerBridge::with_deep_managers(
        Arc::new(WebSocketManager::new()),
        [depth.clone(), Arc::new(WebSocketManager::new())],
        symbols(),
    );
    bridge.set_depth_capability(Arc::new(|_| vec![5, 20]));
    let twenty = DeepFeed::streams(20);
    bridge.set_deep_feed(
        0,
        DeepFeed {
            started: false,
            ..twenty
        },
    );
    let h = serve(&bridge).await;
    let mut c = client(&h).await;

    let ack = c.request(subscribe(&["SBIN"], json!("Depth"), 20)).await;
    assert_eq!(statuses(&ack), ["success"], "{}", ack);
    assert_eq!(ack["subscriptions"][0]["depth"], 20);
    assert!(
        eventually(Duration::from_secs(5), || main_depth(&bridge, "SBIN")
            == Some(5))
        .await
    );
    assert!(bridge.applied_deep().is_empty());

    // A depth socket the broker refused, the main feed untouched.
    bridge.reset();
    bridge.set_depth_capability(Arc::new(|_| vec![5, 20]));
    bridge.set_deep_feed(0, twenty);
    let (url, broker) = refusing_broker().await;
    depth
        .connect(Box::new(MockFeed::new(url)))
        .await
        .expect("connects");
    assert!(
        eventually(Duration::from_secs(5), || matches!(
            depth.status(),
            FeedStatus::AuthFailed { .. }
        ))
        .await,
        "{:?}",
        depth.status()
    );
    let ack = c
        .request(subscribe(&["RELIANCE"], json!("Depth"), 20))
        .await;
    assert_eq!(statuses(&ack), ["success"], "{}", ack);
    let ack = c.request(subscribe(&["RELIANCE"], json!("Quote"), 5)).await;
    assert_eq!(statuses(&ack), ["success"], "{}", ack);
    assert!(
        eventually(Duration::from_secs(5), || main_depth(&bridge, "RELIANCE")
            == Some(5))
        .await
    );
    assert!(bridge.applied_deep().is_empty());

    h.stop().await;
    bridge.stop().await;
    depth.disconnect().await.expect("stops");
    broker.abort();
}

/// Web broker/angel/streaming/angel_adapter.py:360: Angel's adapter
/// refuses a Depth subscribe at anything but 5 levels, before it looks the
/// symbol up; it was acknowledged here as 5 levels. The error item carries
/// the adapter's own words, and nothing is held.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_depth_the_brokers_web_adapter_refuses_is_refused() {
    let h = feed_support::start_full(
        openalgo_desktop_lib::feed::FakeSource::new(feed_support::known()),
        openalgo_desktop_lib::feed::orders::OrderRelay::new(),
        Some("angel"),
        |_| {},
    )
    .await;
    let mut c = Client::connect(&h.url).await;
    c.auth().await;
    let ack = c
        .request(subscribe(&["RELIANCE", "SBIN"], json!("Depth"), 20))
        .await;
    assert_eq!(ack["status"], "partial", "{}", ack);
    for item in ack["subscriptions"].as_array().expect("items") {
        assert_eq!(item["status"], "error", "{}", item);
        assert_eq!(item["message"], "Invalid depth level 20. Must be 5");
        assert_eq!(item["broker"], "angel");
    }
    assert_eq!(h.source.active_count(), 0);
    let ack = c.request(subscribe(&["RELIANCE"], json!("Depth"), 5)).await;
    assert_eq!(statuses(&ack), ["success"], "{}", ack);
    h.handle.stop().await;
}

/// Web openalgo#2735 (test_the_101st_symbol_is_refused_with_counts, through
/// the proxy): on Fyers Standard the 101st symbol is refused in the reply,
/// as an error item carrying the adapter's FYERS_PLAN_LIMIT words, and the
/// reply is partial; a symbol held already still answers success.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_101st_symbol_on_fyers_standard_is_refused_in_the_reply() {
    let names: Vec<String> = (0..=100).map(|i| format!("S{i}")).collect();
    let resolver = SymbolResolver::new();
    resolver.load(
        names
            .iter()
            .enumerate()
            .map(|(i, n)| row(n, &(1000 + i).to_string()))
            .collect(),
    );
    let manager = Arc::new(WebSocketManager::with_config(FeedConfig {
        max_instruments: 5000,
        ..FeedConfig::default()
    }));
    manager.set_room(FyersBroker::new(SymbolResolver::new()).feed_room());
    let bridge = BrokerBridge::new(manager.clone(), resolver);
    let h = serve_as(&bridge, "fyers").await;
    let mut c = client(&h).await;

    let first: Vec<&str> = names[..100].iter().map(String::as_str).collect();
    let ack = c.request(subscribe(&first, json!(1), 5)).await;
    assert_eq!(ack["status"], "success", "{}", ack);
    assert_eq!(manager.instrument_count(), 100);

    let ack = c.request(subscribe(&["S100", "S0"], json!(1), 5)).await;
    assert_eq!(ack["status"], "partial", "{}", ack);
    assert_eq!(statuses(&ack), ["error", "success"], "{}", ack);
    assert_eq!(
        ack["subscriptions"][0],
        json!({
            "symbol": "S100",
            "exchange": "NSE",
            "status": "error",
            "message": "Fyers Standard plan streams at most 100 symbols per user, all \
                connections together. 100 are in use, so NSE:S100 was not subscribed. \
                Unsubscribe other symbols or choose Prime on Broker Configuration if your \
                Fyers API subscription is Prime.",
            "broker": "fyers",
        })
    );
    assert_eq!(manager.instrument_count(), 100);

    h.stop().await;
    bridge.stop().await;
}
