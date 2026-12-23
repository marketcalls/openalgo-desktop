//! The production [`MarketDataSource`]: the feed server on top of the
//! broker-agnostic outbound manager (`crate::websocket::WebSocketManager`).
//!
//! * Symbols resolve against the shared symbol master (`SymbolResolver`), so
//!   an unknown symbol gets the web's "Token not found" refusal and a known
//!   one becomes a `FeedSubscription` with the broker token and exchange.
//! * `subscribe` / `unsubscribe` edit the desired set and wake the
//!   reconcile task (`apply`), which diffs desired against applied, asks
//!   the managers, and answers the feed client waiting on the key: taken or
//!   refused, released or still streamed (audit C01, C02). The feed server
//!   already reference counts across its clients, so the bridge holds
//!   exactly one manager reference per `(instrument, mode, depth)`; the
//!   manager merges modes per instrument for the broker.
//! * The relay task turns the manager's packets (`MarketPacket`: one broker
//!   message's events, and each connection session's opening) into
//!   [`MarketUpdate`]s. A full tick and its book in one packet (Kite) go out
//!   as one update for every held mode (`pairing`); a book in a packet of
//!   its own reaches Depth holders only. A connection's new session forgets
//!   what its earlier session said, and only that (`snapshot`).
//!
//! * Deep books: when the broker runs separate sockets for them (Fyers 50
//!   levels, Dhan 20 and 200; `set_deep_feed`), a Depth subscription asking
//!   for exactly those levels goes to that socket's manager, with a Quote
//!   subscription on the main manager for its price and quote fields.
//! * A broker may read the depth from the symbol ("TCS:200" on Dhan;
//!   `set_symbol_depths`): such a name is a subscription of its own to the
//!   plain symbol's instrument, and its updates carry that name (`desired`).
//!
//! Broker `OrderUpdate` events are not relayed here: order updates reach
//! feed clients through the `order.update` bus topic (`feed::orders`).
//!
//! Both tasks are owned (`JoinSet`), started by `start` and aborted by
//! `stop`, which also releases every manager reference the bridge holds.
//! Every map is bounded by what feed clients currently hold.

use super::source::{
    answered, ClientLosses, InstrumentKey, MarketDataSource, MarketUpdate, Mode, SourceOp,
    DEFAULT_DEPTH,
};
use crate::brokers::common::streaming::{FeedEvent, FeedMode, FeedSubscription, QuoteField};
use crate::brokers::common::symbols::{SymToken, SymbolResolver};
use crate::events::EventBus;
use crate::websocket::{MarketPacket, Packet, PacketKind, Reader, SessionId, WebSocketManager};
use parking_lot::Mutex;
use std::collections::HashMap;
use std::sync::{Arc, OnceLock};
use tokio::sync::broadcast::error::RecvError;
use tokio::sync::{broadcast, Notify};
use tokio::task::JoinSet;

mod apply;
mod deep;
mod desired;
pub(super) mod pairing;
mod render;
pub(super) mod snapshot;
use apply::{Applied, Ops};
pub use apply::{Operations, Refused};
use deep::{DeepBooks, DeepLevels, DeepSocket};
pub use deep::{DeepFeed, Silence, DEEP_SOCKETS};
use desired::{instrument_of, split_depth, Desired};
use pairing::Step;
pub(in crate::feed) use render::snapshot_update;
pub(crate) use render::{depth_update, tick_update};
use snapshot::{LastBook, Snapshot, Socket};

/// Capacity of the update channel between the bridge and feed servers.
pub const BRIDGE_UPDATE_CAP: usize = 8192;

/// A subscribe item's error when the session's broker has no live feed in
/// the desktop (WS-01).
pub const NO_LIVE_FEED: &str = concat!(
    "This broker has no live market data feed in ",
    crate::product_name!(),
    ", so nothing can be streamed."
);
/// A subscribe item's error when the session's live feed did not start.
pub const FEED_NOT_STARTED: &str = "The live market data feed did not start for this broker \
session. Log in to your broker again to resume streaming.";
/// A subscribe item's error when the feed stopped before taking it.
pub const FEED_STOPPED: &str = "The live market data feed stopped before it could take this \
subscription. Subscribe again once it is running.";

/// One desired manager reference.
pub type DesiredKey = (InstrumentKey, Mode, u8);

/// Depth levels per exchange for the connected broker.
pub type DepthCapability = Arc<dyn Fn(&str) -> Vec<u8> + Send + Sync>;

/// Why the connected broker's feed does not stream an exchange, if it
/// does not (`Broker::feed_refusal`).
pub type ExchangeRefusal = Arc<dyn Fn(&str) -> Option<String> + Send + Sync>;

#[derive(Default)]
struct State {
    desired: Desired,
    applied: HashMap<DesiredKey, Applied>,
    /// The merged quote per held instrument, whatever name it is held under
    /// (`snapshot`): what a tick's
    /// frame and a separate depth snapshot's quote fields are built on.
    last_tick: HashMap<InstrumentKey, Snapshot>,
    /// Who waits on what the managers do, and what is retried.
    ops: Ops,
    /// Moves on `reset`: what a manager answers after it forgot every
    /// reference (broker logout) changes nothing.
    generation: u64,
    /// Deep books watched for silence, and those that fell back (`deep`).
    deep_books: DeepBooks,
    /// The latest session seen per connection of each manager, so a new one
    /// forgets what the one it replaced said (`relay_packet`).
    sessions: HashMap<(Socket, usize), u64>,
}

impl State {
    fn holds(&self, instrument: &InstrumentKey) -> bool {
        self.desired.holds(instrument)
    }

    /// `update`, which came from `socket`, once for each name its instrument
    /// is held under.
    fn named(
        &self,
        update: MarketUpdate,
        socket: Socket,
        levels: &DeepLevels,
    ) -> Vec<MarketUpdate> {
        let instrument = update.key.clone();
        let mut names: Vec<&InstrumentKey> = self.desired.names(&instrument).collect();
        let Some(last) = names.pop() else {
            return Vec::new();
        };
        let of = |update: MarketUpdate, name: &InstrumentKey| MarketUpdate {
            key: name.clone(),
            deep: self.deep_holders(name, &instrument, socket, levels),
            ..update
        };
        let mut out: Vec<MarketUpdate> = names
            .into_iter()
            .map(|name| of(update.clone(), name))
            .collect();
        out.push(of(update, last));
        out
    }
}

pub struct BrokerBridge {
    manager: Arc<WebSocketManager>,
    /// The broker's separate sockets for deeper books, shallowest first
    /// (idle unless `set_deep_feed` gave them a part).
    deep: [DeepSocket; DEEP_SOCKETS],
    /// The depths the connected broker reads from the symbol.
    symbol_depths: Mutex<&'static [u8]>,
    symbols: SymbolResolver,
    tx: broadcast::Sender<Arc<MarketUpdate>>,
    state: Arc<Mutex<State>>,
    /// Held while a packet's updates are built and sent, so the main feed's
    /// and the deeper socket's leave in the order they were built: an update
    /// built before an instrument's first deep book must not follow that
    /// book out, or its holder's book would flip back to the shallower one.
    relay_turn: Mutex<()>,
    changed: Arc<Notify>,
    depths: Mutex<DepthCapability>,
    /// The exchanges the connected broker's feed refuses (none by default).
    refusal: Mutex<Option<ExchangeRefusal>>,
    /// Why this session's feed cannot stream (it has none, or it did not
    /// start); cleared by `reset`.
    unavailable: Mutex<Option<&'static str>>,
    tasks: Mutex<Option<JoinSet<()>>>,
    /// What the feed server did not deliver to apps (NEW-REL-05).
    client_losses: Arc<ClientLosses>,
    /// The broker sessions the bridge names with each take and release
    /// (`follow_sessions`); unset, it names none.
    sessions: OnceLock<Arc<EventBus>>,
}

fn mode_of(m: Mode) -> FeedMode {
    match m {
        Mode::Ltp => FeedMode::Ltp,
        Mode::Quote => FeedMode::Quote,
        Mode::Depth => FeedMode::Depth,
    }
}

impl BrokerBridge {
    pub fn new(manager: Arc<WebSocketManager>, symbols: SymbolResolver) -> Arc<Self> {
        let deep = std::array::from_fn(|_| Arc::new(WebSocketManager::new()));
        Self::with_deep_managers(manager, deep, symbols)
    }

    /// A bridge that can route deep books to other managers, one per deeper
    /// socket, shallowest first.
    pub fn with_deep_managers(
        manager: Arc<WebSocketManager>,
        deep: [Arc<WebSocketManager>; DEEP_SOCKETS],
        symbols: SymbolResolver,
    ) -> Arc<Self> {
        let (tx, _) = broadcast::channel(BRIDGE_UPDATE_CAP);
        Arc::new(Self {
            manager,
            deep: deep.map(DeepSocket::new),
            symbol_depths: Mutex::new(&[]),
            symbols,
            tx,
            state: Arc::new(Mutex::new(State::default())),
            relay_turn: Mutex::new(()),
            changed: Arc::new(Notify::new()),
            depths: Mutex::new(Arc::new(|_| vec![DEFAULT_DEPTH])),
            refusal: Mutex::new(None),
            unavailable: Mutex::new(None),
            tasks: Mutex::new(None),
            client_losses: Arc::new(ClientLosses::default()),
            sessions: OnceLock::new(),
        })
    }

    /// Name the broker session (the bus's session generation) with each
    /// take and release, as the app's other holders of manager references
    /// do (`WebSocketManager::end_session`): a take answered after the
    /// session it was asked in ended is then not left counted for nobody.
    /// The app's bridge follows its bus; a bridge driven alone (its tests)
    /// names none, and its `reset` alone moves it to a new session.
    pub(crate) fn follow_sessions(&self, sessions: Arc<EventBus>) {
        let _ = self.sessions.set(sessions);
    }

    /// The broker session a take or release asked now belongs to.
    fn session(&self) -> Option<u64> {
        self.sessions.get().map(|bus| bus.session_generation())
    }

    /// Install the connected broker's depth capability (called on broker
    /// login; the default is 5 levels everywhere, as on the web).
    pub fn set_depth_capability(&self, f: DepthCapability) {
        *self.depths.lock() = f;
    }

    /// Install the exchanges the connected broker's feed refuses (called on
    /// broker login; cleared by `reset`).
    pub fn set_exchange_refusal(&self, f: ExchangeRefusal) {
        *self.refusal.lock() = Some(f);
    }

    /// Record that this session's feed cannot stream ([`NO_LIVE_FEED`],
    /// [`FEED_NOT_STARTED`]): subscribes are refused with it until `reset`.
    pub fn set_unavailable(&self, reason: &'static str) {
        *self.unavailable.lock() = Some(reason);
    }

    /// Install the depths the connected broker reads from the symbol itself
    /// (`Broker::symbol_depths`; none by default and after `reset`).
    pub fn set_symbol_depths(&self, depths: &'static [u8]) {
        *self.symbol_depths.lock() = depths;
    }

    /// References the bridge currently holds on the main manager.
    pub fn applied(&self) -> Vec<FeedSubscription> {
        self.state
            .lock()
            .applied
            .values()
            .map(Applied::main_sub)
            .collect()
    }

    /// What the bridge's subscriptions stand at now, for health.
    pub fn operations(&self) -> Operations {
        self.state.lock().operations()
    }

    /// References the bridge currently holds on the deeper sockets.
    pub fn applied_deep(&self) -> Vec<FeedSubscription> {
        self.state
            .lock()
            .applied
            .values()
            .filter_map(|a| match a {
                Applied::Deep { depth, .. } => Some(depth.clone()),
                Applied::Main(_) => None,
            })
            .collect()
    }

    /// Forget what was applied after the managers dropped their
    /// subscriptions (broker logout): feed clients keep their desired set,
    /// which `resync` re-applies on the next broker session. Depth routing
    /// and the depth capability go back to the defaults.
    pub fn reset(&self) {
        {
            let mut st = self.state.lock();
            st.applied.clear();
            st.last_tick.clear();
            st.generation += 1;
            st.ops.forget_retries();
            st.deep_books = DeepBooks::default();
        }
        for socket in &self.deep {
            *socket.feed.lock() = None;
        }
        self.set_symbol_depths(&[]);
        *self.unavailable.lock() = None;
        *self.refusal.lock() = None;
        self.set_depth_capability(Arc::new(|_| vec![DEFAULT_DEPTH]));
    }

    /// Re-apply the desired set (a broker session started, or the symbol
    /// master was loaded).
    pub fn resync(&self) {
        self.changed.notify_one();
    }

    /// Start the reconcile and relay tasks (no-op when running).
    pub fn start(self: &Arc<Self>) {
        let mut tasks = self.tasks.lock();
        if tasks.is_some() {
            return;
        }
        let mut set = JoinSet::new();
        let me = self.clone();
        set.spawn(async move {
            loop {
                me.reconcile().await;
                let retry = {
                    let st = me.state.lock();
                    [st.ops.next_retry(), st.deep_books.next_deadline()]
                        .into_iter()
                        .flatten()
                        .min()
                };
                match retry {
                    Some(at) => tokio::select! {
                        _ = me.changed.notified() => {}
                        _ = tokio::time::sleep_until(at) => {}
                    },
                    None => me.changed.notified().await,
                }
            }
        });
        let deep = self.deep.iter().enumerate();
        let feeds = std::iter::once((None, self.manager.clone()))
            .chain(deep.map(|(i, s)| (Some(i), s.manager.clone())));
        for (socket, feed) in feeds {
            let me = self.clone();
            let rx = feed.subscribe_packets();
            set.spawn(async move { me.relay(rx, &feed, socket).await });
        }
        *tasks = Some(set);
    }

    /// Stop both tasks and release every manager reference.
    pub async fn stop(&self) {
        let tasks = self.tasks.lock().take();
        if let Some(mut set) = tasks {
            set.abort_all();
            while set.join_next().await.is_some() {}
        }
        let held: Vec<Applied> = {
            let mut st = self.state.lock();
            st.desired.clear();
            st.last_tick.clear();
            st.ops.clear();
            st.deep_books = DeepBooks::default();
            st.applied.drain().map(|(_, s)| s).collect()
        };
        self.release(held).await;
    }

    /// Relay the packets `rx` reads from `from`, the main manager or a
    /// deeper `socket`'s.
    async fn relay(
        &self,
        mut rx: broadcast::Receiver<MarketPacket>,
        from: &WebSocketManager,
        socket: Socket,
    ) {
        // What was read and skipped, in the manager's events as every other
        // reader counts them (`Lagged` says how many packets went by, and
        // one packet can hold hundreds of instruments).
        let (mut read_through, mut fell_behind, mut skipped) = (0u64, false, 0u64);
        loop {
            match rx.recv().await {
                Ok(packet) => {
                    if std::mem::take(&mut fell_behind) {
                        let missed = packet.events_before.saturating_sub(read_through);
                        skipped += missed;
                        from.stats().note_skipped(Reader::FeedClients, missed);
                        tracing::warn!(
                            "Market data relay fell behind the broker feed; skipped {} events ({} total)",
                            missed,
                            skipped
                        );
                    }
                    read_through = read_through.max(packet.events_through());
                    self.relay_packet(&packet, socket);
                }
                Err(RecvError::Lagged(_)) => fell_behind = true,
                Err(RecvError::Closed) => return,
            }
        }
    }

    /// One packet of a manager, the main one or a deeper `socket`'s: a
    /// session's opening forgets what its connection's earlier session said,
    /// the end of a deeper-socket session forgets its books (nothing keeps
    /// them current while it is down), and a broker message's events go out
    /// in order, a full tick and its book right behind it in the packet as
    /// one update (`pairing`).
    fn relay_packet(&self, packet: &Packet, socket: Socket) {
        let _turn = self.relay_turn.lock();
        if !self.note_session(packet.from, socket) {
            return;
        }
        let events = match (&packet.kind, socket) {
            (PacketKind::Events(events), _) => events,
            (PacketKind::Closed, Some(socket)) => {
                return self.note_closed(socket, packet.from);
            }
            (PacketKind::Ended, Some(socket)) => return self.note_ended(socket),
            (PacketKind::Refused(refused), _) => {
                self.state.lock().replay_refused(refused);
                return;
            }
            (PacketKind::Opened | PacketKind::Closed | PacketKind::Ended, _) => return,
        };
        let events: Vec<&FeedEvent> = events.iter().map(|e| e.as_ref()).collect();
        for step in pairing::steps(&events) {
            match step {
                Step::One(ev) => {
                    self.note_deep_book(ev, socket);
                    self.publish(self.convert_from(ev, socket, packet.from));
                }
                Step::Pair(tick, book) => {
                    self.note_deep_book(book, socket);
                    self.convert_from(tick, socket, packet.from);
                    let mut both = self.convert_from(book, socket, packet.from);
                    for u in &mut both {
                        u.exact_mode = false;
                    }
                    self.publish(both);
                }
            }
        }
    }

    /// Whether a packet of session `from` of `socket` is current. A newer
    /// session of its connection forgets what the earlier one said (audit
    /// R107-04: only that connection's state, a deeper socket's apart from
    /// the main feed's); a packet of a session already replaced is dropped.
    fn note_session(&self, from: SessionId, socket: Socket) -> bool {
        let st = &mut *self.state.lock();
        let seen = st.sessions.get(&(socket, from.conn)).copied();
        if seen.is_some_and(|s| from.session < s) {
            return false;
        }
        if seen != Some(from.session) {
            st.sessions.insert((socket, from.conn), from.session);
            snapshot::forget_session(&mut st.last_tick, socket, from);
        }
        true
    }

    fn publish(&self, updates: Vec<MarketUpdate>) {
        for u in updates {
            let _ = self.tx.send(Arc::new(u));
        }
    }

    /// The symbol master's row for the instrument `key` names: its symbol,
    /// less a depth the connected broker reads there.
    fn master_row(&self, key: &InstrumentKey) -> Option<SymToken> {
        let symbol = match self.symbol_depth(key) {
            Some(_) => split_depth(&key.symbol).0,
            None => &key.symbol,
        };
        self.symbols.by_symbol(&key.exchange, symbol)
    }

    /// The instrument's broker token and trading symbol from the symbol
    /// master.
    fn ids(&self, key: &InstrumentKey) -> snapshot::BrokerIds {
        match self.symbols.by_symbol(&key.exchange, &key.symbol) {
            Some(row) => (
                Some(Arc::from(row.token.as_str())),
                Some(Arc::from(row.brsymbol.as_str())),
            ),
            None => (None, None),
        }
    }

    /// `ev` from the main feed's first session (the bridge's tests).
    #[cfg(test)]
    fn convert(&self, ev: &FeedEvent) -> Option<MarketUpdate> {
        self.convert_from(ev, None, SessionId::default())
            .into_iter()
            .next()
    }

    /// `ev`, from a packet of session `from` of `socket`, as an update for
    /// each name its instrument is held under.
    fn convert_from(&self, ev: &FeedEvent, socket: Socket, from: SessionId) -> Vec<MarketUpdate> {
        let deep_levels = self.deep_levels();
        match ev {
            FeedEvent::Tick(t) => {
                let key = InstrumentKey::new(t.symbol.clone(), t.exchange.clone());
                let mut st = self.state.lock();
                if !st.holds(&key) {
                    return Vec::new();
                }
                let mut merged = snapshot::merge(st.last_tick.get(&key), t, from);
                if merged.token().is_none() {
                    merged.set_ids(self.ids(&key));
                }
                // A packet without a trade (OI, circuits) only updates the
                // snapshot; the next priced packet carries what it brought.
                let update = t
                    .knows(QuoteField::Ltp)
                    .then(|| snapshot_update(key.clone(), &merged))
                    .flatten()
                    .map(|u| MarketUpdate {
                        token: merged.token(),
                        broker_symbol: merged.broker_symbol(),
                        ..u
                    });
                st.last_tick.insert(key, merged);
                update.map_or(Vec::new(), |u| st.named(u, None, &deep_levels))
            }
            FeedEvent::Depth(d) => {
                let key = InstrumentKey::new(d.symbol.clone(), d.exchange.clone());
                // A broker with deeper sockets: their books are at their
                // levels, the main feed's at the main levels (those of a
                // holder whose book stepped down, also when a deeper socket
                // did not start this session).
                let levels = match socket {
                    Some(socket) => deep_levels[socket],
                    None => deep_levels[0].map(|_| DEFAULT_DEPTH),
                };
                let mut st = self.state.lock();
                if !st.holds(&key) {
                    return Vec::new();
                }
                // A late book of a deep subscription already let go: kept,
                // the next holder at those levels would be shown it as its
                // own.
                if socket.is_some_and(|s| !st.on_socket(&key, s, &deep_levels)) {
                    return Vec::new();
                }
                let last = st.last_tick.get(&key);
                let lacks = last.map(Snapshot::book_lacks).unwrap_or_default();
                let (token, broker_symbol) = match last.filter(|s| s.token().is_some()) {
                    Some(s) => (s.token(), s.broker_symbol()),
                    None => self.ids(&key),
                };
                let mut update = depth_update(key.clone(), d, last.map(Snapshot::tick), lacks);
                if let Some(book) = update.depth.as_mut() {
                    book.levels = levels;
                }
                if let Some(book) = LastBook::of(&update, from) {
                    snapshot::keep_book(&mut st.last_tick, &key, book, socket);
                }
                if socket.is_some() {
                    update.depth = None;
                }
                update.token = token;
                update.broker_symbol = broker_symbol;
                st.named(update, socket, &deep_levels)
            }
            _ => Vec::new(),
        }
    }
}

impl MarketDataSource for BrokerBridge {
    /// Taken at once when the key is held already; else when the managers
    /// answer the next pass (`apply`).
    fn subscribe(&self, key: &InstrumentKey, mode: Mode, depth: u8) -> SourceOp {
        let k = (key.clone(), mode, depth);
        let taken = {
            let mut st = self.state.lock();
            st.desired.insert(k.clone());
            st.ops.wanted_again(&k);
            if st.applied.contains_key(&k) && !st.ops.releasing(&k) {
                None
            } else {
                Some(st.ops.wait_admission(k))
            }
        };
        let Some(taken) = taken else {
            return answered(Ok(()));
        };
        self.changed.notify_one();
        Box::pin(async move { taken.await.unwrap_or_else(|_| Err(FEED_STOPPED.into())) })
    }

    /// Released at once when the managers hold nothing for the key; else
    /// when the broker answers the next pass. An answer that never comes
    /// because the bridge stopped is a release: it let go of everything.
    fn unsubscribe(&self, key: &InstrumentKey, mode: Mode, depth: u8) -> SourceOp {
        let k = (key.clone(), mode, depth);
        let instrument = instrument_of(key);
        let deep_levels = self.deep_levels();
        let released = {
            let mut st = self.state.lock();
            st.desired.remove(&k);
            // Once nothing names the instrument, its quote goes at once, so
            // a book subscribed again merges only a quote of its own (web
            // openalgo#2376, `forget_quote`). Once nothing holds it on a
            // deeper socket, that socket's book goes: nothing keeps it
            // current, and it must not come back as a later holder's.
            if !st.desired.holds(&instrument) {
                st.last_tick.remove(&instrument);
            } else if mode == Mode::Depth {
                st.forget_unheld_books(&instrument, &deep_levels);
            }
            st.ops.unwanted(&k, FEED_STOPPED);
            if !st.applied.contains_key(&k) && !st.ops.releasing(&k) {
                None
            } else {
                Some(st.ops.wait_release(k))
            }
        };
        let Some(released) = released else {
            return answered(Ok(()));
        };
        self.changed.notify_one();
        Box::pin(async move { released.await.unwrap_or(Ok(())) })
    }

    fn keep(&self, key: &InstrumentKey, mode: Mode, depth: u8) {
        self.state.lock().keep((key.clone(), mode, depth));
    }

    fn updates(&self) -> broadcast::Receiver<Arc<MarketUpdate>> {
        self.tx.subscribe()
    }

    fn resolve(&self, key: &InstrumentKey) -> bool {
        self.master_row(key).is_some()
    }

    fn supported_depths(&self, exchange: &str) -> Vec<u8> {
        let f = self.depths.lock().clone();
        f(exchange)
    }

    fn served_levels(&self, key: &InstrumentKey, depth: u8) -> u8 {
        self.served_levels_of(key, depth)
    }

    fn symbol_depth(&self, key: &InstrumentKey) -> Option<u8> {
        let asked = split_depth(&key.symbol).1?;
        self.symbol_depths.lock().contains(&asked).then_some(asked)
    }

    fn refusal(&self, exchange: &str) -> Option<String> {
        let f = self.refusal.lock().clone();
        f.and_then(|f| f(exchange))
    }

    /// The broker refused the feed (it stays down until the next sign-in,
    /// which closes every authenticated feed client anyway), or this
    /// session's feed has none or did not start.
    fn unavailable(&self) -> Option<String> {
        if let Some(message) = self.manager.status().refusal() {
            return Some(message.to_string());
        }
        self.unavailable.lock().map(String::from)
    }

    fn client_losses(&self) -> Option<Arc<ClientLosses>> {
        Some(self.client_losses.clone())
    }

    fn resume(&self) {
        self.manager.resume();
        for socket in &self.deep {
            socket.manager.resume();
        }
    }
}

#[cfg(test)]
mod first_book_tests;
#[cfg(test)]
mod packet_tests;
#[cfg(test)]
mod tests {
    use super::render::tests::full_tick;
    use super::*;
    use crate::brokers::common::streaming::{NormalizedDepth, NormalizedTick};

    /// NEW-REL-05: what the relay to the apps' feed skipped because it fell
    /// behind is counted against the broker feed it reads (it was a log
    /// line only), in events as the other readers count them, however many
    /// instruments a broker message held (review F4).
    #[tokio::test]
    async fn events_the_relay_skips_are_counted_against_its_feed() {
        let manager = Arc::new(WebSocketManager::with_config(
            crate::websocket::FeedConfig {
                event_capacity: 2,
                ..Default::default()
            },
        ));
        let bridge = BrokerBridge::new(manager.clone(), SymbolResolver::new());
        let rx = manager.subscribe_packets();
        let tick = Arc::new(FeedEvent::Tick(full_tick("SBIN", "NSE")));
        for _ in 0..5 {
            manager.emit_packet(vec![tick.clone(); 184]);
        }
        let relay = {
            let manager = manager.clone();
            tokio::spawn(async move { bridge.relay(rx, &manager, None).await })
        };
        let skipped = || {
            let s = manager.stats().since_connect();
            let feed_clients = s.skipped.iter().find(|(r, _)| *r == Reader::FeedClients);
            feed_clients.map_or(0, |(_, n)| *n)
        };
        tokio::time::timeout(std::time::Duration::from_secs(5), async {
            while skipped() == 0 {
                tokio::task::yield_now().await;
            }
        })
        .await
        .expect("the relay counts what it skipped");
        relay.abort();
        assert_eq!(skipped(), 3 * 184);
    }

    /// A tick is relayed while any reference names its instrument, in any
    /// mode or depth, and not once the last one goes or the bridge stops.
    #[tokio::test]
    async fn ticks_are_relayed_while_any_reference_holds_the_instrument() {
        let bridge = BrokerBridge::new(Arc::new(WebSocketManager::new()), SymbolResolver::new());
        let sbin = InstrumentKey::new("SBIN", "NSE");
        let tcs = InstrumentKey::new("TCS", "NSE");
        let relayed = |b: &BrokerBridge, symbol: &str| {
            b.convert(&FeedEvent::Tick(full_tick(symbol, "NSE")))
                .is_some()
        };
        assert!(!relayed(&bridge, "SBIN"));
        drop(bridge.subscribe(&sbin, Mode::Ltp, 5));
        drop(bridge.subscribe(&sbin, Mode::Depth, 20));
        drop(bridge.subscribe(&tcs, Mode::Quote, 5));
        drop(bridge.subscribe(&tcs, Mode::Quote, 5));
        assert!(relayed(&bridge, "SBIN") && relayed(&bridge, "TCS"));
        drop(bridge.unsubscribe(&sbin, Mode::Depth, 20));
        assert!(relayed(&bridge, "SBIN"), "the LTP reference still holds it");
        drop(bridge.unsubscribe(&sbin, Mode::Ltp, 5));
        assert!(!relayed(&bridge, "SBIN"));
        // A reference added twice is one reference.
        drop(bridge.unsubscribe(&tcs, Mode::Quote, 5));
        assert!(!relayed(&bridge, "TCS"));
        drop(bridge.subscribe(&tcs, Mode::Ltp, 5));
        bridge.stop().await;
        assert!(!relayed(&bridge, "TCS"));
    }

    /// A main-feed book names the main levels for a broker with a deeper
    /// socket, also when that socket did not start this session (Dhan:
    /// `depth_level` 5, web dhan_adapter.py:930; bk-a's
    /// dhan/depth_20_feed_not_made), and no levels for one without.
    #[test]
    fn a_main_book_names_the_main_levels_when_the_deep_socket_is_down() {
        let bridge = BrokerBridge::new(Arc::new(WebSocketManager::new()), SymbolResolver::new());
        let key = InstrumentKey::new("RELIANCE", "NSE");
        drop(bridge.subscribe(&key, Mode::Depth, 20));
        let book = FeedEvent::Depth(NormalizedDepth {
            symbol: "RELIANCE".into(),
            exchange: "NSE".into(),
            buy: vec![Default::default(); 5],
            sell: vec![Default::default(); 5],
            ..Default::default()
        });
        let levels = |b: &BrokerBridge| {
            b.convert(&book)
                .and_then(|u| u.depth)
                .and_then(|d| d.levels)
        };
        assert_eq!(levels(&bridge), None, "no deeper socket");
        bridge.set_deep_feed(
            0,
            DeepFeed {
                started: false,
                ..DeepFeed::streams(20)
            },
        );
        assert_eq!(
            levels(&bridge),
            Some(DEFAULT_DEPTH),
            "the deeper socket is down"
        );
    }

    /// WS-01: a session's "cannot stream" lasts until the session ends
    /// (`reset`), and a refused broker feed reads from the manager.
    #[test]
    fn unavailable_until_the_session_is_reset() {
        let bridge = BrokerBridge::new(Arc::new(WebSocketManager::new()), SymbolResolver::new());
        assert_eq!(bridge.unavailable(), None);
        bridge.set_unavailable(NO_LIVE_FEED);
        assert_eq!(bridge.unavailable().as_deref(), Some(NO_LIVE_FEED));
        bridge.reset();
        assert_eq!(bridge.unavailable(), None);
    }

    /// A deep book from its own socket (Dhan's 20 levels here; Fyers' TBT
    /// alike, web test/test_fyers_quote_feed.py::test_tbt_depth_before_any_quote_has_no_invented_fields)
    /// that comes before the instrument's first quote tick carries its book,
    /// its totals, `ltp` and `timestamp`, and leaves every quote field out
    /// (web docs/api/websocket-streaming/depth.md at a1b9e3250); it sent
    /// them as 0. Once the tick has come, the next book carries its quote.
    #[test]
    fn a_depth_before_the_first_tick_carries_no_quote_fields() {
        let bridge = BrokerBridge::new(Arc::new(WebSocketManager::new()), SymbolResolver::new());
        let key = InstrumentKey::new("RELIANCE", "NSE");
        drop(bridge.subscribe(&key, Mode::Depth, 20));
        let level = crate::brokers::types::DepthLevel {
            price: 1167.5,
            quantity: 10,
            orders: 2,
        };
        let book = FeedEvent::Depth(NormalizedDepth {
            symbol: "RELIANCE".into(),
            exchange: "NSE".into(),
            ltp: 0.0,
            buy: vec![level; 20],
            sell: vec![level; 20],
            total_buy_quantity: 7,
            total_sell_quantity: 8,
            timestamp_ms: 1_791_000_000_200,
            ..Default::default()
        });
        let data = |b: &BrokerBridge| {
            let u = b.convert(&book).expect("held");
            let frame = crate::feed::protocol::market_data(&u, Mode::Depth, 20, "dhan");
            serde_json::from_str::<serde_json::Value>(&frame).unwrap()["data"].clone()
        };
        let early = data(&bridge);
        let quote_keys = [
            "open",
            "high",
            "low",
            "close",
            "volume",
            "average_price",
            "last_quantity",
            "oi",
            "ltt",
        ];
        for k in quote_keys {
            assert!(early.get(k).is_none(), "{}: {}", k, early);
        }
        assert_eq!(
            (early["ltp"].as_f64(), early["timestamp"].as_i64()),
            (Some(0.0), Some(1_791_000_000_200))
        );
        assert_eq!(
            (
                early["total_buy_quantity"].as_i64(),
                early["total_sell_quantity"].as_i64()
            ),
            (Some(7), Some(8))
        );
        assert_eq!(early["depth"]["buy"].as_array().map(Vec::len), Some(20));

        bridge.convert(&FeedEvent::Tick(full_tick("RELIANCE", "NSE")));
        let later = data(&bridge);
        for k in quote_keys {
            assert!(later.get(k).is_some(), "{}: {}", k, later);
        }
        assert_eq!(
            (later["ltp"].as_f64(), later["open"].as_f64()),
            (Some(1167.7), Some(1180.1))
        );
    }

    /// Web test/test_fyers_quote_feed.py::test_tbt_resubscription_does_not_merge_the_old_quote
    /// and test_tbt_release_keeps_the_quote_a_5_level_depth_still_reads:
    /// the instrument's quote goes as soon as nothing names it, so a book
    /// subscribed again merges no old quote; while another reference holds
    /// the instrument, its quote stays.
    #[test]
    fn a_book_subscribed_again_merges_no_old_quote() {
        let bridge = BrokerBridge::new(Arc::new(WebSocketManager::new()), SymbolResolver::new());
        let key = InstrumentKey::new("SBIN", "NSE");
        let book = FeedEvent::Depth(NormalizedDepth {
            symbol: "SBIN".into(),
            exchange: "NSE".into(),
            buy: vec![Default::default(); 50],
            sell: vec![Default::default(); 50],
            ..Default::default()
        });
        let quoted = |b: &BrokerBridge| {
            b.convert(&book)
                .and_then(|u| u.quote)
                .is_some_and(|q| q.open.is_some())
        };

        drop(bridge.subscribe(&key, Mode::Depth, 50));
        bridge.convert(&FeedEvent::Tick(full_tick("SBIN", "NSE")));
        assert!(quoted(&bridge));
        drop(bridge.unsubscribe(&key, Mode::Depth, 50));
        drop(bridge.subscribe(&key, Mode::Depth, 50));
        assert!(!quoted(&bridge), "the old quote is not merged");

        drop(bridge.subscribe(&key, Mode::Depth, 5));
        bridge.convert(&FeedEvent::Tick(full_tick("SBIN", "NSE")));
        drop(bridge.unsubscribe(&key, Mode::Depth, 50));
        assert!(quoted(&bridge), "the 5-level book still reads the quote");
    }

    /// Audit regression matrix, "Reconnect with first packet partial": once
    /// the broker feed has connected again, a book is framed with no quote
    /// until the new connection's first tick, and a partial first tick does
    /// not bring the old connection's quote back.
    #[test]
    fn a_new_broker_connection_starts_every_quote_afresh() {
        let manager = Arc::new(WebSocketManager::new());
        let bridge = BrokerBridge::new(manager.clone(), SymbolResolver::new());
        let key = InstrumentKey::new("SBIN", "NSE");
        drop(bridge.subscribe(&key, Mode::Depth, 5));
        bridge.convert(&FeedEvent::Tick(full_tick("SBIN", "NSE")));
        let book = FeedEvent::Depth(NormalizedDepth {
            symbol: "SBIN".into(),
            exchange: "NSE".into(),
            buy: vec![Default::default(); 5],
            sell: vec![Default::default(); 5],
            ..Default::default()
        });
        let open = |b: &BrokerBridge| b.convert(&book).and_then(|u| u.quote).and_then(|q| q.open);
        assert_eq!(open(&bridge), Some(1180.1));
        let next = SessionId {
            conn: 0,
            session: 1,
        };
        assert!(bridge.note_session(next, None));
        assert_eq!(open(&bridge), None, "the old connection's quote");
        let mut partial = full_tick("SBIN", "NSE");
        partial.mark_absent(QuoteField::Open);
        let u = bridge.convert(&FeedEvent::Tick(partial)).expect("a price");
        assert_eq!(u.quote.and_then(|q| q.open), None);
    }

    /// C03: a packet without a trade is not published (no LTP of 0 reaches a
    /// client) and what it carried reaches the instrument's next frame.
    #[test]
    fn a_packet_without_a_trade_waits_for_the_price() {
        let bridge = BrokerBridge::new(Arc::new(WebSocketManager::new()), SymbolResolver::new());
        let key = InstrumentKey::new("NIFTY28NOV26FUT", "NFO");
        drop(bridge.subscribe(&key, Mode::Quote, 5));
        let mut oi = NormalizedTick {
            symbol: key.symbol.clone(),
            exchange: key.exchange.clone(),
            mode: 1,
            oi: 777,
            ..Default::default()
        };
        oi.mark_absent(QuoteField::Ltp);
        oi.mark_carried(QuoteField::OpenInterest);
        assert!(bridge.convert(&FeedEvent::Tick(oi.clone())).is_none());
        let mut quote = full_tick("NIFTY28NOV26FUT", "NFO");
        quote.mode = 2;
        let u = bridge
            .convert(&FeedEvent::Tick(quote.clone()))
            .expect("a price");
        assert_eq!(u.quote.and_then(|q| q.oi), Some(777));
        oi.oi = 778;
        assert!(
            bridge.convert(&FeedEvent::Tick(oi)).is_none(),
            "an OI packet after a price is not published either"
        );
        let u = bridge.convert(&FeedEvent::Tick(quote)).expect("a price");
        assert_eq!(u.quote.and_then(|q| q.oi), Some(778));
    }
}
