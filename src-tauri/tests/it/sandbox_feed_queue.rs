//! The sandbox's feed subscribe and release calls (web
//! `sandbox/websocket_execution_engine.py` `_feed_calls`,
//! marketcalls/openalgo#2192 5cf708a8a and 398f614cc): the order path never
//! waits for the broker to answer one, the calls are made in the order they
//! were decided, a failed one does not stop the next, and while the broker
//! does not answer, a call that has become unnecessary is cancelled before
//! it starts, so the backlog stays bounded and a subscribe turned away is
//! asked for again. What it holds belongs to the broker session that took
//! it: after a new sign-in it gives back nothing taken before, and takes
//! it again.
//!
//! The broker side is the real `WebSocketManager` with no socket: its
//! subscribe step records every subscribe and can hold it (a broker that
//! does not answer, for up to the manager's 10 s step deadline), and its
//! let-go hook records every release. The adapter is the production
//! `FeedTicks`.
//!
//! A cancel racing a place (web ::test_a_cancel_racing_a_place_is_queued_after_it)
//! is in `sandbox::engine`'s unit tests: the race falls between two
//! statements of the order path, which only the crate can stand between.

use crate::sandbox_support::*;
use futures_util::FutureExt;
use openalgo_desktop_lib::brokers::common::streaming::{
    FeedLetGo, FeedMode, FeedSubscription, Presubscribe,
};
use openalgo_desktop_lib::brokers::common::symbols::SymToken;
use openalgo_desktop_lib::brokers::BrokerRegistry;
use openalgo_desktop_lib::clock::SystemClock;
use openalgo_desktop_lib::sandbox::{GttRequest, SymbolKey, TickSource};
use openalgo_desktop_lib::security::keystore::MemoryKeyStore;
use openalgo_desktop_lib::services::sandbox_feed::FeedTicks;
use openalgo_desktop_lib::state::{AppState, OpenOptions};
use openalgo_desktop_lib::websocket::WebSocketManager;
use parking_lot::Mutex;
use std::collections::HashSet;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::sync::{watch, Notify};

/// How long an order may take while the feed is not answering (the web's
/// bound; a waited subscribe takes up to 55 s here).
const PROMPT: Duration = Duration::from_millis(1500);

/// The symbol whose subscribe keeps the worker busy, as a broker that does
/// not answer would.
const HOLD: &str = "HOLD";

fn nse(symbol: &str) -> SymbolKey {
    SymbolKey::new(symbol, "NSE")
}

/// What the broker heard, in order, as `(call, symbol)`.
fn log(calls: &[(&'static str, &str)]) -> Vec<(&'static str, String)> {
    calls
        .iter()
        .map(|(kind, symbol)| (*kind, symbol.to_string()))
        .collect()
}

/// The broker side of the feed: what it was asked, in order, and whether it
/// answers.
struct Broker {
    /// `("subscribe" | "release", symbol)`, in the order the broker heard
    /// them.
    calls: Mutex<Vec<(&'static str, String)>>,
    /// Symbols whose subscribe waits until [`Broker::answer`].
    held: Mutex<HashSet<String>>,
    /// Symbols whose subscribe the broker refuses.
    refused: Mutex<HashSet<String>>,
    asked: Notify,
    answering: watch::Sender<bool>,
}

impl Broker {
    fn on(feed: &WebSocketManager) -> Arc<Self> {
        let (answering, _) = watch::channel(false);
        let me = Arc::new(Self {
            calls: Mutex::default(),
            held: Mutex::default(),
            refused: Mutex::default(),
            asked: Notify::new(),
            answering,
        });
        me.attach(feed);
        me
    }

    /// Become `feed`'s broker side (again after a disconnect, which drops
    /// the hooks).
    fn attach(self: &Arc<Self>, feed: &WebSocketManager) {
        let step: Presubscribe = {
            let me = self.clone();
            Arc::new(move |subs: Vec<FeedSubscription>| {
                let me = me.clone();
                async move { me.subscribe(subs).await }.boxed()
            })
        };
        feed.set_presubscribe(Some(step));
        let let_go: FeedLetGo = {
            let me = self.clone();
            Arc::new(move |subs: &[FeedSubscription]| {
                let mut calls = me.calls.lock();
                for s in subs {
                    calls.push(("release", s.symbol.clone()));
                }
            })
        };
        feed.set_let_go(Some(let_go));
    }

    async fn subscribe(
        &self,
        subs: Vec<FeedSubscription>,
    ) -> Vec<Result<FeedSubscription, String>> {
        let wait = {
            let mut calls = self.calls.lock();
            let held = self.held.lock();
            let mut wait = false;
            for s in &subs {
                calls.push(("subscribe", s.symbol.clone()));
                wait |= held.contains(&s.symbol);
            }
            wait
        };
        if wait {
            self.asked.notify_one();
            let mut answering = self.answering.subscribe();
            let _ = answering.wait_for(|on| *on).await;
        }
        let refused = self.refused.lock();
        subs.into_iter()
            .map(|s| {
                if refused.contains(&s.symbol) {
                    Err("The broker refused this instrument.".to_string())
                } else {
                    Ok(s)
                }
            })
            .collect()
    }

    /// The broker stops answering these symbols' subscribes.
    fn hold(&self, symbols: &[&str]) {
        self.held
            .lock()
            .extend(symbols.iter().map(|s| s.to_string()));
    }

    fn refuse(&self, symbol: &str) {
        self.refused.lock().insert(symbol.to_string());
    }

    /// The broker answers again.
    fn answer(&self) {
        self.answering.send_replace(true);
    }

    /// Wait until the broker has been asked for a subscribe it holds.
    async fn until_asked(&self) {
        tokio::time::timeout(Duration::from_secs(10), self.asked.notified())
            .await
            .expect("the broker was asked to subscribe");
    }

    /// Everything the broker heard, in order.
    fn calls(&self) -> Vec<(&'static str, String)> {
        self.calls.lock().clone()
    }

    /// What the broker heard for one symbol, in order.
    fn calls_for(&self, symbol: &str) -> Vec<&'static str> {
        self.calls
            .lock()
            .iter()
            .filter(|(_, s)| s == symbol)
            .map(|(kind, _)| *kind)
            .collect()
    }
}

fn listing(symbol: &str, n: usize) -> SymToken {
    SymToken {
        symbol: symbol.into(),
        brsymbol: symbol.into(),
        name: symbol.into(),
        exchange: "NSE".into(),
        brexchange: "NSE".into(),
        token: (10_000 + n).to_string(),
        expiry: String::new(),
        strike: 0.0,
        lot_size: 1,
        instrument_type: "EQ".into(),
        tick_size: 0.05,
    }
}

/// The production adapter on a feed whose broker side is a [`Broker`].
/// (Fields drop in order: the data folder goes after the app that has it
/// open.)
struct Rig {
    ticks: Arc<FeedTicks>,
    broker: Arc<Broker>,
    feed: Arc<WebSocketManager>,
    ctx: Arc<AppState>,
    _dir: tempfile::TempDir,
}

impl Rig {
    /// `symbols` listed on NSE in the symbol master, with [`HOLD`] and
    /// `SETTLED`.
    fn new(symbols: &[String]) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let ctx = AppState::open(
            dir.path(),
            OpenOptions {
                keystore: Arc::new(MemoryKeyStore::new()),
                clock: Arc::new(SystemClock),
                brokers: Arc::new(BrokerRegistry::new()),
            },
        )
        .expect("open app state");
        let helpers = [HOLD, "SETTLED"].map(String::from);
        ctx.symbols.load(
            symbols
                .iter()
                .chain(helpers.iter())
                .enumerate()
                .map(|(n, s)| listing(s, n))
                .collect(),
        );
        let feed = Arc::new(WebSocketManager::new());
        let broker = Broker::on(&feed);
        let ticks = FeedTicks::with_feed(&ctx, feed.clone());
        Self {
            ticks,
            broker,
            feed,
            ctx,
            _dir: dir,
        }
    }

    fn of(symbols: &[&str]) -> Self {
        Self::new(&symbols.iter().map(|s| s.to_string()).collect::<Vec<_>>())
    }

    fn watch(&self, symbol: &str) {
        self.ticks.watch(&nse(symbol));
    }

    fn unwatch(&self, symbol: &str) {
        self.ticks.unwatch(&nse(symbol));
    }

    fn subscribed(&self, symbol: &str) -> bool {
        self.feed.subscriptions().iter().any(|s| s.symbol == symbol)
    }

    async fn until_subscribed(&self, symbol: &str) {
        for _ in 0..1000 {
            if self.subscribed(symbol) {
                return;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        panic!("{symbol} was never subscribed");
    }

    /// Keep the worker busy on a subscribe the broker does not answer
    /// until [`Broker::answer`].
    async fn hold_worker(&self) {
        self.broker.hold(&[HOLD]);
        self.watch(HOLD);
        self.broker.until_asked().await;
    }

    /// Wait until every call decided so far has been made: the worker makes
    /// them oldest first, so a symbol watched now is subscribed only after
    /// them.
    async fn settle(&self) {
        self.watch("SETTLED");
        self.until_subscribed("SETTLED").await;
    }

    /// A new broker session, in the order the runtime starts one
    /// (`BrokerRuntime::activate`, its teardown first): the bus's session
    /// generation moves on, the feed forgets every reference and ends that
    /// generation and every earlier one in the same step, and the new
    /// session's generation starts.
    async fn new_broker_session(&self) {
        let ended = self.ctx.bus.begin_session();
        self.feed.end_session(ended).await.unwrap();
        self.broker.attach(&self.feed);
        self.ctx.bus.begin_session();
    }

    /// Another holder (an 8765 client, a strategy, a scalping stop) takes
    /// `symbol` in LTP mode, as the sandbox does; its reference.
    async fn client_takes(&self, symbol: &str) -> FeedSubscription {
        let row = self.ctx.symbols.by_symbol("NSE", symbol).expect("listed");
        let reference = FeedSubscription {
            symbol: symbol.into(),
            exchange: "NSE".into(),
            token: row.token.clone(),
            brsymbol: row.br_symbol().to_string(),
            brexchange: row.br_exchange().to_string(),
            mode: FeedMode::Ltp,
            depth: 5,
        };
        self.feed.subscribe(vec![reference.clone()]).await.unwrap();
        reference
    }

    async fn close(self) {
        self.broker.answer();
        drop(self.ticks);
        self.ctx.shutdown().await;
    }
}

/// Web test/test_gthread_sandbox_lifecycle.py::test_placing_an_order_does_not_wait_for_the_feed_to_acknowledge
/// and ::test_no_order_path_hook_waits_for_the_feed (order_completed,
/// position_opened, gtt_placed); test/test_gthread_sandbox_eventlet.py's
/// test of the same name (issue #2104). Placing, cancelling and filling an
/// order and placing a GTT tell the engine without waiting, and the engine
/// hands the subscribe to the feed's own worker: none of them waits for a
/// broker that does not answer.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn no_order_path_waits_for_the_feed_to_acknowledge() {
    let rig = Rig::of(&["RELIANCE", "ZEEL", "SBIN"]);
    rig.broker.hold(&["RELIANCE", "ZEEL", "SBIN"]);
    let env = Env::at("2026-10-05 10:00:00");
    env.ltp("RELIANCE", "NSE", "1300");
    env.ltp("ZEEL", "NSE", "100");
    env.ltp("SBIN", "NSE", "800");
    env.sb.start_engine(rig.ticks.clone()).await.unwrap();

    let started = Instant::now();
    let resting = place(
        &env,
        limit(req("RELIANCE", "NSE", "BUY", 1, "LIMIT", "MIS"), "1200"),
    )
    .await;
    let placing = started.elapsed();
    // The subscribe reached the broker, which is not answering it.
    rig.broker.until_asked().await;
    assert!(placing < PROMPT, "placing the order waited {placing:?}");

    let started = Instant::now();
    env.sb.cancel_order(&resting).await.unwrap();
    let cancelling = started.elapsed();
    assert!(cancelling < PROMPT, "cancelling waited {cancelling:?}");

    let started = Instant::now();
    place(&env, req("ZEEL", "NSE", "BUY", 1, "MARKET", "MIS")).await;
    let filling = started.elapsed();
    assert!(
        filling < PROMPT,
        "a fill opening a position waited {filling:?}"
    );

    let started = Instant::now();
    env.sb
        .place_gtt(GttRequest {
            trigger_type: "SINGLE".into(),
            symbol: "SBIN".into(),
            exchange: "NSE".into(),
            action: "BUY".into(),
            product: "CNC".into(),
            quantity: 1.into(),
            pricetype: "LIMIT".into(),
            price: Some(d("700")),
            triggerprice_sl: Some(d("700")),
            strategy: Some("gtt-test".into()),
            ..GttRequest::default()
        })
        .await
        .unwrap();
    let gtt = started.elapsed();
    assert!(gtt < PROMPT, "placing the GTT waited {gtt:?}");
    assert_eq!(
        rig.broker.calls_for("RELIANCE"),
        ["subscribe"],
        "everything above ran while the broker held that subscribe"
    );

    rig.broker.answer();
    env.sb.stop_engine().await;
    env.shutdown().await;
    rig.close().await;
}

/// Web test/test_gthread_sandbox_lifecycle.py::test_a_quick_place_then_cancel_unsubscribes_after_it_subscribes
/// (as 398f614cc left it): the release lands while the subscribe is on its
/// way to the broker, and follows it; it never overtakes it.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_release_while_the_subscribe_is_in_flight_follows_it() {
    let rig = Rig::of(&["RELIANCE"]);
    rig.broker.hold(&["RELIANCE"]);
    rig.watch("RELIANCE");
    rig.broker.until_asked().await;
    rig.unwatch("RELIANCE");
    rig.broker.answer();
    rig.settle().await;

    assert_eq!(rig.broker.calls_for("RELIANCE"), ["subscribe", "release"]);
    assert!(!rig.subscribed("RELIANCE"));
    rig.close().await;
}

/// Web test/test_gthread_sandbox_lifecycle.py::test_a_failed_subscribe_does_not_stop_the_next_one.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_failed_subscribe_does_not_stop_the_next_one() {
    let rig = Rig::of(&["RELIANCE", "ZEEL"]);
    rig.broker.refuse("RELIANCE");
    rig.watch("RELIANCE");
    rig.watch("ZEEL");
    rig.settle().await;

    assert_eq!(rig.broker.calls_for("RELIANCE"), ["subscribe"]);
    assert_eq!(rig.broker.calls_for("ZEEL"), ["subscribe"]);
    assert!(!rig.subscribed("RELIANCE"));
    assert!(rig.subscribed("ZEEL"));
    rig.close().await;
}

/// Web test/test_gthread_sandbox_lifecycle.py::test_a_subscribe_still_waiting_is_cancelled_by_its_unsubscribe
/// (398f614cc): neither call reaches the broker, and the symbol ends
/// unstreamed.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_subscribe_still_waiting_is_cancelled_by_its_release() {
    let rig = Rig::of(&["RELIANCE", "ZEEL"]);
    rig.hold_worker().await;
    rig.watch("RELIANCE");
    rig.unwatch("RELIANCE");
    rig.watch("ZEEL");
    rig.broker.answer();
    rig.until_subscribed("ZEEL").await;

    assert_eq!(
        rig.broker.calls(),
        log(&[("subscribe", HOLD), ("subscribe", "ZEEL")])
    );
    assert!(!rig.subscribed("RELIANCE"));
    rig.close().await;
}

/// Web test/test_gthread_sandbox_lifecycle.py::test_an_unsubscribe_then_a_subscribe_are_both_kept
/// (398f614cc): the release lets go of what is held, and the subscribe
/// after it is the one that streams the symbol.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_release_then_a_subscribe_are_both_kept() {
    let rig = Rig::of(&["RELIANCE", "ZEEL"]);
    rig.watch("RELIANCE");
    rig.until_subscribed("RELIANCE").await;
    rig.hold_worker().await;
    rig.unwatch("RELIANCE");
    rig.watch("RELIANCE");
    rig.watch("ZEEL");
    rig.broker.answer();
    rig.until_subscribed("ZEEL").await;

    assert_eq!(
        rig.broker.calls(),
        log(&[
            ("subscribe", "RELIANCE"),
            ("subscribe", HOLD),
            ("release", "RELIANCE"),
            ("subscribe", "RELIANCE"),
            ("subscribe", "ZEEL"),
        ])
    );
    assert!(rig.subscribed("RELIANCE"));
    rig.close().await;
}

/// Web test/test_gthread_sandbox_lifecycle.py::test_the_queue_stays_bounded_while_the_feed_does_not_answer
/// (398f614cc): orders keep coming on one symbol while the broker does not
/// answer, and the calls do not pile up with them. The symbol ends where
/// the engine left it, released once, and a symbol asked for after them
/// is subscribed next, not behind 500 subscribes and releases.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_queue_stays_bounded_while_the_feed_does_not_answer() {
    let rig = Rig::of(&["RELIANCE", "ZEEL"]);
    rig.watch("RELIANCE");
    rig.until_subscribed("RELIANCE").await;
    rig.hold_worker().await;
    rig.unwatch("RELIANCE");
    for _ in 0..500 {
        rig.watch("RELIANCE");
        rig.unwatch("RELIANCE");
    }
    rig.watch("ZEEL");
    rig.broker.answer();
    rig.until_subscribed("ZEEL").await;

    assert_eq!(
        rig.broker.calls(),
        log(&[
            ("subscribe", "RELIANCE"),
            ("subscribe", HOLD),
            ("release", "RELIANCE"),
            ("subscribe", "ZEEL"),
        ])
    );
    assert!(!rig.subscribed("RELIANCE"));
    rig.close().await;
}

/// What a full queue turns away is asked for again (desktop; the web's
/// queue is unbounded apart from the cancellation above). While the broker
/// does not answer, subscribes for more symbols than the queue's 1024
/// calls are turned away; each stays watched, so the engine's quiet-feed
/// backoff (its `resubscribe`, SB-01) asks for it again. A turned-away
/// watch used to leave the watch list, and the backoff then never asked.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_watch_a_full_queue_turned_away_is_asked_for_again() {
    let names: Vec<String> = (0..1100).map(|n| format!("S{n:04}")).collect();
    let rig = Rig::new(&names);
    rig.hold_worker().await;
    for name in &names {
        rig.watch(name);
    }
    rig.broker.answer();
    // The last subscribe the queue took is made once the worker reaches it.
    rig.until_subscribed("S1023").await;
    assert!(
        !rig.subscribed("S1099"),
        "a subscribe beyond the queue's room was made"
    );

    rig.ticks.resubscribe(&nse("S1099"));
    rig.until_subscribed("S1099").await;
    rig.close().await;
}

/// What the sandbox took before a new broker session is never given back
/// (integration review of 1.0.10, CLAUDE.md "Feed parity with the web": a
/// reference belongs to the broker session that took it). The feed forgot
/// it with the ended session, and another holder (an 8765 client here; a
/// strategy, a scalping stop or a Flow node alike) took the symbol in the
/// new one. Releasing it once the sandbox's order ends leaves that holder
/// streaming; the sandbox gave its reference back before, and the
/// holder's prices stopped with no error. The strategies' form is
/// `strategy::hygiene::a_run_ending_after_a_new_broker_session_leaves_another_holders_price`.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_release_after_a_new_broker_session_leaves_another_holders_price() {
    let rig = Rig::of(&["RELIANCE"]);
    rig.watch("RELIANCE");
    rig.until_subscribed("RELIANCE").await;

    rig.new_broker_session().await;
    rig.client_takes("RELIANCE").await;
    rig.unwatch("RELIANCE");
    rig.settle().await;

    assert!(rig.subscribed("RELIANCE"), "the client's reference stays");
    rig.close().await;
}

/// The same for the quiet-feed resubscribe (SB-01): it lets go only of a
/// reference this session counts for the sandbox, so after it the sandbox
/// holds one of its own beside the other holder's, and that holder going
/// away leaves the sandbox streaming. It took the other holder's
/// reference before, and then held one the feed counted for nobody else.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_resubscribe_after_a_new_broker_session_leaves_another_holders_price() {
    let rig = Rig::of(&["RELIANCE"]);
    rig.watch("RELIANCE");
    rig.until_subscribed("RELIANCE").await;

    rig.new_broker_session().await;
    let client = rig.client_takes("RELIANCE").await;
    rig.ticks.resubscribe(&nse("RELIANCE"));
    rig.settle().await;
    rig.feed.unsubscribe(vec![client]).await.unwrap();

    assert!(
        rig.subscribed("RELIANCE"),
        "the sandbox's own reference stays"
    );
    rig.close().await;
}

/// Web test/test_websocket_cache_invalidation.py::test_internal_client_restores_subscriptions_after_reauthentication
/// (marketcalls/openalgo#2277, 9512aa5fe), for the sandbox: what it
/// streams for its orders is taken again in a new broker session without
/// waiting for the symbol's prices to go quiet, and once released goes
/// back, so the feed carries nothing.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_new_broker_session_takes_the_sandboxs_symbols_again() {
    let rig = Rig::of(&["RELIANCE"]);
    rig.watch("RELIANCE");
    rig.until_subscribed("RELIANCE").await;

    rig.new_broker_session().await;
    rig.until_subscribed("RELIANCE").await;
    rig.unwatch("RELIANCE");
    rig.settle().await;

    assert!(
        !rig.subscribed("RELIANCE"),
        "{:?}",
        rig.feed.subscriptions()
    );
    rig.close().await;
}
