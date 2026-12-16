//! The bridge's waiters and retries (audit C01, C02), and its takes across
//! a broker session change.

use super::super::BrokerBridge;
use crate::brokers::common::streaming::{FeedSubscription, Presubscribe};
use crate::brokers::common::symbols::{tests::row, SymbolResolver};
use crate::events::EventBus;
use crate::feed::source::{InstrumentKey, MarketDataSource, Mode};
use crate::websocket::WebSocketManager;
use futures_util::FutureExt;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::Notify;
use tokio::time::Instant;

fn bridge() -> Arc<BrokerBridge> {
    BrokerBridge::new(Arc::new(WebSocketManager::new()), SymbolResolver::new())
}

fn sbin() -> InstrumentKey {
    InstrumentKey::new("SBIN", "NSE")
}

/// A retry is for a reference still held that nobody wants: one for a key
/// the managers forgot (a new broker session) or that is wanted again is
/// dropped, so the reconcile loop is not woken for nothing.
#[tokio::test]
async fn a_retry_for_nothing_held_is_dropped() {
    let b = bridge();
    let k = (sbin(), Mode::Ltp, 5);
    b.state
        .lock()
        .ops
        .retry
        .insert(k.clone(), (Instant::now(), 0));
    assert!(b.state.lock().ops.next_retry().is_some());
    b.plan();
    assert_eq!(b.state.lock().ops.next_retry(), None, "nothing is held");

    b.state
        .lock()
        .ops
        .retry
        .insert(k, (Instant::now() + Duration::from_secs(5), 1));
    b.reset();
    assert_eq!(b.state.lock().ops.next_retry(), None, "a new session");
}

/// A key the managers hold nothing for is released at once, and one
/// subscribed again before its release started answers that release:
/// another owner keeps the key.
#[tokio::test]
async fn a_release_of_nothing_held_and_a_key_wanted_again_answer_at_once() {
    let b = bridge();
    let released = b.unsubscribe(&sbin(), Mode::Quote, 5).now_or_never();
    assert_eq!(released, Some(Ok(())));

    let k = (sbin(), Mode::Quote, 5);
    let waiter = {
        let mut st = b.state.lock();
        st.ops.wait_release(k.clone())
    };
    drop(b.subscribe(&sbin(), Mode::Quote, 5));
    assert_eq!(waiter.now_or_never(), Some(Ok(Ok(()))));
    let ops = b.operations();
    assert_eq!((ops.waiting, ops.releasing), (1, 0));
}

/// A bridge that follows a bus's broker sessions, as the app's does, over
/// a manager with SBIN in its symbol master.
fn following() -> (Arc<BrokerBridge>, Arc<WebSocketManager>, Arc<EventBus>) {
    let manager = Arc::new(WebSocketManager::new());
    let symbols = SymbolResolver::new();
    symbols.load(vec![row("SBIN", "SBIN", "NSE", "3045")]);
    let b = BrokerBridge::new(manager.clone(), symbols);
    let sessions = Arc::new(EventBus::new());
    b.follow_sessions(sessions.clone());
    (b, manager, sessions)
}

/// The broker's step before a new instrument (Samco's REST lookup): it
/// says it was asked, then answers once `gate` is notified.
fn held_step(asked: Arc<Notify>, gate: Arc<Notify>) -> Presubscribe {
    Arc::new(move |subs: Vec<FeedSubscription>| {
        let (asked, gate) = (asked.clone(), gate.clone());
        async move {
            asked.notify_one();
            gate.notified().await;
            subs.into_iter().map(Ok).collect()
        }
        .boxed()
    })
}

async fn until(what: impl Fn() -> bool) {
    for _ in 0..500 {
        if what() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("never came to pass");
}

/// A client's take whose broker step spans a new sign-in: the managers
/// forgot the ended session's references, the take reaches the manager
/// after that, and the bridge takes the key again in the new session
/// (`resync`). The late take was counted for nobody, so once the client
/// let go the broker kept streaming the instrument until the next sign-in.
/// It is not counted now: the client's take in the new session is the
/// only reference, and letting go leaves nothing.
#[tokio::test]
async fn a_take_that_lands_after_its_broker_session_ended_is_not_left_behind() {
    let (b, manager, sessions) = following();
    let (asked, gate) = (Arc::new(Notify::new()), Arc::new(Notify::new()));
    manager.set_presubscribe(Some(held_step(asked.clone(), gate.clone())));
    b.start();
    let subscribed = tokio::spawn(b.subscribe(&sbin(), Mode::Ltp, 5));
    asked.notified().await;

    // `BrokerRuntime::activate`: the teardown, then the new session.
    let ended = sessions.begin_session();
    manager.end_session(ended).await.unwrap();
    b.reset();
    sessions.begin_session();
    b.resync();
    gate.notify_one();

    assert_eq!(subscribed.await.unwrap(), Ok(()));
    let k = (sbin(), Mode::Ltp, 5);
    until(|| b.state.lock().applied.contains_key(&k)).await;
    assert_eq!(manager.subscriptions().len(), 1);
    assert_eq!(b.unsubscribe(&sbin(), Mode::Ltp, 5).await, Ok(()));
    assert!(
        manager.subscriptions().is_empty(),
        "{:?}",
        manager.subscriptions()
    );
    b.stop().await;
}

/// A take asked while no broker session runs (between a teardown and the
/// next session, or signed out) is answered, not counted and not recorded,
/// and the bridge asks the broker once: asked again before a new session
/// begins it would be answered the same way. The new session's `resync`
/// takes it.
#[tokio::test]
async fn a_take_while_no_broker_session_runs_waits_for_the_next() {
    let (b, manager, sessions) = following();
    let ended = sessions.begin_session();
    manager.end_session(ended).await.unwrap();
    b.reset();
    let asked = Arc::new(AtomicUsize::new(0));
    let counted = asked.clone();
    manager.set_presubscribe(Some(Arc::new(move |subs: Vec<FeedSubscription>| {
        counted.fetch_add(1, Ordering::SeqCst);
        async move { subs.into_iter().map(Ok).collect() }.boxed()
    })));
    b.start();

    assert_eq!(b.subscribe(&sbin(), Mode::Ltp, 5).await, Ok(()));
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert_eq!(asked.load(Ordering::SeqCst), 1, "asked once");
    let k = (sbin(), Mode::Ltp, 5);
    assert!(!b.state.lock().applied.contains_key(&k));
    assert!(manager.subscriptions().is_empty());

    sessions.begin_session();
    b.resync();
    until(|| b.state.lock().applied.contains_key(&k)).await;
    assert_eq!(manager.subscriptions().len(), 1);
    assert_eq!(b.unsubscribe(&sbin(), Mode::Ltp, 5).await, Ok(()));
    assert!(manager.subscriptions().is_empty());
    b.stop().await;
}
