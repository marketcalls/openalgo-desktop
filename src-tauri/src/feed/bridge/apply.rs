//! How the bridge brings the managers in line with what feed clients want:
//! a desired key becomes a manager reference on the main feed, or on one of
//! the broker's deeper sockets for the deep book plus a quote on the main
//! feed, and a reference nobody wants any more is released.
//!
//! Feed clients wait on the outcome (audit C01, C02): a subscribe hears
//! whether the managers took its key, an unsubscribe whether the broker let
//! go of it ([`Ops`]). A release the broker refuses with nobody waiting (a
//! client that disconnected) is tried again with a doubling pause; a key
//! refused with nobody waiting (re-applied after a new broker session) is
//! tried again at the next pass and stays listed as refused until then.
//!
//! A pass only plans. What the managers answer can take as long as the
//! broker does (XTS over REST), so it is waited for beside the pass, and a
//! slow or refused admission holds up only its own keys (review X4).

use super::deep::on_main_levels;
use super::desired::split_depth;
use super::snapshot::Socket;
use super::{mode_of, BrokerBridge, DesiredKey, State};
use crate::brokers::common::streaming::FeedSubscription;
use crate::feed::source::{Mode, SourceOutcome};
use crate::websocket::WebSocketManager;
use std::collections::{HashMap, HashSet};
use std::future::Future;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::oneshot;
use tokio::time::Instant;

/// First pause before a release nobody waits on is tried again; doubled
/// per attempt up to `RETRY_MAX`.
const RETRY_BASE: Duration = Duration::from_secs(1);
const RETRY_MAX: Duration = Duration::from_secs(60);

/// What one desired key holds on the managers.
#[derive(Debug, Clone)]
pub(super) enum Applied {
    Main(FeedSubscription),
    /// A book from deeper socket `socket`, plus the main feed's quote for the
    /// same instrument.
    Deep {
        socket: usize,
        depth: FeedSubscription,
        quote: FeedSubscription,
    },
}

impl Applied {
    /// Its reference on the main manager.
    pub(super) fn main_sub(&self) -> FeedSubscription {
        match self {
            Applied::Main(s) => s.clone(),
            Applied::Deep { quote, .. } => quote.clone(),
        }
    }

    /// Where its book comes from.
    pub(super) fn socket(&self) -> Socket {
        match self {
            Applied::Main(_) => None,
            Applied::Deep { socket, .. } => Some(*socket),
        }
    }

    /// Its book on deeper socket `at`, if it is there.
    pub(super) fn book_on(&self, at: usize) -> Option<FeedSubscription> {
        match self {
            Applied::Deep { socket, depth, .. } if *socket == at => Some(depth.clone()),
            _ => None,
        }
    }

    /// The levels its book is streamed at.
    pub(super) fn book_levels(&self) -> u8 {
        match self {
            Applied::Main(s) | Applied::Deep { depth: s, .. } => s.depth,
        }
    }
}

/// A key being taken: where, and what the managers have said so far.
pub(super) struct Taking {
    key: DesiredKey,
    pub(super) applied: Applied,
    pub(super) outcome: SourceOutcome,
}

type Waiters = Vec<oneshot::Sender<SourceOutcome>>;

/// Who waits on the bridge's operations, and what it retries.
#[derive(Default)]
pub(super) struct Ops {
    /// Feed clients waiting to hear whether a key was taken.
    admitting: HashMap<DesiredKey, Waiters>,
    /// Feed clients waiting to hear whether the broker let go of a key.
    releasing: HashMap<DesiredKey, Waiters>,
    /// Keys whose release is with the managers now.
    in_flight: HashSet<DesiredKey>,
    /// Keys whose admission is with the managers now.
    taking: HashSet<DesiredKey>,
    /// Keys the managers refused while no client waited, with why.
    pub(super) refused: HashMap<DesiredKey, String>,
    /// Releases the broker refused while no client waited: when to try
    /// again, and how many times it was tried.
    retry: HashMap<DesiredKey, (Instant, u32)>,
}

fn any_live(waiters: &Waiters) -> bool {
    waiters.iter().any(|w| !w.is_closed())
}

fn answer(waiters: Waiters, outcome: &SourceOutcome) {
    for w in waiters {
        let _ = w.send(outcome.clone());
    }
}

impl Ops {
    /// A feed client waits on whether `key` is taken.
    pub(super) fn wait_admission(&mut self, key: DesiredKey) -> oneshot::Receiver<SourceOutcome> {
        let (tx, rx) = oneshot::channel();
        self.admitting.entry(key).or_default().push(tx);
        rx
    }

    /// A feed client waits on whether the broker lets go of `key`.
    pub(super) fn wait_release(&mut self, key: DesiredKey) -> oneshot::Receiver<SourceOutcome> {
        self.retry.remove(&key);
        let (tx, rx) = oneshot::channel();
        self.releasing.entry(key).or_default().push(tx);
        rx
    }

    /// `key` is wanted again before its release started: the release is
    /// done for the owner that asked (another holds the key now).
    pub(super) fn wanted_again(&mut self, key: &DesiredKey) {
        self.refused.remove(key);
        if !self.in_flight.contains(key) {
            if let Some(w) = self.releasing.remove(key) {
                answer(w, &Ok(()));
            }
        }
    }

    /// Nobody wants `key` any more: a pending admission answers no one.
    pub(super) fn unwanted(&mut self, key: &DesiredKey, why: &str) {
        self.refused.remove(key);
        if let Some(w) = self.admitting.remove(key) {
            answer(w, &Err(why.to_string()));
        }
    }

    pub(super) fn releasing(&self, key: &DesiredKey) -> bool {
        self.in_flight.contains(key)
    }

    /// A key's references move between the managers (a silent deep book
    /// falling back): a release asked for meanwhile waits for it.
    pub(super) fn start_moving(&mut self, key: &DesiredKey) {
        self.in_flight.insert(key.clone());
    }

    pub(super) fn stop_moving(&mut self, key: &DesiredKey) {
        self.in_flight.remove(key);
    }

    /// When the next release retry is due.
    pub(super) fn next_retry(&self) -> Option<Instant> {
        self.retry.values().map(|(at, _)| *at).min()
    }

    /// The managers forgot every reference (a new broker session): no
    /// release is left to retry.
    pub(super) fn forget_retries(&mut self) {
        self.retry.clear();
    }

    /// Forget every waiter (they hear the bridge stopped) and retry.
    pub(super) fn clear(&mut self) {
        *self = Ops::default();
    }
}

/// A subscription the managers refused while no app waited on it.
#[derive(Debug, Clone, PartialEq)]
pub struct Refused {
    pub symbol: String,
    pub exchange: String,
    pub mode: &'static str,
    pub reason: String,
}

/// What the bridge's subscriptions stand at now (audit Phase 3.5): taken
/// and not yet streaming, released and not yet confirmed, releases the
/// broker refused that are being tried again, and keys refused while no
/// app waited.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Operations {
    pub waiting: usize,
    pub releasing: usize,
    pub release_retrying: usize,
    pub refused: Vec<Refused>,
}

impl State {
    /// A client holds `key` still, its release refused: streamed as before,
    /// and no longer a release to try again.
    pub(super) fn keep(&mut self, key: DesiredKey) {
        self.ops.retry.remove(&key);
        self.desired.insert(key);
    }

    /// The broker refused these instruments of a session's whole set and
    /// the manager let them go, with nobody waiting: they are listed for
    /// Health (its reason), and a key still wanted is tried again at the
    /// next pass (review B2).
    pub(super) fn replay_refused(
        &mut self,
        refused: &crate::brokers::common::streaming::ReleaseRefusals,
    ) {
        for (s, why) in refused {
            let held: Vec<DesiredKey> = self
                .applied
                .keys()
                .filter(|k| split_depth(&k.0.symbol).0 == s.symbol && k.0.exchange == s.exchange)
                .cloned()
                .collect();
            for k in held {
                self.applied.remove(&k);
                self.ops.refused.insert(k, why.clone());
            }
        }
    }

    pub(super) fn operations(&self) -> Operations {
        let mut refused: Vec<Refused> = self
            .ops
            .refused
            .iter()
            .map(|((k, mode, _), why)| Refused {
                symbol: k.symbol.clone(),
                exchange: k.exchange.clone(),
                mode: mode.label(),
                reason: why.clone(),
            })
            .collect();
        refused.sort_by(|a, b| (&a.exchange, &a.symbol).cmp(&(&b.exchange, &b.symbol)));
        Operations {
            waiting: self
                .desired
                .iter()
                .filter(|k| !self.applied.contains_key(*k) && !self.ops.refused.contains_key(*k))
                .count(),
            releasing: self.ops.in_flight.len(),
            release_retrying: self.ops.retry.len(),
            refused,
        }
    }
}

/// The subscription `of` names for each of `items`, by its place there.
fn indexed<T>(
    items: &[T],
    of: impl Fn(usize) -> Option<FeedSubscription>,
) -> Vec<(usize, FeedSubscription)> {
    (0..items.len()).filter_map(|i| Some((i, of(i)?))).collect()
}

/// What `manager` says to releasing `subs`, one answer each.
async fn answers_of(
    manager: &WebSocketManager,
    session: Option<u64>,
    subs: &[(usize, FeedSubscription)],
) -> Vec<SourceOutcome> {
    if subs.is_empty() {
        return Vec::new();
    }
    let subs = subs.iter().map(|(_, s)| s.clone()).collect();
    manager.release_for(session, subs).await
}

/// What a key's release came to.
struct Released {
    key: DesiredKey,
    applied: Applied,
    outcome: SourceOutcome,
}

impl BrokerBridge {
    /// Drop manager references held for `applied` entries, waiting for
    /// nothing (the bridge is stopping).
    pub(super) async fn release(&self, applied: Vec<Applied>) {
        let quotes: Vec<FeedSubscription> = applied.iter().map(Applied::main_sub).collect();
        if !quotes.is_empty() {
            if let Err(e) = self.manager.unsubscribe(quotes).await {
                tracing::warn!("Could not release market data subscriptions: {}", e);
            }
        }
        for (socket, deep) in self.deep.iter().enumerate() {
            let books: Vec<FeedSubscription> =
                applied.iter().filter_map(|a| a.book_on(socket)).collect();
            if books.is_empty() {
                continue;
            }
            if let Err(e) = deep.manager.unsubscribe(books).await {
                tracing::warn!("Could not release market depth subscriptions: {}", e);
            }
        }
    }

    /// How a desired key is applied, or why it cannot be: a book at the
    /// levels of one of the deeper sockets on the deepest one that takes it,
    /// with a quote on the main feed, else on the main feed (`deep`).
    pub(super) fn applied_for(&self, key: &DesiredKey) -> Result<Applied, String> {
        self.route(key).map(|(applied, _)| applied)
    }

    /// `applied_for`, and the broker's words for each place that had no room
    /// for the book: a deeper socket (its plan, its connections) or the main
    /// feed at more than its usual levels (Upstox's 50 books of 30 levels a
    /// connection).
    fn route(&self, key: &DesiredKey) -> Result<(Applied, Vec<String>), String> {
        let sub = self
            .subscription(key)
            .ok_or_else(|| format!("Token not found for {} on {}", key.0.symbol, key.0.exchange))?;
        if key.1 == Mode::Depth {
            if let Some(routed) = self.route_deep(key, &sub) {
                return Ok(routed);
            }
        }
        Ok(match self.no_room_on_main(&sub) {
            Some(why) => (Applied::Main(on_main_levels(sub)), vec![why]),
            None => (Applied::Main(sub), Vec::new()),
        })
    }

    fn subscription(&self, key: &DesiredKey) -> Option<FeedSubscription> {
        let (k, mode, depth) = key;
        let row = self.master_row(k)?;
        Some(FeedSubscription {
            symbol: split_depth(&k.symbol).0.to_string(),
            exchange: k.exchange.clone(),
            token: row.token.clone(),
            brsymbol: row.br_symbol().to_string(),
            brexchange: row.br_exchange().to_string(),
            mode: mode_of(*mode),
            depth: *depth,
        })
    }

    /// Bring the managers in line with the desired set: take what is
    /// wanted, release what is not, and answer whoever waits. Both wait
    /// beside this pass, for as long as the broker takes to answer.
    pub(super) async fn reconcile(self: &Arc<Self>) {
        self.step_down().await;
        let session = self.session();
        let (generation, add, remove) = self.plan();
        if !add.is_empty() {
            let me = self.clone();
            self.beside_the_pass(async move {
                me.admit(generation, session, add).await;
                me.answer_held();
            });
        }
        if !remove.is_empty() {
            let me = self.clone();
            self.beside_the_pass(async move {
                me.release_waited(generation, session, remove).await;
                me.answer_held();
            });
        }
        self.answer_held();
    }

    /// Run `wait` as one of the bridge's owned tasks (gone with `stop`).
    fn beside_the_pass(&self, wait: impl Future<Output = ()> + Send + 'static) {
        let mut tasks = self.tasks.lock();
        if let Some(set) = tasks.as_mut() {
            while set.try_join_next().is_some() {}
            set.spawn(wait);
        }
    }

    /// What this pass takes and releases (the releases leave `applied`
    /// for `in_flight`), and the session it runs in.
    fn plan(&self) -> (u64, Vec<DesiredKey>, Vec<(DesiredKey, Applied)>) {
        let mut st = self.state.lock();
        let now = Instant::now();
        let State {
            desired,
            applied,
            last_tick,
            ops,
            generation,
            deep_books,
            ..
        } = &mut *st;
        let mut add: Vec<DesiredKey> = desired
            .iter()
            .filter(|k| {
                !applied.contains_key(*k) && !ops.in_flight.contains(*k) && !ops.taking.contains(*k)
            })
            .cloned()
            .collect();
        desired.in_order(&mut add);
        ops.taking.extend(add.iter().cloned());
        let gone: Vec<DesiredKey> = applied
            .keys()
            .filter(|k| !desired.contains(k))
            .filter(|k| ops.retry.get(*k).is_none_or(|(at, _)| *at <= now))
            .cloned()
            .collect();
        let remove = gone
            .into_iter()
            .filter_map(|k| {
                let a = applied.remove(&k)?;
                ops.in_flight.insert(k.clone());
                Some((k, a))
            })
            .collect();
        last_tick.retain(|k, _| desired.holds(k));
        // A retry is for a reference still held that nobody wants; one the
        // managers forgot (a new broker session) or that is wanted again
        // has nothing to retry, and must not wake the loop.
        ops.retry
            .retain(|k, _| applied.contains_key(k) && !desired.contains(k));
        deep_books.retain(|k| desired.contains(k));
        (*generation, add, remove)
    }

    /// Ask a manager to take these references in broker session `session`:
    /// one answer each, so the members of a batch that fit start and the
    /// rest are told why (C02).
    pub(super) async fn take(
        &self,
        manager: &WebSocketManager,
        session: Option<u64>,
        subs: Vec<FeedSubscription>,
    ) -> Vec<SourceOutcome> {
        if subs.is_empty() {
            return Vec::new();
        }
        manager.admit_for(session, subs).await
    }

    /// Take `keys` on the managers in broker session `session`: the quote
    /// on the main feed first, then the deep book of a deep key, a step down
    /// where a place has no room for it (`take_books`).
    async fn admit(&self, generation: u64, session: Option<u64>, keys: Vec<DesiredKey>) {
        let mut answers: Vec<(DesiredKey, SourceOutcome, Option<Applied>)> = Vec::new();
        let mut taking = Vec::new();
        for key in keys {
            match self.route(&key) {
                Ok((applied, full)) => {
                    for why in full {
                        tracing::warn!("{}", why);
                    }
                    taking.push(Taking {
                        key,
                        applied,
                        outcome: Ok(()),
                    });
                }
                Err(why) => answers.push((key, Err(why), None)),
            }
        }
        let main = taking.iter().map(|t| t.applied.main_sub()).collect();
        let outcomes = self.take(&self.manager, session, main).await;
        for (t, outcome) in taking.iter_mut().zip(outcomes) {
            t.outcome = outcome;
        }
        self.take_books(session, &mut taking).await;
        answers.extend(taking.into_iter().map(|t| {
            let taken = t.outcome.is_ok().then_some(t.applied);
            (t.key, t.outcome, taken)
        }));
        self.settle_admissions(generation, session, answers);
    }

    /// Record what the managers took and answer whoever waited. A refusal
    /// a client waits on lets go of the key (its owners let go too); one
    /// nobody waits on keeps it wanted and listed as refused.
    ///
    /// A take for a broker session that has ended by now is not recorded:
    /// the managers forgot it with that session, or never counted it
    /// (`WebSocketManager::end_session`), whichever came first. Recorded,
    /// it was either taken again by `resync` beside the one counted after
    /// the forget, which nothing let go of, or held for a client with
    /// nothing streaming it. It is taken afresh once a new session has
    /// begun; asked again before, it would be answered the same way.
    fn settle_admissions(
        &self,
        generation: u64,
        session: Option<u64>,
        answers: Vec<(DesiredKey, SourceOutcome, Option<Applied>)>,
    ) {
        let ended = self.manager.session_ended(session);
        let mut st = self.state.lock();
        let current = st.generation == generation && !ended;
        let retake = !ended || self.session() != session;
        let mut again = false;
        for (k, outcome, taken) in answers {
            st.ops.taking.remove(&k);
            // A new broker session came meanwhile: it takes the key afresh.
            again |= !current && retake && st.desired.contains(&k);
            let waiters = st.ops.admitting.remove(&k).unwrap_or_default();
            match (&outcome, taken) {
                (Ok(()), Some(a)) if current => {
                    again |= !st.desired.contains(&k);
                    if let Applied::Deep { socket, depth, .. } = &a {
                        // The broker may have ended the connection already.
                        let ended = self.deep[*socket].manager.refusal_for(depth).is_some();
                        st.deep_books.watch(&k, *socket, ended);
                        // The pass that planned it has already looked for
                        // what it next has to wake for.
                        again = true;
                    }
                    st.applied.insert(k.clone(), a);
                    st.ops.refused.remove(&k);
                }
                (Ok(()), _) => {}
                (Err(why), _) => {
                    if any_live(&waiters) {
                        st.desired.remove(&k);
                        st.ops.refused.remove(&k);
                    } else if st.desired.contains(&k) {
                        tracing::warn!(
                            "{} on {} could not be streamed: {}",
                            k.0.symbol,
                            k.0.exchange,
                            why
                        );
                        st.ops.refused.insert(k.clone(), why.clone());
                    }
                }
            }
            answer(waiters, &outcome);
        }
        drop(st);
        if again {
            self.changed.notify_one();
        }
    }

    /// Release keys and wait for the broker: a deep book first, then the
    /// main reference (the quote of a deep key only once its book went;
    /// a book that went before a refused quote is taken again).
    async fn release_waited(
        &self,
        generation: u64,
        session: Option<u64>,
        remove: Vec<(DesiredKey, Applied)>,
    ) {
        let mut outcomes: Vec<SourceOutcome> = vec![Ok(()); remove.len()];
        for (socket, deep) in self.deep.iter().enumerate() {
            let books = indexed(&remove, |i| remove[i].1.book_on(socket));
            let answers = answers_of(&deep.manager, session, &books).await;
            for ((i, _), answer) in books.into_iter().zip(answers) {
                outcomes[i] = answer;
            }
        }
        let main = indexed(&remove, |i| {
            outcomes[i].is_ok().then(|| remove[i].1.main_sub())
        });
        let answers = answers_of(&self.manager, session, &main).await;
        for ((i, _), answer) in main.into_iter().zip(answers) {
            if answer.is_err() {
                if let Applied::Deep { socket, depth, .. } = &remove[i].1 {
                    let book = vec![depth.clone()];
                    let _ = self.deep[*socket]
                        .manager
                        .subscribe_for(session, book)
                        .await;
                }
                outcomes[i] = answer;
            }
        }
        let released = remove
            .into_iter()
            .zip(outcomes)
            .map(|((key, applied), outcome)| Released {
                key,
                applied,
                outcome,
            })
            .collect();
        self.settle_releases(generation, released);
    }

    /// Record what the broker let go of and answer whoever waited. What it
    /// kept stays applied, and is tried again after a pause: a client that
    /// still owns it says so (`keep`). Someone waiting is not an owner (an
    /// owner gone by now still has its reply's wait open), so a refusal
    /// never brings a key back on its own (review B1).
    fn settle_releases(&self, generation: u64, released: Vec<Released>) {
        let mut st = self.state.lock();
        let current = st.generation == generation;
        let now = Instant::now();
        let mut again = false;
        for r in released {
            st.ops.in_flight.remove(&r.key);
            let waiters = st.ops.releasing.remove(&r.key).unwrap_or_default();
            if let (Err(why), true) = (&r.outcome, current) {
                if !st.desired.contains(&r.key) {
                    let attempt = st.ops.retry.get(&r.key).map_or(0, |(_, n)| n + 1);
                    let pause = RETRY_BASE
                        .saturating_mul(1u32 << attempt.min(6))
                        .min(RETRY_MAX);
                    tracing::warn!(
                        "The broker still streams {} on {}; trying again in {:?}: {}",
                        r.key.0.symbol,
                        r.key.0.exchange,
                        pause,
                        why
                    );
                    st.ops.retry.insert(r.key.clone(), (now + pause, attempt));
                    again = true;
                }
                st.applied.insert(r.key.clone(), r.applied);
            } else {
                st.ops.retry.remove(&r.key);
            }
            again |= st.desired.contains(&r.key) && !st.applied.contains_key(&r.key);
            let outcome = if current { r.outcome } else { Ok(()) };
            answer(waiters, &outcome);
        }
        drop(st);
        if again {
            self.changed.notify_one();
        }
    }

    /// Answer the clients waiting on a key that is held now (it came back
    /// when its release was refused, or was wanted again meanwhile).
    fn answer_held(&self) {
        let mut st = self.state.lock();
        let State {
            desired,
            applied,
            ops,
            ..
        } = &mut *st;
        let held: Vec<DesiredKey> = ops
            .admitting
            .keys()
            .filter(|k| {
                desired.contains(k) && applied.contains_key(*k) && !ops.in_flight.contains(*k)
            })
            .cloned()
            .collect();
        for k in held {
            if let Some(w) = ops.admitting.remove(&k) {
                answer(w, &Ok(()));
            }
        }
    }
}

#[cfg(test)]
mod tests;
