//! Every stop shown is watched: a contract the feed does not take is asked
//! for again, the trader is told once when its stop is not watched, and a
//! slow or refused contract holds nothing else up.

use super::*;
use futures_util::{SinkExt, StreamExt};
use openalgo_desktop_lib::brokers::common::streaming::{
    BrokerFeed, FeedEvent, FeedSubscription, Message, NormalizedTick, PrepareError, ReleaseAnswer,
    WsRequest,
};
use openalgo_desktop_lib::brokers::mock::MockFeed;
use openalgo_desktop_lib::events::SessionEndReason;
use openalgo_desktop_lib::scalping::monitor::{slkey, WatchNotice};
use openalgo_desktop_lib::services::broker_auth_service::BrokerAuthService;
use openalgo_desktop_lib::services::health_service;
use openalgo_desktop_lib::strategy::tick_feed::Streaming;
use std::collections::HashSet;
use std::sync::atomic::{AtomicUsize, Ordering};
use tokio::time::Instant;

/// Another strike, at the same expiry as `OPT`.
const OTHER: &str = "NIFTY06OCT2622100CE";

fn key(symbol: &str) -> Key {
    (symbol.to_string(), "NFO".to_string())
}

fn stop_on(symbol: &str) -> SlUpsert {
    SlUpsert {
        symbol: symbol.into(),
        ..leg("live")
    }
}

// ------------------------------------------------------------------ a feed with its own mind

/// A price source that refuses some contracts, and never answers for some.
struct Moody {
    tx: broadcast::Sender<MarketEvent>,
    refused: Mutex<HashSet<Key>>,
    hangs: Mutex<HashSet<Key>>,
    held: Mutex<Vec<Key>>,
    asked: Mutex<Vec<(Instant, Key)>>,
    /// How what it took streams.
    streams: Mutex<Streaming>,
}

impl Moody {
    fn new() -> Arc<Self> {
        Arc::new(Self {
            tx: broadcast::channel(64).0,
            refused: Mutex::default(),
            hangs: Mutex::default(),
            held: Mutex::default(),
            asked: Mutex::default(),
            streams: Mutex::new(Streaming::Live),
        })
    }

    /// The seconds after `from` at which `symbol` was asked for.
    fn asked_at(&self, symbol: &str, from: Instant) -> Vec<u64> {
        self.asked
            .lock()
            .iter()
            .filter(|(_, k)| k.0 == symbol)
            .map(|(at, _)| (*at - from).as_secs_f64().round() as u64)
            .collect()
    }

    fn holds(&self, symbol: &str) -> bool {
        self.held.lock().contains(&key(symbol))
    }

    fn tick(&self, symbol: &str, ltp: f64) {
        let tick = NormalizedTick {
            symbol: symbol.into(),
            exchange: "NFO".into(),
            ltp,
            ..Default::default()
        };
        let _ = self.tx.send(Arc::new(FeedEvent::Tick(tick)));
    }
}

#[async_trait]
impl PriceSource for Moody {
    async fn subscribe(&self, keys: &[Key]) -> Vec<Key> {
        let now = Instant::now();
        self.asked
            .lock()
            .extend(keys.iter().map(|k| (now, k.clone())));
        if keys.iter().any(|k| self.hangs.lock().contains(k)) {
            std::future::pending::<()>().await;
        }
        let taken: Vec<Key> = keys
            .iter()
            .filter(|k| !self.refused.lock().contains(*k))
            .cloned()
            .collect();
        self.held.lock().extend(taken.iter().cloned());
        taken
    }
    async fn unsubscribe(&self, keys: &[Key]) {
        self.held.lock().retain(|k| !keys.contains(k));
    }
    fn ticks(&self) -> broadcast::Receiver<MarketEvent> {
        self.tx.subscribe()
    }
    async fn poll(&self, _: &[Key]) -> Vec<(Key, f64)> {
        vec![]
    }
    fn streaming(&self, _: &Key) -> Streaming {
        self.streams.lock().clone()
    }
}

struct W {
    mon: Arc<RiskMonitor>,
    store: Store,
    gw: Arc<FakeGateway>,
    feed: Arc<Moody>,
    /// What the trader was told about stops that are not watched, and how
    /// often that was withdrawn.
    alerts: Arc<Mutex<Vec<String>>>,
    withdrawn: Arc<AtomicUsize>,
    _dir: tempfile::TempDir,
}

fn moody() -> W {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::new(Arc::new(SqliteDb::new(&dir.path().join("t.db")).unwrap()));
    let symbols = SymbolResolver::new();
    symbols.load(crate::api_v1_support::master());
    let gw = Arc::new(FakeGateway::default());
    *gw.net.lock() = 65;
    let feed = Moody::new();
    let mon = RiskMonitor::new(MonitorDeps {
        store: store.clone(),
        gateway: gw.clone(),
        prices: Some(feed.clone()),
        ui: Arc::new(Ui::default()),
        clock: ManualClock::new(chrono::Utc.with_ymd_and_hms(2026, 10, 5, 5, 0, 0).unwrap()),
        symbols,
        freeze: Default::default(),
    });
    let alerts = Arc::new(Mutex::new(Vec::new()));
    let withdrawn = Arc::new(AtomicUsize::new(0));
    let (sink, over) = (alerts.clone(), withdrawn.clone());
    mon.set_watch_sink(Arc::new(move |notice| match notice {
        WatchNotice::NotWatched(m) => sink.lock().push(m),
        WatchNotice::Watched => {
            over.fetch_add(1, Ordering::SeqCst);
        }
    }));
    W {
        mon,
        store,
        gw,
        feed,
        alerts,
        withdrawn,
        _dir: dir,
    }
}

async fn secs(n: u64) {
    tokio::time::sleep(Duration::from_secs(n)).await;
}

/// C3: a contract the feed refuses is asked for again after 5, 10 and 30 s
/// and then every 60 s, the trader is told once, about 30 s after it was
/// first refused, and once the feed takes it a tick through its stop exits.
#[tokio::test(start_paused = true)]
async fn a_refused_contract_is_asked_for_again_and_the_trader_is_told_once() {
    let w = moody();
    w.feed.refused.lock().insert(key(OPT));
    w.store.upsert_sl(&stop_on(OPT)).unwrap();
    let from = Instant::now();
    w.mon.start();
    secs(28).await;
    assert_eq!(w.feed.asked_at(OPT, from), [0, 5, 15]);
    assert!(w.alerts.lock().is_empty(), "not told yet");
    secs(100).await;
    assert_eq!(w.feed.asked_at(OPT, from), [0, 5, 15, 45, 105]);
    let told = w.alerts.lock().clone();
    assert_eq!(told.len(), 1, "{:?}", told);
    assert!(told[0].contains(OPT), "{}", told[0]);
    assert!(w.mon.subscribed().is_empty());
    let withdrawn = w.withdrawn.load(Ordering::SeqCst);

    w.feed.refused.lock().clear();
    secs(60).await;
    assert_eq!(w.mon.subscribed(), [key(OPT)]);
    assert!(w.feed.holds(OPT));
    assert_eq!(w.alerts.lock().len(), 1, "told once");
    assert_eq!(w.withdrawn.load(Ordering::SeqCst), withdrawn + 1);
    w.feed.tick(OPT, 94.0);
    secs(1).await;
    assert_eq!(w.gw.placed.lock().len(), 1, "its breach exits");
    w.mon.stop().await;
    assert!(w.feed.held.lock().is_empty());
}

/// C-V4: one contract the feed never answers for holds up no save. Stop 95
/// on B is moved to 85 while the subscribe of A hangs; the tick at 90 is
/// judged by the new stop.
#[tokio::test]
async fn a_contract_without_an_answer_holds_up_no_other_save() {
    let w = moody();
    w.store.upsert_sl(&stop_on(OPT)).unwrap();
    w.mon.start();
    assert!(within(Duration::from_secs(2), || w.feed.holds(OPT)).await);
    w.feed.hangs.lock().insert(key(OTHER));
    w.store.upsert_sl(&stop_on(OTHER)).unwrap();
    w.mon.request_sync();
    assert!(
        within(Duration::from_secs(2), || !w
            .feed
            .asked_at(OTHER, Instant::now())
            .is_empty())
        .await
    );
    let mut moved = stop_on(OPT);
    moved.initial_sl = Some(85.0);
    w.store.upsert_sl(&moved).unwrap();
    w.mon.request_sync();
    let installed = within(Duration::from_secs(1), || {
        w.mon
            .leg("live", OPT, "NFO", "MIS")
            .is_some_and(|l| l.initial_sl == Some(85.0))
    })
    .await;
    w.feed.tick(OPT, 90.0);
    tokio::time::sleep(Duration::from_millis(100)).await;
    w.mon.wait_idle().await;
    assert!(w.gw.placed.lock().is_empty(), "the old stop was enforced");
    assert!(installed, "the moved stop is installed at once");
    // And a removal.
    w.store.delete_sl(OPT, "NFO", "MIS", Some("live")).unwrap();
    w.mon.request_sync();
    assert!(within(Duration::from_secs(1), || !w.feed.holds(OPT)).await);
    assert_eq!(w.mon.leg_count(), 1);
    w.mon.stop().await;
}

/// Whether the page shows the stop on `symbol` as watched.
fn shown(w: &W, symbol: &str) -> Value {
    json!(w.mon.watching(&slkey("live", symbol, "NFO", "MIS")).0)
}

/// One contract the feed does not answer for says nothing about the others:
/// each is asked for on its own, and the trader reads which one it is and that
/// there is no answer yet, not that the feed refused it.
#[tokio::test(start_paused = true)]
async fn a_contract_without_an_answer_leaves_the_other_stops_watched() {
    let w = moody();
    w.feed.hangs.lock().insert(key(OTHER));
    w.store.upsert_sl(&stop_on(OPT)).unwrap();
    w.store.upsert_sl(&stop_on(OTHER)).unwrap();
    w.mon.start();
    secs(6).await;
    assert_eq!(w.mon.subscribed(), [key(OPT)]);
    assert_eq!(
        (shown(&w, OPT), shown(&w, OTHER)),
        (json!(true), json!(false))
    );
    secs(30).await;
    let told = w.alerts.lock().clone();
    assert_eq!(told.len(), 1, "{told:?}");
    assert!(
        told[0].contains(OTHER) && !told[0].contains(OPT),
        "{told:?}"
    );
    assert!(told[0].contains("has not answered"), "{told:?}");
    w.mon.stop().await;
}

/// The page does not call a stop watched while the connection that carries its
/// prices is known to be down. The alert waits a minute: most come back.
#[tokio::test(start_paused = true)]
async fn a_stop_is_not_watched_while_its_connection_is_down() {
    let w = moody();
    w.store.upsert_sl(&stop_on(OPT)).unwrap();
    w.mon.start();
    secs(3).await;
    assert_eq!(shown(&w, OPT), json!(true));
    *w.feed.streams.lock() = Streaming::Down;
    secs(3).await;
    assert_eq!(shown(&w, OPT), json!(false));
    assert!(w.alerts.lock().is_empty());
    *w.feed.streams.lock() = Streaming::Live;
    secs(3).await;
    assert_eq!(shown(&w, OPT), json!(true));
    w.mon.stop().await;
}

// ------------------------------------------------------------------ the real feed manager

/// A broker's WebSocket server: every connection is accepted, `say` reaches
/// every open one, and `drop_all` closes them.
struct Wire {
    url: String,
    out: broadcast::Sender<Option<String>>,
    task: tokio::task::JoinHandle<()>,
}

impl Wire {
    async fn new() -> Self {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("ws://{}", listener.local_addr().unwrap());
        let (out, _) = broadcast::channel::<Option<String>>(16);
        let sender = out.clone();
        let task = tokio::spawn(async move {
            let mut open = tokio::task::JoinSet::new();
            while let Ok((tcp, _)) = listener.accept().await {
                let mut say = sender.subscribe();
                open.spawn(async move {
                    let Ok(mut ws) = tokio_tungstenite::accept_async(tcp).await else {
                        return;
                    };
                    loop {
                        tokio::select! {
                            said = say.recv() => match said {
                                Ok(Some(t)) => { let _ = ws.send(Message::Text(t)).await; }
                                _ => return,
                            },
                            heard = ws.next() => if !matches!(heard, Some(Ok(_))) { return },
                        }
                    }
                });
            }
        });
        Self { url, out, task }
    }

    fn tick(&self, symbol: &str, ltp: f64) {
        let _ = self
            .out
            .send(Some(json!({"t": symbol, "x": "NFO", "p": ltp}).to_string()));
    }

    fn drop_all(&self) {
        let _ = self.out.send(None);
    }
}

impl Drop for Wire {
    fn drop(&mut self) {
        self.task.abort();
    }
}

/// The mock feed of a broker that refuses `OPT` in the whole set it is sent
/// after it connects again, as the XTS brokers can, and takes it when it is
/// asked for by itself.
struct RefusesTheReplay {
    feed: MockFeed,
    connects: u32,
}

impl BrokerFeed for RefusesTheReplay {
    fn broker(&self) -> &'static str {
        "mock"
    }
    fn ws_request(&self) -> openalgo_desktop_lib::error::Result<WsRequest> {
        self.feed.ws_request()
    }
    fn on_authenticated(&mut self) -> Vec<Message> {
        self.connects += 1;
        Vec::new()
    }
    fn subscribe_frames(&mut self, subs: &[FeedSubscription]) -> Vec<Message> {
        self.feed.subscribe_frames(subs)
    }
    fn unsubscribe_frames(&mut self, subs: &[FeedSubscription]) -> Vec<Message> {
        self.feed.unsubscribe_frames(subs)
    }
    fn parse(&mut self, msg: &Message) -> Vec<FeedEvent> {
        self.feed.parse(msg)
    }
    fn resync_frames(
        &mut self,
        subs: &[FeedSubscription],
    ) -> (Vec<Message>, Option<ReleaseAnswer>) {
        let (to, answer) = tokio::sync::oneshot::channel();
        let refused = subs
            .iter()
            .filter(|s| self.connects > 1 && s.symbol == OPT)
            .map(|s| (s.clone(), "The broker refused it.".to_string()))
            .collect();
        let _ = to.send(refused);
        (self.feed.subscribe_frames(subs), Some(answer))
    }
}

/// The app's price feed connects to a broker's WebSocket server.
async fn connect_feed(h: &H) -> Wire {
    let wire = Wire::new().await;
    let feed = MockFeed::new(wire.url.clone());
    h.ctx.websocket.connect(Box::new(feed)).await.unwrap();
    wait_for(|| h.ctx.websocket.is_connected()).await;
    wire
}

/// Whether the feed manager carries `symbol`.
fn carries(h: &H, symbol: &str) -> bool {
    let subs = h.ctx.websocket.subscriptions();
    subs.iter().any(|s| s.symbol == symbol)
}

async fn save_live_stop(h: &H) {
    wait_for(|| h.ctx.scalping.monitor.is_running()).await;
    h.ctx.scalping.store.upsert_sl(&leg("live")).unwrap();
    h.ctx.scalping.monitor.request_sync();
    assert!(
        within(Duration::from_secs(5), || carries(h, OPT)).await,
        "the stop's contract is subscribed"
    );
}

/// C3, second half: a contract the broker refused when the feed connected
/// again was forgotten by the feed, and nothing asked for it again.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_contract_the_feed_forgot_after_a_reconnect_is_asked_for_again() {
    let h = H::new().await;
    let wire = Wire::new().await;
    let feed = RefusesTheReplay {
        feed: MockFeed::new(wire.url.clone()),
        connects: 0,
    };
    h.ctx.websocket.connect(Box::new(feed)).await.unwrap();
    wait_for(|| h.ctx.websocket.is_connected()).await;
    save_live_stop(&h).await;
    // Heard as the trader's page would: the broker drops it on its replay.
    let mut packets = h.ctx.websocket.subscribe_packets();
    wire.drop_all();
    let forgotten = tokio::time::timeout(Duration::from_secs(10), async {
        loop {
            use openalgo_desktop_lib::websocket::PacketKind;
            match packets.recv().await {
                Ok(p) if matches!(p.kind, PacketKind::Refused(_)) => return,
                Ok(_) => {}
                Err(e) => panic!("{}", e),
            }
        }
    })
    .await;
    assert!(forgotten.is_ok(), "the replay was refused");
    assert!(
        within(Duration::from_secs(10), || carries(&h, OPT)).await,
        "the contract is asked for again"
    );
    h.shutdown().await;
}

/// C4: a dropped connection is told after a minute, not at every blip. When
/// the broker then ends the feed for good, the trader has to do something
/// else, so the message says that instead.
#[tokio::test(start_paused = true)]
async fn a_dropped_feed_is_told_after_a_minute_and_again_when_the_broker_ends_it() {
    let w = moody();
    w.store.upsert_sl(&stop_on(OPT)).unwrap();
    w.mon.start();
    secs(3).await;
    assert!(w.feed.holds(OPT));
    *w.feed.streams.lock() = Streaming::Down;
    secs(50).await;
    *w.feed.streams.lock() = Streaming::Live;
    secs(5).await;
    assert!(w.alerts.lock().is_empty(), "it came back by itself");

    *w.feed.streams.lock() = Streaming::Down;
    secs(120).await;
    {
        let told = w.alerts.lock();
        assert_eq!(told.len(), 1, "{:?}", told);
        assert!(told[0].contains("internet connection"), "{}", told[0]);
    }
    *w.feed.streams.lock() = Streaming::Ended("Sign in to your broker again.".into());
    secs(120).await;
    {
        let told = w.alerts.lock();
        assert_eq!(told.len(), 2, "{:?}", told);
        assert!(told[1].contains("Sign in to your broker"), "{}", told[1]);
        assert!(told[0].contains("keeps trying") && !told[1].contains("keeps trying"));
    }
    // Being opened again after a sign-in is no news.
    *w.feed.streams.lock() = Streaming::Down;
    secs(10).await;
    assert_eq!(w.alerts.lock().len(), 2);
    let withdrawn = w.withdrawn.load(Ordering::SeqCst);
    *w.feed.streams.lock() = Streaming::Live;
    secs(5).await;
    assert_eq!(w.withdrawn.load(Ordering::SeqCst), withdrawn + 1);
    assert_eq!(
        w.feed.asked_at(OPT, Instant::now()).len(),
        1,
        "held all along"
    );
    w.mon.stop().await;
}

/// A feed whose broker refuses the login.
struct NoLogin;

#[async_trait]
impl BrokerFeed for NoLogin {
    fn broker(&self) -> &'static str {
        "mock"
    }
    async fn prepare(&mut self) -> Result<(), PrepareError> {
        Err(PrepareError::AuthFailed(
            "The broker refused the login. Sign in to your broker again.".into(),
        ))
    }
    fn ws_request(&self) -> openalgo_desktop_lib::error::Result<WsRequest> {
        MockFeed::new("ws://127.0.0.1:1").ws_request()
    }
    fn subscribe_frames(&mut self, _: &[FeedSubscription]) -> Vec<Message> {
        Vec::new()
    }
    fn unsubscribe_frames(&mut self, _: &[FeedSubscription]) -> Vec<Message> {
        Vec::new()
    }
    fn parse(&mut self, _: &Message) -> Vec<FeedEvent> {
        Vec::new()
    }
}

/// The open Health alerts about scalping stops.
fn stop_alerts(h: &H) -> Vec<String> {
    health_service::active_alerts(&h.ctx)
        .unwrap()
        .into_iter()
        .filter(|a| a.alert_type.starts_with("scalping"))
        .map(|a| a.message)
        .collect()
}

/// C4: the broker refuses the feed's login while a Live stop is active. The
/// trader is told once, with what to do, and the alert ends once a new
/// sign-in brings the prices back.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_feed_the_broker_refused_is_told_once_and_the_alert_ends_with_a_new_sign_in() {
    let h = H::new().await;
    let wire = connect_feed(&h).await;
    save_live_stop(&h).await;
    assert!(stop_alerts(&h).is_empty());
    h.ctx.websocket.connect(Box::new(NoLogin)).await.unwrap();
    assert!(
        within(Duration::from_secs(6), || !stop_alerts(&h).is_empty()).await,
        "the trader is told that the stop is not watched"
    );
    let told = stop_alerts(&h);
    assert_eq!(told.len(), 1, "{:?}", told);
    assert!(
        told[0].contains(OPT) && told[0].contains("Sign in to your broker again"),
        "{}",
        told[0]
    );
    let raised = || {
        let c = h.ctx.logs.conn().unwrap();
        c.query_row(
            "SELECT COUNT(*) || '/' || MAX(timestamp) FROM health_alerts WHERE alert_type LIKE 'scalping%'",
            [],
            |r| r.get::<_, String>(0),
        )
        .unwrap()
    };
    let first = raised();
    h.clock.advance(chrono::Duration::seconds(30));
    secs(5).await;
    assert_eq!(raised(), first, "told once");
    // A new sign-in: the feed connects.
    h.ctx
        .websocket
        .connect(Box::new(MockFeed::new(wire.url.clone())))
        .await
        .unwrap();
    assert!(
        within(Duration::from_secs(6), || stop_alerts(&h).is_empty()).await,
        "{:?}",
        stop_alerts(&h)
    );
    h.shutdown().await;
}

/// C2: signing in again after the session ended. The monitor starts while
/// the master is still being downloaded, so the contract cannot be
/// resolved; once the master is there its prices are asked for, and a tick
/// through the stop sends one exit.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_stop_is_watched_once_the_master_is_loaded_after_a_sign_in() {
    let h = H::new().await;
    let wire = Wire::new().await;
    *h.mock.positions.lock() = Some(Ok(vec![pos(OPT, "NFO", "MIS", 65)]));
    *h.mock.feed_url.lock() = Some(wire.url.clone());
    save_live_stop(&h).await;
    let mon = h.ctx.scalping.monitor.clone();
    let session = h.ctx.get_broker_session().unwrap();
    BrokerAuthService::revoke(&h.ctx, SessionEndReason::Logout)
        .await
        .unwrap();
    wait_for(|| !mon.is_running()).await;
    assert_eq!(h.ctx.symbol_count(), 0, "the master went with the session");

    *h.mock.master.lock() = Some(Ok(crate::api_v1_support::master()));
    let gate = Arc::new(PlaceGate::default());
    *h.mock.master_gate.lock() = Some(gate.clone());
    BrokerAuthService::persist(&h.ctx, &session).unwrap();
    h.ctx.runtime.activate(&h.ctx, &session).await;
    gate.entered.notified().await;
    wait_for(|| mon.leg_count() == 1).await;
    secs(1).await;
    assert!(mon.subscribed().is_empty(), "nothing can be asked for yet");
    gate.release.notify_one();
    let watched = within(Duration::from_secs(4), || {
        mon.subscribed() == [key(OPT)] && carries(&h, OPT) && h.ctx.websocket.is_connected()
    });
    // A first ask can come back empty while the master is being stored;
    // the wait is far below the 5 s after which it would be asked again.
    assert!(watched.await, "watched once the master is loaded");
    for _ in 0..200 {
        wire.tick(OPT, 90.0);
        if !placed(&h).is_empty() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    mon.wait_idle().await;
    assert_eq!(placed(&h), vec![("SELL".to_string(), 65)]);
    h.shutdown().await;
}

/// The page is told, stop by stop, whether its prices are followed and when
/// the last one came. A contract the feed took while it has no connection is
/// not watched.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_page_is_told_which_stops_are_watched() {
    let h = H::new().await;
    let (cookie, _) = session(&h);
    let list = || async {
        let r = req(Method::GET, "/scalping/api/sl", None, Some(&cookie), None);
        let (s, b) = call(&h, r).await;
        assert_eq!(s, StatusCode::OK, "{}", b);
        let rows = b["data"].as_array().unwrap().clone();
        rows.iter()
            .map(|r| (r["watched"].clone(), r["last_price_at"].clone()))
            .collect::<Vec<_>>()
    };
    let until = |row: usize, watched: bool| {
        let list = &list;
        async move {
            for _ in 0..400 {
                let seen = list().await;
                if seen[row].0 == json!(watched) {
                    return seen;
                }
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
            panic!("stop {row} was never shown with watched: {watched}");
        }
    };
    save_live_stop(&h).await;
    let mon = h.ctx.scalping.monitor.clone();
    wait_for(|| mon.subscribed() == [key(OPT)]).await;
    until(0, false).await;
    let _wire = connect_feed(&h).await;
    assert_eq!(until(0, true).await, [(json!(true), Value::Null)]);
    mon.process_tick(OPT, "NFO", 100.0).await;
    let now = h.clock.now().timestamp_millis();
    assert_eq!(list().await, [(json!(true), json!(now))]);

    // The feed has no room for the next one.
    h.ctx
        .websocket
        .set_refusal(Some(Arc::new(|s: &FeedSubscription| {
            (s.symbol == OTHER).then(|| "The feed is full.".to_string())
        })));
    h.ctx.scalping.store.upsert_sl(&stop_on(OTHER)).unwrap();
    mon.request_sync();
    wait_for(|| mon.leg_count() == 2).await;
    assert_eq!(
        until(1, false).await,
        [(json!(true), json!(now)), (json!(false), Value::Null)]
    );
    h.ctx.websocket.set_refusal(None);
    let again = within(Duration::from_secs(8), || mon.subscribed().len() == 2).await;
    assert!(again, "asked for again");
    assert_eq!(list().await[1].0, json!(true));
    // With the monitor at rest nothing is watched.
    mon.stop().await;
    assert_eq!(list().await[0].0, json!(false));
    h.shutdown().await;
}

/// A stop reads as watched only once the feed took its contract, in the answer
/// to its save as in the list: until the feed has answered nobody knows
/// (null), and while it refuses the contract the stop is not watched.
#[tokio::test]
async fn a_saved_stop_is_not_called_watched_before_the_feed_took_it() {
    let h = H::new().await;
    let _wire = connect_feed(&h).await;
    let (cookie, csrf) = session(&h);
    let mon = h.ctx.scalping.monitor.clone();
    wait_for(|| mon.is_running()).await;
    let full = |s: &FeedSubscription| (s.symbol == OPT).then(|| "The feed is full.".to_string());
    h.ctx.websocket.set_refusal(Some(Arc::new(full)));
    let save = || async {
        let stop = json!({"symbol": OPT, "exchange": "NFO", "product": "MIS", "side": "BUY",
            "quantity": 65, "entry_price": 100, "initial_sl": 95});
        let (c, t) = (Some(&*cookie), Some(&*csrf));
        let (s, b) = call(&h, req(Method::POST, "/scalping/api/sl", Some(stop), c, t)).await;
        assert_eq!(s, StatusCode::OK, "{b}");
        let saved = b["data"].as_object().cloned().unwrap_or_default();
        assert_eq!(saved.get("last_price_at"), Some(&Value::Null), "{b}");
        saved.get("watched").cloned()
    };
    let listed = |wanted: bool| {
        let (h, cookie, mon) = (&h, &cookie, &mon);
        async move {
            for _ in 0..400 {
                let r = req(Method::GET, "/scalping/api/sl", None, Some(cookie), None);
                let watched = call(h, r).await.1["data"][0]["watched"].clone();
                let taken = !mon.subscribed().is_empty();
                assert!(taken || watched != json!(true), "nobody watches it");
                if watched == json!(wanted) {
                    return;
                }
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
            panic!("the list never said watched: {wanted}");
        }
    };
    assert_eq!(save().await, Some(Value::Null), "nobody has asked yet");
    listed(false).await;
    assert_eq!(save().await, Some(json!(false)));
    // It is asked for again after 5 seconds.
    h.ctx.websocket.set_refusal(None);
    listed(true).await;
    assert_eq!(save().await, Some(json!(true)));
    h.shutdown().await;
}
