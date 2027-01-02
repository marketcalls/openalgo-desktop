//! The answers being written now, one a chat, and the ones that just ended
//! (the web's `services/agent/live_turns` registry, openalgo#2604).
//!
//! - [`LiveTurns::begin`] holds a chat for one answer. A chat that is still
//!   answering refuses the next question; one whose answer was stopped, or
//!   is only being stored, takes it as soon as that answer is in the chat.
//! - An answer is stopped by Stop ([`LiveTurns::cancel`]), by deleting its
//!   chat ([`LiveTurns::stop`]), by the end of the browser session that
//!   started it, whatever ends that ([`LiveTurns::sessions_ended`], told by
//!   the session store itself), and all of them by a sign-out, a lock, an
//!   account reset or a quit ([`LiveTurns::stop_all`]).
//! - A request whose session ended while it was being checked is refused:
//!   [`LiveTurns::begin`] and [`LiveTurns::follow`] ask whether it is
//!   signed in under the lock its end needs to stop the answers, so either
//!   the request is refused, or its answer is stopped and its page reads
//!   nothing more.
//! - An entry lives as long as its [`Answering`] guard, which the run's task
//!   holds and drops on every exit path. After its end the tape stays for
//!   [`KEPT_FOR`], so a page that asks just then misses nothing.
//! - Who asked to be told ([`LiveTurns::on_change`]: the pages, by an event)
//!   hears once that an answer started and once that it ended. A chat only
//!   held for an edit is not answering, and nobody hears of it.
//! - A message sent while a chat answers goes into that answer
//!   ([`LiveTurns::steer`]) or waits until the chat is free
//!   ([`LiveTurns::on_free`]).
//!
//! Bounded: a running answer holds a stream slot
//! ([`crate::agent::stream::MAX_CONCURRENT_STREAMS`]), and the tapes kept
//! after their end are at most [`MAX_KEPT`] and [`MAX_KEPT_BYTES`] together,
//! oldest dropped first.

use super::steering::Steered;
use super::tape::{Follower, LiveTurn};
use parking_lot::Mutex;
use std::collections::HashSet;
use std::sync::{Arc, OnceLock};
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

/// The answer a request asks for.
pub struct Ask<'a> {
    pub conversation: i64,
    pub run_id: &'a str,
    /// The browser session asking.
    pub session: &'a str,
    /// Whether that session is signed in now (`session::is_signed_in`).
    /// Asked under the registry's lock, so it must not end a session.
    pub signed_in: &'a (dyn Fn() -> bool + Send + Sync),
    /// Whether it goes on when nobody follows it (not a spoken one).
    pub goes_on: bool,
}

/// Why no answer began.
#[derive(Debug, PartialEq, Eq)]
pub enum NotBegun {
    /// The chat is still answering.
    Busy,
    /// The session that asked ended while the request was being checked.
    SignedOut,
}

/// The session that wants to follow an answer ended while the request was
/// being checked.
#[derive(Debug, PartialEq, Eq)]
pub struct SignedOut;

#[derive(Default)]
struct Inner {
    /// Oldest first; the newest of a chat is the one a page follows.
    turns: Vec<Arc<LiveTurn>>,
}

/// Told that a chat started (`true`) or ended answering.
type Told = Box<dyn Fn(i64, bool) + Send + Sync>;

/// Told that a chat is free for its next question.
type Free = Box<dyn Fn(i64) + Send + Sync>;

#[derive(Default)]
pub struct LiveTurns {
    inner: Mutex<Inner>,
    told: OnceLock<Told>,
    free: OnceLock<Free>,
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

    /// The run starts: the chat is answering from here.
    pub fn started(&self) {
        self.turns.tell(&self.turn, true);
    }
}

impl Drop for Answering {
    fn drop(&mut self) {
        self.turn.over();
        let mut inner = self.turns.inner.lock();
        inner.trim(Instant::now());
        self.turns.publish(&inner);
        drop(inner);
        self.turns.tell(&self.turn, false);
        // Not after an edit: its own question follows at once.
        if let Some(free) = self
            .turns
            .free
            .get()
            .filter(|_| !self.turn.run_id().is_empty())
        {
            free(self.turn.conversation);
        }
    }
}

impl Inner {
    fn running(&self) -> impl Iterator<Item = &Arc<LiveTurn>> {
        self.turns.iter().filter(|t| t.is_running())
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
    /// Tell `told` of every answer that starts or ends, once, at startup. It
    /// is called with no lock of the registry held.
    pub fn on_change(&self, told: impl Fn(i64, bool) + Send + Sync + 'static) {
        if self.told.set(Box::new(told)).is_err() {
            tracing::warn!("The Agent's answers are already reported somewhere");
        }
    }

    /// Call `free` each time a chat is free for its next question: its
    /// answer is over, however it ended, or its question was refused before
    /// it began. Once, at startup; called with no lock of the registry held.
    pub fn on_free(&self, free: impl Fn(i64) + Send + Sync + 'static) {
        if self.free.set(Box::new(free)).is_err() {
            tracing::warn!("The Agent's waiting questions are already started somewhere");
        }
    }

    fn tell(&self, turn: &LiveTurn, running: bool) {
        if let Some(told) = self.told.get().filter(|_| turn.turns_to(running)) {
            told(turn.conversation, running);
        }
    }

    fn publish(&self, inner: &Inner) {
        self.live
            .send_replace(inner.turns.iter().filter(|t| !t.is_over()).count());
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
        if !(ask.signed_in)() {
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
        self.tell(turn, false);
    }

    /// Follow a chat's answer from frame `after` on: the running one, or
    /// the one that ended less than [`KEPT_FOR`] ago. `signed_in` is asked
    /// as [`Ask::signed_in`] is.
    pub fn follow(
        &self,
        conversation: i64,
        after: usize,
        session: &str,
        signed_in: &(dyn Fn() -> bool + Send + Sync),
    ) -> Result<Option<Follower>, SignedOut> {
        let inner = self.inner.lock();
        if !signed_in() {
            return Err(SignedOut);
        }
        let now = Instant::now();
        let turn = inner
            .turns
            .iter()
            .rev()
            .find(|t| t.conversation == conversation && t.is_readable(now, KEPT_FOR));
        Ok(turn.map(|t| {
            t.let_read(session);
            t.follow(after, session)
        }))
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
        self.running(conversation).is_some()
    }

    /// Whether a run has not been told of as over: until its chat is free.
    pub fn is_live(&self, run_id: &str) -> bool {
        let inner = self.inner.lock();
        inner
            .turns
            .iter()
            .any(|t| !t.is_over() && t.run_id() == run_id)
    }

    /// A chat's answer that is not in it yet.
    pub fn running(&self, conversation: i64) -> Option<Arc<LiveTurn>> {
        self.inner
            .lock()
            .running()
            .find(|t| t.conversation == conversation)
            .cloned()
    }

    /// Send a message into the answer a chat is writing; false when no
    /// answer takes it. `signed_in` is asked under the lock the end of a
    /// session needs, so a message is refused here or taken out by
    /// [`LiveTurns::sessions_ended`].
    pub fn steer(
        &self,
        conversation: i64,
        message: Steered,
        signed_in: &(dyn Fn() -> bool + Send + Sync),
    ) -> bool {
        let inner = self.inner.lock();
        let turn = inner.running().find(|t| t.conversation == conversation);
        turn.is_some_and(|t| signed_in() && !t.is_settling() && t.steering().put(message))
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

    /// Stop every answer and drop every tape (sign-out, lock, reset, quit).
    pub fn stop_all(&self) -> usize {
        self.stop_where(|_| true)
    }

    /// Browser sessions ended: the answers they started stop, and their
    /// pages read nothing more of the others.
    pub fn sessions_ended(&self, ended: &[String]) {
        let mut inner = self.inner.lock();
        let stopped = inner
            .turns
            .iter()
            .filter(|t| t.sessions_ended(ended))
            .count();
        inner.trim(Instant::now());
        drop(inner);
        if stopped > 0 {
            tracing::info!("Stopped {} Agent turn(s) of a session that ended", stopped);
        }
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
