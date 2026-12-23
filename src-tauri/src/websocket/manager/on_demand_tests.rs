//! Sockets that are open only while they carry something
//! (`BrokerFeed::idle_close`), as the web's Dhan adapter keeps its deeper
//! books' connections within the five Dhan allows a login (openalgo#2899):
//! nothing connects before the first subscription, the socket closes once
//! the last one has gone for the feed's idle time, with the feed's farewell,
//! and the next subscription opens it again.

use super::pool_tests::{broker, on, sub, until, Seen};
use super::*;
use crate::brokers::common::streaming::{FeedEvent, Message, WsRequest};
use crate::brokers::mock::MockFeed;

struct OnDemand {
    feed: MockFeed,
    idle: Duration,
    /// One instrument a socket, streamed until it closes (Dhan's 200
    /// levels).
    lingers: bool,
}

impl BrokerFeed for OnDemand {
    fn broker(&self) -> &'static str {
        "on_demand"
    }
    fn ws_request(&self) -> crate::error::Result<WsRequest> {
        self.feed.ws_request()
    }
    fn subscribe_frames(&mut self, subs: &[FeedSubscription]) -> Vec<Message> {
        self.feed.subscribe_frames(subs)
    }
    fn unsubscribe_frames(&mut self, subs: &[FeedSubscription]) -> Vec<Message> {
        if self.lingers {
            Vec::new()
        } else {
            self.feed.unsubscribe_frames(subs)
        }
    }
    fn parse(&mut self, msg: &Message) -> Vec<FeedEvent> {
        match msg {
            Message::Text(t) if t == "NO PLAN" => {
                vec![FeedEvent::Stop(StopKind::Other, "no plan".into())]
            }
            m => self.feed.parse(m),
        }
    }
    fn idle_close(&self) -> Option<Duration> {
        Some(self.idle)
    }
    fn releases_linger(&self) -> bool {
        self.lingers
    }
    fn farewell_frames(&self) -> Vec<Message> {
        vec![Message::Text("bye".into())]
    }
}

async fn started(url: &str, idle: Duration, limits: PoolLimits, lingers: bool) -> WebSocketManager {
    let m = WebSocketManager::new();
    let make = {
        let url = url.to_string();
        move || OnDemand {
            feed: MockFeed::new(url.clone()),
            idle,
            lingers,
        }
    };
    let first = Box::new(make());
    let more: FeedFactory = Arc::new(move || Some(Box::new(make()) as Box<dyn BrokerFeed>));
    m.connect_pool(first, more, limits).await.expect("starts");
    m
}

fn byes(seen: &Seen) -> Vec<usize> {
    let seen = seen.lock();
    seen.iter()
        .filter(|(_, f)| f == "bye")
        .map(|(conn, _)| *conn)
        .collect()
}

#[tokio::test]
async fn a_socket_opens_with_its_first_instrument_and_closes_after_its_last() {
    let (url, seen, srv) = broker(Vec::new()).await;
    let idle = Duration::from_millis(150);
    let m = started(&url, idle, PoolLimits::single(10), false).await;
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert_eq!(m.status(), FeedStatus::Disconnected);
    assert_eq!(
        m.stats().connection().connects,
        0,
        "nothing asked for it yet"
    );

    assert_eq!(m.admit(vec![sub("A")]).await, [Ok(())]);
    until("A on the first socket", || on(&seen, 0, "A")).await;

    // Let go of and taken again within the idle time: the same socket.
    m.release(vec![sub("A")]).await;
    assert_eq!(m.admit(vec![sub("B")]).await, [Ok(())]);
    until("B on the first socket", || on(&seen, 0, "B")).await;
    tokio::time::sleep(idle * 2).await;
    assert!(m.is_connected(), "it carries B");

    m.release(vec![sub("B")]).await;
    until("the farewell", || byes(&seen) == [0]).await;
    until("the socket closed", || {
        m.status() == FeedStatus::Disconnected
    })
    .await;

    assert_eq!(m.admit(vec![sub("C")]).await, [Ok(())]);
    until("C on a new socket", || on(&seen, 1, "C")).await;
    m.disconnect().await.unwrap();
    srv.abort();
}

/// One instrument a socket, let go of by closing it: the next one never goes
/// on a socket that still streams the last, and its place is free once that
/// socket has closed.
#[tokio::test]
async fn a_socket_of_one_instrument_is_replaced_not_reused() {
    let (url, seen, srv) = broker(Vec::new()).await;
    let limits = PoolLimits {
        per_connection: 1,
        connections: 2,
    };
    let m = started(&url, Duration::ZERO, limits, true).await;
    let answers = m.admit(["A", "B", "C"].map(sub).to_vec()).await;
    assert_eq!(answers[..2], [Ok(()), Ok(())]);
    assert_eq!(answers[2], Err(m.full_for(&sub("C")).expect("full")));
    until("A and B on sockets of their own", || {
        let seen = seen.lock();
        ["A", "B"].iter().all(|s| {
            let wanted = format!("NSE:{s}:1");
            seen.iter().any(|(_, f)| f.contains(&wanted))
        })
    })
    .await;

    m.release(vec![sub("A")]).await;
    until("A's socket closed", || byes(&seen).len() == 1).await;
    until("its place is free", || m.full_for(&sub("C")).is_none()).await;
    assert_eq!(m.admit(vec![sub("C")]).await, [Ok(())]);
    until("C on a third socket", || on(&seen, 2, "C")).await;
    m.disconnect().await.unwrap();
    srv.abort();
}

/// `FeedEvent::Stop` (Dhan's disconnect packet: no Data APIs Pro plan): the
/// connection is not opened again, takes nothing new, and what it carried
/// reads as ended until the trader's next sign-in or resume.
#[tokio::test]
async fn a_connection_the_broker_ends_for_good_takes_nothing_more() {
    let (url, seen, srv) = broker(vec!["NO PLAN".into()]).await;
    let m = started(&url, Duration::ZERO, PoolLimits::single(1), true).await;
    assert_eq!(m.admit(vec![sub("A")]).await, [Ok(())]);
    until("the broker's refusal", || {
        m.refusal_for(&sub("A")).is_some()
    })
    .await;
    assert_eq!(m.refusal_for(&sub("A")).as_deref(), Some("no plan"));
    m.release(vec![sub("A")]).await;
    assert!(m.full_for(&sub("B")).is_some(), "it is not usable");
    assert_eq!(m.stats().connection().connects, 1);
    assert!(!on(&seen, 1, "A"));

    m.resume();
    until("usable again", || m.full_for(&sub("B")).is_none()).await;
    m.disconnect().await.unwrap();
    srv.abort();
}
