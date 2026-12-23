//! The broker's plan as the manager's limit (openalgo#2735): asked for new
//! instruments only, before the pool's room, counted across every
//! consumer; what a lingering broker still counts after a release stays
//! counted until its socket is replaced, and the last release replaces it.

use super::super::tests::{fast, server, sub, wait_for};
use super::super::*;
use crate::brokers::common::streaming::{
    DeepRoom, FeedEvent, FeedMode, FeedRoom, Message, Occupancy, WsRequest,
};
use crate::brokers::mock::MockFeed;
use std::sync::atomic::Ordering;

/// A plan of `total` instruments that names its counts when full.
fn plan(total: usize) -> FeedRoom {
    Arc::new(move |s: &FeedSubscription, count: Occupancy| {
        (count.held + count.lingering >= total).then(|| {
            format!(
                "plan full: {} held, {} lingering, {} refused",
                count.held, count.lingering, s.symbol
            )
        })
    })
}

/// A broker that keeps counting what it was let go of until the socket
/// closes (Fyers HSM).
struct LingeringFeed(MockFeed);

impl BrokerFeed for LingeringFeed {
    fn broker(&self) -> &'static str {
        "lingering"
    }
    fn ws_request(&self) -> crate::error::Result<WsRequest> {
        self.0.ws_request()
    }
    fn subscribe_frames(&mut self, subs: &[FeedSubscription]) -> Vec<Message> {
        self.0.subscribe_frames(subs)
    }
    fn unsubscribe_frames(&mut self, _subs: &[FeedSubscription]) -> Vec<Message> {
        Vec::new()
    }
    fn parse(&mut self, msg: &Message) -> Vec<FeedEvent> {
        self.0.parse(msg)
    }
    fn releases_linger(&self) -> bool {
        true
    }
}

fn ltp(symbol: &str) -> FeedSubscription {
    sub(symbol, FeedMode::Ltp)
}

fn large() -> FeedConfig {
    FeedConfig {
        max_instruments: 100,
        ..fast()
    }
}

/// web test_the_101st_symbol_is_refused_with_counts and
/// test_resubscribe_and_second_mode_of_a_held_symbol_are_free: the plan
/// answers before the pool, and an instrument held already costs nothing.
#[tokio::test]
async fn the_plan_refuses_a_new_instrument_past_it_in_its_own_words() {
    let m = WebSocketManager::with_config(fast());
    m.set_room(Some(plan(2)));
    let answers = m
        .admit(vec![
            ltp("A"),
            ltp("B"),
            ltp("C"),
            sub("A", FeedMode::Quote),
        ])
        .await;
    assert_eq!(
        answers,
        vec![
            Ok(()),
            Ok(()),
            Err("plan full: 2 held, 0 lingering, C refused".to_string()),
            Ok(())
        ]
    );
    assert_eq!(m.instrument_count(), 2);
    assert_eq!(
        m.room_for(&ltp("D")),
        Err("plan full: 2 held, 0 lingering, D refused".to_string())
    );
    assert_eq!(m.room_for(&sub("B", FeedMode::Depth)), Ok(()));
    // All or none: a subscribe that crosses the plan takes nothing.
    let refused = m.subscribe(vec![ltp("A"), ltp("D")]).await;
    assert!(refused.is_err_and(|e| e.to_string().contains("D refused")));
    assert_eq!(m.instrument_count(), 2);
    // A disconnect forgets the plan.
    m.disconnect().await.unwrap();
    let after = m.admit(vec![ltp("A"), ltp("B"), ltp("C")]).await;
    assert!(after.iter().all(|a| a.is_ok()));
}

/// The plan's words win over the pool's when both are full.
#[tokio::test]
async fn the_plan_answers_before_the_pool() {
    let m = WebSocketManager::with_config(fast());
    m.set_room(Some(plan(3)));
    let answers = m.admit(vec![ltp("A"), ltp("B"), ltp("C"), ltp("D")]).await;
    assert_eq!(
        answers[3],
        Err("plan full: 3 held, 0 lingering, D refused".to_string())
    );
}

/// web test_let_go_keeps_the_slot_until_the_socket_resets and
/// test_a_lingering_symbol_comes_back_free: what the broker still counts
/// after a release is counted, comes back free, and is forgotten once the
/// socket is replaced.
#[tokio::test]
async fn a_release_counts_until_its_socket_is_replaced_and_comes_back_free() {
    let (url, seen, srv) = server(|_| (vec![], false)).await;
    let m = WebSocketManager::with_config(large());
    m.set_room(Some(plan(2)));
    m.connect(Box::new(LingeringFeed(MockFeed::new(url))))
        .await
        .unwrap();
    wait_for(|| m.is_connected()).await;
    assert_eq!(
        m.admit(vec![ltp("A"), ltp("B")]).await,
        vec![Ok(()), Ok(())]
    );
    m.unsubscribe(vec![ltp("A")]).await.unwrap();
    assert_eq!(
        m.admit(vec![ltp("C")]).await,
        vec![Err("plan full: 1 held, 1 lingering, C refused".to_string())]
    );
    // A, still on the wire, comes back without counting twice.
    assert_eq!(m.admit(vec![ltp("A")]).await, vec![Ok(())]);
    assert_eq!(
        m.registry.lock().occupancy(),
        Occupancy {
            held: 2,
            lingering: 0
        }
    );
    m.unsubscribe(vec![ltp("A")]).await.unwrap();
    assert_eq!(m.registry.lock().occupancy().lingering, 1);
    m.reconnect();
    wait_for(|| {
        seen.lock()
            .iter()
            .any(|(i, f)| *i == 1 && f.contains("NSE:B:1"))
    })
    .await;
    assert_eq!(
        m.registry.lock().occupancy(),
        Occupancy {
            held: 1,
            lingering: 0
        }
    );
    assert_eq!(m.admit(vec![ltp("C")]).await, vec![Ok(())]);
    m.disconnect().await.unwrap();
    srv.abort();
}

/// web test_last_unsubscribe_drops_the_socket_and_frees_every_slot: the
/// last release replaces the socket at once, so the broker counts nothing,
/// and it is not reported as a drop.
#[tokio::test]
async fn the_last_release_replaces_the_socket_and_frees_the_plan() {
    let (url, _seen, srv) = server(|_| (vec![], false)).await;
    let m = WebSocketManager::with_config(large());
    m.set_room(Some(plan(1)));
    m.connect(Box::new(LingeringFeed(MockFeed::new(url))))
        .await
        .unwrap();
    wait_for(|| m.is_connected()).await;
    assert_eq!(m.admit(vec![ltp("A")]).await, vec![Ok(())]);
    m.unsubscribe_all().await.unwrap();
    wait_for(|| m.stats().connects.load(Ordering::Relaxed) == 2 && m.is_connected()).await;
    assert_eq!(m.registry.lock().occupancy(), Occupancy::default());
    assert_eq!(m.admit(vec![ltp("B")]).await, vec![Ok(())]);
    assert_eq!(m.stats().disconnects.load(Ordering::Relaxed), 0);
    assert_eq!(m.stats().stalls.load(Ordering::Relaxed), 0);
    m.disconnect().await.unwrap();
    srv.abort();
}

/// A broker that unsubscribes for real frees its count at once, and its
/// socket stays.
#[tokio::test]
async fn a_broker_that_lets_go_frees_the_plan_at_once() {
    let (url, _seen, srv) = server(|_| (vec![], false)).await;
    let m = WebSocketManager::with_config(large());
    m.set_room(Some(plan(1)));
    m.connect(Box::new(MockFeed::new(url))).await.unwrap();
    wait_for(|| m.is_connected()).await;
    assert_eq!(m.admit(vec![ltp("A")]).await, vec![Ok(())]);
    m.unsubscribe(vec![ltp("A")]).await.unwrap();
    assert_eq!(m.admit(vec![ltp("B")]).await, vec![Ok(())]);
    assert_eq!(m.stats().connects.load(Ordering::Relaxed), 1);
    m.disconnect().await.unwrap();
    srv.abort();
}

/// A 30-level book of `symbol`, as Upstox's `full_d30`.
fn thirty(symbol: &str) -> FeedSubscription {
    FeedSubscription {
        depth: 30,
        ..sub(symbol, FeedMode::Depth)
    }
}

/// Web test_symbol_past_the_50th_gets_5_levels_until_one_is_freed
/// (openalgo#2898): each connection carries so many deeper books, counted
/// across every consumer in the step that places them, whether the
/// instrument is new or held in another mode; the usual levels, and another
/// reference to a book already streamed, are never counted.
#[tokio::test]
async fn a_connection_takes_so_many_deeper_books() {
    let m = WebSocketManager::with_config(large());
    m.set_deep_room(Some(DeepRoom {
        above: 5,
        per_connection: 2,
        full: Arc::new(|s| format!("{} gets 5 levels", s.symbol)),
    }));
    m.admit(vec![ltp("C"), sub("D", FeedMode::Depth)]).await;
    let answers = m
        .admit(vec![thirty("A"), thirty("B"), thirty("C"), thirty("A")])
        .await;
    let full = Err("C gets 5 levels".to_string());
    assert_eq!(answers, [Ok(()), Ok(()), full.clone(), Ok(())]);
    assert_eq!(m.room_for(&thirty("C")), full);
    assert_eq!(m.room_for(&thirty("B")), Ok(()));
    assert_eq!(m.room_for(&sub("E", FeedMode::Depth)), Ok(()));
    assert!(m.subscribe(vec![thirty("E")]).await.is_err());

    m.unsubscribe(vec![thirty("B")]).await.unwrap();
    assert_eq!(m.admit(vec![thirty("C")]).await, [Ok(())]);
}
