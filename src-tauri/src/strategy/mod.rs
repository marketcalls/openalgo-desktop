//! The strategy module and RMS (web `services/strategy_module/`): multi-leg
//! strategies with end-to-end risk management, and the signal-driven mode
//! that reacts to individual TradingView alerts.
//!
//! Two kinds share one engine: `batch` enters and exits every leg together
//! (`start` / `stop`), `signal` moves one leg per alert (`long_entry`,
//! `long_exit`, `short_entry`, `short_exit`).
//!
//! The rules are not here: `risk_adapter` translates run state into the pure
//! `crate::risk` core and back. The invariants that reversed real positions
//! on the web are held here exactly:
//!
//! * **Claim under the same lock that checks.** `state::claim_leg_exit` and
//!   friends write the `exit_kind` marker in the same hold as the duplicate
//!   check, before dispatch; a refused dispatch releases exactly that claim.
//! * **A fill is matched to the order it belongs to**, by order row and
//!   position reference, never by leg alone.
//! * **A live run passes `force_live`**; a sandbox run calls the sandbox
//!   directly. The global analyzer toggle never decides a run's destination.
//! * **A stop whose exits were refused leaves the run open and managed.**
//!
//! | File | Concern |
//! |---|---|
//! | `store` | the six `sm_` tables |
//! | `state` | live run state and every claim |
//! | `risk_adapter` | leg and run state to the risk core and back |
//! | `dispatch` | order building and the run's pipe (live or sandbox) |
//! | `engine` | start, stop, close leg, fills, ticks, finalise |
//! | `signals` | signal-mode protocol |
//! | `start_claim` | the stopped-to-running claim and its refusals (SM-01) |
//! | `order_events` | `order.update` folded into order rows and fills |
//! | `broadcast` | the six `strategy_*` Socket.IO frames |
//! | `webhook` | the public `/strategy/webhook/<token>` pipeline |
//! | `scheduler` | IST start and square-off jobs, pending-stop retries |
//! | `checkpoint` | periodic snapshots |
//! | `recovery` | rebuild open runs at startup |
//! | `tick_feed` | refcounted price subscriptions; each price decided on arrival, acted on after |
//! | `resolver` | leg to exact contract |
//! | `validate` | configuration validation (the session API's rules) |
//! | `views` | broker-backed books per strategy |
//! | `book` | the per-strategy position book (`strategy_order_tags`) |

pub mod book;
pub mod broadcast;
pub mod checkpoint;
pub mod dispatch;
pub mod engine;
mod held;
pub mod order_events;
pub mod reconcile;
pub mod recovery;
pub mod resolver;
pub mod risk_adapter;
mod run_owner;
pub mod scheduler;
pub mod session;
pub mod signals;
mod start_claim;
pub mod state;
pub mod store;
pub mod tick_context;
pub mod tick_feed;
pub mod validate;
pub mod views;
pub mod webhook;

use crate::brokers::common::symbols::SymbolResolver;
use crate::clock::Clock;
use crate::db::sqlite::SqliteDb;
use crate::services::lifecycle::drain;
use parking_lot::Mutex;
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use tokio::task::JoinSet;
use tokio_util::sync::CancellationToken;
use tokio_util::task::TaskTracker;

pub use dispatch::{OrderGateway, RunMode};
pub use engine::StartResult;
pub use store::Store;

/// Where the module's alerts about one order go: the order's number at the
/// broker and the trader's text.
pub type OrderAlert = Arc<dyn Fn(&str, String) + Send + Sync>;

/// Everything the module needs from the app, injectable for tests.
pub struct Deps {
    pub db: Arc<SqliteDb>,
    pub gateway: Arc<dyn OrderGateway>,
    pub rooms: Arc<dyn broadcast::RoomEmitter>,
    pub clock: Arc<dyn Clock>,
    pub symbols: SymbolResolver,
    /// The platform session boundary (`SESSION_EXPIRY_TIME`, IST).
    pub session_hour: u32,
    pub session_minute: u32,
    /// Price subscriptions for runs (the market-data feed in production).
    pub prices: Option<Arc<dyn tick_feed::PriceSource>>,
}

/// Subscribe the module's bus consumers: order updates for strategy runs,
/// and the per-strategy position book.
pub fn register(ctx: &Arc<crate::state::AppState>) {
    order_events::register(&ctx.bus, &ctx.strategy);
    if let Err(e) = ctx.strategy.book.prune() {
        tracing::warn!("Could not prune the strategy book: {}", e);
    }
    book::register(&ctx.bus, ctx.strategy.book.clone());
}

/// One strategy module per app context.
pub struct StrategyModule {
    pub store: Store,
    pub state: state::StateRegistry,
    pub gateway: Arc<dyn OrderGateway>,
    pub broadcast: broadcast::Broadcaster,
    pub clock: Arc<dyn Clock>,
    pub symbols: SymbolResolver,
    pub webhook: webhook::WebhookState,
    pub order_events: order_events::Stash,
    pub feed: tick_feed::TickFeed,
    /// What the tick path needs of each running run, read once.
    pub tick_contexts: tick_context::TickContexts,
    pub scheduler: scheduler::Scheduler,
    /// The per-strategy position book fed by `order.placed` tags.
    pub book: Arc<book::StrategyBook>,
    /// A strategy's order history, read once for the books that ask at once.
    histories: crate::services::report_flight::KeyedFlight<(i64, Option<i64>), views::History>,
    pub(crate) session: (u32, u32),
    /// Runs whose risk fired while no broker session existed (one critical
    /// event per episode). Bounded by the number of open runs.
    unactionable: Mutex<HashSet<i64>>,
    /// Open runs that could not be read back from their orders, so that
    /// nothing watches them (`recovery`). Bounded by the number of open runs.
    unwatched: Mutex<HashSet<i64>>,
    /// One async lock per strategy while its signal day-run is found or
    /// opened; entries removed when unheld.
    day_run_locks: Mutex<HashMap<i64, Arc<tokio::sync::Mutex<()>>>>,
    tasks: Mutex<JoinSet<()>>,
    shutdown: CancellationToken,
    /// The exits being sent, whoever sends them: the scheduler, a tick, the
    /// order reconciler, a fill on the bus. A quit waits for them.
    exiting: TaskTracker,
    /// The starts a previous run of OpenAlgo was cut off in, read before
    /// this one can start anything and released by [`Self::start`]: a claim
    /// made since is a start at work.
    cut_off_starts: Mutex<Vec<(i64, String)>>,
    /// Reads that missed each unconfirmed order row (pruned every pass).
    pub(crate) reconcile_absence: crate::services::order_reconciler::AbsenceTracker,
    /// What was said once of an open order: that several orders in the book
    /// match it, or that its cancel or change was refused (pruned every pass).
    pub(crate) reconcile_told: Mutex<HashSet<String>>,
    order_alert: std::sync::OnceLock<OrderAlert>,
    /// What decides whether new entries may be placed now (the order
    /// reconciler while a gap in order facts is open).
    entry_gate: std::sync::OnceLock<Arc<dyn crate::services::order_reconciler::EntryGate>>,
    /// Held while a broker frame is folded into its order row and its fill
    /// applied to the run (`order_events`), so fills reach the run in the
    /// order their folds committed.
    fold_gate: tokio::sync::Mutex<()>,
}

impl StrategyModule {
    pub fn new(deps: Deps) -> Arc<Self> {
        let store = Store::new(deps.db.clone(), deps.clock.clone());
        let book = Arc::new(book::StrategyBook::new(
            deps.db,
            deps.clock.clone(),
            (deps.session_hour, deps.session_minute),
        ));
        let cut_off_starts = store.claims_without_a_run().unwrap_or_else(|e| {
            tracing::warn!("Could not look for starts that were cut off: {}", e);
            Vec::new()
        });
        Arc::new(Self {
            store,
            cut_off_starts: Mutex::new(cut_off_starts),
            state: state::StateRegistry::new(),
            gateway: deps.gateway,
            broadcast: broadcast::Broadcaster::new(deps.rooms, deps.clock.clone()),
            clock: deps.clock.clone(),
            symbols: deps.symbols,
            webhook: webhook::WebhookState::new(),
            order_events: order_events::Stash::new(),
            feed: tick_feed::TickFeed::new(deps.prices),
            tick_contexts: tick_context::TickContexts::default(),
            scheduler: scheduler::Scheduler::new(),
            book,
            histories: crate::services::report_flight::KeyedFlight::new(
                "a strategy's order history",
            ),
            session: (deps.session_hour, deps.session_minute),
            unactionable: Mutex::new(HashSet::new()),
            unwatched: Mutex::new(HashSet::new()),
            day_run_locks: Mutex::new(HashMap::new()),
            tasks: Mutex::new(JoinSet::new()),
            shutdown: CancellationToken::new(),
            exiting: TaskTracker::new(),
            reconcile_absence: crate::services::order_reconciler::AbsenceTracker::new(),
            reconcile_told: Mutex::new(HashSet::new()),
            order_alert: std::sync::OnceLock::new(),
            entry_gate: std::sync::OnceLock::new(),
            fold_gate: tokio::sync::Mutex::new(()),
        })
    }

    /// Send the alerts about one order here (set once, by the app).
    pub fn set_order_alert_sink(&self, sink: OrderAlert) {
        let _ = self.order_alert.set(sink);
    }

    /// Gate new entries on `gate` (set once, by the app).
    pub fn set_entry_gate(&self, gate: Arc<dyn crate::services::order_reconciler::EntryGate>) {
        let _ = self.entry_gate.set(gate);
    }

    /// Why a new entry in `mode` must wait right now, if it must.
    pub fn entry_refusal(&self, mode: RunMode) -> Option<String> {
        self.entry_gate.get().and_then(|g| g.entry_refusal(mode))
    }

    /// Record one audit event and push the stored row. Never fails the caller:
    /// an engine that fell over on an audit write would turn a bookkeeping
    /// problem into an open position.
    pub async fn emit(
        &self,
        strategy_id: i64,
        user_id: &str,
        kind: &str,
        message: &str,
        fields: store::EventFields,
    ) {
        // Written on the blocking pool: the order reconciler's pass and the
        // order-update path record events, on the runtime that judges the
        // ticks (PROD-REL-02).
        let (user, k, m) = (user_id.to_string(), kind.to_string(), message.to_string());
        let recorded = self
            .store
            .blocking(move |s| s.record_event(strategy_id, &user, &k, &m, &fields))
            .await;
        match recorded {
            Ok(row) => {
                self.broadcast.push_event(strategy_id, row.to_dict()).await;
            }
            Err(e) => tracing::error!(
                "Could not record strategy event {} for strategy {}: {}",
                kind,
                strategy_id,
                e
            ),
        }
    }

    pub(crate) fn claim_unactionable(&self, run_id: i64) -> bool {
        self.unactionable.lock().insert(run_id)
    }

    /// Whether this run's inability to act has been reported and holds.
    pub(crate) fn is_unactionable(&self, run_id: i64) -> bool {
        self.unactionable.lock().contains(&run_id)
    }

    pub(crate) fn release_unactionable(&self, run_id: i64) -> bool {
        self.unactionable.lock().remove(&run_id)
    }

    pub(crate) fn note_unwatched(&self, run_id: i64) {
        self.unwatched.lock().insert(run_id);
    }

    /// Whether this open run could not be read back. Asked only while it has
    /// no live state: one that is read back later has one.
    pub(crate) fn is_unwatched(&self, run_id: i64) -> bool {
        self.unwatched.lock().contains(&run_id)
    }

    pub(crate) fn day_run_lock(&self, strategy_id: i64) -> Arc<tokio::sync::Mutex<()>> {
        let mut map = self.day_run_locks.lock();
        // Drop locks nobody holds (bounded by strategies being opened now).
        map.retain(|_, l| Arc::strong_count(l) > 1);
        map.entry(strategy_id)
            .or_insert_with(|| Arc::new(tokio::sync::Mutex::new(())))
            .clone()
    }

    /// Background work in flight (hygiene tests).
    pub fn task_count(&self) -> usize {
        let mut t = self.tasks.lock();
        while t.try_join_next().is_some() {}
        t.len()
    }

    pub(crate) fn spawn<F>(&self, fut: F)
    where
        F: std::future::Future<Output = ()> + Send + 'static,
    {
        let mut tasks = self.tasks.lock();
        while tasks.try_join_next().is_some() {}
        tasks.spawn(fut);
    }

    pub fn shutdown_token(&self) -> CancellationToken {
        self.shutdown.clone()
    }

    /// Bring the module up in the order the pieces need (web `runtime.py`):
    /// recovery before any price, the price hook before subscriptions,
    /// checkpointing, then the scheduler last. Each step is guarded.
    pub async fn start(self: &Arc<Self>) -> Value {
        let cut_off = std::mem::take(&mut *self.cut_off_starts.lock());
        recovery::release_cut_off_starts(self, cut_off).await;
        let recovered = match recovery::recover_all(self).await {
            Ok(r) => r,
            Err(e) => {
                tracing::error!("Strategy recovery failed: {}", e);
                HashMap::new()
            }
        };
        if !recovered.is_empty() {
            tracing::info!("Strategy module recovered {} run(s)", recovered.len());
        }
        for (run_id, symbols) in &recovered {
            self.follow_prices(*run_id, symbols).await;
        }
        tick_feed::start(self);
        checkpoint::start(self);
        scheduler::start(self);
        serde_json::json!({
            "recovery": recovered.len(),
            "tick_feed": true,
            "checkpoint": true,
            "scheduler": true,
        })
    }

    /// A quit: the scheduler and the ticks take nothing new, and what they
    /// have begun goes on until `deadline`: a square-off sends the exit of
    /// every leg and records each answer.
    pub(crate) async fn finish(&self, deadline: tokio::time::Instant) {
        self.shutdown.cancel();
        let mut tasks = std::mem::take(&mut *self.tasks.lock());
        self.exiting.close();
        let (left, exits) = tokio::join!(
            drain::finish_tasks(&mut tasks, deadline),
            tokio::time::timeout_at(deadline, self.exiting.wait()),
        );
        self.exiting.reopen();
        if left > 0 || exits.is_err() {
            tracing::error!(
                "OpenAlgo closed while a strategy was still sending its orders. Check each strategy's positions with your broker."
            );
        }
    }

    /// Stop every background task this module owns and release its price
    /// subscriptions.
    pub async fn shutdown(&self) {
        self.shutdown.cancel();
        let mut tasks = std::mem::take(&mut *self.tasks.lock());
        tasks.abort_all();
        while tasks.join_next().await.is_some() {}
        self.feed.release_all().await;
    }
}
