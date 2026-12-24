//! Nubra's live sockets against a local fake (web openalgo#2928), run by the
//! app's own connection manager: where each address comes from, what goes out on
//! the wire, the previous close read over REST, and what ends a connection. The
//! frames are in `feed_frames.json`; how they are merged is in the adapter's own
//! tests.

use crate::lost_answer::serve_or_drop;
use futures_util::{SinkExt, StreamExt};
use openalgo_desktop_lib::brokers::common::streaming::{
    BrokerFeed, FeedEvent, FeedMode, FeedSubscription, MarketEvent, Message, NormalizedTick,
    OrderFeed, QuoteField,
};
use openalgo_desktop_lib::brokers::common::symbols::SymbolResolver;
use openalgo_desktop_lib::brokers::nubra::NubraBroker;
use openalgo_desktop_lib::brokers::types::AuthToken;
use openalgo_desktop_lib::brokers::Broker;
use openalgo_desktop_lib::websocket::{handshake, FeedConfig, FeedStatus, WebSocketManager};
use parking_lot::Mutex;
use serde_json::{json, Value};
use std::sync::Arc;
use std::time::Duration;
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{broadcast, mpsc};
use tokio_tungstenite::tungstenite::handshake::server::{Request, Response};
use tokio_tungstenite::tungstenite::protocol::CloseFrame;
use tokio_tungstenite::WebSocketStream;

/// A session token that does not survive an address unencoded.
const TOKEN: &str = "SESS 1/+";
const TOKEN_IN_ADDRESS: &str = "SESS+1%2F%2B";
const QUOTES: &str = "/marketdata/v2/entity/quotes?levels=1&dayCandle=true";

fn hexframe(name: &str) -> Message {
    let frames: Value = serde_json::from_str(include_str!(
        "../../fixtures/brokers/nubra/feed_frames.json"
    ))
    .unwrap();
    Message::Binary(hex::decode(frames[name].as_str().unwrap()).unwrap())
}

async fn within<T>(what: &str, wait: impl std::future::Future<Output = T>) -> T {
    tokio::time::timeout(Duration::from_secs(10), wait)
        .await
        .unwrap_or_else(|_| panic!("nothing came: {what}"))
}

/// A connection the fake accepted.
struct Socket {
    /// Path and query.
    address: String,
    headers: Vec<String>,
    ws: WebSocketStream<TcpStream>,
}

impl Socket {
    /// The next text frame.
    async fn hears(&mut self) -> String {
        loop {
            match within("a text frame", self.ws.next()).await {
                Some(Ok(Message::Text(text))) => return text,
                Some(Ok(_)) => {}
                other => panic!("the app ended the connection: {:?}", other),
            }
        }
    }

    async fn says(&mut self, message: Message) {
        self.ws.send(message).await.unwrap();
    }

    async fn closes_with(mut self, code: u16) {
        let frame = CloseFrame {
            code: code.into(),
            reason: "".into(),
        };
        self.ws.close(Some(frame)).await.unwrap();
        // The app answers the close before the connection may go.
        while let Some(Ok(_)) = self.ws.next().await {}
    }
}

struct Nubra {
    broker: NubraBroker,
    auth: AuthToken,
    /// The path with its query, and the body, of every request.
    requests: Arc<Mutex<Vec<(String, Value)>>>,
    sockets: mpsc::Receiver<Socket>,
}

impl Nubra {
    async fn accepts(&mut self) -> Socket {
        within("a connection", self.sockets.recv()).await.unwrap()
    }

    fn asked(&self, path: &str) -> Vec<Value> {
        let requests = self.requests.lock();
        let asked = requests.iter().filter(|(p, _)| p == path);
        asked.map(|(_, body)| body.clone()).collect()
    }

    async fn asked_times(&self, path: &str, times: usize) {
        within(path, async {
            while self.asked(path).len() < times {
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        })
        .await;
    }

    fn feeds(&self) -> [Box<dyn BrokerFeed>; 2] {
        let prices = self.broker.create_feed(&self.auth).unwrap();
        let OrderFeed::Socket(orders) = self.broker.create_order_feed(&self.auth).unwrap() else {
            panic!("Nubra's order updates come on a socket")
        };
        [prices, orders]
    }
}

/// A Nubra whose REST API answers with `answer`, given the request's path and
/// the address its sockets are on.
async fn nubra(answer: impl Fn(&str, &str) -> (u16, Value) + Send + Sync + 'static) -> Nubra {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let ws = format!("ws://{}", listener.local_addr().unwrap());
    let (accepted, sockets) = mpsc::channel(16);
    tokio::spawn(async move {
        while let Ok((tcp, _)) = listener.accept().await {
            let seen: Arc<Mutex<(String, Vec<String>)>> = Arc::default();
            let request = seen.clone();
            let check = handshake::check(move |req: &Request, resp: Response| {
                let headers = req.headers().keys().map(ToString::to_string).collect();
                *request.lock() = (req.uri().to_string(), headers);
                Ok(resp)
            });
            if let Ok(ws) = tokio_tungstenite::accept_hdr_async(tcp, check).await {
                let (address, headers) = seen.lock().clone();
                let socket = Socket {
                    address,
                    headers,
                    ws,
                };
                if accepted.send(socket).await.is_err() {
                    return;
                }
            }
        }
    });
    let requests: Arc<Mutex<Vec<(String, Value)>>> = Arc::default();
    let seen = requests.clone();
    let base = serve_or_drop(move |line, body| {
        let path = line.split(' ').nth(1).unwrap_or_default();
        let body = serde_json::from_str(body).unwrap_or(Value::Null);
        seen.lock().push((path.to_string(), body));
        let (status, reply) = answer(path, &ws);
        Some((status, reply.to_string()))
    })
    .await;
    Nubra {
        broker: NubraBroker::with_base_url(SymbolResolver::new(), base).with_fast_timings(),
        auth: AuthToken::new(TOKEN),
        requests,
        sockets,
    }
}

/// `/userinfo` naming every socket Nubra has, the older ones too, and the
/// previous close of RELIANCE.
fn answers(path: &str, ws: &str) -> (u16, Value) {
    match path {
        "/userinfo" => (
            200,
            json!({"env_info": {
                "market_v2_ws_url": format!("{ws}/prices"),
                "order_service_ws_url": format!("{ws}/orders"),
                "market_ws_url": format!("{ws}/old-prices"),
                "user_ws_url": format!("{ws}/old-orders"),
            }}),
        ),
        QUOTES => (
            200,
            json!({"quotes": [{"refId": 72329, "prevClosePrice": 123_500}]}),
        ),
        _ => (404, json!({"error": "no such endpoint"})),
    }
}

fn manager() -> WebSocketManager {
    WebSocketManager::with_config(FeedConfig {
        backoff_base: Duration::from_millis(5),
        backoff_max: Duration::from_millis(20),
        ..FeedConfig::default()
    })
}

fn quote(symbol: &str, token: &str) -> FeedSubscription {
    FeedSubscription {
        symbol: symbol.into(),
        exchange: "NSE".into(),
        token: token.into(),
        brsymbol: symbol.into(),
        brexchange: "NSE".into(),
        mode: FeedMode::Quote,
        depth: 5,
    }
}

async fn tick(events: &mut broadcast::Receiver<MarketEvent>) -> NormalizedTick {
    match &*within("a tick", events.recv()).await.unwrap() {
        FeedEvent::Tick(tick) => tick.clone(),
        other => panic!("not a tick: {:?}", other),
    }
}

async fn auth_failed(m: &WebSocketManager) -> String {
    let mut status = m.watch_status();
    within("a refused session", async {
        loop {
            if let FeedStatus::AuthFailed { message, .. } = &*status.borrow_and_update() {
                return message.clone();
            }
            status.changed().await.unwrap();
        }
    })
    .await
}

/// The address comes from `/userinfo` before every connection, with the token
/// in it and no header; the previous close, which no channel carries, from the
/// quotes API. A connection that drops is replaced, and everything is asked
/// for again.
#[tokio::test]
async fn prices_and_the_previous_close_make_the_quote() {
    let mut nubra = nubra(answers).await;
    let m = manager();
    let mut events = m.subscribe_ticks();
    m.subscribe(vec![quote("RELIANCE", "72329")]).await.unwrap();
    let [prices, _] = nubra.feeds();
    m.connect(prices).await.unwrap();

    let commands = [
        r#"subscribe candle {"refIds":[72329],"bucket":"1d"}"#,
        r#"subscribe fast {"refIds":[72329]}"#,
        r#"subscribe stats {"refIds":[72329]}"#,
    ];
    for connection in 1..=2 {
        let mut socket = nubra.accepts().await;
        assert_eq!(socket.address, format!("/prices?token={TOKEN_IN_ADDRESS}"));
        for ours in ["authorization", "x-device-id"] {
            assert!(!socket.headers.iter().any(|h| h == ours), "{ours}");
        }
        assert_eq!(nubra.asked("/userinfo").len(), connection);
        for command in commands {
            assert_eq!(socket.hears().await, command);
        }
        socket.says(hexframe("market_every_field")).await;
        let mut t = tick(&mut events).await;
        assert_eq!((t.symbol.as_str(), t.mode, t.ltp), ("RELIANCE", 2, 1227.3));
        if !t.knows(QuoteField::Close) {
            // The close came after the price: the quote goes out again with it,
            // although the socket said nothing more.
            t = tick(&mut events).await;
        }
        assert_eq!((t.ltp, t.close, t.open), (1227.3, 1235.0, 1235.0));
        let asked = nubra.asked(QUOTES);
        assert_eq!(asked.len(), connection);
        assert_eq!(asked[0], json!({"refIds": [72329], "tickers": []}));
        // Dropped without a word, and replaced.
        drop(socket);
    }
    m.disconnect().await.unwrap();
}

/// A read of previous closes that failed is made again with the next
/// subscription, for every symbol still without one.
#[tokio::test]
async fn a_failed_read_of_closes_is_made_again_with_the_next_symbol() {
    let down = std::sync::atomic::AtomicBool::new(true);
    let mut nubra = nubra(move |path, ws| {
        if path == QUOTES && down.swap(false, std::sync::atomic::Ordering::SeqCst) {
            return (500, json!({"error": "down"}));
        }
        answers(path, ws)
    })
    .await;
    let m = manager();
    let mut events = m.subscribe_ticks();
    m.subscribe(vec![quote("RELIANCE", "72329")]).await.unwrap();
    let [prices, _] = nubra.feeds();
    m.connect(prices).await.unwrap();
    let mut socket = nubra.accepts().await;
    for _ in 0..3 {
        socket.hears().await;
    }
    socket.says(hexframe("market_every_field")).await;
    assert!(!tick(&mut events).await.knows(QuoteField::Close));
    nubra.asked_times(QUOTES, 1).await;
    // The failure has to be heard before the next symbol comes, or the two
    // reads would follow each other anyway.
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert_eq!(nubra.asked(QUOTES).len(), 1, "not repeated at once");

    m.subscribe(vec![quote("TCS", "71900")]).await.unwrap();
    assert_eq!(
        socket.hears().await,
        r#"subscribe candle {"refIds":[71900],"bucket":"1d"}"#
    );
    assert_eq!(tick(&mut events).await.close, 1235.0);
    let again = json!({"refIds": [72329, 71900], "tickers": []});
    assert_eq!(nubra.asked(QUOTES)[1], again);
    m.disconnect().await.unwrap();
}

/// Prices go on coming after a read of previous closes failed. None of them
/// sends it again, neither to a Nubra in trouble nor with a session it refused.
#[tokio::test]
async fn prices_do_not_repeat_a_failed_read_of_closes() {
    for status in [500, 401, 440] {
        let mut nubra = nubra(move |path, ws| match path {
            QUOTES => (status, json!({"error": "no"})),
            _ => answers(path, ws),
        })
        .await;
        let m = manager();
        let mut events = m.subscribe_ticks();
        m.subscribe(vec![quote("RELIANCE", "72329")]).await.unwrap();
        let [prices, _] = nubra.feeds();
        m.connect(prices).await.unwrap();
        let mut socket = nubra.accepts().await;
        nubra.asked_times(QUOTES, 1).await;
        for _ in 0..20 {
            socket.says(hexframe("market_every_field")).await;
            assert!(!tick(&mut events).await.knows(QuoteField::Close));
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        assert_eq!(nubra.asked(QUOTES).len(), 1, "after a {status}");
        m.disconnect().await.unwrap();
    }
}

/// Nubra's close code for an expired token ends the feed until the next login,
/// and so does a session `/userinfo` says has expired; neither is tried again.
#[tokio::test]
async fn a_refused_session_waits_for_the_next_login() {
    let mut refused = nubra(answers).await;
    let m = manager();
    m.subscribe(vec![quote("RELIANCE", "72329")]).await.unwrap();
    let [prices, _] = refused.feeds();
    m.connect(prices).await.unwrap();
    refused.accepts().await.closes_with(4002).await;
    let message = auth_failed(&m).await;
    assert!(message.contains("Log in to Nubra again"), "{message}");
    assert_eq!(refused.asked("/userinfo").len(), 1);
    m.disconnect().await.unwrap();

    ends_after_asking(440, 1).await;
}

/// Both feeds end once `/userinfo` has answered `status` so many `times`.
async fn ends_after_asking(status: u16, times: usize) {
    let mut nubra = nubra(move |_, _| (status, json!({}))).await;
    for (i, feed) in nubra.feeds().into_iter().enumerate() {
        let m = manager();
        m.connect(feed).await.unwrap();
        let message = auth_failed(&m).await;
        assert!(message.contains("Log in to Nubra again"), "{message}");
        m.disconnect().await.unwrap();
        assert_eq!(nubra.asked("/userinfo").len(), times * (i + 1), "{status}");
    }
    assert!(nubra.sockets.try_recv().is_err());
}

/// A refusal of the moment, such as a gateway's, leaves the session as it is:
/// the feed asks again and connects.
#[tokio::test]
async fn a_passing_refusal_does_not_end_the_feeds() {
    for status in [401, 403] {
        let refusals = std::sync::atomic::AtomicUsize::new(0);
        let mut nubra = nubra(move |path, ws| {
            // Three for each feed.
            if refusals.fetch_add(1, std::sync::atomic::Ordering::SeqCst) % 4 < 3 {
                return (status, json!({"error": "no"}));
            }
            answers(path, ws)
        })
        .await;
        for feed in nubra.feeds() {
            let m = manager();
            m.connect(feed).await.unwrap();
            nubra.accepts().await;
            m.disconnect().await.unwrap();
        }
        assert_eq!(nubra.asked("/userinfo").len(), 8, "after a {status}");
    }
}

/// A session refused every time is over, whatever status says so.
#[tokio::test]
async fn a_session_refused_every_time_waits_for_the_next_login() {
    for status in [401, 403] {
        ends_after_asking(status, 8).await;
    }
}

/// Without an address there is no socket: the session token is never sent to
/// another host, and `/userinfo` is asked again after the backoff.
#[tokio::test]
async fn a_socket_nubra_does_not_name_is_not_opened() {
    let unnamed = |_: &str, ws: &str| {
        let old = json!({"market_ws_url": ws, "user_ws_url": ws, "market_v2_ws_url": ""});
        (200, json!({"env_info": old}))
    };
    let down = |_: &str, _: &str| (503, json!({"error": "down"}));
    for mut nubra in [nubra(unnamed).await, nubra(down).await] {
        for (i, feed) in nubra.feeds().into_iter().enumerate() {
            let m = manager();
            m.connect(feed).await.unwrap();
            nubra.asked_times("/userinfo", 3 * (i + 1)).await;
            assert!(!matches!(
                m.status(),
                FeedStatus::Connected { .. } | FeedStatus::AuthFailed { .. }
            ));
            m.disconnect().await.unwrap();
        }
        assert!(nubra.sockets.try_recv().is_err(), "a socket was opened");
    }
}

/// Order updates come on the socket `/userinfo` names for them, subscribed by
/// one text command; a text frame is no update.
#[tokio::test]
async fn order_updates_come_from_the_order_service() {
    let mut nubra = nubra(answers).await;
    let m = manager();
    let mut events = m.subscribe_ticks();
    let [_, orders] = nubra.feeds();
    m.connect(orders).await.unwrap();
    let mut socket = nubra.accepts().await;
    assert_eq!(socket.address, format!("/orders?token={TOKEN_IN_ADDRESS}"));
    assert_eq!(
        socket.hears().await,
        format!("subscribe {TOKEN} direct_intent notification")
    );
    socket.says(Message::Text("OK".into())).await;
    socket.says(hexframe("market_every_field")).await;
    socket.says(hexframe("order")).await;
    let event = within("an order update", events.recv()).await.unwrap();
    let FeedEvent::OrderUpdate(update) = &*event else {
        panic!("{:?}", event)
    };
    assert_eq!(
        (update.orderid.as_str(), update.order_status.as_str()),
        ("1234567890", "complete")
    );
    m.disconnect().await.unwrap();
}
