//! The scalping risk monitor (web `services/scalping_risk_monitor_service.py`):
//! server-side, event-driven stop loss, target and trailing stop for the legs
//! the terminal manages.
//!
//! * Prices arrive as live ticks; each tick drives one evaluation. What is
//!   watched follows the saved stops (`request_sync`); every two seconds the
//!   watcher looks whether the feed still carries it (`watch`).
//! * The rules are not here: every tick is judged by `crate::risk`
//!   (`evaluate_position`). This module translates a leg to the core's input
//!   and its decision back; it does not decide.
//! * **One sender per position, claimed under the same lock that checks.** A
//!   breach is claimed (the in-flight marker and the retry clock) in the same
//!   hold that found it, so concurrent ticks produce exactly one exit. The
//!   trader's Close holds the same claim, so a stop and a Close, or two
//!   Closes, never send beside each other. A refused exit releases the claim
//!   and leaves the leg managed; it is retried after a pause that grows from
//!   3 to 15 seconds, and the trader is told once per cause.
//! * **Protection stays until the position is flat** (LOG-05, a deliberate
//!   departure: the web clears on acceptance). An exit is an attempt with
//!   child orders, a Close's and the page's own included, recorded in memory
//!   and on the leg's row, where it outlives the stop. The stop, its
//!   row and its price subscription stay while any child works; the order
//!   reconciler follows the children in the broker's order book, and the leg
//!   is cleared only once every child has ended and the position book shows
//!   it flat. A child that was rejected or cancelled leaves the leg managed,
//!   and a retry sends only what was neither filled nor is still working, so
//!   a partly refused or lagging exit never doubles up.
//! * **A decision is only acted on for the stop it was made on** (LOG-06).
//!   Each installed stop carries its row identity and version; an exit worker
//!   re-checks it before placing and before clearing, and never deletes a
//!   replacement. A running worker keeps its claim until it ends.
//! * **A leg's destination is the mode it was opened in.** A live leg exits
//!   to the broker with `force_live`; a sandbox leg exits to the sandbox. The
//!   analyzer toggle is never re-read for an exit, so switching analyzer mode
//!   on while a live leg is open cannot divert its exit into the sandbox.
//!   (The web skips such an exit and re-reads the toggle; see the module
//!   notes in `mod.rs`.)
//! * **At a quit the stops are the last to rest.** While the other owners of
//!   orders finish theirs (`AppState::shutdown`), every tick is still
//!   judged, and a stop that is reached sends its exit: that protects the
//!   trader and opens nothing. Once they are done (`finish`) no exit begins,
//!   and one on its way sends every order of a split and records each
//!   answer, by the deadline all of them share. One still being sent then is
//!   ended: it is on the stop's row and followed at the next start.
//! * Trailing moves and clears are pushed as `scalping_sl_update` with the
//!   web payload.
//!
//! Hygiene: one owned consumer task (ticks and sync requests) and one
//! watcher plus one owned task per exit in flight (bounded by the managed
//! legs) and per trailed stop being saved or waiting to be (one each per
//! leg), all in one `JoinSet`, aborted by `stop`. `stop` also saves the
//! trailing moves not written yet and releases every price subscription. Every map is keyed by a leg with a
//! stop or with exit orders, or by its contract, and pruned with it; exit
//! orders end with the session at the latest.
//!
//! Here: the monitor, its lifecycle, sync and ticks. `consumer`: the owned
//! task that judges ticks and runs syncs beside them; `watch`: the owned
//! task that keeps the stops' prices coming, or tells the trader; `writes`:
//! a leg's writes to its row, outside the monitor's lock; `leftover`: an entry
//! that meets the stop of a position closed before; `attempt`: what proves a leg flat
//! and the exit attempt; `record`: the attempts read back and kept;
//! `closing`: the claim and the trader's Close; `exits`: a breach's exit and
//! clearing; `sending`: an exit's orders; `placing`: the page's own orders;
//! `predefined`: the stop an order of the page brings; `reads`: the last read
//! of each position book; `reconcile`: following the orders in the order
//! book, and `blind` while it cannot be read; `retries`: the pauses between
//! tries; `telling`: what the trader hears; `rest`: how a position stands
//! beside its orders, and what they were told of it; `idle`: why nothing is sent
//! for it whatever its orders leave; `guard`: what is set on it, a stop, a target
//! or both, in words; `unfinished`: what the row of a stop says.

use super::store::{SlState, Store, MODE_LIVE};
use crate::brokers::common::symbols::SymbolResolver;
use crate::clock::Clock;
use crate::events::subscribers::socketio::UiEmitter;
use crate::risk::{evaluate_position, PositionRisk, Side, TrailMode};
use crate::services::batch_order_service::{split_chunks, MAX_SPLIT_ORDERS};
use crate::services::freeze_qty_service::FreezeLimits;
use crate::services::lifecycle::drain;
use crate::services::order_reconciler::AbsenceTracker;
use crate::strategy::book::SCALPING_EXIT;
use crate::strategy::dispatch::{BookOrder, OrderGateway, RunMode};
use crate::strategy::tick_feed::{Key, PriceSource};
use chrono::{DateTime, Utc};
use parking_lot::Mutex;
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::Arc;
use tokio::sync::Notify;
use tokio::task::JoinSet;
use tokio_util::sync::CancellationToken;
use tokio_util::task::TaskTracker;

mod attempt;
mod blind;
mod closing;
mod consumer;
mod exits;
mod guard;
mod held_orders;
mod idle;
mod leftover;
mod one_product;
mod placing;
mod predefined;
mod reads;
mod reconcile;
mod record;
mod rest;
mod retries;
mod sending;
#[cfg(test)]
mod sequence_tests;
mod shares;
mod telling;
mod unfinished;
mod watch;
mod writes;

pub use attempt::*;
pub(crate) use closing::not_in_the_book;
pub use closing::{Ask, NotClosed, Positions, CLOSE_UNDER_WAY};
pub use consumer::STOPS_UNREAD;
pub use placing::{Answer, NewOrder, NotSent, Placing};
pub use predefined::{Distance, Levels};
pub use reads::Reading;
pub use reconcile::ScalpingOrders;
pub use sending::{Halt, Part, Sent};
pub use shares::{ReadOrder, ToBook, ToBookSink};
pub use watch::{WatchNotice, WatchSink};

use record::LegExit;

/// Least time between two writes of one trailed stop. A move inside it is
/// written once it is over, and at once when the monitor stops.
pub const PERSIST_THROTTLE_MS: i64 = 1500;
/// Debounce on browser pushes of a trailing move.
pub const EMIT_THROTTLE_MS: i64 = 1000;
/// The longest `RiskMonitor::wait_idle` waits.
const IDLE_WAIT: std::time::Duration = std::time::Duration::from_secs(30);
/// The pause before an exit is tried again; it grows while the orders are
/// refused (`retries`).
pub const EXIT_RETRY_COOLDOWN_MS: i64 = 3000;
/// How long a leg whose exit orders have all filled waits for the position
/// book to show it before the book is taken as it stands.
pub const BOOK_LAG_GRACE_MS: i64 = 30_000;
/// Strategy tag on every scalping order, but one that closes all of a
/// position (`SCALPING_EXIT`).
pub const SCALPING_STRATEGY: &str = "Scalping";
/// Most lots one manual order may carry (and the exit chunk when the
/// exchange freeze is unknown).
pub const MAX_LOTS: i64 = 20;

/// The Socket.IO event the terminal listens to.
pub const SL_UPDATE_EVENT: &str = "scalping_sl_update";

/// Derivative venues: lot rules and freeze-safe chunking apply.
pub const LEG_EXCHANGES: &[&str] = &["NFO", "BFO", "MCX", "CDS"];

pub fn slkey(mode: &str, symbol: &str, exchange: &str, product: &str) -> String {
    format!("{}:{}:{}:{}", mode, exchange, symbol, product)
}

fn run_mode(mode: &str) -> RunMode {
    if mode == MODE_LIVE {
        RunMode::Live
    } else {
        RunMode::Sandbox
    }
}

/// The risk core's input for one leg.
pub fn leg_risk(key: &str, s: &SlState) -> PositionRisk {
    PositionRisk {
        identifier: key.to_string(),
        side: if s.side.eq_ignore_ascii_case("SELL") {
            Side::Sell
        } else {
            Side::Buy
        },
        entry_price: s.entry_price,
        quantity: s.quantity.unsigned_abs() as f64,
        stop_price: s.current_sl,
        initial_stop_price: s.initial_sl,
        target_price: s.target,
        trailing_enabled: s.trailing_enabled,
        trail_step: s.trailing_step.unwrap_or(0.0),
        // The web's MIN_TRAIL_PROFIT: no trail until one point in profit.
        trail_trigger: crate::risk::DEFAULT_TRAIL_TRIGGER,
        trail_mode: TrailMode::Continuous,
        highest_price: s.highest_price,
        lowest_price: s.lowest_price,
    }
}

/// The size of each exit order for `quantity`: whole lots, never above the
/// exchange freeze (`MAX_LOTS` lots when it is unknown). `Ok(None)` means no
/// chunking (cash venues). `Err` is a trader-facing refusal.
pub fn exit_chunk(
    symbols: &SymbolResolver,
    freeze: &FreezeLimits,
    symbol: &str,
    exchange: &str,
    quantity: i64,
) -> Result<Option<i64>, String> {
    if !LEG_EXCHANGES.contains(&exchange) {
        return Ok(None);
    }
    let lot = symbols
        .by_symbol(exchange, symbol)
        .map(|r| i64::from(r.lot_size))
        .filter(|l| *l > 0)
        .ok_or_else(|| format!("Unknown symbol: {}", symbol))?;
    if quantity % lot != 0 {
        return Err(format!("quantity must be a whole number of lots ({})", lot));
    }
    // A known limit is never exceeded by more than the exchange forces:
    // one lot when the limit is below a lot (a trader's entry can be).
    // `MAX_LOTS` lots only when no limit is known (web `split_chunk`).
    let raw = freeze.for_option(symbol, exchange);
    Ok(Some(if raw > 0 {
        ((raw / lot) * lot).max(lot)
    } else {
        MAX_LOTS * lot
    }))
}

/// Split `quantity` into orders of at most `chunk` (the last one smaller),
/// counted before any is built. The quantity comes from the broker's
/// position book, so a wrong one there is refused (`Err`, trader-facing)
/// rather than sent as more than `MAX_SPLIT_ORDERS` exit orders or
/// allocated first ("Count before allocating", PROD-TR-03).
pub fn chunks(quantity: i64, chunk: Option<i64>) -> Result<Vec<i64>, String> {
    match chunk {
        Some(c) if c > 0 && quantity > c => split_chunks(quantity, c).ok_or_else(|| {
            format!(
                "Closing {} would take more than {} orders of {}, so no exit was sent",
                quantity, MAX_SPLIT_ORDERS, c
            )
        }),
        _ => Ok(vec![quantity]),
    }
}

/// When the current trading session began: the 03:00 IST boundary at or
/// before `now`.
pub fn session_start(now: DateTime<Utc>) -> DateTime<Utc> {
    use chrono::TimeZone;
    let ist = now.with_timezone(&chrono_tz::Asia::Kolkata);
    let boundary = |d: chrono::NaiveDate| {
        chrono_tz::Asia::Kolkata
            .from_local_datetime(&d.and_hms_opt(3, 0, 0).unwrap_or_default())
            .single()
            .map(|t| t.with_timezone(&Utc))
    };
    let today = ist.date_naive();
    match boundary(today) {
        Some(b) if now >= b => b,
        _ => today
            .pred_opt()
            .and_then(boundary)
            .unwrap_or(now - chrono::Duration::days(1)),
    }
}

/// Everything the monitor needs from the app, injectable for tests.
pub struct MonitorDeps {
    pub store: Store,
    pub gateway: Arc<dyn OrderGateway>,
    pub prices: Option<Arc<dyn PriceSource>>,
    pub ui: Arc<dyn UiEmitter>,
    pub clock: Arc<dyn Clock>,
    pub symbols: SymbolResolver,
    /// The freeze limits exits are split by.
    pub freeze: FreezeLimits,
}

/// A stop's identity: its row and the version of its settings. A decision
/// made on one is never acted on for another (LOG-06).
type Gen = (i64, i64);

struct Leg {
    gen: Gen,
    sl: SlState,
    /// The trail its row holds: what `sl` has beyond it is not saved yet.
    saved: writes::Trail,
    /// When this version of the stop was saved.
    since: DateTime<Utc>,
    /// The last price of its contract, and when it came.
    priced: Option<(DateTime<Utc>, f64)>,
}

#[derive(Default)]
struct Inner {
    states: HashMap<String, Leg>,
    /// The contracts the feed took for this monitor.
    subscribed: HashSet<Key>,
    /// What is missing of the contracts the legs need (`watch`).
    watch: watch::Watches,
    /// Whether the last read of the saved stops went well; `None` before it.
    stops_read: Option<bool>,
    /// The legs someone is sending for, a stop's exit worker or a Close.
    /// Only its `closing::Claim` removes the marker: a sync that drops or
    /// replaces the stop never frees it.
    inflight: HashMap<String, closing::Holder>,
    /// When a position was last seen closed, or partly closed, by orders
    /// followed here, kept as long as the page may still show its old row
    /// (`closing::ROW_OLD_MS`). Not a leg under management, so it is left
    /// out of `tracked_entries`.
    last_closed: HashMap<String, DateTime<Utc>>,
    /// Orders sent and not answered yet (`child_key`), each kept by its
    /// `OnItsWay`.
    on_their_way: HashSet<String>,
    /// The exit attempt each leg has in flight, with a stop or without.
    attempts: HashMap<String, LegExit>,
    /// The attempts were read back from the rows since the start.
    loaded: bool,
    /// Each stop's tries since it was hit (`retries`).
    tries: HashMap<String, retries::Tries>,
    last_persist: HashMap<String, DateTime<Utc>>,
    /// Legs whose trail moved since its last write, each with a task that
    /// writes it once the time between two writes is over.
    owed: HashSet<String>,
    last_emit: HashMap<String, DateTime<Utc>>,
    /// Legs whose stored exit orders could not be read: no exit is sent
    /// until the trader reconciles them (fail closed).
    broken: HashSet<String>,
    /// Alerts already raised, per leg and reason (once each).
    alerted: HashSet<String>,
    /// Legs the trader was alerted about and not yet told that it is over.
    troubled: HashSet<String>,
    /// What the trader was told last is left of each position beside its
    /// orders (`rest`).
    words: HashMap<String, rest::Word>,
    /// The zero rows of a leg its stop's own exit orders did not close: a
    /// fresh entry's row can lag the book, so zero is flat only after
    /// BOOK_LAG_GRACE_MS of zero reads (review P1-4).
    zero_since: HashMap<String, exits::ZeroRows>,
    /// Legs cleared and attempts ended so far. A sync installs a read of the
    /// rows only if there was none while it ran (see `install`).
    clears: u64,
    /// Claims taken and given back, and attempts ended, so far: whether a
    /// position book read earlier may be behind what was sent since
    /// (`closing::Positions`).
    moves: u64,
    /// The position books as they were read last (`reads`).
    reads: reads::Reads,
    /// Who is signed in to a broker, once it was asked (`idle`).
    session: Option<idle::Session>,
    /// The order books, by mode, that could not be read last time.
    blind: HashMap<&'static str, blind::Blind>,
    /// Each leg's writer locks (`writes`), kept while anyone holds or
    /// awaits them.
    writers: HashMap<String, Arc<writes::LegWriters>>,
}

impl Inner {
    /// The contracts whose prices are needed: those with a level that a price
    /// can reach, or a trailing stop, which a price can still set.
    fn wanted(&self) -> HashSet<Key> {
        let needs = |l: &&Leg| guard::Guard::of(&l.sl).is_some() || l.sl.trailing_enabled;
        self.states
            .values()
            .filter(needs)
            .map(|l| (l.sl.symbol.clone(), l.sl.exchange.clone()))
            .collect()
    }

    fn prune(&mut self, now: DateTime<Utc>) {
        self.forget_closed(now);
        let keys: HashSet<String> = self.states.keys().cloned().collect();
        self.tries.retain(|k, _| keys.contains(k));
        self.last_persist.retain(|k, _| keys.contains(k));
        self.owed.retain(|k| keys.contains(k));
        let wanted = self.wanted();
        self.watch.prune(&wanted);
        self.last_emit.retain(|k, _| keys.contains(k));
        self.broken.retain(|k| keys.contains(k));
        // Exit orders outlive their stop.
        let sent = &self.attempts;
        self.zero_since
            .retain(|k, _| keys.contains(k) || sent.contains_key(k));
        self.words.retain(|k, _| sent.contains_key(k));
        self.writers
            .retain(|k, w| keys.contains(k) || sent.contains_key(k) || Arc::strong_count(w) > 1);
        // A Close being sent still has to say what became of it.
        let sending = &self.inflight;
        let kept = |k: &str| keys.contains(k) || sent.contains_key(k) || sending.contains_key(k);
        self.alerted
            .retain(|k| kept(k.split('|').next().unwrap_or_default()));
        self.troubled.retain(|k| kept(k));
    }
}

/// Where the monitor's trader notices go (the event bus in the app).
pub type MonitorAlert = Arc<dyn Fn(crate::events::StopNotice) + Send + Sync>;

/// How many reads of the stops one sync makes while legs keep being
/// cleared under it, before it leaves the rest to the next sync.
const SYNC_READS: usize = 4;

/// The saved stops as one read found them, and the clear count it began
/// at.
struct StopsRead {
    rows: Vec<SlState>,
    clears: u64,
}

pub struct RiskMonitor {
    store: Store,
    gateway: Arc<dyn OrderGateway>,
    prices: Option<Arc<dyn PriceSource>>,
    ui: Arc<dyn UiEmitter>,
    clock: Arc<dyn Clock>,
    symbols: SymbolResolver,
    freeze: FreezeLimits,
    inner: Mutex<Inner>,
    /// When OpenAlgo was opened: what happened before is not in `inner`.
    opened: DateTime<Utc>,
    sync_wanted: Notify,
    /// The watcher is to look now.
    watch_wanted: Notify,
    tasks: Mutex<JoinSet<()>>,
    running: Mutex<Option<CancellationToken>>,
    /// The exits begun, each from its claim until its orders are sent and
    /// recorded. A quit closes it, and no exit begins after that.
    exiting: TaskTracker,
    /// OpenAlgo is closing: a trailed stop waiting to be saved is saved now.
    closing: CancellationToken,
    /// Serialises syncs, so an older read is never installed over a newer.
    sync_lock: tokio::sync::Mutex<()>,
    /// Reads that missed an unconfirmed exit order (pruned every pass).
    absence: AbsenceTracker,
    alert: std::sync::OnceLock<MonitorAlert>,
    pass_request: std::sync::OnceLock<record::PassRequest>,
    watch_sink: std::sync::OnceLock<WatchSink>,
    book_sink: std::sync::OnceLock<ToBookSink>,
    /// Reads of the saved stops done, counted on the thread that read.
    stop_reads: Arc<AtomicU64>,
    /// Trailed stops being saved (`writes::TrailSave`).
    trail_saves: AtomicUsize,
    /// An exit or the save of a trailed stop has ended (`wait_idle`).
    ended: Notify,
}

fn elapsed_ms(now: DateTime<Utc>, then: Option<&DateTime<Utc>>) -> i64 {
    then.map(|t| (now - *t).num_milliseconds())
        .unwrap_or(i64::MAX)
}

/// Why a book could not be read, from the reply that said so.
fn read_error(reply: &Value) -> String {
    let why = reply.get("message").and_then(Value::as_str);
    why.unwrap_or("The position book could not be read")
        .to_string()
}

/// Fold one book row into a child order.
fn fold_child(child: &mut ExitChild, b: &BookOrder) {
    let status = b.status.trim().to_ascii_lowercase().replace('_', " ");
    let filled = b.filled_quantity.max(0).min(child.qty);
    child.filled = child.filled.max(filled);
    match status.as_str() {
        "complete" | "completed" | "filled" | "executed" | "traded" => {
            child.state = ChildState::Filled;
            if child.filled == 0 {
                child.filled = child.qty;
            }
        }
        "rejected" | "cancelled" | "canceled" => child.state = ChildState::Dead,
        _ => child.state = ChildState::Working,
    }
    child.change_refused = b.change_refused && child.state == ChildState::Working;
}

impl RiskMonitor {
    pub fn new(deps: MonitorDeps) -> Arc<Self> {
        Arc::new(Self {
            opened: deps.clock.now(),
            store: deps.store,
            gateway: deps.gateway,
            prices: deps.prices,
            ui: deps.ui,
            clock: deps.clock,
            symbols: deps.symbols,
            freeze: deps.freeze,
            inner: Mutex::new(Inner::default()),
            sync_wanted: Notify::new(),
            watch_wanted: Notify::new(),
            tasks: Mutex::new(JoinSet::new()),
            running: Mutex::new(None),
            exiting: TaskTracker::new(),
            closing: CancellationToken::new(),
            sync_lock: tokio::sync::Mutex::new(()),
            absence: AbsenceTracker::new(),
            alert: std::sync::OnceLock::new(),
            pass_request: std::sync::OnceLock::new(),
            watch_sink: std::sync::OnceLock::new(),
            book_sink: std::sync::OnceLock::new(),
            stop_reads: Arc::new(AtomicU64::new(0)),
            trail_saves: AtomicUsize::new(0),
            ended: Notify::new(),
        })
    }

    // ------------------------------------------------------------ lifecycle

    /// Start the owned consumer and the watcher (idempotent) and reconcile
    /// with the stored stops. The watcher also takes again what the stops'
    /// prices held from a broker session that ended: a new session for the
    /// same broker does not end this one's run. Not once OpenAlgo is
    /// closing.
    pub fn start(self: &Arc<Self>) {
        {
            let mut running = self.running.lock();
            if self.exiting.is_closed() {
                return;
            }
            if running.is_some() {
                drop(running);
                self.sync_wanted.notify_one();
                return;
            }
            let token = CancellationToken::new();
            *running = Some(token.clone());
            let ticks = self.prices.as_ref().map(|p| p.ticks());
            self.spawn(consumer::consume(
                Arc::downgrade(self),
                self.prices.clone(),
                ticks,
                token.clone(),
            ));
            if let Some(prices) = &self.prices {
                self.spawn(watch::watch(Arc::downgrade(self), prices.clone(), token));
            }
        }
        self.sync_wanted.notify_one();
    }

    /// A quit, once every other owner of orders has finished: no exit
    /// begins from here on, and the ones on their way, and the trailed
    /// stops not saved yet, have until `deadline`.
    pub async fn finish(&self, deadline: tokio::time::Instant) {
        {
            // Under the lock an exit is claimed in: none is claimed later.
            let _claims = self.inner.lock();
            self.exiting.close();
        }
        if let Some(t) = self.running.lock().take() {
            t.cancel();
        }
        self.closing.cancel();
        let sent = tokio::time::timeout_at(deadline, self.exiting.wait()).await;
        if sent.is_err() {
            tracing::error!(
                "OpenAlgo closed while the exit of a scalping stop was still being sent. Check its position with your broker."
            );
        }
        let mut tasks = std::mem::take(&mut *self.tasks.lock());
        drain::finish_tasks(&mut tasks, deadline).await;
    }

    /// Stop every owned task, save the trailing moves not written yet,
    /// release every price subscription and forget the in-memory legs (the
    /// stored rows, exit attempts included, stay; the next start reloads
    /// them). A Close or an order of the page still being sent is a
    /// request's, not a task here: it keeps its attempt. Idempotent.
    pub async fn stop(&self) {
        if let Some(t) = self.running.lock().take() {
            t.cancel();
        }
        let mut tasks = std::mem::take(&mut *self.tasks.lock());
        tasks.abort_all();
        while tasks.join_next().await.is_some() {}
        self.save_trails().await;
        let held: Vec<Key> = {
            let mut inner = self.inner.lock();
            inner.states.clear();
            inner.reads.forget(None);
            inner.blind.clear();
            let Inner {
                attempts,
                inflight,
                on_their_way,
                ..
            } = &mut *inner;
            let answered = |key: &str, a: &ExitAttempt| {
                let mut orders = 0..a.children.len();
                !orders.any(|i| on_their_way.contains(&child_key(key, &a.id, i)))
            };
            attempts.retain(|k, e| inflight.contains_key(k) || !answered(k, &e.attempt));
            inner.loaded = false;
            inner.prune(self.clock.now());
            inner.stops_read = None;
            let asked = inner.watch.end();
            inner.subscribed.drain().chain(asked).collect()
        };
        self.forget_absent_of_others();
        if let (Some(src), false) = (&self.prices, held.is_empty()) {
            src.unsubscribe(&held).await;
        }
    }

    pub fn is_running(&self) -> bool {
        self.running.lock().is_some()
    }

    /// Ask the consumer to reconcile (an SL was saved or deleted). Never
    /// blocks; a no-op while stopped (the next start reconciles).
    pub fn request_sync(&self) {
        if self.is_running() {
            self.sync_wanted.notify_one();
        }
    }

    fn spawn<F>(&self, fut: F)
    where
        F: std::future::Future<Output = ()> + Send + 'static,
    {
        let mut tasks = self.tasks.lock();
        while tasks.try_join_next().is_some() {}
        tasks.spawn(fut);
    }

    // ------------------------------------------------------------ hygiene views

    /// Owned tasks alive (consumer plus exits in flight).
    pub fn task_count(&self) -> usize {
        let mut t = self.tasks.lock();
        while t.try_join_next().is_some() {}
        t.len()
    }

    /// Instruments this monitor holds a price subscription for.
    pub fn subscribed(&self) -> Vec<Key> {
        let mut v: Vec<Key> = self.inner.lock().subscribed.iter().cloned().collect();
        v.sort();
        v
    }

    /// Legs under management.
    pub fn leg_count(&self) -> usize {
        self.inner.lock().states.len()
    }

    /// One managed leg, as held in memory.
    pub fn leg(&self, mode: &str, symbol: &str, exchange: &str, product: &str) -> Option<SlState> {
        self.inner
            .lock()
            .states
            .get(&slkey(mode, symbol, exchange, product))
            .map(|l| l.sl.clone())
    }

    /// One leg's exit attempt in flight.
    pub fn exit_attempt(
        &self,
        mode: &str,
        symbol: &str,
        exchange: &str,
        product: &str,
    ) -> Option<ExitAttempt> {
        self.inner
            .lock()
            .attempts
            .get(&slkey(mode, symbol, exchange, product))
            .map(|e| e.attempt.clone())
    }

    /// Exit orders missing from a book are the trader's to decide only while
    /// their leg is held here.
    fn forget_absent_of_others(&self) {
        let sent: HashSet<String> = self.inner.lock().attempts.keys().cloned().collect();
        self.absence
            .retain_by(|k| sent.contains(k.split('#').next().unwrap_or_default()));
    }

    /// Entries across every per-leg map (bounded by the managed legs).
    pub fn tracked_entries(&self) -> usize {
        let i = self.inner.lock();
        i.states.len()
            + i.inflight.len()
            + i.on_their_way.len()
            + i.attempts.len()
            + i.tries.len()
            + i.last_persist.len()
            + i.last_emit.len()
            + i.owed.len()
            + i.writers.len()
            + i.words.len()
            + i.watch.len()
            + self.absence.len()
    }

    /// Reads of the saved stops done so far (tests: one that ran while a
    /// leg was cleared).
    pub fn stop_reads(&self) -> u64 {
        self.stop_reads.load(Ordering::SeqCst)
    }

    /// Wait until no exit is in flight and no trailed stop is being saved
    /// (tests). One waiting for its turn to be saved is not waited for. By
    /// what ends, not by looking again and again: a timer of 2 ms takes 13 to
    /// 16 on Windows, and the generated sequences wait here after each price.
    pub async fn wait_idle(&self) {
        let is_idle = || {
            self.inner.lock().inflight.is_empty() && self.trail_saves.load(Ordering::SeqCst) == 0
        };
        let idle = async {
            loop {
                let ended = self.ended.notified();
                if is_idle() {
                    return;
                }
                ended.await;
            }
        };
        let _ = tokio::time::timeout(IDLE_WAIT, idle).await;
    }

    // ------------------------------------------------------------ sync

    /// Reconcile the managed legs with the stored stops, and wait for one
    /// round of asking for their prices. Answers whether the stops could be
    /// read. A running monitor does the two apart (`consumer`, `watch`).
    pub async fn sync(&self) -> bool {
        let read = self.reread().await;
        if read {
            self.watch_once().await;
        }
        read
    }

    /// Reconcile the managed legs with the stored stops (every mode: a live
    /// leg stays protected while analyzer mode is on, and the other way
    /// round). Answers whether the stops could be read; when not, the legs
    /// held stay as they are and the consumer tries again (`consumer`).
    /// Their prices are the watcher's to ask for: a broker slow to answer
    /// holds up no stop saved, moved or removed.
    ///
    /// The stops are read on the blocking pool and outside the monitor's
    /// lock (PROD-REL-02): a busy pool or a slow disk holds neither the
    /// async worker that judges the ticks nor the legs a tick judges. A
    /// read that a clear overtook is read again, never installed. Exit
    /// orders of an earlier session that the install ended are saved after
    /// it, outside the lock.
    async fn reread(&self) -> bool {
        let _serial = self.sync_lock.lock().await;
        let mut installed = None;
        for _ in 0..SYNC_READS {
            let Some(read) = self.read_stops().await else {
                return false;
            };
            installed = self.install(read);
            if installed.is_some() {
                break;
            }
        }
        let Some(restored) = installed else {
            tracing::warn!("Scalping stops kept being cleared while they were read; reading them again shortly");
            self.request_sync();
            return true;
        };
        self.after_restore(restored).await;
        self.forget_absent_of_others();
        self.tell_held_back();
        true
    }

    /// The saved stops and the legs with exit orders, read on the blocking
    /// pool, less those on expired contracts and the stops on a product that
    /// the broker does not have (`one_product`), which are removed; `None`
    /// when they could not be read (the legs held stay as they are). Who is
    /// signed in is asked there too: until the account is known that reads
    /// the database, and this runs in the loop that judges the prices.
    async fn read_stops(&self) -> Option<StopsRead> {
        let clears = self.inner.lock().clears;
        let (store, reads) = (self.store.clone(), self.stop_reads.clone());
        let (now, gateway) = (self.clock.now(), self.gateway.clone());
        let read = tokio::task::spawn_blocking(move || {
            let nrml_only = one_product::NrmlOnly::now(gateway.as_ref());
            let ended = nrml_only.map(|on| on.end_dead_stops(&store, now));
            let rows = store.legs_less_expired(now);
            reads.fetch_add(1, Ordering::SeqCst);
            (rows, ended.unwrap_or_default())
        })
        .await
        .map_err(|e| e.to_string());
        let read = read.and_then(|(rows, ended)| {
            ended.into_iter().for_each(|told| self.tell(told));
            rows.map_err(|e| e.to_string())
        });
        self.inner.lock().stops_read = Some(read.is_ok());
        match read {
            Ok(rows) => Some(StopsRead { rows, clears }),
            Err(e) => {
                tracing::error!("Scalping stops could not be loaded: {}", e);
                None
            }
        }
    }

    /// Install a read of the stops as the managed legs, in one hold of the
    /// lock. `None` when a leg was cleared since the read began: an exit
    /// deletes its stop's row and then forgets the leg here, so a row read
    /// before that delete would bring a closed leg back. A leg held at the
    /// same row and version keeps the trail this monitor moved: its row
    /// gets a move only every PERSIST_THROTTLE_MS, and a read may begin
    /// before the last one was written.
    fn install(&self, read: StopsRead) -> Option<record::Restored> {
        let mut inner = self.inner.lock();
        if inner.clears != read.clears {
            return None;
        }
        let mut states = HashMap::with_capacity(read.rows.len());
        let restored = self.restore_attempts(&mut inner, &read.rows);
        for mut sl in read.rows.into_iter().filter(|sl| sl.is_active) {
            let key = slkey(&sl.mode, &sl.symbol, &sl.exchange, &sl.product);
            let gen = (sl.id, sl.version);
            let mut saved = writes::trail(&sl);
            // Not when it is installed: yesterday's stop is no new one right
            // after a start.
            let now = self.clock.now();
            let mut since = sl.saved_at.map_or(now, |at| at.min(now));
            let held = inner.states.get(&key);
            let priced = held.and_then(|l| l.priced);
            if let Some(held) = held.filter(|l| l.gen == gen) {
                sl.current_sl = held.sl.current_sl;
                sl.highest_price = held.sl.highest_price;
                sl.lowest_price = held.sl.lowest_price;
                (saved, since) = (held.saved, held.since);
            }
            let leg = Leg {
                gen,
                sl,
                saved,
                since,
                priced,
            };
            states.insert(key, leg);
        }
        inner.states = states;
        // `inflight` is the senders' own: never pruned here (LOG-06).
        inner.prune(self.clock.now());
        Some(restored)
    }

    // ------------------------------------------------------------ ticks

    /// Judge every managed leg on this instrument against one price.
    pub async fn process_tick(self: &Arc<Self>, symbol: &str, exchange: &str, ltp: f64) {
        if !(ltp.is_finite() && ltp > 0.0) {
            return;
        }
        let now = self.clock.now();
        let (mut breached, mut exits, mut alerts) = (Vec::new(), Vec::new(), Vec::new());
        let mut persists: Vec<(String, Gen, bool)> = Vec::new();
        let mut owed: Vec<(String, i64)> = Vec::new();
        {
            let mut guard = self.inner.lock();
            let inner = &mut *guard;
            for (key, leg) in inner.states.iter_mut() {
                if leg.sl.symbol != symbol || leg.sl.exchange != exchange {
                    continue;
                }
                leg.priced = Some((now, ltp));
                let has_sl = leg.sl.current_sl.is_some() || leg.sl.initial_sl.is_some();
                let has_target = leg.sl.target.is_some_and(|t| t > 0.0);
                if !has_sl && !has_target {
                    continue;
                }
                let decision = evaluate_position(&leg_risk(key, &leg.sl), Some(ltp));
                if !decision.evaluated {
                    continue;
                }
                if decision.breached {
                    breached.push((key.clone(), leg.gen, leg.sl.clone(), decision.reason));
                    continue;
                }
                let moved = decision.stop_price != leg.sl.current_sl
                    || decision.highest_price != leg.sl.highest_price
                    || decision.lowest_price != leg.sl.lowest_price;
                if moved {
                    leg.sl.current_sl = decision.stop_price;
                    leg.sl.highest_price = decision.highest_price;
                    leg.sl.lowest_price = decision.lowest_price;
                    let since = elapsed_ms(now, inner.last_persist.get(key));
                    if since < PERSIST_THROTTLE_MS {
                        // Nothing else may come: written once the time
                        // between two writes is over.
                        if inner.owed.insert(key.clone()) {
                            owed.push((key.clone(), PERSIST_THROTTLE_MS - since));
                        }
                    } else {
                        inner.last_persist.insert(key.clone(), now);
                        let emit = elapsed_ms(now, inner.last_emit.get(key)) >= EMIT_THROTTLE_MS;
                        if emit {
                            inner.last_emit.insert(key.clone(), now);
                        }
                        persists.push((key.clone(), leg.gen, emit));
                    }
                }
            }
            // The claim, written in the same hold as the check.
            for (key, gen, sl, reason) in breached {
                if let Some(claim) = self.claim_breach(inner, &key, &sl, now) {
                    exits.push((claim, gen, sl, reason));
                    continue;
                }
                // By the position book as it was read last. An exit that is
                // decided now says so itself, once it has read it.
                let sender = inner.sender(&key);
                if sender != Some(SentBy::Stop) {
                    alerts.extend(self.reached(inner, &key, &sl, now));
                }
                if sender.is_none() {
                    alerts.extend(inner.exit_rests(&key, &sl, now));
                }
            }
        }
        self.raise(alerts);
        // Decided under the lock; the work it calls for happens after.
        for (claim, gen, sl, reason) in exits {
            self.spawn(self.clone().run_exit(claim, gen, sl, reason, ltp));
        }
        // A save is never awaited here (DB-01, PROD-REL-02): a write waits
        // for any other writer of the database, and the consumer judges the
        // next tick meanwhile.
        for (key, gen, emit) in persists {
            self.spawn(writes::TrailSave::new(self.clone()).run(key, gen, emit));
        }
        for (key, wait) in owed {
            self.spawn(self.clone().save_owed(key, wait));
        }
    }
}

/// The trailing-move payload (web `_emit_update` with a state).
pub fn update_payload(sl: &SlState) -> Value {
    json!({
        "symbol": sl.symbol,
        "exchange": sl.exchange,
        "product": sl.product,
        "cleared": false,
        "current_sl": sl.current_sl,
        "target": sl.target,
    })
}
