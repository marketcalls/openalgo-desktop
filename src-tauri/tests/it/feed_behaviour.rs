//! Feed server behaviour beyond the recorded transcripts: reference counting
//! across clients, bounded memory for slow consumers, order-update fan-out
//! from the event bus, throttling, connection and message limits, shutdown.

use crate::feed_support;

use feed_support::*;
use futures_util::SinkExt;
use openalgo_desktop_lib::events::{Event, EventBus};
use openalgo_desktop_lib::feed::orders::OrderRelay;
use openalgo_desktop_lib::feed::source::{DepthBook, DepthLevel, QuoteFields};
use openalgo_desktop_lib::feed::{FakeSource, InstrumentKey, MarketUpdate, Mode};
use rand::{Rng, SeedableRng};
use serde_json::{json, Value};
use std::collections::{BTreeSet, HashMap};
use std::time::Duration;

fn sym(i: usize) -> InstrumentKey {
    InstrumentKey::new(format!("SYM{}", i), "NSE")
}

fn depth_update(key: InstrumentKey, ltp: f64, levels: usize) -> MarketUpdate {
    let lv = |p: f64| DepthLevel {
        price: p,
        quantity: 100,
        orders: Some(3),
    };
    MarketUpdate {
        key,
        mode: Mode::Depth,
        ltp,
        ltt: Some(1_791_000_000_000),
        timestamp: 1_791_000_000_000,
        quote: Some(QuoteFields {
            volume: Some(1000),
            open: Some(1.0),
            high: Some(2.0),
            low: Some(0.5),
            close: Some(1.5),
            ..Default::default()
        }),
        depth: Some(DepthBook {
            buy: (0..levels).map(|i| lv(ltp - i as f64 * 0.05)).collect(),
            sell: (0..levels).map(|i| lv(ltp + i as f64 * 0.05)).collect(),
            ..Default::default()
        }),
        exact_mode: false,
        token: None,
        broker_symbol: None,
        deep: Vec::new(),
    }
}

fn source_depth(mode: Mode, depth: u8) -> u8 {
    if mode == Mode::Depth {
        depth
    } else {
        5
    }
}

/// Twenty clients subscribe, re-subscribe, unsubscribe, unsubscribe_all and
/// disconnect abruptly in a seeded random order. After every step the
/// source's active set equals the union of what live clients hold, and each
/// source key was subscribed at most once at a time.
#[tokio::test]
async fn refcount_matches_union_of_live_clients() {
    let h = start_with(FakeSource::permissive(), |_| {}).await;
    let mut rng = rand::rngs::StdRng::seed_from_u64(7);
    const N: usize = 20;
    let mut clients: Vec<Option<Client>> = Vec::new();
    let mut held: Vec<HashMap<(usize, Mode), u8>> = vec![HashMap::new(); N];
    for _ in 0..N {
        let mut c = Client::connect(&h.url).await;
        c.auth().await;
        clients.push(Some(c));
    }
    let modes = [Mode::Ltp, Mode::Quote, Mode::Depth];
    let depths = [5u8, 20, 30, 50];

    for step in 0..600 {
        let i = rng.gen_range(0..N);
        let Some(c) = clients[i].as_mut() else {
            continue;
        };
        match rng.gen_range(0..10) {
            0..=4 => {
                let s = rng.gen_range(0..6);
                let m = modes[rng.gen_range(0..3)];
                let d = depths[rng.gen_range(0..4)];
                let v = c
                    .request(json!({"action": "subscribe", "symbols": [{"symbol": sym(s).symbol, "exchange": "NSE"}], "mode": m as u8, "depth": d}))
                    .await;
                assert_eq!(v["status"], "success", "{}", v);
                held[i].insert((s, m), d);
            }
            5..=6 => {
                let s = rng.gen_range(0..6);
                let m = modes[rng.gen_range(0..3)];
                let v = c
                    .request(json!({"action": "unsubscribe", "symbols": [{"symbol": sym(s).symbol, "exchange": "NSE", "mode": m.label()}]}))
                    .await;
                assert_eq!(v["status"], "success", "{}", v);
                held[i].remove(&(s, m));
            }
            7 => {
                let v = c.request(json!({"action": "unsubscribe_all"})).await;
                assert_eq!(v["type"], "unsubscribe");
                assert_eq!(
                    v["successful"].as_array().map(Vec::len),
                    Some(held[i].len())
                );
                held[i].clear();
            }
            _ => {
                // Abrupt disconnect: drop the socket without a close frame,
                // then reconnect a fresh client in the same slot.
                clients[i] = None;
                held[i].clear();
                let mut c = Client::connect(&h.url).await;
                c.auth().await;
                clients[i] = Some(c);
            }
        }
        let expected: BTreeSet<(InstrumentKey, Mode, u8)> = held
            .iter()
            .flat_map(|m| m.iter())
            .map(|((s, m), d)| (sym(*s), *m, source_depth(*m, *d)))
            .collect();
        let ok = eventually(Duration::from_secs(5), || {
            h.source.active().into_iter().collect::<BTreeSet<_>>() == expected
        })
        .await;
        assert!(
            ok,
            "step {}: source {:?} expected {:?}",
            step,
            h.source.active(),
            expected
        );
    }
    assert!(
        h.source.violations().is_empty(),
        "{:?}",
        h.source.violations()
    );
    clients.clear();
    assert!(
        eventually(Duration::from_secs(5), || h.source.active_count() == 0
            && h.handle.stats().clients == 0)
        .await
    );
    assert_eq!(h.handle.stats().instruments, 0);
    assert_eq!(h.handle.stats().source_keys, 0);
    assert!(h.source.violations().is_empty());
    h.handle.stop().await;
}

/// A client that stops reading never makes the server buffer more than one
/// frame per subscription; when it reads again it gets the latest prices.
/// NEW-REL-05: what a slow app was not sent is counted for health across
/// clients, and stays counted after it leaves: market frames its queue
/// folded into newer ones (it gets the latest price, by design). The
/// counts lived in each connection's queue and went with it.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn frames_a_slow_app_was_not_sent_are_counted_after_it_leaves() {
    let h = start_with(FakeSource::permissive(), |_| {}).await;
    let losses = openalgo_desktop_lib::feed::MarketDataSource::client_losses(&*h.source)
        .expect("the source keeps the counts");
    let mut slow = Client::connect(&h.url).await;
    slow.auth().await;
    let symbols: Vec<Value> = (0..5)
        .map(|i| json!({"symbol": sym(i).symbol, "exchange": "NSE"}))
        .collect();
    let ack = slow
        .request(json!({"action": "subscribe", "symbols": symbols, "mode": 3, "depth": 50}))
        .await;
    assert_eq!(ack["status"], "success");
    // The client reads nothing while 20,000 deep books arrive: its socket
    // fills and its queue keeps one frame per instrument.
    for n in 0..20_000u64 {
        h.source.publish(depth_update(
            sym((n % 5) as usize),
            100.0 + n as f64 / 100.0,
            50,
        ));
        if n % 500 == 0 {
            tokio::time::sleep(Duration::from_millis(1)).await;
        }
    }
    let folded = || losses.coalesced.load(std::sync::atomic::Ordering::SeqCst);
    assert!(
        eventually(Duration::from_secs(5), || folded() > 0).await,
        "nothing counted as folded"
    );
    drop(slow);
    assert!(eventually(Duration::from_secs(5), || h.handle.connections() == 0).await);
    let after = folded();
    assert!(after > 0, "the count went with the client");
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert_eq!(folded(), after);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn slow_consumer_memory_is_bounded_and_gets_latest() {
    crate::isolated!(slow_consumer_memory_is_bounded_and_gets_latest);
    const SYMBOLS: usize = 50;
    let h = start_with(FakeSource::permissive(), |_| {}).await;
    let mut slow = Client::connect(&h.url).await;
    slow.auth().await;
    let symbols: Vec<Value> = (0..SYMBOLS)
        .map(|i| json!({"symbol": sym(i).symbol, "exchange": "NSE"}))
        .collect();
    let ack = slow
        .request(json!({"action": "subscribe", "symbols": symbols, "mode": 3, "depth": 50}))
        .await;
    assert_eq!(ack["status"], "success");

    let rss_before = rss_kib();
    let mut max_queue = 0usize;
    let mut last = HashMap::new();
    for n in 0..60_000u64 {
        let i = (n as usize) % SYMBOLS;
        let ltp = 100.0 + n as f64 / 100.0;
        last.insert(sym(i).symbol, ltp);
        h.source.publish(depth_update(sym(i), ltp, 50));
        if n % 500 == 0 {
            tokio::task::yield_now().await;
            tokio::time::sleep(Duration::from_millis(1)).await;
            max_queue = max_queue.max(h.handle.queue_lengths().into_iter().max().unwrap_or(0));
        }
    }
    // Let the dispatcher drain the broadcast channel.
    tokio::time::sleep(Duration::from_millis(300)).await;
    max_queue = max_queue.max(h.handle.queue_lengths().into_iter().max().unwrap_or(0));
    let rss_after = rss_kib();
    assert!(
        max_queue <= SYMBOLS,
        "queue grew to {} frames for {} subscriptions",
        max_queue,
        SYMBOLS
    );
    eprintln!(
        "slow consumer: max queued frames {}, RSS {} KiB -> {} KiB",
        max_queue, rss_before, rss_after
    );

    // Now read everything; the final frame per symbol carries the final price.
    let mut seen: HashMap<String, f64> = HashMap::new();
    let mut frames = 0;
    while let Some(v) = slow.recv_within(Duration::from_millis(500)).await {
        if v["type"] == "market_data" {
            frames += 1;
            seen.insert(
                v["symbol"].as_str().unwrap().to_string(),
                v["data"]["ltp"].as_f64().unwrap(),
            );
        }
    }
    assert!(frames < 60_000, "slow client got every tick ({})", frames);
    assert_eq!(seen.len(), SYMBOLS);
    for (s, ltp) in &last {
        assert_eq!(seen.get(s), Some(ltp), "latest price for {}", s);
    }
    drop(slow);
    assert!(eventually(Duration::from_secs(5), || h.source.active_count() == 0).await);
    h.handle.stop().await;
}

/// A client that sends requests but never reads the answers is disconnected
/// once its control queue is full, instead of growing without limit.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn non_reading_client_is_disconnected_at_control_cap() {
    let h = start_with(FakeSource::permissive(), |c| c.control_queue_cap = 16).await;
    let mut c = Client::connect(&h.url).await;
    let ping = json!({"action": "ping"}).to_string();
    let mut sent = 0;
    let disconnected = tokio::time::timeout(Duration::from_secs(30), async {
        loop {
            if c.ws
                .send(tokio_tungstenite::tungstenite::Message::Text(ping.clone()))
                .await
                .is_err()
            {
                return;
            }
            sent += 1;
            if h.handle.connections() == 0 {
                return;
            }
        }
    })
    .await;
    assert!(disconnected.is_ok(), "server kept a non-reading client");
    assert!(eventually(Duration::from_secs(5), || h.handle.connections() == 0).await);
    eprintln!("non-reading client dropped after {} unanswered pings", sent);
    h.handle.stop().await;
}

/// `order.update` published on the event bus reaches every socket that sent
/// `subscribe_orders`, as the 18-key web frame, and no other socket.
#[tokio::test]
async fn order_update_fans_out_from_the_event_bus() {
    let bus = EventBus::new();
    let relay = OrderRelay::register(&bus);
    let h = start_full(FakeSource::new(known()), relay, Some(BROKER), |_| {}).await;
    let mut a = Client::connect(&h.url).await;
    let mut b = Client::connect(&h.url).await;
    let mut quiet = Client::connect(&h.url).await;
    for c in [&mut a, &mut b, &mut quiet] {
        c.auth().await;
    }
    for c in [&mut a, &mut b] {
        let v = c
            .request(json!({"action": "subscribe_orders", "request_id": "o1"}))
            .await;
        assert_eq!(
            v,
            json!({"type": "subscribe_orders", "status": "success", "message": "Subscribed to order updates", "request_id": "o1"})
        );
    }
    bus.publish(Event::OrderUpdate(order_update("26071590395364")));
    let want = json!({
        "type": "order_update", "user_id": USER_ID, "mode": "analyze", "broker": "sandbox",
        "orderid": "26071590395364", "symbol": "NIFTY25AUG26FUT", "exchange": "NFO",
        "action": "BUY", "quantity": 65, "price": 24077.8, "trigger_price": 0.0,
        "pricetype": "MARKET", "product": "NRML", "order_status": "complete",
        "filled_quantity": 65, "pending_quantity": 0, "average_price": 24077.8,
        "rejection_reason": ""
    });
    for c in [&mut a, &mut b] {
        let v = c.recv().await;
        assert_eq!(v, want);
        assert_eq!(v.as_object().unwrap().len(), 18);
    }
    assert_eq!(quiet.recv_within(Duration::from_millis(200)).await, None);

    let v = a.request(json!({"action": "unsubscribe_orders"})).await;
    assert_eq!(
        v,
        json!({"type": "unsubscribe_orders", "status": "success", "message": "Unsubscribed from order updates"})
    );
    bus.publish(Event::OrderUpdate(order_update("2")));
    assert_eq!(b.recv().await["orderid"], "2");
    assert_eq!(a.recv_within(Duration::from_millis(200)).await, None);
    h.handle.stop().await;
    bus.shutdown(Duration::from_secs(1)).await;
}

/// With a throttle window, a burst for one symbol is coalesced and the last
/// price is never lost.
#[tokio::test]
async fn throttle_coalesces_and_keeps_the_latest() {
    let h = start_with(FakeSource::new(known()), |c| {
        c.throttle = Duration::from_millis(100)
    })
    .await;
    let mut c = Client::connect(&h.url).await;
    c.auth().await;
    c.request(json!({"action": "subscribe", "symbol": "RELIANCE", "exchange": "NSE", "mode": 1}))
        .await;
    for i in 0..500 {
        h.source.publish(MarketUpdate::ltp(
            InstrumentKey::new("RELIANCE", "NSE"),
            1000.0 + i as f64,
            1_791_000_000_000 + i,
        ));
    }
    let mut frames = Vec::new();
    while let Some(v) = c.recv_within(Duration::from_millis(400)).await {
        frames.push(v);
    }
    assert!(
        !frames.is_empty() && frames.len() <= 3,
        "{} frames",
        frames.len()
    );
    assert_eq!(frames.last().unwrap()["data"]["ltp"], 1499.0);
    h.handle.stop().await;
}

/// Web `test/test_feed_listener_keeps_messages.py` (openalgo#3039): the web's
/// listener lost a message that came just as its wait ended, a price, an
/// order update or a sign-out. Every wait of this server holds on to what it
/// has taken, so nothing is lost when a price, an order update and a client's
/// own message come at the end of its two short waits, the throttle's window
/// and the ping's.
#[tokio::test]
async fn a_message_that_comes_as_a_wait_ends_is_kept() {
    const WAIT: Duration = Duration::from_millis(20);
    let bus = EventBus::new();
    let relay = OrderRelay::register(&bus);
    let h = start_full(FakeSource::new(known()), relay, Some(BROKER), |c| {
        c.throttle = WAIT;
        c.ping_interval = WAIT;
    })
    .await;
    let mut ends = tokio::time::interval(WAIT);
    let mut c = Client::connect(&h.url).await;
    c.auth().await;
    c.request(json!({"action": "subscribe", "symbol": "SBIN", "exchange": "NSE", "mode": 1}))
        .await;
    c.request(json!({"action": "subscribe_orders"})).await;
    for round in 0..60u64 {
        // The server's waits began within a few milliseconds of `ends`.
        ends.tick().await;
        tokio::time::sleep(Duration::from_millis(round % 5)).await;
        h.source.publish(MarketUpdate::ltp(
            InstrumentKey::new("SBIN", "NSE"),
            900.0 + round as f64,
            1_791_000_000_000 + round as i64,
        ));
        bus.publish(Event::OrderUpdate(order_update(&round.to_string())));
        c.send(&json!({"action": "ping", "timestamp": round})).await;
        let mut came = BTreeSet::new();
        while came.len() < 3 {
            let v = c.recv().await;
            let kind = v["type"].as_str().unwrap_or_default().to_string();
            match kind.as_str() {
                "market_data" => assert_eq!(v["data"]["ltp"], 900.0 + round as f64),
                "order_update" => assert_eq!(v["orderid"], round.to_string()),
                "pong" => assert_eq!(v["client_timestamp"], round),
                other => panic!("round {round}: unexpected {other}: {v}"),
            }
            assert!(came.insert(kind), "round {round}: twice: {v}");
        }
    }
    h.handle.stop().await;
    bus.shutdown(Duration::from_secs(1)).await;
}

/// Without a throttle every tick is forwarded to a reading client (the web's
/// current behaviour).
#[tokio::test]
async fn no_throttle_forwards_every_tick_to_a_fast_client() {
    let h = start_default().await;
    let mut c = Client::connect(&h.url).await;
    c.auth().await;
    c.request(json!({"action": "subscribe", "symbol": "SBIN", "exchange": "NSE", "mode": "LTP"}))
        .await;
    for i in 0..20 {
        h.source.publish(MarketUpdate::ltp(
            InstrumentKey::new("SBIN", "NSE"),
            900.0 + i as f64,
            i,
        ));
        let v = c.recv().await;
        assert_eq!(v["data"]["ltp"], 900.0 + i as f64);
    }
    h.handle.stop().await;
}

/// This computer's pool: over it, a connection is closed with 1013.
#[tokio::test]
async fn connection_cap_rejects_with_try_again_later() {
    let h = start_with(FakeSource::new(known()), |c| c.local_connections = 2).await;
    let a = Client::connect(&h.url).await;
    let _b = Client::connect(&h.url).await;
    assert!(eventually(Duration::from_secs(2), || h.handle.connections() == 2).await);
    let mut c = Client::connect(&h.url).await;
    assert_eq!(
        c.expect_close(Duration::from_secs(5)).await,
        Some((1013, "Too many connections".into()))
    );
    drop(a);
    assert!(eventually(Duration::from_secs(2), || h.handle.connections() == 1).await);
    let mut d = Client::connect(&h.url).await;
    assert_eq!(d.request(json!({"action": "ping"})).await["type"], "pong");
    h.handle.stop().await;
}

#[tokio::test]
async fn oversize_message_closes_with_1009() {
    let h = start_with(FakeSource::new(known()), |c| c.max_message_bytes = 4096).await;
    let mut c = Client::connect(&h.url).await;
    c.send_raw(&"x".repeat(10_000)).await;
    let got = c.expect_close(Duration::from_secs(5)).await;
    assert_eq!(got.map(|g| g.0), Some(1009));
    assert!(eventually(Duration::from_secs(2), || h.handle.connections() == 0).await);
    h.handle.stop().await;
}

/// Stop closes clients with 1001, releases every source key and the port.
#[tokio::test]
async fn stop_closes_clients_and_releases_port_and_subscriptions() {
    let h = start_default().await;
    let addr = h.handle.local_addr();
    let mut c = Client::connect(&h.url).await;
    c.auth().await;
    c.request(json!({"action": "subscribe", "symbols": [{"symbol": "RELIANCE", "exchange": "NSE"}], "mode": 2}))
        .await;
    assert_eq!(h.source.active_count(), 1);
    let source = h.source.clone();
    let stopping = tokio::spawn(h.handle.stop());
    assert_eq!(
        c.expect_close(Duration::from_secs(5)).await.map(|g| g.0),
        Some(1001)
    );
    stopping.await.unwrap();
    assert_eq!(source.active_count(), 0);
    assert!(source.violations().is_empty());
    let rebind = tokio::net::TcpListener::bind(addr).await;
    assert!(rebind.is_ok(), "port released after stop");
}

/// Security review S-10: a web page on another site cannot open the feed;
/// the app's own page, a client without `Origin` (the SDK, Amibroker) and a
/// client whose `Origin` names the feed itself (Python websocket-client)
/// connect and authenticate exactly as before.
#[tokio::test]
async fn s10_browser_pages_from_other_sites_cannot_open_the_feed() {
    use tokio_tungstenite::tungstenite::client::IntoClientRequest;
    let h = start_default().await;
    let with_origin = |origin: &str| {
        let mut r = h.url.as_str().into_client_request().unwrap();
        r.headers_mut().insert("origin", origin.parse().unwrap());
        r
    };
    match tokio_tungstenite::connect_async(with_origin("https://evil.example")).await {
        Err(tokio_tungstenite::tungstenite::Error::Http(resp)) => {
            assert_eq!(resp.status(), 403)
        }
        other => panic!("a foreign page was let in: {:?}", other.map(|_| ())),
    }
    assert!(tokio_tungstenite::connect_async(with_origin("null"))
        .await
        .is_err());

    // No Origin: unchanged.
    let mut c = Client::connect(&h.url).await;
    assert_eq!(c.auth().await["status"], "success");
    // The app's own page.
    let (ws, _) = tokio_tungstenite::connect_async(with_origin("http://127.0.0.1:5000"))
        .await
        .expect("the app's page connects");
    let mut c = Client { ws };
    assert_eq!(c.auth().await["status"], "success");
    // websocket-client's default Origin: the feed's own address.
    let own = format!("http://{}", h.handle.local_addr());
    let (ws, _) = tokio_tungstenite::connect_async(with_origin(&own))
        .await
        .expect("websocket-client style Origin connects");
    let mut c = Client { ws };
    assert_eq!(c.auth().await["status"], "success");

    // DNS rebinding: a page on evil.example resolved to 127.0.0.1 names its
    // own host in both Origin and Host. Refused, and so is a foreign Host
    // without any Origin.
    let port = h.handle.local_addr().port();
    let mut r = with_origin(&format!("http://evil.example:{}", port));
    r.headers_mut()
        .insert("host", format!("evil.example:{}", port).parse().unwrap());
    assert!(tokio_tungstenite::connect_async(r).await.is_err());
    let mut r = h.url.as_str().into_client_request().unwrap();
    r.headers_mut()
        .insert("host", format!("evil.example:{}", port).parse().unwrap());
    assert!(tokio_tungstenite::connect_async(r).await.is_err());
}

/// S-10: the configured public tunnel host opens the feed, as Host and as
/// the page's Origin.
#[tokio::test]
async fn s10_the_public_tunnel_host_opens_the_feed() {
    use openalgo_desktop_lib::feed::server::{HandshakeGate, HandshakePolicy};
    use tokio_tungstenite::tungstenite::client::IntoClientRequest;
    let h = start_with(FakeSource::new(known()), |c| {
        c.handshake = HandshakeGate::fixed(HandshakePolicy {
            public: vec![("abc.ngrok.app".into(), 443)],
            ..HandshakePolicy::default()
        });
    })
    .await;
    let mut r = h.url.as_str().into_client_request().unwrap();
    r.headers_mut()
        .insert("host", "abc.ngrok.app".parse().unwrap());
    r.headers_mut()
        .insert("origin", "https://abc.ngrok.app".parse().unwrap());
    let (ws, _) = tokio_tungstenite::connect_async(r)
        .await
        .expect("the public host connects");
    let mut c = Client { ws };
    assert_eq!(c.auth().await["status"], "success");
}

/// Security review S-03 follow-up: the feed asks the ban list before the
/// handshake. An auth that refuses the peer gets the connection closed
/// before anything is read from it; the same server with an auth that
/// refuses nobody lets the client in (the app's own `AppAuth::refused`
/// answers from the shared ban list, tested in `server::tests::security`).
#[tokio::test]
async fn a_refused_address_is_closed_before_the_handshake() {
    use openalgo_desktop_lib::feed::auth::{AuthOutcome, FeedAuth};
    use openalgo_desktop_lib::feed::{start, FeedConfig, FeedDeps};
    struct Refuse(bool);
    #[async_trait::async_trait]
    impl FeedAuth for Refuse {
        async fn authenticate(&self, _api_key: &str) -> AuthOutcome {
            AuthOutcome::Invalid
        }
        fn refused(&self, _peer: std::net::IpAddr) -> bool {
            self.0
        }
    }
    for refuse in [true, false] {
        let handle = start(
            FeedConfig {
                port: 0,
                ..FeedConfig::default()
            },
            FeedDeps {
                source: FakeSource::new(known()),
                auth: std::sync::Arc::new(Refuse(refuse)),
                orders: None,
                supported_brokers: brokers(),
            },
        )
        .await
        .expect("feed server starts on an ephemeral port");
        let url = format!("ws://{}", handle.local_addr());
        let connected = tokio::time::timeout(
            Duration::from_secs(10),
            tokio_tungstenite::connect_async(url.as_str()),
        )
        .await
        .expect("the handshake ends within the bound")
        .is_ok();
        assert_eq!(connected, !refuse, "refuse = {}", refuse);
        handle.stop().await;
    }
}

/// Availability guarantee G1: callers other than this computer (here
/// through the tunnel) can fill only their own pool; the trader's own
/// programs on this computer keep theirs and still connect and
/// authenticate.
#[tokio::test]
async fn others_cannot_fill_this_computers_connection_pool() {
    let h = start_with(FakeSource::new(known()), |c| c.max_connections = 2).await;
    let mut a = through_the_tunnel(&h.url).await;
    let mut b = through_the_tunnel(&h.url).await;
    assert_eq!(a.auth().await["status"], "success");
    assert_eq!(b.auth().await["status"], "success");
    let mut c = through_the_tunnel(&h.url).await;
    assert_eq!(
        c.expect_close(Duration::from_secs(5)).await,
        Some((1013, "Too many connections".into())),
        "the tunnel's pool is full"
    );
    // This computer's SDK client still connects and authenticates.
    let mut local = Client::connect(&h.url).await;
    assert_eq!(local.auth().await["status"], "success");
    let mut second = Client::connect(&h.url).await;
    assert_eq!(second.auth().await["status"], "success");
    h.handle.stop().await;
}

/// A client that connects from elsewhere (its forwarding header makes it a
/// tunnel caller).
async fn through_the_tunnel(url: &str) -> Client {
    use tokio_tungstenite::tungstenite::client::IntoClientRequest;
    let mut r = url.into_client_request().unwrap();
    r.headers_mut()
        .insert("x-forwarded-for", "203.0.113.7".parse().unwrap());
    let (ws, _) = tokio_tungstenite::connect_async(r).await.unwrap();
    Client { ws }
}

/// Pre-release review 2026-12-22, M1: callers from elsewhere that never
/// authenticate wait in a room of their own. They take no place of the
/// clients that did, and when the room is full the oldest of them leaves
/// for the next caller, so a client that sends its key always gets in, and
/// stays however many come after it.
#[tokio::test]
async fn callers_who_never_authenticate_keep_no_client_out() {
    let h = start_with(FakeSource::new(known()), |c| {
        c.max_connections = 1;
        c.waiting_connections = 3;
    })
    .await;
    let mut strangers = Vec::new();
    for _ in 0..3 {
        let mut s = through_the_tunnel(&h.url).await;
        assert_eq!(s.request(json!({"action": "ping"})).await["type"], "pong");
        strangers.push(s);
    }
    let mut client = through_the_tunnel(&h.url).await;
    assert_eq!(client.auth().await["status"], "success");
    assert_eq!(
        strangers[0].expect_close(Duration::from_secs(5)).await,
        Some((1013, "Too many connections".into())),
        "the oldest made place"
    );
    for s in &mut strangers[1..] {
        assert_eq!(s.request(json!({"action": "ping"})).await["type"], "pong");
    }
    // The client left the room for the main pool, which is now full: a
    // second one is refused, the first is not disturbed.
    assert!(eventually(Duration::from_secs(2), || h.handle.connections() == 3).await);
    let mut second = through_the_tunnel(&h.url).await;
    assert_eq!(
        second.expect_close(Duration::from_secs(5)).await,
        Some((1013, "Too many connections".into()))
    );
    assert_eq!(
        client.request(json!({"action": "ping"})).await["type"],
        "pong"
    );
    drop(client);
    assert!(eventually(Duration::from_secs(2), || h.handle.connections() == 2).await);
    let mut next = through_the_tunnel(&h.url).await;
    assert_eq!(next.auth().await["status"], "success");
    h.handle.stop().await;
}

/// A loopback connection that stalls in its handshake (a slow caller
/// through the tunnel) is dropped at the short loopback deadline, freeing
/// its place in the pending pool this computer's programs share with the
/// tunnel.
#[tokio::test]
async fn a_stalled_loopback_handshake_is_dropped_at_its_deadline() {
    use tokio::io::AsyncReadExt;
    let h = start_with(FakeSource::new(known()), |c| {
        c.loopback_handshake_timeout = Duration::from_millis(300);
    })
    .await;
    let mut stalled = tokio::net::TcpStream::connect(h.handle.local_addr())
        .await
        .unwrap();
    assert!(eventually(Duration::from_secs(2), || h.handle.connections() == 1).await);
    let started = std::time::Instant::now();
    let mut buf = [0u8; 16];
    let n = tokio::time::timeout(Duration::from_secs(5), stalled.read(&mut buf))
        .await
        .expect("dropped before the outer timeout")
        .unwrap_or(0);
    assert_eq!(n, 0, "the server closed the stalled connection");
    assert!(
        started.elapsed() < Duration::from_secs(3),
        "{:?}",
        started.elapsed()
    );
    assert!(eventually(Duration::from_secs(2), || h.handle.connections() == 0).await);
    // A program on this computer connects at once afterwards.
    let mut c = Client::connect(&h.url).await;
    assert_eq!(c.auth().await["status"], "success");
    h.handle.stop().await;
}

/// docs-8: like the web's proxy, which checks no level, any whole-number
/// depth is taken and the broker's rules decide what is streamed: 7, 0 and
/// -1 are acknowledged (Zerodha echoes the depth asked for), where the
/// desktop said "Depth must be one of 5, 20, 30 or 50" for 0 and -1 and
/// took 7 anyway. A depth that is not a whole number is refused, saying so.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn any_whole_number_depth_is_taken_as_the_web_takes_it() {
    let h = start_default().await;
    let mut c = Client::connect(&h.url).await;
    c.auth().await;
    let sbin = json!([{"symbol": "SBIN", "exchange": "NSE"}]);
    for d in [7, 0, -1] {
        let ack = c
            .request(json!({"action": "subscribe", "symbols": sbin, "mode": 3, "depth": d}))
            .await;
        assert_eq!(ack["type"], "subscribe", "{}", ack);
        assert_eq!(ack["status"], "success", "{}", ack);
        assert_eq!(ack["subscriptions"][0]["depth"], d, "{}", ack);
    }
    let refused = c
        .request(json!({"action": "subscribe", "symbols": sbin, "mode": 3, "depth": "deep"}))
        .await;
    assert_eq!(refused["status"], "error", "{}", refused);
    assert_eq!(refused["code"], "INVALID_PARAMETERS");
    assert_eq!(
        refused["message"],
        "Depth must be a whole number, such as 5, 20, 30 or 50"
    );
    h.handle.stop().await;
}
