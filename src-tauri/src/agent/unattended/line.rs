//! Where what OpenAlgo starts itself waits for each other (the web's
//! `services/agent/run_queue.py`, without its lane for engines).
//!
//! At most [`MAX_AI_TURNS`] answer at once and two starts are
//! [`START_SPACING`] apart, so twenty times at 9:20 neither stop the
//! trader's own chats nor ask a provider twenty questions in one second. The
//! scripts of automations have places of their own ([`Lane`]): none waits
//! behind an answer, and no answer behind one. The earliest due goes first. What has waited [`MAX_WAIT`] is skipped and says
//! so: an answer about 9:20 that comes at 9:45 misleads.
//!
//! The line keeps no work of its own. Every look of the clock offers it all
//! that is due ([`Line::offer`]) and it remembers since when each has waited,
//! so what was cancelled or paused meanwhile is simply not offered again, and
//! a restart loses nothing. [`Line::claim`] is for a run the trader asks for:
//! it goes ahead of the line, and never past the limit.
//!
//! Bounded: a source offers at most [`DUE_AT_ONCE`] pieces of work, and the
//! line remembers only what it was last offered.

use crate::state::AppState;
use async_trait::async_trait;
use chrono::{DateTime, Utc};
use parking_lot::Mutex;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::Notify;

/// Answers OpenAlgo started that may run at once.
pub const MAX_AI_TURNS: usize = 2;

/// Scripts of automations that may run at once.
pub const MAX_SCRIPTS: usize = 2;

/// Between the starts of two answers. A script asks no model.
pub const START_SPACING: Duration = Duration::from_secs(3);

/// The longest a piece of work waits for its turn.
pub const MAX_WAIT: Duration = Duration::from_secs(10 * 60);

/// What one source may offer at once; the rest is offered as these start.
pub const DUE_AT_ONCE: usize = 200;

/// Until work whose start came to nothing is tried again: its chat answers,
/// say, or waits for the trader.
pub const TRY_AGAIN: Duration = Duration::from_secs(15);

/// Why work that waited [`MAX_WAIT`] did not start.
pub const WAITED_TOO_LONG: &str = "Skipped: it waited too long behind other runs.";

/// The same, where it was the chat it was for that had no room.
pub const CHAT_NOT_FREE: &str =
    "Skipped: for ten minutes its chat was answering, or was waiting for you.";

/// Why an earlier time did not start once the next one of the same work had
/// come.
pub const PASSED_BY: &str = "Skipped: its next time came while it waited behind other runs.";

/// Whose places a piece of work takes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Lane {
    /// An answer of a bot.
    Ai,
    /// The script of an automation, which asks no bot.
    Script,
}

impl Lane {
    fn places(self) -> usize {
        match self {
            Lane::Ai => MAX_AI_TURNS,
            Lane::Script => MAX_SCRIPTS,
        }
    }

    fn spacing(self) -> Duration {
        match self {
            Lane::Ai => START_SPACING,
            Lane::Script => Duration::ZERO,
        }
    }

    /// What is under way in it, for a sentence.
    fn busy(self) -> &'static str {
        match self {
            Lane::Ai => "background runs are already answering",
            Lane::Script => "automations are already running their code",
        }
    }
}

/// Names one piece of work: its source, and the row there.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Key {
    pub source: &'static str,
    pub row: i64,
}

/// What a piece of work does when its turn comes, or passes.
#[async_trait]
pub trait Job: Send + Sync {
    /// Claim it in its table, then start it in `slot`; true when it started.
    /// The claim is the source's own: two looks, or a look and the trader,
    /// may reach for the same row, and one of them gets it. What did not
    /// start and is still due is tried again after [`TRY_AGAIN`], its wait
    /// counting on.
    async fn start(&self, app: &Arc<AppState>, slot: Slot) -> bool;

    /// It was due at `due` and did not start; `why` is for the trader.
    async fn skip(&self, app: &Arc<AppState>, due: DateTime<Utc>, why: &str);
}

/// A piece of work that has come due.
#[derive(Clone)]
pub struct Work {
    pub key: Key,
    pub lane: Lane,
    pub due: DateTime<Utc>,
    /// Its turn is kept, and the next in line may go ahead of it: its own
    /// chat answers, say. Its wait counts on.
    pub held: bool,
    /// Work that comes again and again (a routine): the time that waits is
    /// skipped when the next one comes, so both are never run one after the
    /// other.
    pub newer_due_replaces: bool,
    pub job: Arc<dyn Job>,
}

/// Work on the line.
#[derive(Debug, Clone, Copy)]
struct Waiting {
    key: Key,
    lane: Lane,
    due: DateTime<Utc>,
    since: DateTime<Utc>,
    /// Its last start came to nothing: not before then.
    again: Option<DateTime<Utc>>,
    /// Since it waits, a start of it has come to nothing.
    tried: bool,
    /// Not its turn that it waits for ([`Work::held`]).
    held: bool,
}

impl Waiting {
    fn new(work: &Work, now: DateTime<Utc>) -> Self {
        Self {
            key: work.key,
            lane: work.lane,
            due: work.due,
            since: now,
            again: None,
            tried: false,
            held: work.held,
        }
    }

    /// Its turn may come now. A clock that was set back holds it up no
    /// longer than [`TRY_AGAIN`].
    fn may_start(&self, now: DateTime<Utc>) -> bool {
        self.again.is_none_or(|again| {
            let left = (again - now).to_std().unwrap_or_default();
            left.is_zero() || left > TRY_AGAIN
        })
    }
}

/// What is under way in one lane.
#[derive(Debug, Default)]
struct Places {
    /// Slots in use.
    open: usize,
    last_start: Option<DateTime<Utc>>,
    /// The log has been told that the lane is at its limit.
    told_full: bool,
}

#[derive(Debug, Default)]
struct Inner {
    answers: Places,
    scripts: Places,
    /// As it was last offered: in the order it starts.
    waiting: Vec<Waiting>,
}

impl Inner {
    fn of(&mut self, lane: Lane) -> &mut Places {
        match lane {
            Lane::Ai => &mut self.answers,
            Lane::Script => &mut self.scripts,
        }
    }

    fn is_full(&mut self, lane: Lane) -> bool {
        self.of(lane).open >= lane.places()
    }

    /// How long until the next start in a lane may come. A clock that was set
    /// back lets it come at once.
    fn spacing(&mut self, lane: Lane, now: DateTime<Utc>) -> Duration {
        let since = self.of(lane).last_start.map(|last| (now - last).to_std());
        match since {
            Some(Ok(passed)) => lane.spacing().saturating_sub(passed),
            _ => Duration::ZERO,
        }
    }
}

/// One of the places for what OpenAlgo starts. Given back when it is dropped,
/// which wakes the clock if something waits.
#[derive(Debug)]
pub struct Slot {
    lane: Lane,
    inner: Arc<Mutex<Inner>>,
    bell: Arc<Notify>,
}

impl Drop for Slot {
    fn drop(&mut self) {
        let waits = {
            let mut inner = self.inner.lock();
            let places = inner.of(self.lane);
            places.open = places.open.saturating_sub(1);
            // What is tried again later has no use for the place: a start
            // that came to nothing wakes the clock for nobody but the others.
            inner.waiting.iter().any(|w| w.again.is_none())
        };
        if waits {
            self.bell.notify_one();
        }
    }
}

/// The runs of one lane, for the system page (the web's `run_queue.status`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Counts {
    pub working: usize,
    pub waiting: usize,
}

/// What the line does with a piece of work it is offered.
enum Step {
    Start(Slot),
    Wait,
    Skip(&'static str),
}

/// The waiting line.
#[derive(Debug)]
pub struct Line {
    inner: Arc<Mutex<Inner>>,
    bell: Arc<Notify>,
}

impl Line {
    pub fn new(bell: Arc<Notify>) -> Self {
        Self {
            inner: Arc::default(),
            bell,
        }
    }

    /// Start what may start of everything that is due, the earliest first;
    /// the rest waits or is skipped. Work of the sources in `unread`, whose
    /// table could not be read this time, keeps its place.
    ///
    /// One caller at a time: the clock holds its own lock around a look.
    pub async fn offer(
        &self,
        app: &Arc<AppState>,
        mut due: Vec<Work>,
        unread: &[&'static str],
        now: DateTime<Utc>,
    ) {
        due.sort_by_key(|w| (w.due, w.key));
        for (job, was_due) in self.take_places(&due, unread, now) {
            job.skip(app, was_due, PASSED_BY).await;
        }
        for work in due {
            match self.step(&work, now) {
                Step::Wait => {}
                Step::Skip(why) => work.job.skip(app, work.due, why).await,
                Step::Start(slot) => {
                    if work.job.start(app, slot).await {
                        self.started(&work, now);
                    }
                }
            }
        }
    }

    /// Put `due` on the line in its order, each with the time it has waited
    /// since; the earlier times it passes by, with their jobs.
    fn take_places(
        &self,
        due: &[Work],
        unread: &[&'static str],
        now: DateTime<Utc>,
    ) -> Vec<(Arc<dyn Job>, DateTime<Utc>)> {
        let mut inner = self.inner.lock();
        let before = std::mem::take(&mut inner.waiting);
        let mut passed = Vec::new();
        for work in due {
            let was = before.iter().find(|w| w.key == work.key);
            let moved = was.filter(|w| w.due != work.due);
            if let Some(earlier) = moved.filter(|_| work.newer_due_replaces) {
                passed.push((work.job.clone(), earlier.due));
            }
            let was = was.filter(|w| w.due == work.due).copied();
            let mut waits = was.unwrap_or_else(|| Waiting::new(work, now));
            waits.again = waits.again.filter(|_| !waits.may_start(now));
            waits.held = work.held;
            inner.waiting.push(waits);
        }
        inner.waiting.extend(
            before
                .into_iter()
                .filter(|w| unread.contains(&w.key.source)),
        );
        inner.waiting.sort_by_key(|w| (w.due, w.key));
        passed
    }

    /// What becomes of `work` now. Taken under one lock: a slot is never
    /// counted twice. What is started keeps its place until it has: when that
    /// comes to nothing it has waited since it came, not since then.
    fn step(&self, work: &Work, now: DateTime<Utc>) -> Step {
        let mut inner = self.inner.lock();
        let Some(at) = inner.waiting.iter().position(|w| w.key == work.key) else {
            return Step::Wait;
        };
        let waits = inner.waiting[at];
        let waited = (now - waits.since).to_std().unwrap_or_default();
        if waited >= MAX_WAIT {
            inner.waiting.remove(at);
            let chat = work.held || waits.tried;
            return Step::Skip(if chat { CHAT_NOT_FREE } else { WAITED_TOO_LONG });
        }
        if work.held || !waits.may_start(now) {
            return Step::Wait;
        }
        let lane = work.lane;
        if inner.is_full(lane) {
            if !std::mem::replace(&mut inner.of(lane).told_full, true) {
                tracing::info!("{} {}: the next ones wait", lane.places(), lane.busy());
            }
            return Step::Wait;
        }
        inner.of(lane).told_full = false;
        if !inner.spacing(lane, now).is_zero() {
            return Step::Wait;
        }
        inner.waiting[at].again = Some(now + TRY_AGAIN);
        inner.waiting[at].tried = true;
        inner.of(lane).open += 1;
        Step::Start(self.slot(lane))
    }

    /// It runs, and waits no more.
    fn started(&self, work: &Work, now: DateTime<Utc>) {
        let mut inner = self.inner.lock();
        inner.waiting.retain(|w| w.key != work.key);
        inner.of(work.lane).last_start = Some(now);
    }

    fn slot(&self, lane: Lane) -> Slot {
        Slot {
            lane,
            inner: self.inner.clone(),
            bell: self.bell.clone(),
        }
    }

    /// A slot for a run the trader asks for now: ahead of the line, and not
    /// past the limit; the sentence says so then.
    pub fn claim(&self, lane: Lane, now: DateTime<Utc>) -> Result<Slot, String> {
        let mut inner = self.inner.lock();
        if inner.is_full(lane) {
            return Err(format!(
                "{} {}. Run it again when one finishes.",
                lane.places(),
                lane.busy()
            ));
        }
        let places = inner.of(lane);
        places.open += 1;
        places.last_start = Some(now);
        Ok(self.slot(lane))
    }

    /// How many run now, and how many wait for their turn. Work whose own
    /// chat has no room for it waits for that, not for its turn.
    pub fn counts(&self, lane: Lane) -> Counts {
        let mut inner = self.inner.lock();
        let waiting = inner.waiting.iter().filter(|w| w.lane == lane && !w.held);
        Counts {
            waiting: waiting.count(),
            working: inner.of(lane).open,
        }
    }

    /// How many wait ahead of a piece of work for the same places; none when
    /// it does not wait.
    pub fn ahead_of(&self, key: Key) -> Option<usize> {
        let inner = self.inner.lock();
        let at = inner.waiting.iter().position(|w| w.key == key)?;
        let lane = inner.waiting[at].lane;
        let ahead = inner.waiting[..at].iter().filter(|w| w.lane == lane);
        Some(ahead.count())
    }

    /// How long the clock may sleep: `longest`, or less when what waits
    /// waits only for the spacing. A slot that is given back wakes it.
    pub fn next_look(&self, now: DateTime<Utc>, longest: Duration) -> Duration {
        let mut inner = self.inner.lock();
        let waits = inner.waiting.iter().any(|w| w.lane == Lane::Ai);
        let spaced = waits && !inner.is_full(Lane::Ai);
        match inner.spacing(Lane::Ai, now) {
            left if spaced && !left.is_zero() => left.min(longest),
            _ => longest,
        }
    }

    /// Nobody is signed in, or the computer slept: nothing waits behind
    /// anything now, and what is due then begins its wait again.
    pub fn forget(&self) {
        self.inner.lock().waiting.clear();
    }
}
