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
//! * **Claim under the same lock that checks.** A breach is claimed (the
//!   in-flight marker and the retry clock) in the same hold that found it, so
//!   concurrent ticks produce exactly one exit. A refused exit releases the
//!   claim and leaves the leg managed; it is retried after a short cooldown.
//! * **Protection stays until the position is flat** (LOG-05, a deliberate
//!   departure: the web clears on acceptance). An exit is an attempt with
//!   child orders, recorded in memory and on the stop's row. The stop, its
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
//! legs), per trailed stop being saved or waiting to be (one each per leg)
//! and one while closed legs are followed, all in one `JoinSet`, aborted by
//! `stop`. `stop` also saves the trailing moves not written yet and
//! releases every price subscription. Every map is keyed by a managed leg
//! or its contract and pruned with it.
//!
//! Here: the monitor, its lifecycle, sync and ticks. `consumer`: the owned
//! task that judges ticks and runs syncs beside them; `watch`: the owned
//! task that keeps the stops' prices coming, or tells the trader; `writes`:
//! a leg's writes to its row, outside the monitor's lock; `leftover`: stops
//! whose position was closed otherwise; `attempt`: what proves a leg flat
//! and the exit attempt; `exits`: placing and clearing; `reconcile`:
//! following exit orders in the broker's book.

use super::store::{SlState, Store, MODE_LIVE};
use crate::brokers::common::symbols::SymbolResolver;
use crate::clock::Clock;
use crate::events::subscribers::socketio::UiEmitter;
use crate::risk::{evaluate_position, PositionRisk, Side, TrailMode};
use crate::services::batch_order_service::{split_chunks, MAX_SPLIT_ORDERS};
use crate::services::freeze_qty_service::FreezeLimits;
use crate::services::lifecycle::drain;
use crate::services::order_reconciler::AbsenceTracker;
use crate::strategy::dispatch::{Book, BookOrder, OrderGateway, RunMode};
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
mod consumer;
mod exits;
mod leftover;
mod reconcile;
mod watch;
mod writes;

pub use attempt::*;
pub use consumer::STOPS_UNREAD;
pub use leftover::InTheWay;
pub use reconcile::ScalpingOrders;
pub use watch::{WatchNotice, WatchSink};

/// Least time between two writes of one trailed stop. A move inside it is
/// written once it is over, and at once when the monitor stops.
pub const PERSIST_THROTTLE_MS: i64 = 1500;
/// Debounce on browser pushes of a trailing move.
pub const EMIT_THROTTLE_MS: i64 = 1000;
/// Retry spacing for a leg whose exit keeps being refused.
pub const EXIT_RETRY_COOLDOWN_MS: i64 = 3000;
/// How long a leg whose exit orders have all filled waits for the position
/// book to show it before the book is taken as it stands.
pub const BOOK_LAG_GRACE_MS: i64 = 30_000;
/// Strategy tag on every scalping order.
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
    /// When this version of the stop was installed.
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
    /// Legs closed or entered from the page (`leftover`).
    closes: leftover::Closes,
    /// The saved stops were read, and the last read did not fail.
    stops_read: bool,
    /// Exit workers running. Only a worker removes its own marker: a sync
    /// that drops or replaces the stop never frees it.
    inflight: HashSet<String>,
    /// Exit orders sent and not answered yet (`child_key`), each kept by its
    /// `OnItsWay`.
    on_their_way: HashSet<String>,
    /// The exit attempt each leg has in flight.
    attempts: HashMap<String, ExitAttempt>,
    last_exit: HashMap<String, DateTime<Utc>>,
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
    /// When a leg with no exit orders first read as a zero row: a fresh
    /// entry's row can lag the book, so zero is flat only after
    /// BOOK_LAG_GRACE_MS of zero reads (review P1-4).
    zero_since: HashMap<String, DateTime<Utc>>,
    /// Legs cleared so far (`clear`). A sync installs a read of the stops
    /// only if none was cleared while it ran (see `install`).
    clears: u64,
    /// Each leg's writer locks (`writes`), kept while anyone holds or
    /// awaits them.
    writers: HashMap<String, Arc<writes::LegWriters>>,
}

impl Inner {
    fn wanted(&self) -> HashSet<Key> {
        self.states
            .values()
            .map(|l| (l.sl.symbol.clone(), l.sl.exchange.clone()))
            .collect()
    }

    fn prune(&mut self) {
        let keys: HashSet<String> = self.states.keys().cloned().collect();
        self.attempts.retain(|k, _| keys.contains(k));
        self.last_exit.retain(|k, _| keys.contains(k));
        self.last_persist.retain(|k, _| keys.contains(k));
        self.owed.retain(|k| keys.contains(k));
        self.closes.prune(|k| keys.contains(k));
        let wanted = self.wanted();
        self.watch.prune(&wanted);
        self.last_emit.retain(|k, _| keys.contains(k));
        self.broken.retain(|k| keys.contains(k));
        self.zero_since.retain(|k, _| keys.contains(k));
        self.writers
            .retain(|k, w| keys.contains(k) || Arc::strong_count(w) > 1);
        self.alerted
            .retain(|k| keys.contains(k.split('|').next().unwrap_or_default()));
    }
}

/// Where the monitor's trader alerts go (the Health page in the app).
pub type MonitorAlert = Arc<dyn Fn(String) + Send + Sync>;

/// How many reads of the stops one sync makes while legs keep being
/// cleared under it, before it leaves the rest to the next sync.
const SYNC_READS: usize = 4;

/// The saved stops as one read found them, and the clear count it began
/// at.
struct StopsRead {
    rows: Vec<SlState>,
    clears: u64,
}

/// What installing a read of the stops found: the legs whose stored exit
/// orders could not be read back, and the legs (key and row) whose restored
/// exit orders were ended and are to be saved again.
struct Installed {
    unreadable: Vec<(String, String)>,
    ended: Vec<(String, i64)>,
}

/// What restoring a leg's exit attempt from its row found.
enum Restored {
    /// No attempt, or one restored as it was saved.
    AsSaved,
    /// Orders from an earlier session were ended: the row is to be saved.
    Ended,
    /// The attempt cannot be read back; true when newly so.
    Unreadable(bool),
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
    watch_sink: std::sync::OnceLock<WatchSink>,
    /// Reads of the saved stops done, counted on the thread that read.
    stop_reads: Arc<AtomicU64>,
    /// Trailed stops being saved (`writes::TrailSave`).
    trail_saves: AtomicUsize,
}

fn elapsed_ms(now: DateTime<Utc>, then: Option<&DateTime<Utc>>) -> i64 {
    then.map(|t| (now - *t).num_milliseconds())
        .unwrap_or(i64::MAX)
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
}

impl RiskMonitor {
    pub fn new(deps: MonitorDeps) -> Arc<Self> {
        Arc::new(Self {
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
            watch_sink: std::sync::OnceLock::new(),
            stop_reads: Arc::new(AtomicU64::new(0)),
            trail_saves: AtomicUsize::new(0),
        })
    }

    /// Send trader alerts here (set once, by the app).
    pub fn set_alert_sink(&self, sink: MonitorAlert) {
        let _ = self.alert.set(sink);
    }

    /// Raise a trader alert once per leg and reason.
    fn alert_once(&self, key: &str, reason: &str, message: String) {
        if self
            .inner
            .lock()
            .alerted
            .insert(format!("{}|{}", key, reason))
        {
            self.alert(message);
        }
    }

    /// Raise a trader alert.
    fn alert(&self, message: String) {
        tracing::error!("{}", message);
        if let Some(a) = self.alert.get() {
            a(message);
        }
    }

    /// The position book for `mode`, read again (bounded) while it does
    /// not prove the leg either open or flat.
    async fn read_leg(
        &self,
        mode: RunMode,
        sl: &SlState,
        attempt: Option<&ExitAttempt>,
    ) -> Result<(LegPosition, Flatness), String> {
        let mut reads = 0;
        loop {
            let book = match self.gateway.book(mode, Book::Positions).await {
                Ok(b) => b,
                Err(body) => {
                    // Never treated as flat: an unreadable book is not a
                    // closed position.
                    return Err(body
                        .get("message")
                        .and_then(Value::as_str)
                        .unwrap_or("The position book could not be read")
                        .to_string());
                }
            };
            let pos = leg_position(&book, &sl.symbol, &sl.exchange, &sl.product);
            let f = flatness(pos, attempt);
            if f != Flatness::Unknown || reads >= POSITION_REREADS {
                return Ok((pos, f));
            }
            reads += 1;
            tokio::time::sleep(std::time::Duration::from_millis(POSITION_REREAD_MS)).await;
        }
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
    /// them). Idempotent.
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
            inner.inflight.clear();
            inner.prune();
            inner.closes.end();
            inner.stops_read = false;
            let asked = inner.watch.end();
            inner.subscribed.drain().chain(asked).collect()
        };
        self.absence.retain(&HashSet::new());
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
            .cloned()
    }

    /// Entries across every per-leg map (bounded by the managed legs).
    pub fn tracked_entries(&self) -> usize {
        let i = self.inner.lock();
        i.states.len()
            + i.inflight.len()
            + i.on_their_way.len()
            + i.attempts.len()
            + i.last_exit.len()
            + i.last_persist.len()
            + i.last_emit.len()
            + i.owed.len()
            + i.writers.len()
            + i.watch.len()
            + i.closes.len()
            + self.absence.len()
    }

    /// Reads of the saved stops done so far (tests: one that ran while a
    /// leg was cleared).
    pub fn stop_reads(&self) -> u64 {
        self.stop_reads.load(Ordering::SeqCst)
    }

    /// Wait until no exit is in flight and no trailed stop is being saved
    /// (tests). One waiting for its turn to be saved is not waited for.
    pub async fn wait_idle(&self) {
        for _ in 0..2000 {
            if self.inner.lock().inflight.is_empty() && self.trail_saves.load(Ordering::SeqCst) == 0
            {
                return;
            }
            tokio::time::sleep(std::time::Duration::from_millis(2)).await;
        }
    }

    // ------------------------------------------------------------ sync

    /// A leg's exit attempt restored from its row. A day order from an
    /// earlier session is ended (review P1-5), and the caller saves that
    /// once the monitor's lock is released; an attempt that cannot be read
    /// back marks the leg broken (fail closed).
    fn restore_attempt(&self, inner: &mut Inner, key: &str, sl: &SlState) -> Restored {
        match sl.exit_attempt.as_deref().filter(|t| !t.trim().is_empty()) {
            None => {
                inner.broken.remove(key);
                Restored::AsSaved
            }
            Some(t) => match serde_json::from_str::<ExitAttempt>(t) {
                Ok(mut a) => {
                    inner.broken.remove(key);
                    // A day order from an earlier session cannot still be
                    // working (review P1-5).
                    let since = session_start(self.clock.now());
                    let mut ended = false;
                    for c in a.children.iter_mut().filter(|c| !c.terminal()) {
                        if c.placed_at < since {
                            c.state = ChildState::Dead;
                            ended = true;
                        }
                    }
                    if ended {
                        tracing::warn!(
                            "Scalping exit orders for {} from an earlier session were ended",
                            sl.symbol
                        );
                        if !a.working() && a.settled_at.is_none() {
                            a.settled_at = Some(self.clock.now());
                        }
                    }
                    inner.attempts.insert(key.to_string(), a);
                    if ended {
                        Restored::Ended
                    } else {
                        Restored::AsSaved
                    }
                }
                Err(e) => {
                    // Exit orders were sent and cannot be read back: never
                    // assume none (fail closed).
                    tracing::error!(
                        "Stored scalping exit orders for {} could not be read: {}",
                        sl.symbol,
                        e
                    );
                    Restored::Unreadable(inner.broken.insert(key.to_string()))
                }
            },
        }
    }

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
        let Some(Installed { unreadable, ended }) = installed else {
            tracing::warn!("Scalping stops kept being cleared while they were read; reading them again shortly");
            self.request_sync();
            return true;
        };
        for (key, row_id) in ended {
            self.update_attempt(&key, row_id, |_| {}).await;
        }
        // Held exits of a stop that is gone are no longer the trader's to
        // decide here.
        {
            let legs: HashSet<String> = self.inner.lock().states.keys().cloned().collect();
            self.absence
                .retain_by(|k| legs.contains(k.split('#').next().unwrap_or_default()));
        }
        for (key, symbol) in unreadable {
            self.alert_once(
                &key,
                "unreadable",
                format!(
                    "Scalping stop for {}: the exit orders sent for it earlier could not be read back. No further exit is sent for it automatically. Check the position and the order book at the broker, then remove and set the stop again.",
                    symbol
                ),
            );
        }
        true
    }

    /// The saved stops, read on the blocking pool, less those on expired
    /// contracts, which are removed; `None` when they could not be read
    /// (the legs held stay as they are).
    async fn read_stops(&self) -> Option<StopsRead> {
        let clears = self.inner.lock().clears;
        let (store, reads) = (self.store.clone(), self.stop_reads.clone());
        let now = self.clock.now();
        let read = tokio::task::spawn_blocking(move || {
            let rows = store.active_sl_less_expired(now);
            reads.fetch_add(1, Ordering::SeqCst);
            rows
        })
        .await
        .map_err(|e| e.to_string())
        .and_then(|r| r.map_err(|e| e.to_string()));
        self.inner.lock().stops_read = read.is_ok();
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
    fn install(&self, read: StopsRead) -> Option<Installed> {
        let mut inner = self.inner.lock();
        if inner.clears != read.clears {
            return None;
        }
        let mut states = HashMap::with_capacity(read.rows.len());
        let (mut unreadable, mut ended) = (Vec::new(), Vec::new());
        for mut sl in read.rows {
            let key = slkey(&sl.mode, &sl.symbol, &sl.exchange, &sl.product);
            let gen = (sl.id, sl.version);
            let mut saved = writes::trail(&sl);
            let mut since = self.clock.now();
            let held = inner.states.get(&key);
            let priced = held.and_then(|l| l.priced);
            if let Some(held) = held.filter(|l| l.gen == gen) {
                sl.current_sl = held.sl.current_sl;
                sl.highest_price = held.sl.highest_price;
                sl.lowest_price = held.sl.lowest_price;
                (saved, since) = (held.saved, held.since);
            }
            // An attempt survives a restart on its row; the one in memory
            // is newer while the monitor runs.
            if !inner.attempts.contains_key(&key) {
                match self.restore_attempt(&mut inner, &key, &sl) {
                    Restored::AsSaved | Restored::Unreadable(false) => {}
                    Restored::Ended => ended.push((key.clone(), sl.id)),
                    Restored::Unreadable(true) => unreadable.push((key.clone(), sl.symbol.clone())),
                }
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
        // `inflight` is the workers' own: never pruned here (LOG-06).
        inner.prune();
        Some(Installed { unreadable, ended })
    }

    // ------------------------------------------------------------ ticks

    /// Judge every managed leg on this instrument against one price.
    pub async fn process_tick(self: &Arc<Self>, symbol: &str, exchange: &str, ltp: f64) {
        if !(ltp.is_finite() && ltp > 0.0) {
            return;
        }
        let now = self.clock.now();
        let mut exits = Vec::new();
        let mut persists: Vec<(String, Gen, bool)> = Vec::new();
        let mut owed: Vec<(String, Gen, i64)> = Vec::new();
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
                    // The claim: in-flight marker and retry clock, written in
                    // the same hold as the check.
                    if inner.inflight.contains(key) || self.exiting.is_closed() {
                        continue;
                    }
                    // Its earlier exit orders cannot be read: never sent
                    // again blindly (the trader was alerted).
                    if inner.broken.contains(key) {
                        continue;
                    }
                    // Exit orders already cover the whole position: nothing
                    // to decide until they end.
                    if inner
                        .attempts
                        .get(key)
                        .is_some_and(|a| a.working() && a.unexited() == 0)
                    {
                        continue;
                    }
                    if elapsed_ms(now, inner.last_exit.get(key)) < EXIT_RETRY_COOLDOWN_MS {
                        continue;
                    }
                    inner.inflight.insert(key.clone());
                    inner.last_exit.insert(key.clone(), now);
                    let sending = self.exiting.token();
                    let claim = (key.clone(), leg.gen, leg.sl.clone(), decision.reason);
                    exits.push((claim, sending));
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
                            owed.push((key.clone(), leg.gen, PERSIST_THROTTLE_MS - since));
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
        }
        // Decided under the lock; the work it calls for happens after.
        for ((key, gen, sl, reason), sending) in exits {
            let me = self.clone();
            self.spawn(async move {
                let _sending = sending;
                me.run_exit(key, gen, sl, reason, ltp).await;
            });
        }
        // A save is never awaited here (DB-01, PROD-REL-02): a write waits
        // for any other writer of the database, and the consumer judges the
        // next tick meanwhile.
        for (key, gen, emit) in persists {
            self.spawn(writes::TrailSave::new(self.clone()).run(key, gen, emit));
        }
        for (key, gen, wait) in owed {
            self.spawn(self.clone().save_owed(key, gen, wait));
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
