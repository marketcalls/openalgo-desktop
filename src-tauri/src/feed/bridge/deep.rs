//! The broker's sockets for books deeper than its main feed's (Dhan 20 and
//! 200, Fyers 50), and how a book steps down from one to the next below it
//! and at last to the main feed's levels, as the web's adapters do (lead
//! decision 2026-11-09; audit P-10; openalgo#2899):
//!
//! * the socket did not start for the session, or the broker refused it: a
//!   Depth subscription at its levels is taken a step down, and
//!   acknowledged as the broker's web adapter acknowledges it (web Fyers:
//!   "TBT unavailable, falling back to 5-level depth",
//!   `fyers_websocket_adapter.py:373-381`; web Dhan gets there through its
//!   fallback monitor);
//! * a deep book that stays silent steps down for as long as it is held,
//!   by its socket's rule ([`Silence`]); the web does not move it back, and
//!   neither does this;
//! * the broker ended the connection that carried it for good (Dhan: no
//!   Data APIs Pro plan): the book steps down at once;
//! * the broker has no room for another book on the socket (Fyers: 1 symbol
//!   of 50 levels on Standard, 5 on Prime; web `_tbt_cap_reached`,
//!   openalgo#2735; Dhan: 3 connections of 200 levels): the book is taken a
//!   step down. A 51st Dhan book of 20 levels is refused instead, as the
//!   web refuses it.
//!
//! A broker may stream its deeper books on the main feed itself and only
//! so many of them (Upstox: 50 books of 30 levels a connection,
//! openalgo#2898): a book past that is served the main feed's levels in the
//! same way.
//!
//! The acknowledgement names the depth the broker's web adapter names
//! (`dialect::subscribe_depth`, and `dialect::fewer_levels_ack` for a book
//! served fewer levels than it asked for); the frames carry the levels
//! streamed.

use super::apply::{Applied, Taking};
use super::desired::instrument_of;
use super::snapshot::{self, Socket};
use super::{BrokerBridge, DesiredKey, State};
use crate::brokers::common::streaming::{FeedEvent, FeedMode, FeedSubscription};
use crate::feed::source::{DeepHolder, InstrumentKey, Mode, DEFAULT_DEPTH};
use crate::websocket::{SessionId, WebSocketManager};
use parking_lot::Mutex;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::Duration;
use tokio::time::Instant;

/// The deeper sockets a broker has at most (Dhan: 20 and 200 levels).
pub const DEEP_SOCKETS: usize = 2;

/// The levels each deeper socket's books have, for those the broker has.
pub(super) type DeepLevels = [Option<u8>; DEEP_SOCKETS];

/// When a silent deep book steps down.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Silence {
    /// Counted from its subscription, and from its last book.
    pub after: Duration,
    /// Only until its first book on the connection: later quiet is the
    /// market's (web `_check_200depth_fallbacks`).
    pub until_first: bool,
}

/// What one of the deeper sockets does in this broker session.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DeepFeed {
    /// The levels of the books it streams.
    pub levels: u8,
    /// Whether its feed could be made: one that could not serves every book
    /// a step down.
    pub started: bool,
    /// When a silent book steps down (`None`: never).
    pub silence: Option<Silence>,
}

impl DeepFeed {
    /// A socket that streams `levels`-level books, whose silence is never
    /// judged.
    pub fn streams(levels: u8) -> Self {
        Self {
            levels,
            started: true,
            silence: None,
        }
    }
}

/// One of the broker's deeper sockets, and its part in this session.
pub(super) struct DeepSocket {
    pub(super) manager: Arc<WebSocketManager>,
    pub(super) feed: Mutex<Option<DeepFeed>>,
}

impl DeepSocket {
    pub(super) fn new(manager: Arc<WebSocketManager>) -> Self {
        Self {
            manager,
            feed: Mutex::new(None),
        }
    }

    /// The levels it streams now: none when the broker has none, it did not
    /// start, or the broker refused it.
    fn streaming(&self) -> Option<u8> {
        let feed = (*self.feed.lock()).filter(|f| f.started)?;
        let refused = self.manager.status().refusal().is_some();
        (!refused).then_some(feed.levels)
    }
}

/// A deep book watched for silence.
struct Watch {
    instrument: InstrumentKey,
    socket: usize,
    since: Instant,
    /// The broker ended its connection: due at once.
    ended: bool,
}

/// The deep books watched for silence, and those that stepped down.
#[derive(Default)]
pub(super) struct DeepBooks {
    silence: [Option<Silence>; DEEP_SOCKETS],
    watched: HashMap<DesiredKey, Watch>,
    /// When a deep book last came, per socket and watched instrument.
    last_book: HashMap<(usize, InstrumentKey), Instant>,
    /// Keys that stepped down while held: only sockets below this one serve
    /// them (0: the main feed).
    pub(super) stepped_down: HashMap<DesiredKey, usize>,
}

impl DeepBooks {
    /// Socket `socket`'s rule for this session.
    pub(super) fn set_silence(&mut self, socket: usize, silence: Option<Silence>) {
        if let Some(rule) = self.silence.get_mut(socket) {
            *rule = silence;
        }
    }

    /// `key`'s deep book was just taken on `socket` (`ended`: whose
    /// connection the broker has ended for good meanwhile).
    pub(super) fn watch(&mut self, key: &DesiredKey, socket: usize, ended: bool) {
        if self.silence.get(socket).copied().flatten().is_some() {
            let watch = Watch {
                instrument: instrument_of(&key.0),
                socket,
                since: Instant::now(),
                ended,
            };
            self.watched.insert(key.clone(), watch);
        }
    }

    /// Forget keys no longer wanted, and books of instruments not watched.
    pub(super) fn retain(&mut self, wanted: impl Fn(&DesiredKey) -> bool) {
        self.watched.retain(|k, _| wanted(k));
        self.stepped_down.retain(|k, _| wanted(k));
        let watched: HashSet<(usize, &InstrumentKey)> = self
            .watched
            .values()
            .map(|w| (w.socket, &w.instrument))
            .collect();
        self.last_book
            .retain(|(socket, i), _| watched.contains(&(*socket, i)));
    }

    fn deadline(&self, watch: &Watch) -> Option<Instant> {
        if watch.ended {
            return Some(watch.since);
        }
        let rule = self.silence.get(watch.socket).copied().flatten()?;
        let last = self
            .last_book
            .get(&(watch.socket, watch.instrument.clone()));
        match last {
            Some(_) if rule.until_first => None,
            Some(at) => Some((*at).max(watch.since) + rule.after),
            None => Some(watch.since + rule.after),
        }
    }

    /// When the next watched book is due to step down.
    pub(super) fn next_deadline(&self) -> Option<Instant> {
        self.watched.values().filter_map(|w| self.deadline(w)).min()
    }

    /// The watched keys whose book is due to step down, unwatched.
    fn take_due(&mut self, now: Instant) -> Vec<DesiredKey> {
        let due: Vec<DesiredKey> = self
            .watched
            .iter()
            .filter(|(_, w)| self.deadline(w).is_some_and(|at| at <= now))
            .map(|(k, _)| k.clone())
            .collect();
        for k in &due {
            self.watched.remove(k);
        }
        due
    }

    /// A book of `instrument` came from `socket`.
    fn heard(&mut self, socket: usize, instrument: InstrumentKey) {
        let watched = |w: &Watch| w.socket == socket && w.instrument == instrument;
        if self.watched.values().any(watched) {
            self.last_book.insert((socket, instrument), Instant::now());
        }
    }

    /// The connection on `socket` that brought these instruments' books
    /// closed: a rule that waits for the first book waits for the next
    /// connection's.
    pub(super) fn connection_closed(&mut self, socket: usize, instruments: &[InstrumentKey]) {
        let rule = self.silence.get(socket).copied().flatten();
        if !rule.is_some_and(|r| r.until_first) {
            return;
        }
        let now = Instant::now();
        for i in instruments {
            self.last_book.remove(&(socket, i.clone()));
        }
        for w in self.watched.values_mut() {
            if w.socket == socket && instruments.contains(&w.instrument) {
                w.since = now;
            }
        }
    }

    /// Due at once: the watched keys on `socket` that `ended` says the
    /// broker ended the connection of.
    fn mark_ended(&mut self, socket: usize, ended: impl Fn(&DesiredKey) -> bool) {
        let now = Instant::now();
        for (k, w) in &mut self.watched {
            if w.socket == socket && ended(k) {
                w.ended = true;
                w.since = now;
                self.last_book.remove(&(socket, w.instrument.clone()));
            }
        }
    }
}

/// A deep book stepping down.
struct Stepping {
    key: DesiredKey,
    socket: usize,
    depth: FeedSubscription,
    quote: FeedSubscription,
}

impl Stepping {
    fn applied(&self) -> Applied {
        Applied::Deep {
            socket: self.socket,
            depth: self.depth.clone(),
            quote: self.quote.clone(),
        }
    }
}

/// The main feed's reference for a Depth key served at its own levels.
pub(super) fn on_main_levels(sub: FeedSubscription) -> FeedSubscription {
    FeedSubscription {
        depth: DEFAULT_DEPTH,
        ..sub
    }
}

impl BrokerBridge {
    /// Say what deeper socket `socket` (shallowest first) does this session,
    /// until `reset`. Set before `resync`.
    pub fn set_deep_feed(&self, socket: usize, feed: DeepFeed) {
        if let Some(s) = self.deep.get(socket) {
            *s.feed.lock() = Some(feed);
            let mut st = self.state.lock();
            st.deep_books.set_silence(socket, feed.silence);
        }
    }

    /// The levels of the broker's deeper sockets, started or not.
    pub(super) fn deep_levels(&self) -> DeepLevels {
        std::array::from_fn(|socket| self.deep[socket].feed.lock().map(|f| f.levels))
    }

    /// The broker's words when the main feed has no room for `sub` as a book
    /// deeper than its usual levels; `None` when it has, or for any other
    /// subscription.
    pub(super) fn no_room_on_main(&self, sub: &FeedSubscription) -> Option<String> {
        if sub.mode != FeedMode::Depth || sub.depth <= DEFAULT_DEPTH {
            return None;
        }
        self.manager.room_for(sub).err()
    }

    /// The broker's words when deeper socket `socket` has no room for `sub`
    /// and it is served a step down: its plan is full, or, above the
    /// shallowest socket, its connections are. The shallowest one's full
    /// connection refuses the subscribe itself.
    fn no_room_on(&self, socket: usize, sub: &FeedSubscription) -> Option<String> {
        let manager = &self.deep[socket].manager;
        let plan = manager.room_for(sub).err();
        plan.or_else(|| (socket > 0).then(|| manager.full_for(sub)).flatten())
    }

    /// Where the Depth book `sub` of `key` goes, for a key at one of the
    /// deeper sockets' levels: with why each socket passed over had no room.
    pub(super) fn route_deep(
        &self,
        key: &DesiredKey,
        sub: &FeedSubscription,
    ) -> Option<(Applied, Vec<String>)> {
        let at = self.deep.iter().position(|s| {
            let levels = s.feed.lock().map(|f| f.levels);
            levels == Some(key.2)
        })?;
        let below = self.state.lock().deep_books.stepped_down.get(key).copied();
        Some(self.route_below(sub, below.unwrap_or(at + 1)))
    }

    /// The deepest socket below `below` that takes the book, with a quote on
    /// the main feed for its price; else the main feed's levels.
    fn route_below(&self, sub: &FeedSubscription, below: usize) -> (Applied, Vec<String>) {
        let mut full = Vec::new();
        for socket in (0..below).rev() {
            let Some(depth) = self.book_on(socket, sub) else {
                continue;
            };
            if let Some(why) = self.no_room_on(socket, &depth) {
                full.push(why);
                continue;
            }
            let quote = FeedSubscription {
                mode: FeedMode::Quote,
                ..on_main_levels(depth.clone())
            };
            let applied = Applied::Deep {
                socket,
                depth,
                quote,
            };
            return (applied, full);
        }
        (Applied::Main(on_main_levels(sub.clone())), full)
    }

    /// `sub` as deeper socket `socket` streams it, if it does now.
    fn book_on(&self, socket: usize, sub: &FeedSubscription) -> Option<FeedSubscription> {
        let depth = self.deep.get(socket)?.streaming()?;
        Some(FeedSubscription {
            depth,
            ..sub.clone()
        })
    }

    /// The levels a Depth subscription of `key` at `depth` is served now:
    /// where it is held, if it is (a book that stepped down stays there
    /// after the room it wanted is freed), else as `applied_for` would route
    /// it.
    pub(super) fn served_levels_of(&self, key: &InstrumentKey, depth: u8) -> u8 {
        let desired: DesiredKey = (key.clone(), Mode::Depth, depth);
        let held = self.state.lock().applied.get(&desired).cloned();
        let applied = match held {
            Some(applied) => Ok(applied),
            None => self.applied_for(&desired),
        };
        applied.map_or(depth, |a| a.book_levels())
    }

    /// The deep books of a subscribe whose quotes the main feed took, each
    /// on its socket, deepest first. One refused because the last place went
    /// meanwhile (to another subscribe, or an earlier member of this one),
    /// on a deeper socket or on the main feed at its own levels, is served a
    /// step down, as routed then; one refused otherwise gives its quote
    /// back. The trader is told in the log, in the web's words.
    pub(super) async fn take_books(&self, session: Option<u64>, taking: &mut [Taking]) {
        let mut quotes_back = Vec::new();
        let mut to_main: Vec<usize> = Vec::new();
        for (i, t) in taking.iter_mut().enumerate() {
            let full = match (&t.applied, &t.outcome) {
                (Applied::Main(s), Err(_)) => self.no_room_on_main(s).map(|why| (s.clone(), why)),
                _ => None,
            };
            if let Some((book, why)) = full {
                tracing::warn!("{}", why);
                t.applied = Applied::Main(on_main_levels(book));
                to_main.push(i);
            }
        }
        for socket in (0..self.deep.len()).rev() {
            let books: Vec<(usize, FeedSubscription)> = taking
                .iter()
                .enumerate()
                .filter(|(_, t)| t.outcome.is_ok())
                .filter_map(|(i, t)| Some((i, t.applied.book_on(socket)?)))
                .collect();
            let subs = books.iter().map(|(_, book)| book.clone()).collect();
            let manager = &self.deep[socket].manager;
            let answers = self.take(manager, session, subs).await;
            for ((i, book), answer) in books.into_iter().zip(answers) {
                let Err(refused) = answer else {
                    continue;
                };
                let t = &mut taking[i];
                let quote = t.applied.main_sub();
                let Some(why) = self.no_room_on(socket, &book) else {
                    t.outcome = Err(refused);
                    quotes_back.push(quote);
                    continue;
                };
                tracing::warn!("{}", why);
                t.applied = self.route_below(&book, socket).0;
                if matches!(t.applied, Applied::Main(_)) {
                    quotes_back.push(quote);
                    to_main.push(i);
                }
            }
        }
        let mains = to_main.iter().map(|i| taking[*i].applied.main_sub());
        let answers = self.take(&self.manager, session, mains.collect()).await;
        for (i, answer) in to_main.into_iter().zip(answers) {
            taking[i].outcome = answer;
        }
        if !quotes_back.is_empty() {
            let _ = self.manager.unsubscribe_for(session, quotes_back).await;
        }
    }

    /// `ev` came from `socket`: a deeper one's book is not silent.
    pub(super) fn note_deep_book(&self, ev: &FeedEvent, socket: Socket) {
        if let (FeedEvent::Depth(d), Some(socket)) = (ev, socket) {
            let instrument = InstrumentKey::new(d.symbol.clone(), d.exchange.clone());
            self.state.lock().deep_books.heard(socket, instrument);
        }
    }

    /// Deeper socket `socket`'s session `from` closed: no book it sent is
    /// current any more.
    pub(super) fn note_closed(&self, socket: usize, from: SessionId) {
        {
            let st = &mut *self.state.lock();
            let gone = snapshot::forget_deep_session(&mut st.last_tick, socket, from);
            st.deep_books.connection_closed(socket, &gone);
        }
        self.changed.notify_one();
    }

    /// A connection of deeper socket `socket` was ended by the broker for
    /// good: the books it carried step down at the next pass.
    pub(super) fn note_ended(&self, socket: usize) {
        let manager = self.deep[socket].manager.clone();
        {
            let st = &mut *self.state.lock();
            let applied = &st.applied;
            st.deep_books.mark_ended(socket, |k| {
                let book = applied.get(k).and_then(|a| a.book_on(socket));
                book.is_some_and(|b| manager.refusal_for(&b).is_some())
            });
        }
        self.changed.notify_one();
    }

    /// Move the deep books that are due a step down: the next socket below,
    /// or the main feed, takes the instrument, then the deep book goes (and
    /// its quote, once the main feed carries the book). One nothing below
    /// can take is watched again. A move that a new broker session overtakes
    /// records nothing: the managers forgot both books with the session, and
    /// the key is taken afresh.
    pub(super) async fn step_down(&self) {
        let session = self.session();
        let (generation, moving) = {
            let mut st = self.state.lock();
            let due = st.deep_books.take_due(Instant::now());
            let moving: Vec<Stepping> = due.into_iter().filter_map(|k| st.start_step(k)).collect();
            (st.generation, moving)
        };
        if moving.is_empty() {
            return;
        }
        for m in moving {
            let Some(next) = self.place_below(session, &m).await else {
                // Nothing below has room: the deep book stays, watched.
                self.finish_step(generation, session, &m.key, |st| {
                    st.applied.insert(m.key.clone(), m.applied());
                    st.deep_books.watch(&m.key, m.socket, false);
                });
                continue;
            };
            let from = &self.deep[m.socket].manager;
            tracing::warn!(
                "No {}-level book for {} on {} ({}); streaming {} levels instead",
                m.depth.depth,
                m.depth.symbol,
                m.depth.exchange,
                from.refusal_for(&m.depth)
                    .unwrap_or_else(|| "nothing came in time".into()),
                next.book_levels()
            );
            let _ = from.unsubscribe_for(session, vec![m.depth.clone()]).await;
            if matches!(next, Applied::Main(_)) {
                let quote = vec![m.quote.clone()];
                let _ = self.manager.unsubscribe_for(session, quote).await;
            }
            let levels = self.deep_levels();
            self.finish_step(generation, session, &m.key, |st| {
                st.stepped(&m, next, &levels);
            });
        }
        // A release asked for while a book moved waits for the next pass.
        self.changed.notify_one();
    }

    /// Take `m`'s book on the deepest socket below its own that takes it, or
    /// at the main feed's levels.
    async fn place_below(&self, session: Option<u64>, m: &Stepping) -> Option<Applied> {
        for socket in (0..m.socket).rev() {
            let Some(depth) = self.book_on(socket, &m.depth) else {
                continue;
            };
            let manager = &self.deep[socket].manager;
            let taken = manager.admit_for(session, vec![depth.clone()]).await;
            if taken.first().is_some_and(|r| r.is_ok()) {
                return Some(Applied::Deep {
                    socket,
                    depth,
                    quote: m.quote.clone(),
                });
            }
        }
        let main = on_main_levels(m.depth.clone());
        let taken = self.manager.admit_for(session, vec![main.clone()]).await;
        taken
            .first()
            .is_some_and(|r| r.is_ok())
            .then_some(Applied::Main(main))
    }

    /// End `key`'s step, begun in bridge generation `generation` and broker
    /// session `session`, recording its outcome unless a new broker session
    /// overtook it (`step_down`).
    fn finish_step(
        &self,
        generation: u64,
        session: Option<u64>,
        key: &DesiredKey,
        record: impl FnOnce(&mut State),
    ) {
        let ended = self.manager.session_ended(session);
        let mut st = self.state.lock();
        st.ops.stop_moving(key);
        if st.generation == generation && !ended {
            record(&mut st);
        }
    }
}

impl State {
    /// `key`'s deep book leaves its place, for `Stepping` to hold.
    fn start_step(&mut self, key: DesiredKey) -> Option<Stepping> {
        match self.applied.remove(&key)? {
            Applied::Deep {
                socket,
                depth,
                quote,
            } => {
                self.ops.start_moving(&key);
                Some(Stepping {
                    key,
                    socket,
                    depth,
                    quote,
                })
            }
            main => {
                self.applied.insert(key, main);
                None
            }
        }
    }

    /// `m`'s book is at `next` now, for as long as it is held.
    fn stepped(&mut self, m: &Stepping, next: Applied, levels: &DeepLevels) {
        let below = next.socket().map_or(0, |socket| socket + 1);
        if let Some(socket) = next.socket() {
            self.deep_books.watch(&m.key, socket, false);
        }
        self.deep_books.stepped_down.insert(m.key.clone(), below);
        self.applied.insert(m.key.clone(), next);
        self.forget_unheld_books(&instrument_of(&m.key.0), levels);
    }

    /// Whether a subscription of `instrument` that is still wanted streams
    /// from deeper socket `socket`, or is about to.
    pub(super) fn on_socket(
        &self,
        instrument: &InstrumentKey,
        socket: usize,
        levels: &DeepLevels,
    ) -> bool {
        self.desired.names(instrument).any(|name| {
            levels.iter().enumerate().any(|(at, asked)| {
                let Some(asked) = asked else {
                    return false;
                };
                let key = (name.clone(), Mode::Depth, *asked);
                self.desired.contains(&key)
                    && match self.applied.get(&key) {
                        Some(applied) => applied.socket() == Some(socket),
                        None => at == socket,
                    }
            })
        })
    }

    /// Forget the last book of each deeper socket nothing holds
    /// `instrument` on any more: nothing keeps it current.
    pub(super) fn forget_unheld_books(&mut self, instrument: &InstrumentKey, levels: &DeepLevels) {
        for socket in 0..DEEP_SOCKETS {
            if !self.on_socket(instrument, socket, levels) {
                snapshot::forget_deep_book(&mut self.last_tick, instrument, socket);
            }
        }
    }

    /// The Depth subscriptions of `name` that stream from a deeper socket,
    /// each with the socket's last book of its `instrument`; for an update
    /// that came from a deeper socket itself, only those on that one.
    pub(super) fn deep_holders(
        &self,
        name: &InstrumentKey,
        instrument: &InstrumentKey,
        from: Socket,
        levels: &DeepLevels,
    ) -> Vec<DeepHolder> {
        let last = self.last_tick.get(instrument);
        let holder = |depth: u8| {
            let key = (name.clone(), Mode::Depth, depth);
            let socket = self.applied.get(&key)?.socket()?;
            if from.is_some_and(|from| from != socket) {
                return None;
            }
            let book = last.and_then(|s| s.deep_book(socket));
            Some(DeepHolder {
                depth,
                book: book.map(|b| b.book.clone()),
            })
        };
        levels
            .iter()
            .flatten()
            .copied()
            .filter_map(holder)
            .collect()
    }
}

#[cfg(test)]
mod plan_tests;
#[cfg(test)]
mod steps_tests;
#[cfg(test)]
mod tests;
