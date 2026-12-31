//! A turn's frames as Server-Sent Events over the POST that asked for it,
//! or that follows it (the web's `stream._pump` and the blueprint's stream
//! admission).
//!
//! Each frame is `data: {json}\n\n` with no `event:` line. A heartbeat
//! comment goes out at once, so the browser and anything between commit to
//! the connection before the model says anything, and again after
//! [`HEARTBEAT`] of quiet, so an idle stream is not closed while a model
//! thinks. The stream ends when the answer is over.
//!
//! At most [`MAX_CONCURRENT_STREAMS`] answers are written at once (always
//! on the desktop, D-016); one more is refused with
//! [`STREAMS_BUSY_MESSAGE`]. The slot belongs to the answer, not to the
//! page: it is given back when the answer is in its chat, so leaving pages
//! never makes room for more than six paid answers. Pages that follow an
//! answer again have as many slots of their own, held by their response.

use crate::agent::contract::frames::HEARTBEAT;
use crate::agent::run::tape::Follower;
use axum::body::{Body, Bytes};
use futures_util::stream;
use std::convert::Infallible;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;

/// Answers being written at once, and pages following one again at once.
pub const MAX_CONCURRENT_STREAMS: usize = 6;

/// What a seventh answer is told (429, kind `busy`).
pub const STREAMS_BUSY_MESSAGE: &str =
    "Several answers are already being written. Wait for one to finish, then send this again.";

/// A comment after this long without a frame.
pub const HEARTBEAT_EVERY: Duration = Duration::from_secs(15);

/// The stream slots, owned by the Agent module.
#[derive(Debug, Default)]
pub struct StreamSlots {
    open: Arc<AtomicUsize>,
    following: Arc<AtomicUsize>,
}

/// One admitted answer or follower; released when dropped.
#[derive(Debug)]
pub struct Slot {
    open: Arc<AtomicUsize>,
}

impl Drop for Slot {
    fn drop(&mut self) {
        self.open.fetch_sub(1, Ordering::SeqCst);
    }
}

impl StreamSlots {
    /// Take a slot for an answer, or `None` when every slot is in use.
    pub fn admit(&self) -> Option<Slot> {
        take(&self.open)
    }

    /// Take a slot for a page that follows an answer again.
    pub fn admit_follower(&self) -> Option<Slot> {
        take(&self.following)
    }

    #[cfg(test)]
    pub fn open(&self) -> usize {
        self.open.load(Ordering::SeqCst) + self.following.load(Ordering::SeqCst)
    }
}

fn take(open: &Arc<AtomicUsize>) -> Option<Slot> {
    open.try_update(Ordering::SeqCst, Ordering::SeqCst, |n| {
        (n < MAX_CONCURRENT_STREAMS).then_some(n + 1)
    })
    .ok()
    .map(|_| Slot { open: open.clone() })
}

struct Pump {
    follower: Follower,
    _slot: Option<Slot>,
    started: bool,
}

/// The response body: a heartbeat at once, each frame as it comes, a
/// heartbeat after a quiet [`HEARTBEAT_EVERY`], and the end when the answer
/// is over. Dropping the body (the page was left) leaves the answer. A page
/// that follows an answer again brings its own `slot`.
pub fn sse_body(follower: Follower, slot: Option<Slot>) -> Body {
    let pump = Pump {
        follower,
        _slot: slot,
        started: false,
    };
    let frames = stream::unfold(pump, |mut p| async move {
        let chunk = if p.started {
            match tokio::time::timeout(HEARTBEAT_EVERY, p.follower.next()).await {
                Ok(frame) => frame?,
                Err(_) => Bytes::from_static(HEARTBEAT.as_bytes()),
            }
        } else {
            p.started = true;
            Bytes::from_static(HEARTBEAT.as_bytes())
        };
        Some((Ok::<Bytes, Infallible>(chunk), p))
    });
    Body::from_stream(frames)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agent::contract::frames::{DoneReason, Frame};
    use crate::agent::run::registry::{Answering, Ask, LiveTurns};
    use http_body_util::BodyExt;

    async fn answering() -> Answering {
        let turns = Arc::new(LiveTurns::default());
        let asked = turns.asked(chrono::Utc::now());
        let ask = Ask {
            conversation: 1,
            run_id: "r1",
            session: "a",
            goes_on: true,
            asked,
        };
        turns.begin(ask).await.unwrap()
    }

    #[test]
    fn a_seventh_stream_is_refused_and_a_slot_comes_back() {
        let slots = StreamSlots::default();
        let held: Vec<Slot> = (0..MAX_CONCURRENT_STREAMS)
            .map(|_| slots.admit().unwrap())
            .collect();
        assert!(slots.admit().is_none());
        assert!(
            slots.admit_follower().is_some(),
            "a page may follow an answer while six are written"
        );
        drop(held);
        assert_eq!(slots.open(), 0);
        assert!(slots.admit().is_some());
    }

    #[tokio::test]
    async fn the_body_opens_with_a_heartbeat_and_ends_with_the_run() {
        let slots = StreamSlots::default();
        let a = answering().await;
        let body = sse_body(a.turn().follow(0, "a"), slots.admit_follower());
        a.turn().push(&Frame::Token { delta: "hi".into() });
        a.turn().push(&Frame::Done {
            reason: DoneReason::Stop,
        });
        drop(a);
        let bytes = body.collect().await.unwrap().to_bytes();
        assert_eq!(
            std::str::from_utf8(&bytes).unwrap(),
            ": heartbeat\n\ndata: {\"type\":\"token\",\"delta\":\"hi\"}\n\ndata: {\"type\":\"done\",\"reason\":\"stop\"}\n\n"
        );
        assert_eq!(slots.open(), 0, "the slot is released with the body");
    }

    #[tokio::test(start_paused = true)]
    async fn a_quiet_stream_gets_a_heartbeat_every_fifteen_seconds() {
        let a = answering().await;
        let mut body = sse_body(a.turn().follow(0, "a"), None);
        let first = body.frame().await.unwrap().unwrap().into_data().unwrap();
        assert_eq!(first, HEARTBEAT.as_bytes());
        let second = body.frame().await.unwrap().unwrap().into_data().unwrap();
        assert_eq!(second, HEARTBEAT.as_bytes(), "after 15 s of quiet");
        drop(a);
        assert!(body.frame().await.is_none());
    }
}
