//! Audit P-10, web broker/dhan/streaming/dhan_adapter.py:409-412 and
//! 972-1066 (`depth_20_timeouts`, `_fallback_monitor_loop`): a 20-level
//! book that does not come within 30 s of the subscription, or stops for
//! 30 s, falls back to the main feed's 5 levels while held; a book that
//! keeps coming stays on the depth socket.

use super::super::{BrokerBridge, DesiredKey};
use super::{DeepFeed, Silence, DEEP_SOCKETS};
use crate::brokers::common::streaming::{
    FeedEvent, FeedMode, FeedSubscription, NormalizedDepth, Presubscribe,
};
use crate::brokers::common::symbols::{SymToken, SymbolResolver};
use crate::events::EventBus;
use crate::feed::source::{InstrumentKey, MarketDataSource, Mode};
use crate::websocket::WebSocketManager;
use futures_util::FutureExt;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::Notify;

pub(super) fn row(symbol: &str, token: &str) -> SymToken {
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

/// A bridge whose deeper books come from `deep`, its main feed not
/// connected.
pub(super) fn bridge_on(
    deep: [Arc<WebSocketManager>; DEEP_SOCKETS],
    symbols: SymbolResolver,
) -> Arc<BrokerBridge> {
    BrokerBridge::with_deep_managers(Arc::default(), deep, symbols)
}

/// Dhan's 20 levels: silent for 30 s, at any time, and the book steps down.
pub(super) const TWENTY: DeepFeed = DeepFeed {
    levels: 20,
    started: true,
    silence: Some(Silence {
        after: Duration::from_secs(30),
        until_first: false,
    }),
};

fn stepped_down(bridge: &BrokerBridge, key: &DesiredKey) -> bool {
    let st = bridge.state.lock();
    st.deep_books.stepped_down.contains_key(key)
}

/// A Dhan-like bridge: 20-level books on a socket of their own, 30 s of
/// silence before one falls back.
fn dhan_like() -> (Arc<BrokerBridge>, Arc<WebSocketManager>) {
    let depth = Arc::new(WebSocketManager::new());
    let symbols = SymbolResolver::new();
    symbols.load(vec![row("SBIN", "3045"), row("INFY", "1594")]);
    let bridge = bridge_on([depth.clone(), Arc::default()], symbols);
    bridge.set_deep_feed(0, TWENTY);
    bridge.start();
    (bridge, depth)
}

pub(super) fn book_of(symbol: &str, levels: usize) -> Arc<FeedEvent> {
    Arc::new(FeedEvent::Depth(NormalizedDepth {
        symbol: symbol.into(),
        exchange: "NSE".into(),
        buy: vec![Default::default(); levels],
        sell: vec![Default::default(); levels],
        ..Default::default()
    }))
}

fn book(symbol: &str) -> Arc<FeedEvent> {
    book_of(symbol, 20)
}

fn on_main_at_depth(bridge: &BrokerBridge, symbol: &str) -> Option<u8> {
    bridge
        .applied()
        .iter()
        .find(|s| s.symbol == symbol && s.mode == FeedMode::Depth)
        .map(|s| s.depth)
}

fn on_depth_socket(bridge: &BrokerBridge, symbol: &str) -> bool {
    bridge.applied_deep().iter().any(|s| s.symbol == symbol)
}

/// Let the bridge's tasks run on the paused clock.
pub(super) async fn settle() {
    for _ in 0..50 {
        tokio::task::yield_now().await;
    }
}

#[tokio::test(start_paused = true)]
async fn a_silent_deep_book_falls_back_and_a_live_one_stays() {
    let (bridge, depth) = dhan_like();
    let sbin = InstrumentKey::new("SBIN", "NSE");
    let infy = InstrumentKey::new("INFY", "NSE");
    assert_eq!(bridge.subscribe(&sbin, Mode::Depth, 20).await, Ok(()));
    assert_eq!(bridge.subscribe(&infy, Mode::Depth, 20).await, Ok(()));
    assert!(on_depth_socket(&bridge, "SBIN") && on_depth_socket(&bridge, "INFY"));

    // INFY's book keeps coming; SBIN's never does.
    for _ in 0..3 {
        tokio::time::advance(Duration::from_secs(10)).await;
        depth.emit(book("INFY"));
        settle().await;
    }
    tokio::time::advance(Duration::from_secs(1)).await;
    settle().await;
    assert!(
        !on_depth_socket(&bridge, "SBIN"),
        "{:?}",
        bridge.applied_deep()
    );
    assert_eq!(on_main_at_depth(&bridge, "SBIN"), Some(5));
    assert!(on_depth_socket(&bridge, "INFY"));

    // INFY's book stops: it falls back 30 s after the last one.
    tokio::time::advance(Duration::from_secs(31)).await;
    settle().await;
    assert!(!on_depth_socket(&bridge, "INFY"));
    assert_eq!(on_main_at_depth(&bridge, "INFY"), Some(5));

    // The web does not move it back; a new subscription tries 20 again.
    assert_eq!(bridge.unsubscribe(&sbin, Mode::Depth, 20).await, Ok(()));
    settle().await;
    assert_eq!(bridge.subscribe(&sbin, Mode::Depth, 20).await, Ok(()));
    assert!(on_depth_socket(&bridge, "SBIN"));
    bridge.stop().await;
}

/// A broker whose web adapter has no such fallback (Fyers' TBT) keeps its
/// deep book however quiet it is.
#[tokio::test(start_paused = true)]
async fn without_a_timeout_a_quiet_deep_book_stays() {
    let (bridge, _depth) = dhan_like();
    bridge.set_deep_feed(0, DeepFeed::streams(20));
    let sbin = InstrumentKey::new("SBIN", "NSE");
    assert_eq!(bridge.subscribe(&sbin, Mode::Depth, 20).await, Ok(()));
    tokio::time::advance(Duration::from_secs(120)).await;
    settle().await;
    assert!(on_depth_socket(&bridge, "SBIN"));
    bridge.stop().await;
}

/// The broker's step before a new instrument on the main feed: the first
/// time it says it was asked, then answers once `gate` is notified; after
/// that it answers at once.
fn held_once(asked: Arc<Notify>, gate: Arc<Notify>) -> Presubscribe {
    let first = Arc::new(AtomicBool::new(true));
    Arc::new(move |subs: Vec<FeedSubscription>| {
        let (asked, gate) = (asked.clone(), gate.clone());
        let hold = first.swap(false, Ordering::SeqCst);
        async move {
            if hold {
                asked.notify_one();
                gate.notified().await;
            }
            subs.into_iter().map(Ok).collect()
        }
        .boxed()
    })
}

/// A silent deep book's move to the main feed's levels that a new sign-in
/// overtakes (its main-feed take still with the broker as the managers
/// forget the ended session and the bridge resets) records nothing. Were
/// it recorded, the key would read as served on the main feed with no
/// reference behind it: the new session's resync would not take it again,
/// and the client would get no book until it subscribed again.
#[tokio::test(start_paused = true)]
async fn a_fall_back_a_new_broker_session_overtakes_records_nothing() {
    let (bridge, depth) = dhan_like();
    let main = bridge.manager.clone();
    let sessions = Arc::new(EventBus::new());
    bridge.follow_sessions(sessions.clone());
    let sbin = InstrumentKey::new("SBIN", "NSE");
    assert_eq!(bridge.subscribe(&sbin, Mode::Depth, 20).await, Ok(()));
    assert!(on_depth_socket(&bridge, "SBIN"));
    settle().await;

    // `BrokerRuntime::activate`: the teardown ends the session on both
    // managers; the 30 s of silence run out before the bridge resets.
    let ended = sessions.begin_session();
    main.end_session(ended).await.unwrap();
    depth.end_session(ended).await.unwrap();
    let (asked, gate) = (Arc::new(Notify::new()), Arc::new(Notify::new()));
    main.set_presubscribe(Some(held_once(asked.clone(), gate.clone())));
    tokio::time::advance(Duration::from_secs(31)).await;
    asked.notified().await;
    bridge.reset();
    sessions.begin_session();
    bridge.set_deep_feed(0, TWENTY);
    bridge.resync();
    gate.notify_one();

    let k = (sbin.clone(), Mode::Depth, 20);
    for _ in 0..20 {
        settle().await;
        if on_depth_socket(&bridge, "SBIN") {
            break;
        }
    }
    assert!(!stepped_down(&bridge, &k));
    assert!(
        on_depth_socket(&bridge, "SBIN"),
        "taken afresh in the new session: {:?}",
        bridge.applied()
    );
    assert_eq!(
        (main.subscriptions().len(), depth.subscriptions().len()),
        (1, 1)
    );

    assert_eq!(bridge.unsubscribe(&sbin, Mode::Depth, 20).await, Ok(()));
    settle().await;
    assert!(
        main.subscriptions().is_empty(),
        "{:?}",
        main.subscriptions()
    );
    assert!(
        depth.subscriptions().is_empty(),
        "{:?}",
        depth.subscriptions()
    );
    bridge.stop().await;
}
