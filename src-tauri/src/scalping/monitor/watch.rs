//! The watcher: the owned task that keeps every managed leg's contract
//! streaming, or tells the trader that its stop is not watched.
//!
//! A stop whose contract the feed does not carry sends no exit. That
//! happened silently: a contract asked for before the instrument list was
//! loaded, one the feed refused, one the broker dropped after a reconnect,
//! and a feed the broker ended for good. The watcher compares what the legs
//! need with what the feed carries, on every change and every
//! [`LOOK_EVERY`]:
//!
//! * what is missing is asked for, again after 5, 10, 30 and then every 60
//!   seconds while it is refused, and at once when the instrument list was
//!   loaded (`RiskMonitor::look_again`);
//! * what no leg needs any more is given back;
//! * a contract that stays without prices is told once
//!   ([`WatchNotice::NotWatched`]) and withdrawn when the prices are back.
//!
//! Nothing waits for it: a feed can take 45 s to answer one contract, so a
//! sync installs the saved stops and leaves the asking here, and each
//! contract has an ask of its own. A contract is never
//! asked for while an ask or a release of it is under way (`Watches::busy`),
//! so the feed counts it once.

use super::{Inner, Leg, RiskMonitor};
use crate::scalping::expiry::expired;
use crate::strategy::tick_feed::{Key, PriceSource, Streaming, POLL_EVERY};
use chrono::{DateTime, Utc};
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Weak};
use std::time::Duration;
use tokio::task::JoinSet;
use tokio::time::Instant;
use tokio_util::sync::CancellationToken;

/// How often the watcher looks whether what it holds still streams.
const LOOK_EVERY: Duration = POLL_EVERY;

/// How long a contract not taken may go without prices before the trader is
/// told, and one whose connection is down: the feed reconnects by itself,
/// mostly within seconds.
const TELL_NOT_TAKEN: Duration = Duration::from_secs(30);
const TELL_DOWN: Duration = Duration::from_secs(60);

/// How long the page shows it as not known yet while a contract's first ask
/// waits for the feed's answer.
const FIRST_ANSWER: Duration = Duration::from_secs(5);

/// Most contracts a notice names.
const NAMED: usize = 5;

/// How long to wait after `refusals` refused asks in a row.
fn ask_after(refusals: u32) -> Duration {
    Duration::from_secs(match refusals {
        0 => 0,
        1 => 5,
        2 => 10,
        3 => 30,
        _ => 60,
    })
}

/// What the watcher tells the trader.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WatchNotice {
    /// Stops that are not watched, and what to do.
    NotWatched(String),
    /// Every stop is watched again.
    Watched,
}

pub type WatchSink = Arc<dyn Fn(WatchNotice) + Send + Sync>;

/// Why a contract has no prices.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Why {
    /// The feed was asked for it and has not answered yet.
    Unanswered,
    /// The feed did not take it.
    NotTaken,
    /// The connection that carries it is down and being opened again.
    Down,
    /// The broker ended that connection until the next sign-in, in its
    /// own words.
    Ended(String),
}

/// A contract without prices.
#[derive(Debug, Clone)]
struct Gap {
    since: Instant,
    why: Why,
    /// Asks refused in a row, and when the next one goes.
    refusals: u32,
    next: Instant,
}

impl Gap {
    fn new(now: Instant, why: Why) -> Self {
        Self {
            since: now,
            why,
            refusals: 0,
            next: now,
        }
    }

    /// When the trader is told.
    fn tell_at(&self) -> Instant {
        match self.why {
            Why::Unanswered | Why::NotTaken => self.since + TELL_NOT_TAKEN,
            Why::Down => self.since + TELL_DOWN,
            Why::Ended(_) => self.since,
        }
    }

    fn refused(&mut self, now: Instant) {
        self.why = Why::NotTaken;
        self.refusals = self.refusals.saturating_add(1);
        self.next = now + ask_after(self.refusals);
    }
}

/// What the watcher knows besides the contracts the feed took
/// (`Inner::subscribed`). Bounded by the managed legs.
#[derive(Default)]
pub(super) struct Watches {
    gaps: HashMap<Key, Gap>,
    /// Contracts being asked for or given back.
    busy: HashSet<Key>,
    /// Contracts the open notice was raised for, and whether it said that
    /// only a new sign-in brings them back.
    told: HashMap<Key, bool>,
    /// The last look found every contract watched and withdrew the notice;
    /// false at a start, when one from before may still be open.
    quiet: bool,
}

impl Watches {
    pub(super) fn len(&self) -> usize {
        self.gaps.len() + self.busy.len()
    }

    /// Forget what is missing of contracts no leg needs any more.
    pub(super) fn prune(&mut self, wanted: &HashSet<Key>) {
        self.gaps.retain(|k, _| wanted.contains(k));
        self.told.retain(|k, _| wanted.contains(k));
    }

    /// Whether the open notice says what there is to say about this
    /// contract. One told as down is told again when the broker then ends
    /// the feed: what the trader has to do has changed.
    fn said(&self, key: &Key, why: &Why) -> bool {
        let told = self.told.get(key);
        told.is_some_and(|ended| *ended || !matches!(why, Why::Ended(_)))
    }

    /// Forget everything (the monitor stops); the contracts whose ask was
    /// under way, which the feed may have taken.
    pub(super) fn end(&mut self) -> Vec<Key> {
        std::mem::take(self).busy.into_iter().collect()
    }
}

/// The work one look found.
#[derive(Default)]
struct Look {
    asks: Vec<Key>,
    release: Vec<Key>,
    notice: Option<WatchNotice>,
    /// How long nothing more is due.
    wait: Duration,
}

/// What ended in the watcher's own tasks.
enum Done {
    Asked { key: Key, taken: bool },
    Released(Vec<Key>),
    Told,
}

async fn ask(src: Arc<dyn PriceSource>, key: Key) -> Done {
    let taken = src.subscribe(std::slice::from_ref(&key)).await;
    let taken = taken.contains(&key);
    Done::Asked { key, taken }
}

async fn release(src: Arc<dyn PriceSource>, keys: Vec<Key>) -> Done {
    src.unsubscribe(&keys).await;
    Done::Released(keys)
}

/// The watcher's loop, until `token` is cancelled. Its asks, releases and
/// notices are tasks it owns, so they end with it.
pub(super) async fn watch(
    weak: Weak<RiskMonitor>,
    src: Arc<dyn PriceSource>,
    token: CancellationToken,
) {
    let mut work: JoinSet<Done> = JoinSet::new();
    // One notice at a time, so that a withdrawal never overtakes the
    // notice it withdraws.
    let mut telling = false;
    loop {
        let Some(m) = weak.upgrade() else { break };
        let look = m.look(src.as_ref(), !telling);
        for key in look.asks {
            work.spawn(ask(src.clone(), key));
        }
        if !look.release.is_empty() {
            work.spawn(release(src.clone(), look.release));
        }
        if let (Some(notice), Some(sink)) = (look.notice, m.watch_sink.get().cloned()) {
            telling = true;
            // It writes to the log database: never on the async worker.
            work.spawn(async move {
                let _ = tokio::task::spawn_blocking(move || sink(notice)).await;
                Done::Told
            });
        }
        tokio::select! {
            _ = token.cancelled() => break,
            _ = m.watch_wanted.notified() => {}
            _ = tokio::time::sleep(look.wait) => {}
            Some(done) = work.join_next(), if !work.is_empty() => match done {
                Ok(Done::Told) => telling = false,
                Ok(done) => m.fold_done(done),
                Err(e) => tracing::error!("Scalping watcher: a task ended early: {}", e),
            },
        }
    }
}

impl Inner {
    /// Whether the feed brings the prices of the contract of `leg`, by the last
    /// look (`RiskMonitor::watching`).
    pub(super) fn streams(&self, leg: &Leg, today: DateTime<Utc>) -> Option<bool> {
        let key: Key = (leg.sl.symbol.clone(), leg.sl.exchange.clone());
        let taken = self.subscribed.contains(&key);
        match self.watch.gaps.get(&key) {
            None if taken => Some(true),
            Some(gap) if taken => Some(!matches!(gap.why, Why::Down | Why::Ended(_))),
            None => expired(&key.0, &key.1, today).then_some(false),
            Some(gap) => {
                let answered = gap.refusals > 0 || Instant::now() >= gap.since + FIRST_ANSWER;
                answered.then_some(false)
            }
        }
    }

    /// Fold how each contract the feed took streams now.
    fn fold_streams(&mut self, streams: Vec<(Key, Streaming)>, now: Instant) {
        for (key, streaming) in streams {
            if !self.subscribed.contains(&key) || self.watch.busy.contains(&key) {
                continue;
            }
            let why = match streaming {
                Streaming::Live => {
                    self.watch.gaps.remove(&key);
                    continue;
                }
                Streaming::Gone => {
                    // Asked for again: at once the first time, and later
                    // each time when the feed keeps losing it.
                    self.subscribed.remove(&key);
                    match self.watch.gaps.get_mut(&key) {
                        Some(gap) => gap.refused(now),
                        None => {
                            self.watch.gaps.insert(key, Gap::new(now, Why::Unanswered));
                        }
                    }
                    continue;
                }
                Streaming::Down => Why::Down,
                Streaming::Ended(words) => Why::Ended(words),
            };
            let gaps = &mut self.watch.gaps;
            gaps.entry(key)
                .or_insert_with(|| Gap::new(now, Why::Down))
                .why = why;
        }
    }

    /// The contracts to ask for now, each in an ask of its own: one the feed
    /// does not answer for says nothing about the others.
    fn plan_asks(&mut self, wanted: &HashSet<Key>, now: Instant) -> Vec<Key> {
        let watch = &mut self.watch;
        let due = |key: &&Key| {
            let waits = watch.gaps.get(*key).is_some_and(|gap| gap.next > now);
            !waits && !self.subscribed.contains(*key) && !watch.busy.contains(*key)
        };
        let asks: Vec<Key> = wanted.iter().filter(due).cloned().collect();
        for key in &asks {
            let first = || Gap::new(now, Why::Unanswered);
            watch.gaps.entry(key.clone()).or_insert_with(first);
        }
        watch.busy.extend(asks.iter().cloned());
        asks
    }

    /// The contracts no leg needs any more.
    fn plan_release(&mut self, wanted: &HashSet<Key>) -> Vec<Key> {
        let release: Vec<Key> = self
            .subscribed
            .iter()
            .filter(|k| !wanted.contains(*k) && !self.watch.busy.contains(*k))
            .cloned()
            .collect();
        for k in &release {
            self.subscribed.remove(k);
        }
        self.watch.busy.extend(release.iter().cloned());
        release
    }

    /// The contracts the trader is to be told of now, or `None` when the
    /// open notice already says it.
    fn untold(&mut self, now: Instant) -> Option<Vec<(Key, Why)>> {
        let mut due: Vec<(Key, Why)> = self
            .watch
            .gaps
            .iter()
            .filter(|(_, g)| g.tell_at() <= now)
            .map(|(k, g)| (k.clone(), g.why.clone()))
            .collect();
        if due.iter().all(|(k, why)| self.watch.said(k, why)) {
            return None;
        }
        due.sort_by(|a, b| a.0.cmp(&b.0));
        for (key, why) in &due {
            let ended = matches!(why, Why::Ended(_));
            *self.watch.told.entry(key.clone()).or_default() |= ended;
        }
        self.watch.quiet = false;
        Some(due)
    }

    /// Every contract streams and a notice may still be open: withdraw it.
    fn all_watched(&mut self) -> bool {
        if self.watch.quiet || self.stops_read != Some(true) || !self.watch.gaps.is_empty() {
            return false;
        }
        self.watch.told.clear();
        self.watch.quiet = true;
        true
    }

    /// How long until the next ask or notice is due.
    fn next_look(&self, now: Instant) -> Duration {
        let watch = &self.watch;
        let due = watch.gaps.iter().flat_map(|(key, gap)| {
            let ask = !watch.busy.contains(key) && !self.subscribed.contains(key);
            let tell = !watch.said(key, &gap.why);
            [ask.then_some(gap.next), tell.then(|| gap.tell_at())]
        });
        due.flatten()
            .map(|at| at.saturating_duration_since(now))
            .chain([LOOK_EVERY])
            .min()
            .unwrap_or(LOOK_EVERY)
    }
}

impl RiskMonitor {
    /// Send the watcher's notices here (set once, by the app).
    pub fn set_watch_sink(&self, sink: WatchSink) {
        let _ = self.watch_sink.set(sink);
    }

    /// The instrument list was loaded: read the stops again, and ask at
    /// once for every contract that could not be resolved before.
    pub fn look_again(&self) {
        {
            let now = Instant::now();
            let mut inner = self.inner.lock();
            for gap in inner.watch.gaps.values_mut() {
                gap.refusals = 0;
                gap.next = now;
            }
        }
        self.request_sync();
        self.watch_wanted.notify_one();
    }

    /// Compare what the legs need with what the feed carries.
    fn look(&self, src: &dyn PriceSource, may_tell: bool) -> Look {
        let held: Vec<Key> = self.inner.lock().subscribed.iter().cloned().collect();
        // Asked outside the monitor's lock: it takes the feed's.
        let streams: Vec<(Key, Streaming)> = held
            .into_iter()
            .map(|k| {
                let streaming = src.streaming(&k);
                (k, streaming)
            })
            .collect();
        let (now, today) = (Instant::now(), self.clock.now());
        let mut inner = self.inner.lock();
        let mut wanted = inner.wanted();
        wanted.retain(|(symbol, exchange)| !expired(symbol, exchange, today));
        inner.fold_streams(streams, now);
        inner.watch.prune(&wanted);
        let release = inner.plan_release(&wanted);
        let asks = inner.plan_asks(&wanted, now);
        let untold = if may_tell { inner.untold(now) } else { None };
        let over = may_tell && untold.is_none() && inner.all_watched();
        let wait = if may_tell {
            inner.next_look(now)
        } else {
            LOOK_EVERY
        };
        drop(inner);
        let notice = match untold {
            Some(due) => Some(WatchNotice::NotWatched(self.not_watched(&due))),
            None => over.then_some(WatchNotice::Watched),
        };
        if let Some(WatchNotice::NotWatched(text)) = &notice {
            tracing::error!("{}", text);
        }
        Look {
            asks,
            release,
            notice,
            wait,
        }
    }

    /// Fold what an ask or a release came to. A contract taken that no leg
    /// needs any more is given back by the next look.
    fn fold_done(&self, done: Done) {
        let now = Instant::now();
        let mut inner = self.inner.lock();
        match done {
            Done::Asked { key, taken } => {
                inner.watch.busy.remove(&key);
                if taken {
                    inner.subscribed.insert(key);
                } else if let Some(gap) = inner.watch.gaps.get_mut(&key) {
                    gap.refused(now);
                }
            }
            Done::Released(keys) => {
                for key in keys {
                    inner.watch.busy.remove(&key);
                }
            }
            Done::Told => {}
        }
    }

    /// One round of the watcher's asks and releases, waited for
    /// (`RiskMonitor::sync`, for callers without the watcher).
    pub(super) async fn watch_once(&self) {
        let Some(src) = &self.prices else { return };
        let look = self.look(src.as_ref(), false);
        let asks = look.asks.into_iter().map(|key| ask(src.clone(), key));
        for done in futures_util::future::join_all(asks).await {
            self.fold_done(done);
        }
        if !look.release.is_empty() {
            let done = release(src.clone(), look.release).await;
            self.fold_done(done);
        }
    }

    /// What the trader is told about stops that are not watched: which, why,
    /// and what to do.
    fn not_watched(&self, due: &[(Key, Why)]) -> String {
        let mut names: Vec<&str> = due
            .iter()
            .take(NAMED)
            .map(|((s, _), _)| s.as_str())
            .collect();
        let more = format!("{} more", due.len().saturating_sub(NAMED));
        if due.len() > NAMED {
            names.push(&more);
        }
        let ended = due.iter().find_map(|(_, why)| match why {
            Why::Ended(words) => Some(words.trim().to_string()),
            _ => None,
        });
        // A feed the broker ended is not opened again before a sign-in.
        let then = if ended.is_some() {
            "This message goes away once the prices are back."
        } else {
            "OpenAlgo keeps trying, and this message goes away once the prices are back."
        };
        let cause = if let Some(words) = ended {
            words
        } else if due.iter().any(|(_, why)| *why == Why::Down) {
            "The connection to your broker's live prices is down and has not come back for a minute. Check your internet connection.".to_string()
        } else if self.symbols.is_empty() {
            "Your broker's instrument list is not loaded yet, so the prices cannot be asked for."
                .to_string()
        } else if due
            .iter()
            .any(|((s, e), _)| self.symbols.by_symbol(e, s).is_none())
        {
            "The contract is not in your broker's instrument list. Download the master contract again.".to_string()
        } else if due.iter().any(|(_, why)| *why == Why::NotTaken) {
            "Your broker's live price feed did not take the contract. It may be full: close option chains and watchlists you do not need.".to_string()
        } else {
            "Your broker's live price feed has not answered yet.".to_string()
        };
        format!(
            "Scalping stop or target not watched: {}. {} Without live prices the stop-loss, target and trailing do not work, and no exit is sent. {} Until then watch the position yourself, and close it from the Scalping page or at your broker if you need to. Before you close it at your broker, remove its stop or its target here first.",
            names.join(", "),
            cause,
            then
        )
    }

    /// Whether a stop's prices are followed now, as the page shows it, and
    /// when the last one came. `None` is not known yet, and never counts as
    /// watched: a stop saved a moment ago was not read yet, or the feed has
    /// not answered the first ask for its contract. A connection known to be
    /// down is not watched at once, long before the trader is alerted.
    pub fn watching(&self, key: &str) -> (Option<bool>, Option<i64>) {
        let running = self.is_running();
        let inner = self.inner.lock();
        let Some(leg) = inner.states.get(key) else {
            let unread = inner.stops_read == Some(false);
            return ((!running || unread).then_some(false), None);
        };
        let watched = inner.streams(leg, self.clock.now());
        let last = leg.priced.map(|(at, _)| at.timestamp_millis());
        (if running { watched } else { Some(false) }, last)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_refused_contract_is_asked_for_after_5_10_30_and_then_every_60_s() {
        let waits: Vec<u64> = (1..=6).map(|n| ask_after(n).as_secs()).collect();
        assert_eq!(waits, [5, 10, 30, 60, 60, 60]);
    }
}
