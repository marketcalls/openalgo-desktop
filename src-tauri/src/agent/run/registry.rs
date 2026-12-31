//! The answers being written now, one a chat, and the ones that just ended
//! (the web's `services/agent/live_turns` registry, openalgo#2604).
//!
//! - [`LiveTurns::begin`] holds a chat for one answer. A chat that is still
//!   answering refuses the next question; one whose answer was stopped, or
//!   is only being stored, takes it as soon as that answer is in the chat.
//! - An answer is stopped by Stop ([`LiveTurns::cancel`]), by deleting its
//!   chat ([`LiveTurns::stop`]), and all of them by a sign-out, a lock, an
//!   account reset or a quit ([`LiveTurns::stop_all`]) and at the daily
//!   boundary ([`LiveTurns::end_before`]). A request being checked at a
//!   sign-out is refused: it never starts behind it.
//! - An entry lives as long as its [`Answering`] guard, which the run's task
//!   holds and drops on every exit path. After its end the tape stays for
//!   [`KEPT_FOR`], so a page that asks just then misses nothing.
//!
//! Bounded: a running answer holds a stream slot
//! ([`crate::agent::stream::MAX_CONCURRENT_STREAMS`]), and the tapes kept
//! after their end are at most [`MAX_KEPT`] and [`MAX_KEPT_BYTES`] together,
//! oldest dropped first.

use super::tape::{Follower, LiveTurn};
use chrono::{DateTime, Utc};
use parking_lot::Mutex;
use std::collections::HashSet;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::watch;
use tokio::time::{timeout_at, Instant};

/// How long an ended answer's tape stays readable (the web's
/// `FINISHED_KEPT_SECONDS`).
pub const KEPT_FOR: Duration = Duration::from_secs(120);

/// Ended answers kept at once.
const MAX_KEPT: usize = 12;

/// What the ended answers may hold together.
const MAX_KEPT_BYTES: usize = 64 * 1024 * 1024;

/// How long the next question waits for a stopped answer to be stored (the
/// web's `FRESH_CLAIM_WAIT_S`).
const SETTLE_WITHIN: Duration = Duration::from_secs(5);

/// When a request came in, read before anything of it is checked.
#[derive(Debug, Clone, Copy)]
pub struct Asked {
    at: DateTime<Utc>,
    sign_outs: u64,
}

/// The answer a request asks for.
pub struct Ask<'a> {
    pub conversation: i64,
    pub run_id: &'a str,
    /// The browser session asking.
    pub session: &'a str,
    /// Whether it goes on when nobody follows it (not a spoken one).
    pub goes_on: bool,
    pub asked: Asked,
}

/// Why no answer began.
#[derive(Debug, PartialEq, Eq)]
pub enum NotBegun {
    /// The chat is still answering.
    Busy,
    /// The trader signed out while the request was being checked.
    SignedOut,
}

#[derive(Default)]
struct Inner {
    /// Oldest first; the newest of a chat is the one a page follows.
    turns: Vec<Arc<LiveTurn>>,
    sign_outs: u64,
    /// The last daily boundary that ended answers.
    day_began: Option<DateTime<Utc>>,
}

#[derive(Default)]
pub struct LiveTurns {
    inner: Mutex<Inner>,
    /// How many answers still have their guard, published on every change so
    /// a waiter learns of it without polling.
    live: watch::Sender<usize>,
}

/// One chat held for one answer; dropping it ends the answer.
pub struct Answering {
    turns: Arc<LiveTurns>,
    turn: Arc<LiveTurn>,
}

impl Answering {
    pub fn turn(&self) -> &Arc<LiveTurn> {
        &self.turn
    }
}

impl Drop for Answering {
    fn drop(&mut self) {
        self.turn.over();
        let mut inner = self.turns.inner.lock();
        inner.trim(Instant::now());
        self.turns.publish(&inner);
    }
}

impl Inner {
    fn running(&self) -> impl Iterator<Item = &Arc<LiveTurn>> {
        self.turns.iter().filter(|t| t.is_running())
    }

    fn refuses(&self, asked: Asked) -> bool {
        asked.sign_outs != self.sign_outs || self.day_began.is_some_and(|day| asked.at < day)
    }

    /// Drop every ended answer nobody may read any more, then the oldest of
    /// the rest until they fit their budget.
    fn trim(&mut self, now: Instant) {
        self.turns
            .retain(|t| !t.is_over() || (t.has_frames() && t.is_readable(now, KEPT_FOR)));
        let (mut kept, mut bytes) = (0, 0);
        let mut fits: Vec<bool> = self
            .turns
            .iter()
            .rev()
            .map(|t| {
                if !t.is_over() {
                    return true;
                }
                kept += 1;
                bytes += t.bytes();
                kept <= MAX_KEPT && bytes <= MAX_KEPT_BYTES
            })
            .collect();
        self.turns.retain(|_| fits.pop().unwrap_or(true));
    }
}

impl LiveTurns {
    fn publish(&self, inner: &Inner) {
        self.live
            .send_replace(inner.turns.iter().filter(|t| !t.is_over()).count());
    }

    /// Note a request as it comes in, for [`LiveTurns::begin`].
    pub fn asked(&self, at: DateTime<Utc>) -> Asked {
        Asked {
            at,
            sign_outs: self.inner.lock().sign_outs,
        }
    }

    /// Hold a chat for one answer. Waits at most [`SETTLE_WITHIN`] for an
    /// answer that was stopped, or is only being stored; a spoken question
    /// stops the spoken answer before it.
    pub async fn begin(self: &Arc<Self>, ask: Ask<'_>) -> Result<Answering, NotBegun> {
        let deadline = Instant::now() + SETTLE_WITHIN;
        let mut live = self.live.subscribe();
        loop {
            live.borrow_and_update();
            if let Some(answering) = self.try_begin(&ask)? {
                return Ok(answering);
            }
            if timeout_at(deadline, live.changed()).await.is_err() {
                return Err(NotBegun::Busy);
            }
        }
    }

    /// The chat held, or `None` while its last answer is being stored.
    fn try_begin(self: &Arc<Self>, ask: &Ask<'_>) -> Result<Option<Answering>, NotBegun> {
        let mut inner = self.inner.lock();
        if inner.refuses(ask.asked) {
            return Err(NotBegun::SignedOut);
        }
        let before = inner
            .running()
            .find(|t| t.conversation == ask.conversation)
            .cloned();
        if let Some(before) = before {
            if !before.goes_on() && !ask.goes_on {
                before.stop();
            }
            if before.is_settling() {
                return Ok(None);
            }
            return Err(NotBegun::Busy);
        }
        // Its last answer is in the chat now; a page follows the new one.
        inner
            .turns
            .retain(|t| !t.is_over() || t.conversation != ask.conversation);
        let turn = Arc::new(LiveTurn::new(
            ask.conversation,
            ask.run_id,
            ask.session,
            ask.goes_on,
            ask.asked.at,
        ));
        inner.turns.push(turn.clone());
        self.publish(&inner);
        Ok(Some(Answering {
            turns: self.clone(),
            turn,
        }))
    }

    /// The answer of a run is in its chat: the next question may come.
    pub fn stored(&self, turn: &LiveTurn) {
        turn.stored();
        self.publish(&self.inner.lock());
    }

    /// Follow a chat's answer from frame `after` on: the running one, or
    /// the one that ended less than [`KEPT_FOR`] ago.
    pub fn follow(&self, conversation: i64, after: usize, session: &str) -> Option<Follower> {
        let now = Instant::now();
        let inner = self.inner.lock();
        let turn = inner
            .turns
            .iter()
            .rev()
            .find(|t| t.conversation == conversation && t.is_readable(now, KEPT_FOR))?;
        Some(turn.follow(after, session))
    }

    /// Whether [`LiveTurns::follow`] finds an answer in a chat.
    pub fn is_readable(&self, conversation: i64) -> bool {
        self.inner
            .lock()
            .turns
            .iter()
            .any(|t| t.conversation == conversation && t.is_readable(Instant::now(), KEPT_FOR))
    }

    /// Whether a chat's answer is not in it yet.
    pub fn is_running(&self, conversation: i64) -> bool {
        self.inner
            .lock()
            .running()
            .any(|t| t.conversation == conversation)
    }

    /// The chats whose answer is not in them yet.
    pub fn running_ids(&self) -> HashSet<i64> {
        self.inner
            .lock()
            .running()
            .map(|t| t.conversation)
            .collect()
    }

    /// Stop a run that `session` started or follows; anything else is
    /// ignored (the web answers success either way, so live run ids cannot
    /// be probed).
    pub fn cancel(&self, run_id: &str, session: &str) -> bool {
        let inner = self.inner.lock();
        let mut found = false;
        for t in inner.running() {
            if t.run_id() == run_id && t.may_be_stopped_by(session) {
                t.stop();
                found = true;
            }
        }
        found
    }

    /// Stop a chat's answer and drop its tape: the chat is being deleted.
    pub fn stop(&self, conversation: i64) {
        self.stop_where(|t| t.conversation == conversation);
    }

    /// Stop every answer and drop every tape, and refuse the requests still
    /// being checked (sign-out, lock, reset, quit).
    pub fn stop_all(&self) -> usize {
        self.inner.lock().sign_outs += 1;
        self.stop_where(|_| true)
    }

    /// Stop the answers asked for before the daily boundary, as the
    /// sessions that asked for them end.
    pub fn end_before(&self, boundary: DateTime<Utc>) -> usize {
        self.inner.lock().day_began = Some(boundary);
        self.stop_where(|t| t.started_at() < boundary)
    }

    fn stop_where(&self, which: impl Fn(&LiveTurn) -> bool) -> usize {
        let mut inner = self.inner.lock();
        let mut stopped = 0;
        for t in inner.turns.iter().filter(|t| which(t)) {
            stopped += usize::from(t.is_running());
            t.stop_and_forget();
        }
        inner.trim(Instant::now());
        stopped
    }

    /// Drop the tapes whose time is over (once a minute).
    pub fn sweep(&self) {
        self.inner.lock().trim(Instant::now());
    }

    /// Wait until no answer is live.
    pub async fn wait_idle(&self) {
        // The sender lives in this registry.
        let _ = self.live.subscribe().wait_for(|n| *n == 0).await;
    }

    /// Whether a live run has been told to stop.
    #[cfg(test)]
    pub fn is_stopping(&self, run_id: &str) -> bool {
        self.inner
            .lock()
            .running()
            .any(|t| t.run_id() == run_id && t.is_settling())
    }

    /// How many tapes are held, running and ended.
    #[cfg(test)]
    pub fn tapes(&self) -> usize {
        self.inner.lock().turns.len()
    }
}

#[cfg(test)]
mod tests;
