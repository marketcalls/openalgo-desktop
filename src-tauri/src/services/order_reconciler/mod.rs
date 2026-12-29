//! The order reconciler: one service that settles what an order update did
//! not (Codex LOG-08, ARCH-01, EV-01, EV-03).
//!
//! Order updates are events, and events can be lost: a placement whose
//! answer never came back, a critical queue that was full, a relay that fell
//! behind the feed, an order socket that reconnected while an order filled.
//! The broker's order book is the authority. Every [`PASS_INTERVAL`], and at
//! once after a gap, the reconciler reads it **once per destination** (Live
//! through the broker session, Sandbox through the sandbox engine) and
//! hands that one read to every owner of open orders (strategies, scalping,
//! OpenScript) to fold:
//!
//! * **an order with a broker id** is folded through the owner's own fill
//!   path, which is idempotent on cumulative quantities, so a fill applied
//!   twice is booked once;
//! * **an unconfirmed placement** (no definite answer from the broker) is
//!   looked up by its client tag where the broker reports one, else by its
//!   order fields among the orders nobody owns ([`find_placed`]). Found, it
//!   is bound and folded. Absent, the owner asks [`AbsenceTracker::judge`]:
//!   * **Sandbox**: an absence confirmed by [`ABSENT_READS`] reads over at
//!     least [`ABSENT_SPAN_SECS`] seconds releases the claim (the sandbox
//!     book is complete).
//!   * **Live, never on absence alone** (P0-3): a broker's book can lag or
//!     drop an order, so a confirmed absence holds the claim and raises a
//!     critical alert once. The order is released when the trader says it
//!     was not placed ([`OrderReconciler::confirm_not_placed`], from the
//!     Health page), or automatically only with corroboration: absent for
//!     [`LIVE_RELEASE_SECS`], no matching trade in the trade book, and the
//!     net position unchanged over that window.
//!
//!   Until then nothing is placed again.
//!
//! **Gaps.** A lost order fact opens a gap for the destination: a critical
//! bus delivery dropped, a critical subscriber failed, the order relay
//! lagged, the order feed (re)connected, a broker session started. While a
//! gap is open, new entries are refused ([`OrderReconciler::entry_refusal`])
//! and risk-reducing exits still run. A pass that read the book after the
//! gap opened closes it. Health shows open gaps and the counters behind
//! them.
//!
//! Hygiene: one owned task (a `JoinHandle`), aborted on shutdown and
//! restarted on every broker session change (logout, switch), so a pass
//! never applies one session's facts after another began. Owners are held
//! weakly. Every per-order map is pruned to the orders still unconfirmed.

use crate::brokers::common::mapping::same_product;
use crate::clock::Clock;
use crate::events::{Event, EventBus, Lane, Subscriber, Topic};
use crate::strategy::dispatch::{BookOrder, OrderGateway, RunMode};
use chrono::{DateTime, Utc};
use parking_lot::{Mutex, RwLock};
use serde_json::{json, Value};
use std::collections::HashSet;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Weak};
use std::time::Duration;
use tokio::sync::Notify;
use tokio::task::JoinHandle;
use tokio_util::sync::CancellationToken;

mod held;
mod matching;
mod owners;
mod seen;
mod session;
mod trades;

pub(crate) use held::refused_change_saying;
pub use held::{
    held_message, held_message_saying, part_unread, refused_change_message, HeldOrder,
    STILL_ON_ITS_WAY,
};
pub use matching::*;
pub use seen::FirstSeen;

/// How often open orders are checked against the broker's order book.
pub const PASS_INTERVAL: Duration = Duration::from_secs(5);
/// Consecutive reads that must miss an unconfirmed order before its
/// absence is confirmed.
pub const ABSENT_READS: u32 = 4;
/// ... spanning at least this long (a broker's book can lag its orders).
pub const ABSENT_SPAN_SECS: i64 = 20;
/// Live: an absent unconfirmed order may be released without the trader
/// only after this long, and only with corroboration (P0-3).
pub const LIVE_RELEASE_SECS: i64 = 600;
/// A book row timestamped more than this before the placement cannot be it.
pub const TIMESTAMP_SLACK_SECS: i64 = crate::brokers::common::outcome::compare::CLOCK_SLACK_SECS;

/// What a trader reads when a new entry waits for a reconcile.
pub const ENTRIES_PAUSED: &str = "New entries are paused for a moment while OpenAlgo re-checks \
the broker's order book after a gap in order updates. Stops and exits keep running. Try again in \
a few seconds.";

/// Why a destination's order facts may be incomplete.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum GapCause {
    /// A critical bus delivery was dropped or its consumer failed.
    EventLoss,
    /// The broker order relay fell behind the feed and skipped updates.
    RelayLagged,
    /// The order feed connected or reconnected: updates in between are lost.
    OrderFeedReconnected,
}

impl GapCause {
    pub fn as_str(&self) -> &'static str {
        match self {
            GapCause::EventLoss => "event_loss",
            GapCause::RelayLagged => "relay_lagged",
            GapCause::OrderFeedReconnected => "order_feed_reconnected",
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
struct Gap {
    cause: GapCause,
    since: DateTime<Utc>,
    /// The gap sequence number when it opened; a pass that started after
    /// it closes it.
    seq: u64,
}

fn slot(mode: RunMode) -> usize {
    match mode {
        RunMode::Live => 0,
        RunMode::Sandbox => 1,
    }
}

const MODES: [RunMode; 2] = [RunMode::Live, RunMode::Sandbox];

/// Where a Live position book, inside the app, lists the exchanges of its rows
/// in contracts that the contract list does not have; empty for a row whose
/// exchange is not known either.
pub const UNLISTED: &str = "unlisted";

/// The trade book and positions of one destination, read at most once per
/// pass and only when a Live absence needs corroborating (P0-3).
#[derive(Debug, Clone, Default)]
pub struct Corroboration {
    /// Trade book rows (`symbol`, `exchange`, `action`, `quantity`,
    /// `timestamp`, ...).
    pub trades: Vec<Value>,
    /// Position book rows (`symbol`, `exchange`, `product`, `quantity`).
    pub positions: Vec<Value>,
    /// Exchanges whose positions the broker did not return, or with one in a
    /// contract that the contract list does not have, which may be any of
    /// that exchange. An empty one is every exchange.
    unread: Vec<String>,
    /// Exchanges whose trades it did not return.
    trades_unread: Vec<String>,
}

/// The exchanges that `book` lists under `key`.
fn exchanges_of(book: &Value, key: &str) -> Vec<String> {
    let unread = book.get(key).and_then(Value::as_array);
    let unread = unread.into_iter().flatten().filter_map(Value::as_str);
    unread.map(str::to_string).collect()
}

/// Whether `exchange` is one of the `unread`.
fn leaves_out<S: AsRef<str>>(unread: &[S], exchange: &str) -> bool {
    let wanted = exchange.trim();
    let mut unread = unread.iter().map(|e| e.as_ref().trim());
    unread.any(|e| e.eq_ignore_ascii_case(wanted))
}

fn envelope_rows(body: &Value, key: &str) -> Vec<Value> {
    let data = body.get("data").unwrap_or(&Value::Null);
    data.get(key)
        .or(Some(data))
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default()
}

fn text_of(row: &Value, key: &str) -> String {
    match row.get(key) {
        Some(Value::String(s)) => s.trim().to_string(),
        Some(Value::Number(n)) => n.to_string(),
        _ => String::new(),
    }
}

fn qty_of(row: &Value, key: &str) -> Option<i64> {
    match row.get(key)? {
        Value::Number(n) => n.as_i64().or_else(|| n.as_f64().map(|f| f as i64)),
        Value::String(s) => s.trim().parse::<f64>().ok().map(|f| f as i64),
        _ => None,
    }
}

impl Corroboration {
    /// From the service envelopes of `tradebook` and `positionbook`.
    pub fn from_books(trades: &Value, positions: &Value) -> Self {
        Self {
            trades: envelope_rows(trades, "trades"),
            positions: envelope_rows(positions, "positions"),
            unread: ["unread", UNLISTED]
                .iter()
                .flat_map(|key| exchanges_of(positions, key))
                .collect(),
            trades_unread: exchanges_of(trades, "unread"),
        }
    }

    /// The net position on this instrument (product when given, and when the
    /// venue's books tell it), or `None` when a matching row's quantity
    /// cannot be read or may be larger than it says, its exchange's positions
    /// were not returned, or one of them is in a contract that nobody knows.
    pub fn net(&self, symbol: &str, exchange: &str, product: Option<&str>) -> Option<i64> {
        let same = |a: &str, b: &str| a.trim().eq_ignore_ascii_case(b.trim());
        if leaves_out(&self.unread, exchange) || leaves_out(&self.unread, "") {
            return None;
        }
        let mut net = 0i64;
        for p in &self.positions {
            if !(same(&text_of(p, "symbol"), symbol) && same(&text_of(p, "exchange"), exchange)) {
                continue;
            }
            let told = product
                .filter(|w| !w.trim().is_empty())
                .filter(|_| matching::product_told(exchange));
            if let Some(want) = told {
                let have = text_of(p, "product");
                if !have.is_empty() && !same_product(exchange, &have, want) {
                    continue;
                }
            }
            if super::held_book::at_least(p) {
                return None;
            }
            net = net.checked_add(qty_of(p, "quantity")?)?;
        }
        Some(net)
    }
}

/// Raises the critical "held order" alert (the reconciler's alert sink).
pub type HeldAlert = Arc<dyn Fn(String) + Send + Sync>;

/// One order-book read, shared by every owner in a pass.
#[derive(Clone)]
pub struct BookSnapshot {
    pub rows: Vec<BookOrder>,
    pub read_at: DateTime<Utc>,
    /// The book's orders that are known to belong to an owner: asked of
    /// every owner once per read (`owned_by`), plus those bound in this pass
    /// (`claim`).
    owned: Arc<Mutex<HashSet<String>>>,
    /// Every owner could say which of them are its own.
    owners_known: bool,
    /// Exchanges whose orders the broker did not return.
    unread: &'static [&'static str],
    /// Since when each order of the read is known (`seen`).
    seen: seen::SeenAt,
    /// The broker reports every order's client tag (its capability).
    pub tags_reported: bool,
    /// Where the corroborating books are read from, on demand.
    source: Option<(Arc<dyn OrderGateway>, RunMode)>,
    corroboration: Arc<tokio::sync::OnceCell<Option<Arc<Corroboration>>>>,
    held_alert: Option<HeldAlert>,
    /// The Live session the book was read through, the same before and
    /// after the read; `None` for Sandbox (NEW-TR-01: an owner settles only
    /// its own session's orders from it).
    pub session: Option<crate::services::live_owner::LiveOwner>,
}

impl BookSnapshot {
    pub fn new(rows: Vec<BookOrder>, read_at: DateTime<Utc>) -> Self {
        Self {
            rows,
            read_at,
            owned: Arc::default(),
            owners_known: true,
            unread: &[],
            seen: Arc::default(),
            tags_reported: false,
            source: None,
            corroboration: Arc::new(tokio::sync::OnceCell::new()),
            held_alert: None,
            session: None,
        }
    }

    /// A read that leaves out the orders of these exchanges.
    pub fn with_unread(self, unread: &'static [&'static str]) -> Self {
        Self { unread, ..self }
    }

    /// A read from a broker that reports every order's client tag.
    pub fn with_tags(self, tags_reported: bool) -> Self {
        Self {
            tags_reported,
            ..self
        }
    }

    /// Find an unconfirmed placement in this read ([`find_placed`]).
    pub fn find<'a>(&'a self, u: &Unconfirmed<'_>, bound: &dyn Fn(&str) -> bool) -> Found<'a> {
        let product = self.booked(u);
        let u = &Unconfirmed {
            product: product.as_deref(),
            ..*u
        };
        let found = find_placed(&self.rows, u, bound, self.tags_reported);
        if let Found::Order(r) = &found {
            tracing::info!(
                "The unconfirmed {} {} {} on {} is in the order book, found by {}",
                u.action,
                u.quantity,
                u.symbol,
                u.exchange,
                matching::tied_by(r, u)
            );
        }
        found
    }

    /// When several orders of this read could be the placement, one of
    /// `waiting` alike of the same position, and it makes no difference which
    /// of them it is: one of them (`either_one`).
    pub fn either_one<'a>(
        &'a self,
        u: &Unconfirmed<'_>,
        bound: &dyn Fn(&str) -> bool,
        waiting: usize,
    ) -> Option<&'a BookOrder> {
        let product = self.booked(u);
        let u = &Unconfirmed {
            product: product.as_deref(),
            ..*u
        };
        matching::either_one(&self.rows, u, bound, self.tags_reported, waiting)
    }

    /// The product under which these books show the order `u`: at some
    /// brokers another one than it was sent as (`OrderGateway::book_product`).
    pub(super) fn booked(&self, u: &Unconfirmed<'_>) -> Option<String> {
        let sent = u.product?;
        Some(match &self.source {
            Some((gateway, mode)) => gateway.book_product(*mode, u.exchange, sent),
            None => sent.to_string(),
        })
    }

    /// This book order belongs to an order its owner knows by its number.
    pub(crate) fn keep(&self, order_id: &str) {
        self.owned.lock().insert(order_id.to_string());
    }

    /// A read whose trade book and positions are already known (tests).
    pub fn with_corroboration(self, c: Corroboration) -> Self {
        let cell = tokio::sync::OnceCell::new();
        let _ = cell.set(Some(Arc::new(c)));
        Self {
            corroboration: Arc::new(cell),
            ..self
        }
    }

    /// Read corroborating books from `gateway` when an owner asks.
    pub fn with_source(self, gateway: Arc<dyn OrderGateway>, mode: RunMode) -> Self {
        Self {
            source: Some((gateway, mode)),
            ..self
        }
    }

    /// Send held-order alerts here.
    pub fn with_held_alert(self, alert: HeldAlert) -> Self {
        Self {
            held_alert: Some(alert),
            ..self
        }
    }

    /// The trade book and positions, read once for this pass. `None` when
    /// they cannot be read: nothing is then released on them.
    pub async fn corroboration(&self) -> Option<Arc<Corroboration>> {
        self.corroboration
            .get_or_init(|| async {
                let (gw, mode) = self.source.as_ref()?;
                let trades = gw.trades(*mode).await;
                let positions = gw
                    .book(*mode, crate::strategy::dispatch::Book::Positions)
                    .await;
                match (trades, positions) {
                    (Ok(t), Ok(p)) => Some(Arc::new(Corroboration::from_books(&t, &p))),
                    _ => {
                        tracing::warn!(
                            "Trade book or positions could not be read to check an unconfirmed order"
                        );
                        None
                    }
                }
            })
            .await
            .clone()
    }

    /// Raise the critical alert for an order held for the trader.
    pub fn alert_held(&self, message: String) {
        tracing::error!("{}", message);
        if let Some(a) = &self.held_alert {
            a(message);
        }
    }

    pub fn by_id(&self, order_id: &str) -> Option<&BookOrder> {
        let mut numbered = self.rows.iter().filter(|r| !r.order_id.is_empty());
        numbered.find(|r| r.order_id == order_id)
    }

    /// Whether a book order already belongs to some owner, or may (never a
    /// match for an unconfirmed placement).
    pub fn owned(&self, order_id: &str) -> bool {
        !self.owners_known || self.known_owned(order_id)
    }

    /// Whether every owner could say which of the book's orders are its own.
    /// Otherwise no placement was looked for among them.
    pub(crate) fn owners_known(&self) -> bool {
        self.owners_known
    }

    /// Whether this read leaves out the orders of `exchange`.
    pub(crate) fn leaves_out(&self, exchange: &str) -> bool {
        leaves_out(self.unread, exchange)
    }

    /// Whether a book order is known to belong to some owner. What only may
    /// is no reason to leave a row or a trade out where it would prove that
    /// an order was placed.
    fn known_owned(&self, order_id: &str) -> bool {
        self.owned.lock().contains(order_id)
    }
}

/// An owner of orders: folds a book read into its own state.
#[async_trait::async_trait]
pub trait OrderOwner: Send + Sync {
    fn name(&self) -> &'static str;
    /// Whether this owner holds working or unconfirmed orders in `mode`
    /// (a pass reads a destination's book only when someone does). Asked
    /// on the blocking pool; unknown counts as yes.
    fn has_open_orders(&self, mode: RunMode) -> bool;
    /// Which of these broker order ids are already this owner's orders, or
    /// why that cannot be told. Asked on the blocking pool, once per book
    /// read. Not told, none of them is matched to another owner's placement,
    /// and none counts as another order's either (`owners::owned`).
    fn owned_among(&self, order_ids: &[String]) -> crate::error::Result<HashSet<String>>;
    /// Fold one book read. Returns how many unconfirmed placements are
    /// still unresolved, or why this owner's own orders could not be read
    /// (then nothing of them was settled, and the destination's gap stays
    /// open).
    async fn reconcile(&self, mode: RunMode, book: &BookSnapshot) -> crate::error::Result<usize>;
    /// The order book of `mode` could not be read in this pass. For an owner
    /// that can tell by other means what became of its orders.
    async fn book_unread(&self, _mode: RunMode) {}
    /// Live unconfirmed orders held for the trader's decision (P0-3).
    fn held_orders(&self) -> Vec<HeldOrder> {
        Vec::new()
    }
    /// Why the held order `id` cannot be marked as not placed yet, whatever
    /// the broker's books show: its request is still on its way, or the
    /// broker accepted it meanwhile.
    fn not_placed_refusal(&self, _id: &str) -> Option<String> {
        None
    }
    /// The trader says the held order `id` was not placed: release its
    /// claim and manage the position again. `Ok(false)` when `id` is not
    /// one of this owner's held orders; `Err` is a trader-facing refusal.
    async fn confirm_not_placed(&self, _id: &str) -> Result<bool, String> {
        Ok(false)
    }
}

/// What a confirmed absence lets the owner do.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Absence {
    /// Not yet confirmed: keep waiting.
    Wait,
    /// Settle it as never placed and release the claim.
    NotPlaced,
    /// Live: keep the claim. `alert` is true the first time, when the owner
    /// raises its critical alert.
    Hold { alert: bool },
}

/// Who may open new exposure right now.
pub trait EntryGate: Send + Sync {
    /// A trader-facing refusal while new entries must wait.
    fn entry_refusal(&self, mode: RunMode) -> Option<String>;
}

// ------------------------------------------------------------ the service

/// What the health alert for lost order facts should do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FactAlert {
    /// An order fact may have been lost (a critical delivery dropped or
    /// failed, the relay fell behind).
    Raised(GapCause),
    /// Every gap is repaired.
    Resolved,
    /// A Live unconfirmed order is held for the trader (P0-3): trader text.
    Held(String),
    /// No unconfirmed order is left.
    HeldResolved,
}

/// Where fact alerts go (the health alert table in the app).
pub type AlertSink = Arc<dyn Fn(FactAlert) + Send + Sync>;

/// Counters health reads.
#[derive(Debug, Default)]
pub struct ReconcileStats {
    pub passes: AtomicU64,
    pub book_reads: AtomicU64,
    pub book_read_failures: AtomicU64,
    /// Books read while the Live session changed, so whose they were is not
    /// known: nothing was settled from them.
    pub book_reads_discarded: AtomicU64,
    pub gaps_opened: AtomicU64,
    pub gaps_closed: AtomicU64,
    pub unresolved: AtomicU64,
    /// Passes asked for at once (an uncertain placement was just recorded).
    pub requested: AtomicU64,
}

pub struct OrderReconciler {
    gateway: Arc<dyn OrderGateway>,
    clock: Arc<dyn Clock>,
    bus: Option<Arc<EventBus>>,
    owners: RwLock<Vec<Arc<dyn OrderOwner>>>,
    gaps: Mutex<[Option<Gap>; 2]>,
    gap_seq: AtomicU64,
    wake: Notify,
    task: Mutex<Option<JoinHandle<()>>>,
    /// Stopped for good (shutdown).
    stopped: std::sync::atomic::AtomicBool,
    /// OpenAlgo is closing: a book still being read is not waited for.
    closing: CancellationToken,
    /// One pass at a time.
    pass_lock: tokio::sync::Mutex<()>,
    first_seen: Mutex<seen::FirstSeen>,
    pub stats: ReconcileStats,
    /// Order-feed status streams a reconnect is detected on.
    feeds: Mutex<Vec<tokio::sync::watch::Receiver<crate::websocket::FeedStatus>>>,
    alert_sink: std::sync::OnceLock<AlertSink>,
    /// A fact-loss alert is raised and not yet resolved.
    alerting: std::sync::atomic::AtomicBool,
    /// A held-order alert is raised and not yet resolved.
    held_alerting: Arc<std::sync::atomic::AtomicBool>,
    /// The bus's fact-loss count already acted on (survives a restart).
    gaps_seen: AtomicU64,
    /// Of those, the relay's.
    relays_seen: AtomicU64,
}

impl OrderReconciler {
    pub fn new(
        gateway: Arc<dyn OrderGateway>,
        clock: Arc<dyn Clock>,
        bus: Option<Arc<EventBus>>,
    ) -> Arc<Self> {
        Arc::new(Self {
            gateway,
            clock,
            bus,
            owners: RwLock::new(Vec::new()),
            gaps: Mutex::new([None, None]),
            gap_seq: AtomicU64::new(0),
            wake: Notify::new(),
            task: Mutex::new(None),
            stopped: std::sync::atomic::AtomicBool::new(false),
            closing: CancellationToken::new(),
            pass_lock: tokio::sync::Mutex::new(()),
            first_seen: Mutex::default(),
            stats: ReconcileStats::default(),
            feeds: Mutex::new(Vec::new()),
            alert_sink: std::sync::OnceLock::new(),
            alerting: std::sync::atomic::AtomicBool::new(false),
            held_alerting: Arc::new(std::sync::atomic::AtomicBool::new(false)),
            gaps_seen: AtomicU64::new(0),
            relays_seen: AtomicU64::new(0),
        })
    }

    /// The held-order alert a pass hands its owners.
    fn held_alert(&self) -> HeldAlert {
        let sink = self.alert_sink.get().cloned();
        let flag = self.held_alerting.clone();
        Arc::new(move |message: String| {
            flag.store(true, Ordering::SeqCst);
            if let Some(s) = &sink {
                s(FactAlert::Held(message));
            }
        })
    }

    /// Send fact-loss alerts here (set once, by the app).
    pub fn set_alert_sink(&self, sink: AlertSink) {
        let _ = self.alert_sink.set(sink);
    }

    /// An order fact may have been lost: raise the health alert and open a
    /// gap for each destination someone holds orders in.
    pub async fn report_fact_loss(&self, relay: bool) {
        let cause = if relay {
            GapCause::RelayLagged
        } else {
            GapCause::EventLoss
        };
        if let Some(sink) = self.alert_sink.get() {
            self.alerting.store(true, Ordering::SeqCst);
            sink(FactAlert::Raised(cause));
        }
        if relay {
            // The broker relay carries Live updates only.
            self.open_gap(RunMode::Live, cause).await;
        } else {
            for m in MODES {
                self.open_gap(m, cause).await;
            }
        }
    }

    /// Add an owner of orders. Owners hold their module weakly, so this
    /// keeps nothing alive.
    pub fn register(&self, owner: Arc<dyn OrderOwner>) {
        self.owners.write().push(owner);
    }

    /// Watch an order-carrying feed: every connect opens a Live gap.
    pub fn watch_feed(&self, rx: tokio::sync::watch::Receiver<crate::websocket::FeedStatus>) {
        self.feeds.lock().push(rx);
    }

    fn owners(&self) -> Vec<Arc<dyn OrderOwner>> {
        self.owners.read().clone()
    }

    /// Open a gap for one destination (or keep the open one) and reconcile
    /// at once. A destination where nobody holds a working or unconfirmed
    /// order has nothing a lost fact could belong to: no gap, only a pass.
    pub async fn open_gap(&self, mode: RunMode, cause: GapCause) {
        if !owners::any_holding(&self.owners(), mode).await {
            self.wake.notify_one();
            return;
        }
        let seq = self.gap_seq.fetch_add(1, Ordering::SeqCst) + 1;
        let now = self.clock.now();
        {
            let mut g = self.gaps.lock();
            let s = &mut g[slot(mode)];
            match s {
                Some(open) => {
                    // A later fault: the pass that closes it must start after.
                    open.seq = seq;
                }
                None => {
                    self.stats.gaps_opened.fetch_add(1, Ordering::Relaxed);
                    tracing::warn!(
                        "Order facts for {} may be incomplete ({}); reconciling with the broker's order book",
                        mode.as_str(),
                        cause.as_str()
                    );
                    *s = Some(Gap {
                        cause,
                        since: now,
                        seq,
                    });
                }
            }
        }
        self.wake.notify_one();
    }

    /// Open gaps, for health: `(mode, cause, since)`.
    pub fn open_gaps(&self) -> Vec<(RunMode, GapCause, DateTime<Utc>)> {
        let g = self.gaps.lock();
        MODES
            .iter()
            .filter_map(|m| g[slot(*m)].as_ref().map(|x| (*m, x.cause, x.since)))
            .collect()
    }

    pub fn gap_open(&self, mode: RunMode) -> bool {
        self.gaps.lock()[slot(mode)].is_some()
    }

    /// Ask for a pass now (an uncertain placement was just recorded).
    pub fn request_pass(&self) {
        self.stats.requested.fetch_add(1, Ordering::Relaxed);
        self.wake.notify_one();
    }

    /// One pass: per destination with open orders, one book read, folded
    /// by every owner. Closes a destination's gap when its read succeeded
    /// (or nobody held anything there).
    pub async fn pass(&self) -> Value {
        let _one = self.pass_lock.lock().await;
        let seq_at_start = self.gap_seq.load(Ordering::SeqCst);
        self.stats.passes.fetch_add(1, Ordering::Relaxed);
        let owners = self.owners();
        let holding = owners::holding(&owners).await;
        let mut report = serde_json::Map::new();
        let mut unresolved_total = 0usize;
        for mode in MODES {
            let holders = &holding[slot(mode)];
            let read_ok = if holders.is_empty() {
                true
            } else {
                self.stats.book_reads.fetch_add(1, Ordering::Relaxed);
                let tags = self.gateway.reports_order_tags(mode);
                let session = self.session_of(mode);
                let read = tokio::select! {
                    biased;
                    _ = self.closing.cancelled() => Err("OpenAlgo is closing".into()),
                    read = self.gateway.order_book_read(mode) => read,
                };
                match read {
                    // The session changed during the read: whose book it is
                    // is not known, so nothing is settled from it.
                    Ok(_) if self.session_changed(mode, &session) => false,
                    Ok(read) => {
                        let book = BookSnapshot::new(read.rows, self.clock.now())
                            .with_unread(read.unread)
                            .with_tags(tags)
                            .with_source(self.gateway.clone(), mode)
                            .with_held_alert(self.held_alert())
                            .with_session(session)
                            .noted_in(&mut self.first_seen.lock(), mode);
                        let book = book.owned_by(&owners).await;
                        let (unresolved, folded) = owners::fold(holders, mode, &book).await;
                        unresolved_total += unresolved;
                        folded
                    }
                    Err(e) => {
                        self.stats
                            .book_read_failures
                            .fetch_add(1, Ordering::Relaxed);
                        tracing::warn!(
                            "Order book for {} could not be read to reconcile open orders: {}",
                            mode.as_str(),
                            e
                        );
                        if !self.closing.is_cancelled() {
                            owners::book_unread(holders, mode).await;
                        }
                        false
                    }
                }
            };
            if read_ok {
                let closed = {
                    let mut g = self.gaps.lock();
                    let s = &mut g[slot(mode)];
                    if s.as_ref().is_some_and(|x| x.seq <= seq_at_start) {
                        s.take()
                    } else {
                        None
                    }
                };
                if let Some(gap) = closed {
                    self.stats.gaps_closed.fetch_add(1, Ordering::Relaxed);
                    tracing::info!(
                        "Order facts for {} reconciled after {} (open {} s)",
                        mode.as_str(),
                        gap.cause.as_str(),
                        (self.clock.now() - gap.since).num_seconds()
                    );
                }
            }
            report.insert(
                mode.as_str().into(),
                json!({"owners": holders.len(), "read": read_ok}),
            );
        }
        self.stats
            .unresolved
            .store(unresolved_total as u64, Ordering::Relaxed);
        report.insert("unresolved".into(), json!(unresolved_total));
        let all_closed = self.gaps.lock().iter().all(Option::is_none);
        if all_closed && self.alerting.swap(false, Ordering::SeqCst) {
            if let Some(sink) = self.alert_sink.get() {
                sink(FactAlert::Resolved);
            }
        }
        // Every held order settled (found, released or confirmed). Read
        // from the owners, never from this pass's count: a pass whose book
        // read failed settled nothing (review P2-1).
        if owners::none_held(&owners).await && self.held_alerting.swap(false, Ordering::SeqCst) {
            if let Some(sink) = self.alert_sink.get() {
                sink(FactAlert::HeldResolved);
            }
        }
        Value::Object(report)
    }

    /// Health's view: open gaps, the counters, and whether management is
    /// degraded right now.
    pub fn health(&self) -> Value {
        let gaps: Vec<Value> = self
            .open_gaps()
            .into_iter()
            .map(|(m, c, since)| {
                json!({"mode": m.as_str(), "cause": c.as_str(), "since": since.to_rfc3339()})
            })
            .collect();
        let s = &self.stats;
        json!({
            "status": if gaps.is_empty() { "pass" } else { "fail" },
            "gaps": gaps,
            "running": self.is_running(),
            "passes": s.passes.load(Ordering::Relaxed),
            "book_reads": s.book_reads.load(Ordering::Relaxed),
            "book_read_failures": s.book_read_failures.load(Ordering::Relaxed),
            "book_reads_discarded": s.book_reads_discarded.load(Ordering::Relaxed),
            "gaps_opened": s.gaps_opened.load(Ordering::Relaxed),
            "gaps_closed": s.gaps_closed.load(Ordering::Relaxed),
            "unconfirmed_orders": s.unresolved.load(Ordering::Relaxed),
        })
    }

    // ------------------------------------------------------------ lifecycle

    /// Start the owned task (idempotent; never once stopped).
    pub fn start(self: &Arc<Self>) {
        let mut task = self.task.lock();
        if self.stopped.load(Ordering::SeqCst) || task.as_ref().is_some_and(|t| !t.is_finished()) {
            return;
        }
        let weak = Arc::downgrade(self);
        let bus = self.bus.clone();
        // Clones: the feeds outlive a restart.
        let mut feeds: Vec<_> = self.feeds.lock().iter().cloned().collect();
        *task = Some(tokio::spawn(async move {
            let mut tick = tokio::time::interval(PASS_INTERVAL);
            tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
            loop {
                let Some(me) = weak.upgrade() else { break };
                let lost = async {
                    match &bus {
                        Some(b) => b.gap_notified().await,
                        None => std::future::pending().await,
                    }
                };
                let reconnect = feed_connected(&mut feeds);
                tokio::select! {
                    _ = tick.tick() => {}
                    _ = me.wake.notified() => {}
                    _ = lost => {}
                    _ = reconnect => {
                        me.open_gap(RunMode::Live, GapCause::OrderFeedReconnected).await;
                    }
                }
                if let Some(b) = &bus {
                    // Kept on the reconciler, not in this task: a loss
                    // reported while a restart was under way is still seen.
                    // The relay count is read first: a loss counted in the
                    // total but not yet as relay reads as an event loss,
                    // which opens both destinations' gaps.
                    let relay = b.relay_loss_count();
                    let total = b.gap_count();
                    let new_relay =
                        relay.saturating_sub(me.relays_seen.swap(relay, Ordering::SeqCst));
                    let new_total =
                        total.saturating_sub(me.gaps_seen.swap(total, Ordering::SeqCst));
                    if new_total > new_relay {
                        me.report_fact_loss(false).await;
                    }
                    if new_relay > 0 {
                        me.report_fact_loss(true).await;
                    }
                }
                me.pass().await;
                drop(me);
            }
        }));
    }

    /// A quit: no pass begins any more, and what the one running now found
    /// in a book is acted on, until `deadline`: it can be sending the exits
    /// of a pending stop.
    pub(crate) async fn finish(&self, deadline: tokio::time::Instant) {
        self.stopped.store(true, Ordering::SeqCst);
        self.closing.cancel();
        // The lock is fair: it comes after the running pass and before any
        // later one, which the abort then ends while it waits for it.
        let idle = tokio::time::timeout_at(deadline, self.pass_lock.lock()).await;
        if idle.is_err() {
            tracing::warn!(
                "The check of the broker's order book did not finish in time at shutdown"
            );
        }
        self.abort();
    }

    /// Abort the owned task for good (shutdown). A session change already on
    /// the bus is handled after this and must not start it again.
    pub fn stop(&self) {
        self.stopped.store(true, Ordering::SeqCst);
        self.abort();
    }

    fn abort(&self) {
        if let Some(t) = self.task.lock().take() {
            t.abort();
        }
    }

    /// A broker session changed (logout, switch, sign-in): abort any pass in
    /// flight so it cannot apply the old session's facts, and start again.
    pub fn restart(self: &Arc<Self>) {
        self.abort();
        self.start();
    }

    pub fn is_running(&self) -> bool {
        self.task.lock().as_ref().is_some_and(|t| !t.is_finished())
    }
}

impl EntryGate for OrderReconciler {
    fn entry_refusal(&self, mode: RunMode) -> Option<String> {
        self.gap_open(mode).then(|| ENTRIES_PAUSED.to_string())
    }
}

/// Resolves when any watched feed reports Connected; pending otherwise.
async fn feed_connected(feeds: &mut [tokio::sync::watch::Receiver<crate::websocket::FeedStatus>]) {
    if feeds.is_empty() {
        return std::future::pending().await;
    }
    let futs = feeds.iter_mut().map(|rx| {
        Box::pin(async move {
            loop {
                if rx.changed().await.is_err() {
                    return std::future::pending::<()>().await;
                }
                if matches!(
                    *rx.borrow_and_update(),
                    crate::websocket::FeedStatus::Connected { .. }
                ) {
                    return;
                }
            }
        })
    });
    futures_util::future::select_all(futs).await;
}

/// Restarts the reconciler on broker session changes and opens a Live gap
/// when a session starts.
struct Lifecycle {
    reconciler: Weak<OrderReconciler>,
}

#[async_trait::async_trait]
impl Subscriber for Lifecycle {
    fn name(&self) -> &'static str {
        "order-reconciler"
    }

    fn topics(&self) -> Vec<Topic> {
        vec![Topic::BrokerConnected, Topic::BrokerSessionEnded]
    }

    async fn handle(&self, event: Arc<Event>) {
        let Some(r) = self.reconciler.upgrade() else {
            return;
        };
        match event.as_ref() {
            Event::BrokerConnected { .. } => {
                // Fills may have happened while signed out: read the book
                // now. The order feed's own connect opens a gap if anything
                // is held.
                r.restart();
                r.wake.notify_one();
            }
            Event::BrokerSessionEnded { .. } => r.restart(),
            _ => {}
        }
    }
}

/// Subscribe the reconciler's lifecycle on the bus.
pub fn register(bus: &EventBus, reconciler: &Arc<OrderReconciler>) {
    bus.subscribe(
        Arc::new(Lifecycle {
            reconciler: Arc::downgrade(reconciler),
        }),
        Lane::Critical,
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::brokers::types::{Standing, TiedBy};
    use chrono::TimeZone;
    use std::collections::HashSet;

    fn row(
        id: &str,
        symbol: &str,
        action: &str,
        qty: i64,
        tag: Option<&str>,
        ts: &str,
    ) -> BookOrder {
        BookOrder {
            order_id: id.into(),
            symbol: symbol.into(),
            exchange: "NFO".into(),
            action: action.into(),
            quantity: qty,
            product: "NRML".into(),
            status: "complete".into(),
            filled_quantity: qty,
            average_price: 100.0,
            client_tag: tag.map(str::to_string),
            row: json!({"orderid": id, "timestamp": ts}),
            ..Default::default()
        }
    }

    fn u<'a>(tag: Option<&'a str>) -> Unconfirmed<'a> {
        Unconfirmed {
            symbol: "NIFTY24500CE",
            exchange: "NFO",
            action: "BUY",
            quantity: 75,
            product: Some("NRML"),
            client_tag: tag,
            placed_at: Some(Utc.with_ymd_and_hms(2026, 10, 7, 4, 30, 0).unwrap()),
            ..Default::default()
        }
    }

    #[test]
    fn a_tag_finds_exactly_its_order() {
        let book = vec![
            row("1", "NIFTY24500CE", "BUY", 75, Some("oaother"), ""),
            row("2", "NIFTY24500CE", "BUY", 75, Some("oamine"), ""),
        ];
        assert_eq!(
            find_placed(&book, &u(Some("oamine")), &|_| false, true),
            Found::Order(&book[1])
        );
        assert_eq!(
            find_placed(&book, &u(Some("oamissing")), &|_| false, true),
            Found::Absent
        );
    }

    /// A crypto broker's rows say NRML whatever the order was sent as: its
    /// order is found, and its position counted, by the contract alone.
    #[test]
    fn a_crypto_order_is_found_whatever_product_the_book_names() {
        let mut sent = u(None);
        (sent.symbol, sent.exchange, sent.product) = ("BTCUSDFUT", "CRYPTO", Some("MIS"));
        let mut shown = row("1", "BTCUSDFUT", "BUY", 75, None, "2026-10-07 10:00:02");
        shown.exchange = "CRYPTO".into();
        let book = vec![shown];
        assert_eq!(
            find_placed(&book, &sent, &|_| false, false),
            Found::Order(&book[0])
        );
        let c = Corroboration::from_books(
            &Value::Null,
            &json!({"data": [{"symbol": "BTCUSDFUT", "exchange": "CRYPTO", "product": "NRML",
                              "quantity": 75}]}),
        );
        assert_eq!(c.net("BTCUSDFUT", "CRYPTO", Some("MIS")), Some(75));
    }

    /// P1-4: whether tags decide is the broker's capability, never the
    /// rows'. A broker that reports tags: only the tag matches, even when
    /// the rows carry none. One that does not: the order fields decide,
    /// and a row with another order's tag is never taken.
    #[test]
    fn tags_follow_the_broker_capability_not_the_rows() {
        let untagged = vec![row(
            "1",
            "NIFTY24500CE",
            "BUY",
            75,
            None,
            "2026-10-07 10:00:02",
        )];
        assert_eq!(
            find_placed(&untagged, &u(Some("oamine")), &|_| false, true),
            Found::Absent,
            "a tagging broker's untagged row is not this order"
        );
        assert_eq!(
            find_placed(&untagged, &u(Some("oamine")), &|_| false, false),
            Found::Order(&untagged[0]),
            "a broker without tags: the fields decide"
        );
        let foreign = vec![row(
            "2",
            "NIFTY24500CE",
            "BUY",
            75,
            Some("oaother"),
            "2026-10-07 10:00:02",
        )];
        assert_eq!(
            find_placed(&foreign, &u(None), &|_| false, false),
            Found::Absent,
            "another order's tag"
        );
        assert_eq!(
            find_placed(&foreign, &u(Some("oamine")), &|_| false, false),
            Found::Absent
        );
    }

    /// "Not placed" is refused while the book may show the order. The tag of
    /// an order that kept none is not known, so a row's tag proves nothing;
    /// one that kept its tag is told from every other by it.
    #[test]
    fn a_row_may_be_an_order_whatever_tag_it_shows_unless_the_orders_own_is_known() {
        let shown = |tag| row("1", "NIFTY24500CE", "BUY", 75, tag, "2026-10-07 10:00:02");
        let free = |_: &str| false;
        for tag in [None, Some("oamine")] {
            let book = [shown(tag)];
            assert!(may_be_placed(&book, &u(None), &free), "{tag:?}");
            assert!(may_be_placed(&book, &u(Some("oamine")), &free), "{tag:?}");
            let owned = |id: &str| id == "1";
            assert!(!may_be_placed(&book, &u(None), &owned), "another owner's");
        }
        let other = [shown(Some("oaother"))];
        assert!(may_be_placed(&other, &u(None), &free));
        assert!(!may_be_placed(&other, &u(Some("oamine")), &free));

        // Changed at the broker, or placed before this order, by its details.
        let mut changed = shown(Some("oamine"));
        changed.quantity = 150;
        let changed = [changed];
        assert!(!may_be_placed(&changed, &u(None), &free));
        assert!(may_be_placed(&changed, &u(Some("oamine")), &free));
        let mut earlier = shown(Some("oaother"));
        earlier.row = json!({"timestamp": "2026-10-07 09:58:30"});
        assert!(!may_be_placed(&[earlier], &u(None), &free));
    }

    /// A row with a tag that was refused or taken back before any of it
    /// filled is no reason to refuse "Not placed", unless its tag says that
    /// it is the order. One that filled in part is, and so is one without a
    /// tag: not every broker says "rejected" only of an order that ended.
    #[test]
    fn a_tagged_row_that_ended_without_a_fill_does_not_keep_an_order_held() {
        let free = |_: &str| false;
        let shown = |status: &str, filled, tag| {
            let mut r = row("1", "NIFTY24500CE", "BUY", 75, tag, "2026-10-07 10:00:02");
            r.status = status.into();
            r.filled_quantity = filled;
            [r]
        };
        for status in ["rejected", "cancelled", "canceled", "expired"] {
            let other = Some("oaother");
            assert!(!may_be_placed(&shown(status, 0, other), &u(None), &free));
            assert!(may_be_placed(&shown(status, 25, other), &u(None), &free));
            for tag in [None, Some("")] {
                assert!(may_be_placed(&shown(status, 0, tag), &u(None), &free));
            }
            // As an XTS adapter reports a row with one of OpenAlgo's tags.
            let mut tied = shown(status, 0, Some("oaother"));
            tied[0].standing = Standing::Tied(TiedBy::Tag);
            assert!(!may_be_placed(&tied, &u(None), &free), "{status}");
            let mine = u(Some("oamine"));
            assert!(may_be_placed(&shown(status, 0, None), &mine, &free));
            assert!(may_be_placed(
                &shown(status, 0, mine.client_tag),
                &mine,
                &free
            ));
        }
        for status in ["open", "trigger pending", "complete"] {
            assert!(may_be_placed(
                &shown(status, 0, Some("oaother")),
                &u(None),
                &free
            ));
        }
    }

    /// A 75 BUY that HDFC Sky shows with this status, as the reconciler
    /// reads it.
    fn at_hdfcsky(status: &str) -> BookOrder {
        use crate::brokers::common::symbols::SymbolResolver;
        use crate::brokers::types::TaggedOrder;
        let shown = json!({
            "oms_order_id": "1", "order_status": status, "exchange": "NFO",
            "trading_symbol": "NIFTY24500CE", "order_side": "BUY", "order_type": "MARKET",
            "product": "NRML", "quantity": 75, "filled_quantity": 0, "pending_quantity": 75,
        });
        let order = crate::brokers::hdfcsky::mapping::map_order(&shown, &SymbolResolver::new());
        assert_eq!(
            (order.status.as_str(), order.filled_quantity),
            ("rejected", 0)
        );
        BookOrder::from_tagged(TaggedOrder::shown_as(order, status), &[]).unwrap()
    }

    /// HDFC Sky's word for a cancel it refused reads as rejected, as on the
    /// web, but the order works on: it may be the one, so it stays held.
    #[test]
    fn an_order_whose_cancel_was_refused_keeps_an_order_held() {
        let book = [at_hdfcsky("CANCEL_REJECTED")];
        assert!(may_be_placed(&book, &u(None), &|_| false));
    }

    /// P1-4: a row whose time cannot be read could be any earlier order of
    /// the same fields; it is never bound to an unconfirmed placement.
    #[test]
    fn a_row_with_an_unreadable_time_is_never_taken() {
        for ts in ["", "10:00:03", "not a time"] {
            let book = vec![row("1", "NIFTY24500CE", "BUY", 75, None, ts)];
            assert_eq!(
                find_placed(&book, &u(None), &|_| false, false),
                Found::Absent,
                "timestamp {:?}",
                ts
            );
        }
    }

    /// Never taken for the order, such a row may still be it, so the trader's
    /// "Not placed" is refused while it is there.
    #[test]
    fn a_row_with_an_unreadable_time_may_be_the_order() {
        let free = |_: &str| false;
        let owned = |id: &str| id == "1";
        for ts in ["", "10:00:03", "not a time"] {
            let shown = |tag| [row("1", "NIFTY24500CE", "BUY", 75, tag, ts)];
            assert!(may_be_placed(&shown(None), &u(None), &free), "{ts:?}");
            assert!(!may_be_placed(&shown(None), &u(None), &owned), "{ts:?}");
            let other = shown(Some("oaother"));
            assert!(may_be_placed(&other, &u(None), &free), "{ts:?}");
            assert!(!may_be_placed(&other, &u(Some("oamine")), &free), "{ts:?}");
        }
    }

    /// P1-4: a row more than TIMESTAMP_SLACK_SECS before the placement is
    /// an earlier order (the slack was 120 s).
    #[test]
    fn an_earlier_order_inside_the_old_slack_is_not_taken() {
        // Placed at 10:00:00 IST; this row is from 09:58:30.
        let book = vec![row(
            "1",
            "NIFTY24500CE",
            "BUY",
            75,
            None,
            "2026-10-07 09:58:30",
        )];
        assert_eq!(
            find_placed(&book, &u(None), &|_| false, false),
            Found::Absent
        );
    }

    /// P1-4: the order's shape must match: price type (a MARKET order may
    /// show as LIMIT after market protection, an SL-M as SL), limit price
    /// and trigger price.
    #[test]
    fn the_order_shape_must_match() {
        let shaped = |pricetype: &str, price: f64, trigger: f64| {
            let mut r = row("1", "NIFTY24500CE", "BUY", 75, None, "2026-10-07 10:00:02");
            r.pricetype = pricetype.into();
            r.price = price;
            r.trigger_price = trigger;
            vec![r]
        };
        let sent = |pricetype: &'static str, price: f64, trigger: f64| Unconfirmed {
            pricetype: Some(pricetype),
            price: Some(price),
            trigger_price: Some(trigger),
            ..u(None)
        };
        let found = |book: &[BookOrder], s: &Unconfirmed<'_>| {
            matches!(find_placed(book, s, &|_| false, false), Found::Order(_))
        };
        assert!(found(
            &shaped("LIMIT", 100.0, 0.0),
            &sent("LIMIT", 100.0, 0.0)
        ));
        assert!(!found(
            &shaped("LIMIT", 101.0, 0.0),
            &sent("LIMIT", 100.0, 0.0)
        ));
        assert!(!found(&shaped("SL", 99.0, 98.0), &sent("MARKET", 0.0, 0.0)));
        assert!(found(
            &shaped("LIMIT", 104.5, 0.0),
            &sent("MARKET", 0.0, 0.0)
        ));
        assert!(found(&shaped("SL", 99.0, 98.0), &sent("SL-M", 0.0, 98.0)));
        assert!(!found(&shaped("SL-M", 0.0, 97.0), &sent("SL-M", 0.0, 98.0)));
        assert!(!found(
            &shaped("LIMIT", 100.0, 0.0),
            &sent("SL", 100.0, 98.0)
        ));
        // A book that does not say the type is not compared.
        assert!(found(&shaped("", 0.0, 0.0), &sent("LIMIT", 100.0, 0.0)));
    }

    #[test]
    fn without_a_tag_owned_and_older_orders_are_never_taken() {
        // 10:00 IST is 04:30 UTC: the placement time.
        let book = vec![
            row(
                "old",
                "NIFTY24500CE",
                "BUY",
                75,
                None,
                "2026-10-07 09:15:00",
            ),
            row(
                "owned",
                "NIFTY24500CE",
                "BUY",
                75,
                None,
                "2026-10-07 10:00:01",
            ),
            row(
                "new",
                "NIFTY24500CE",
                "BUY",
                75,
                None,
                "2026-10-07 10:00:02",
            ),
            row(
                "other",
                "NIFTY24500CE",
                "SELL",
                75,
                None,
                "2026-10-07 10:00:02",
            ),
        ];
        let found = find_placed(&book, &u(None), &|id| id == "owned", false);
        assert_eq!(found, Found::Order(&book[2]));
        // Two unowned candidates: never a guess.
        let found = find_placed(&book, &u(None), &|_| false, false);
        assert_eq!(found, Found::Ambiguous(2));
    }

    // ------------------------------------------------------------ service

    use crate::strategy::dispatch::{Book, DispatchResult, OrderPayload, OrderStatusResult};
    use std::sync::atomic::AtomicBool;

    #[derive(Default)]
    struct Gw {
        reads: AtomicU64,
        /// Never answers a read.
        hangs: AtomicBool,
    }

    #[async_trait::async_trait]
    impl OrderGateway for Gw {
        async fn place(&self, _: RunMode, _: &OrderPayload) -> DispatchResult {
            DispatchResult::refused("unused")
        }
        async fn cancel(&self, _: RunMode, _: &str) -> DispatchResult {
            DispatchResult::refused("unused")
        }
        async fn order_status(&self, _: RunMode, _: &str) -> OrderStatusResult {
            OrderStatusResult::default()
        }
        fn authorised(&self, _: RunMode) -> Result<(), String> {
            Ok(())
        }
        fn broker_name(&self, _: RunMode) -> String {
            "fake".into()
        }
        async fn book(&self, _: RunMode, _: Book) -> Result<Value, Value> {
            self.reads.fetch_add(1, Ordering::SeqCst);
            if self.hangs.load(Ordering::SeqCst) {
                std::future::pending::<()>().await;
            }
            Ok(json!({"status": "success", "data": {"orders": []}}))
        }
        async fn ltp(&self, _: &str, _: &str) -> Result<f64, String> {
            Err("unused".into())
        }
    }

    #[derive(Default)]
    struct Holder {
        holds: AtomicBool,
        /// Also holds Sandbox orders.
        sandbox: AtomicBool,
        /// Cannot say which orders are its own.
        unread: AtomicBool,
        folds: AtomicU64,
    }

    #[async_trait::async_trait]
    impl OrderOwner for Holder {
        fn name(&self) -> &'static str {
            "holder"
        }
        fn has_open_orders(&self, mode: RunMode) -> bool {
            match mode {
                RunMode::Live => self.holds.load(Ordering::SeqCst),
                RunMode::Sandbox => self.sandbox.load(Ordering::SeqCst),
            }
        }
        fn owned_among(&self, _: &[String]) -> crate::error::Result<HashSet<String>> {
            match self.unread.load(Ordering::SeqCst) {
                true => Err(crate::error::AppError::Internal("not read".into())),
                false => Ok(HashSet::new()),
            }
        }
        async fn reconcile(&self, _: RunMode, _: &BookSnapshot) -> crate::error::Result<usize> {
            self.folds.fetch_add(1, Ordering::SeqCst);
            Ok(0)
        }
    }

    async fn until(f: impl Fn() -> bool) -> bool {
        for _ in 0..400 {
            if f() {
                return true;
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        false
    }

    /// A quit waits for what a pass does with a book, not for a broker that
    /// does not answer the read; and no pass begins after it.
    #[tokio::test]
    async fn a_quit_does_not_wait_for_a_book_still_being_read() {
        let gw = Arc::new(Gw::default());
        gw.hangs.store(true, Ordering::SeqCst);
        let clock =
            crate::clock::ManualClock::new(Utc.with_ymd_and_hms(2026, 10, 7, 4, 30, 0).unwrap());
        let r = OrderReconciler::new(gw.clone(), clock, None);
        let a = Arc::new(Holder::default());
        a.holds.store(true, Ordering::SeqCst);
        r.register(a.clone());
        r.start();
        assert!(until(|| gw.reads.load(Ordering::SeqCst) == 1).await);
        let quit = r.finish(tokio::time::Instant::now() + Duration::from_secs(60));
        let waited = tokio::time::timeout(Duration::from_secs(5), quit).await;
        assert!(waited.is_ok(), "the quit waits for the read");
        r.start();
        assert!(!r.is_running(), "started again");
        assert_eq!(a.folds.load(Ordering::SeqCst), 0);
    }

    /// ARCH-01: an order feed that reconnects may have missed fills: the
    /// destination is reconciled at once (one book read for every owner),
    /// and the gap closes with that read.
    #[tokio::test]
    async fn an_order_feed_reconnect_triggers_one_book_read_for_every_owner() {
        let gw = Arc::new(Gw::default());
        let clock =
            crate::clock::ManualClock::new(Utc.with_ymd_and_hms(2026, 10, 7, 4, 30, 0).unwrap());
        let r = OrderReconciler::new(gw.clone(), clock, None);
        let a = Arc::new(Holder::default());
        let b = Arc::new(Holder::default());
        a.holds.store(true, Ordering::SeqCst);
        b.holds.store(true, Ordering::SeqCst);
        r.register(a.clone());
        r.register(b.clone());
        let (tx, rx) = tokio::sync::watch::channel(crate::websocket::FeedStatus::Disconnected);
        r.watch_feed(rx);
        r.start();
        // The task's first pass (the interval's first tick).
        assert!(until(|| r.stats.passes.load(Ordering::SeqCst) >= 1).await);
        let reads = gw.reads.load(Ordering::SeqCst);
        let opened = r.stats.gaps_opened.load(Ordering::SeqCst);
        tx.send(crate::websocket::FeedStatus::Connected {
            broker: "zerodha".into(),
        })
        .unwrap();
        assert!(
            until(|| r.stats.gaps_closed.load(Ordering::SeqCst) > 0).await,
            "the reconnect's gap is repaired"
        );
        assert_eq!(r.stats.gaps_opened.load(Ordering::SeqCst), opened + 1);
        assert!(gw.reads.load(Ordering::SeqCst) > reads);
        // One read per pass, shared: both owners folded every read.
        assert_eq!(
            a.folds.load(Ordering::SeqCst),
            gw.reads.load(Ordering::SeqCst)
        );
        assert_eq!(
            b.folds.load(Ordering::SeqCst),
            gw.reads.load(Ordering::SeqCst)
        );
        assert!(!r.gap_open(RunMode::Live));
        r.stop();
        assert!(until(|| !r.is_running()).await);
    }

    /// A fact loss reported while the reconciler's task is being restarted
    /// (a broker session change) is still acted on by the new task.
    #[tokio::test]
    async fn a_loss_reported_across_a_restart_still_opens_a_gap() {
        let gw = Arc::new(Gw::default());
        let clock =
            crate::clock::ManualClock::new(Utc.with_ymd_and_hms(2026, 10, 7, 4, 30, 0).unwrap());
        let bus = Arc::new(EventBus::new());
        let r = OrderReconciler::new(gw, clock, Some(bus.clone()));
        let a = Arc::new(Holder::default());
        a.holds.store(true, Ordering::SeqCst);
        r.register(a);
        r.start();
        assert!(until(|| r.stats.passes.load(Ordering::SeqCst) >= 1).await);
        // The task is aborted (a restart under way) when the loss arrives.
        r.abort();
        bus.report_fact_loss(crate::events::bus::FactLoss::Event);
        r.start();
        assert!(
            until(|| r.stats.gaps_opened.load(Ordering::SeqCst) >= 1).await,
            "the new task acts on the loss"
        );
        r.stop();
    }

    /// A broker session change still on the bus at shutdown is handled
    /// after the reconciler has stopped: it must not start a task that
    /// outlives the app's state. Delivered straight to the subscriber, as
    /// the bus would deliver it late.
    #[tokio::test]
    async fn a_session_change_after_stop_does_not_start_it_again() {
        let gw = Arc::new(Gw::default());
        let clock =
            crate::clock::ManualClock::new(Utc.with_ymd_and_hms(2026, 10, 7, 4, 30, 0).unwrap());
        let r = OrderReconciler::new(gw, clock, Some(Arc::new(EventBus::new())));
        r.start();
        assert!(r.is_running());
        r.stop();
        let lifecycle = Lifecycle {
            reconciler: Arc::downgrade(&r),
        };
        let events = [
            Event::BrokerConnected {
                broker: "zerodha".into(),
                user_id: None,
            },
            Event::BrokerSessionEnded {
                reason: crate::events::SessionEndReason::Logout,
            },
        ];
        for event in events {
            lifecycle.handle(Arc::new(event)).await;
            assert!(!r.is_running(), "a stopped reconciler stays stopped");
        }
        r.start();
        assert!(!r.is_running(), "start after stop does nothing");
    }

    /// Review: an event loss and a relay lag seen in the same pass open
    /// both destinations' gaps (a relay lag alone opens Live only).
    #[tokio::test]
    async fn an_event_loss_and_a_relay_lag_in_one_pass_open_both_gaps() {
        let gw = Arc::new(Gw::default());
        let clock =
            crate::clock::ManualClock::new(Utc.with_ymd_and_hms(2026, 10, 7, 4, 30, 0).unwrap());
        let bus = Arc::new(EventBus::new());
        let r = OrderReconciler::new(gw, clock, Some(bus.clone()));
        let a = Arc::new(Holder::default());
        a.holds.store(true, Ordering::SeqCst);
        a.sandbox.store(true, Ordering::SeqCst);
        r.register(a);
        // Both reported before the task looks.
        bus.report_fact_loss(crate::events::bus::FactLoss::Event);
        bus.report_relay_lag(1);
        r.start();
        assert!(
            until(|| r.stats.gaps_opened.load(Ordering::SeqCst) >= 2).await,
            "Live and Sandbox gaps: {}",
            r.stats.gaps_opened.load(Ordering::SeqCst)
        );
        r.stop();
    }

    #[tokio::test]
    async fn nothing_held_means_no_gap_and_no_book_read() {
        let gw = Arc::new(Gw::default());
        let clock =
            crate::clock::ManualClock::new(Utc.with_ymd_and_hms(2026, 10, 7, 4, 30, 0).unwrap());
        let r = OrderReconciler::new(gw.clone(), clock, None);
        r.register(Arc::new(Holder::default()));
        r.open_gap(RunMode::Live, GapCause::EventLoss).await;
        assert!(!r.gap_open(RunMode::Live));
        assert!(r.entry_refusal(RunMode::Live).is_none());
        r.pass().await;
        assert_eq!(gw.reads.load(Ordering::SeqCst), 0);
    }

    /// P0-3: Live never releases on absence alone; Sandbox does once the
    /// absence is confirmed.
    #[tokio::test]
    async fn live_absence_holds_and_sandbox_absence_releases() {
        let t0 = Utc.with_ymd_and_hms(2026, 10, 7, 4, 30, 0).unwrap();
        let at = |s: i64| BookSnapshot::new(vec![], t0 + chrono::Duration::seconds(s));
        let order = u(None);
        let live = AbsenceTracker::new();
        let sandbox = AbsenceTracker::new();
        let mut verdicts = Vec::new();
        for i in 0..=ABSENT_READS {
            let b = at(i64::from(i) * ABSENT_SPAN_SECS);
            verdicts.push(live.judge("l", "7", RunMode::Live, &b, &order).await);
            let s = sandbox.judge("s", "8", RunMode::Sandbox, &b, &order).await;
            if i + 1 < ABSENT_READS {
                assert_eq!(s, Absence::Wait);
            } else {
                assert_eq!(s, Absence::NotPlaced);
            }
        }
        let last = verdicts.len() - 1;
        assert_eq!(verdicts[last - 1], Absence::Hold { alert: true });
        assert_eq!(verdicts[last], Absence::Hold { alert: false });
        // Far past the window, but with nothing to corroborate it: held.
        assert_eq!(
            live.judge("l", "7", RunMode::Live, &at(LIVE_RELEASE_SECS * 10), &order)
                .await,
            Absence::Hold { alert: false }
        );
        let held = live.held();
        assert_eq!(held.len(), 1);
        assert_eq!(held[0].id, "7");
        assert_eq!(live.held_key("7").as_deref(), Some("l"));
        assert!(sandbox.held().is_empty());
        live.forget("l");
        assert!(live.held().is_empty());
    }

    /// An order is held after 20 seconds while its request may take 30, and
    /// its tag comes with the answer. From then on "Not placed" tells it from
    /// the others by the tag, and a later read without it changes nothing.
    #[tokio::test]
    async fn a_held_order_takes_the_tag_that_came_after_it_was_held() {
        let t0 = Utc.with_ymd_and_hms(2026, 10, 7, 4, 30, 0).unwrap();
        let live = AbsenceTracker::new();
        let free = |_: &str| false;
        let other = [row(
            "1",
            "NIFTY24500CE",
            "BUY",
            75,
            Some("oaother"),
            "2026-10-07 10:00:02",
        )];
        let mut changed = other.clone();
        changed[0].client_tag = Some("oamine".into());
        changed[0].quantity = 150;
        let mut may_be = Vec::new();
        for (i, tag) in [None, None, None, None, Some("oamine"), None]
            .into_iter()
            .enumerate()
        {
            let at = t0 + chrono::Duration::seconds(i as i64 * ABSENT_SPAN_SECS);
            let book = BookSnapshot::new(vec![], at);
            live.judge("l", "7", RunMode::Live, &book, &u(tag)).await;
            if let Some(held) = live.held().first() {
                let held = held.unconfirmed();
                may_be.push((
                    may_be_placed(&other, &held, &free),
                    may_be_placed(&changed, &held, &free),
                ));
            }
        }
        assert_eq!(may_be, [(true, false), (false, true), (false, true)]);
    }

    /// Review: a working order of the same instrument and side that the
    /// matcher did not take (its time cannot be read) blocks the automatic
    /// release, even with no trade and an unchanged position.
    #[tokio::test]
    async fn a_working_lookalike_in_the_book_blocks_the_automatic_release() {
        let t0 = Utc.with_ymd_and_hms(2026, 10, 7, 4, 30, 0).unwrap();
        let corr = Corroboration::from_books(
            &json!({"data": []}),
            &json!({"data": [{"symbol": "NIFTY24500CE", "exchange": "NFO", "product": "NRML", "quantity": 0}]}),
        );
        let at = |s: i64, rows: Vec<BookOrder>| {
            BookSnapshot::new(rows, t0 + chrono::Duration::seconds(s))
                .with_corroboration(corr.clone())
        };
        let mut working = row("9", "NIFTY24500CE", "BUY", 75, None, "");
        working.status = "open".into();
        // Shown as rejected: a cancel or a change was, the order works on
        // (scalping review A:X5).
        let refused = ["CANCEL_REJECTED", "MODIFY_REJECTED"].map(at_hdfcsky);
        let live = AbsenceTracker::new();
        // Flat before the order was sent, flat now.
        let order = Unconfirmed {
            net_before: Some(0),
            ..u(None)
        };
        for i in 0..=ABSENT_READS {
            let b = at(i64::from(i) * ABSENT_SPAN_SECS, vec![]);
            live.judge("l", "7", RunMode::Live, &b, &order).await;
        }
        let late = LIVE_RELEASE_SECS + 60;
        for shown in [working].into_iter().chain(refused) {
            let b = at(late, vec![shown]);
            assert_eq!(
                live.judge("l", "7", RunMode::Live, &b, &order).await,
                Absence::Hold { alert: false }
            );
        }
        // The order's own rejection holds nothing.
        let ended = vec![at_hdfcsky("REJECTED")];
        assert_eq!(
            live.judge("l", "7", RunMode::Live, &at(late + 30, ended), &order)
                .await,
            Absence::NotPlaced
        );
    }

    /// An order several rows could be is held, and those reads did not miss
    /// it: a book read empty for a moment long after does not release it.
    #[tokio::test]
    async fn an_unclear_order_is_not_released_by_a_short_absence_later() {
        let t0 = Utc.with_ymd_and_hms(2026, 10, 7, 4, 30, 0).unwrap();
        let flat = Corroboration::from_books(
            &json!({"data": []}),
            &json!({"data": [{"symbol": "NIFTY24500CE", "exchange": "NFO", "product": "NRML", "quantity": 0}]}),
        );
        let at = |s: i64| t0 + chrono::Duration::seconds(s);
        let live = AbsenceTracker::new();
        let order = Unconfirmed {
            net_before: Some(0),
            ..u(None)
        };
        assert!(live.hold("l", "7", &order, at(0)));
        let late = LIVE_RELEASE_SECS + 60;
        assert!(!live.hold("l", "7", &order, at(late)), "told once");
        for i in 1..=ABSENT_READS {
            let read = at(late + i64::from(i) * ABSENT_SPAN_SECS);
            let b = BookSnapshot::new(vec![], read).with_corroboration(flat.clone());
            let verdict = live.judge("l", "7", RunMode::Live, &b, &order).await;
            assert_ne!(verdict, Absence::NotPlaced);
        }
        assert_eq!(live.held()[0].since, at(0));
    }

    /// Review P1-2: a Live release needs the broker's position to be what
    /// the owner had before sending. An exit that filled before the first
    /// read (the position already moved) is never released, however long
    /// it stays absent and whatever the later reads show.
    #[tokio::test]
    async fn a_live_release_compares_with_the_position_before_sending() {
        let t0 = Utc.with_ymd_and_hms(2026, 10, 7, 4, 30, 0).unwrap();
        let positions = |q: i64| {
            Corroboration::from_books(
                &json!({"data": []}),
                &json!({"data": [{"symbol": "NIFTY24500CE", "exchange": "NFO", "product": "NRML", "quantity": q}]}),
            )
        };
        // Long 75 before a SELL 75 whose answer was lost; it filled, so the
        // book shows 0 from the first read on.
        let order = Unconfirmed {
            action: "SELL",
            net_before: Some(75),
            ..u(None)
        };
        let live = AbsenceTracker::new();
        let at = |s: i64, q: i64| {
            BookSnapshot::new(vec![], t0 + chrono::Duration::seconds(s))
                .with_corroboration(positions(q))
        };
        for i in 0..=ABSENT_READS {
            let b = at(i64::from(i) * ABSENT_SPAN_SECS, 0);
            live.judge("l", "7", RunMode::Live, &b, &order).await;
        }
        assert_eq!(
            live.judge(
                "l",
                "7",
                RunMode::Live,
                &at(LIVE_RELEASE_SECS + 60, 0),
                &order
            )
            .await,
            Absence::Hold { alert: false },
            "the position moved: never released without the trader"
        );
        // The position as it was before sending, nothing traded: released.
        assert_eq!(
            live.judge(
                "l",
                "7",
                RunMode::Live,
                &at(LIVE_RELEASE_SECS + 90, 75),
                &order
            )
            .await,
            Absence::NotPlaced
        );
        // Without the position before sending, never.
        let unknown = AbsenceTracker::new();
        let blind = Unconfirmed {
            net_before: None,
            ..order
        };
        for i in 0..=ABSENT_READS {
            let b = at(i64::from(i) * ABSENT_SPAN_SECS, 75);
            unknown.judge("u", "8", RunMode::Live, &b, &blind).await;
        }
        assert_eq!(
            unknown
                .judge(
                    "u",
                    "8",
                    RunMode::Live,
                    &at(LIVE_RELEASE_SECS * 2, 75),
                    &blind
                )
                .await,
            Absence::Hold { alert: false }
        );
    }

    #[test]
    fn corroboration_reads_trades_and_positions_conservatively() {
        let c = Corroboration::from_books(
            &json!({"data": [
                {"symbol": "NIFTY24500CE", "exchange": "NFO", "action": "BUY", "quantity": 75,
                 "timestamp": "2026-10-07 09:00:00"}
            ]}),
            &json!({"data": [
                {"symbol": "NIFTY24500CE", "exchange": "NFO", "product": "NRML", "quantity": "75"},
                {"symbol": "NIFTY24500CE", "exchange": "NFO", "product": "MIS", "quantity": 10}
            ]}),
        );
        let nobody = |_: &str| false;
        // A trade from before the placement is not this order's.
        assert!(!c.trade_seen(&u(None), &nobody));
        assert_eq!(c.net("NIFTY24500CE", "NFO", Some("NRML")), Some(75));
        assert_eq!(c.net("NIFTY24500CE", "NFO", None), Some(85));
        assert_eq!(c.net("BANKNIFTY", "NFO", None), Some(0));
        // A trade whose time cannot be read counts.
        let c = Corroboration::from_books(
            &json!({"data": [{"symbol": "NIFTY24500CE", "exchange": "NFO", "action": "BUY",
                              "timestamp": "10:00:03", "orderid": "A1"}]}),
            &json!({"data": [{"symbol": "NIFTY24500CE", "exchange": "NFO", "quantity": "x"}]}),
        );
        assert!(c.trade_seen(&u(None), &nobody));
        // Not when it is known whose it is.
        assert!(!c.trade_seen(&u(None), &|id: &str| id == "A1"));
        assert_eq!(c.net("NIFTY24500CE", "NFO", None), None, "unreadable");
        // One of two sizes the broker states: a fill can leave it as it was.
        let least = json!({"data": [{"symbol": "NIFTY24500CE", "exchange": "NFO",
            "product": "NRML", "quantity": 75, "at_least": true}]});
        let c = Corroboration::from_books(&json!({}), &least);
        assert_eq!(c.net("NIFTY24500CE", "NFO", Some("NRML")), None);
        assert_eq!(c.net("NIFTY24500CE", "NFO", Some("MIS")), Some(0));
        // The broker did not return that exchange's positions: not flat.
        let c = Corroboration::from_books(&json!({}), &json!({"data": [], "unread": ["NFO"]}));
        assert_eq!(c.net("NIFTY24500CE", "NFO", None), None);
        assert_eq!(c.net("SENSEX80000CE", "BFO", None), Some(0));
    }

    /// The net counts a carried derivative position under either word (Nubra
    /// takes NRML and shows CNC), and neither the intraday one nor delivered
    /// shares under another product.
    #[test]
    fn a_net_counts_a_carried_position_under_either_word() {
        let row = |symbol: &str, exchange: &str, product: &str, quantity: i64| {
            json!({"symbol": symbol, "exchange": exchange, "product": product,
                "quantity": quantity})
        };
        let positions = json!({"data": [
            row("NIFTY24500CE", "NFO", "CNC", 75),
            row("NIFTY24500CE", "NFO", "MIS", 10),
            row("SBIN", "NSE", "CNC", 5),
        ]});
        let c = Corroboration::from_books(&json!({}), &positions);
        assert_eq!(c.net("NIFTY24500CE", "NFO", Some("NRML")), Some(75));
        assert_eq!(c.net("NIFTY24500CE", "NFO", Some("MIS")), Some(10));
        assert_eq!(c.net("SBIN", "NSE", Some("NRML")), Some(0));
    }

    /// A position in a contract that nobody knows may be this one, so the net
    /// of its exchange is not known; without an exchange, that of none is.
    #[test]
    fn an_unlisted_position_leaves_the_net_unknown() {
        let net = |unlisted: Value, exchange: &str| {
            let positions = json!({"data": [], "unlisted": unlisted});
            let c = Corroboration::from_books(&json!({}), &positions);
            c.net("NIFTY24500CE", exchange, Some("NRML"))
        };
        assert_eq!(net(json!(["NFO"]), "NFO"), None);
        assert_eq!(net(json!(["NFO"]), "MCX"), Some(0));
        assert_eq!(net(json!([""]), "MCX"), None);
        assert_eq!(net(json!([]), "NFO"), Some(0));
    }

    /// An accepted order the order book no longer shows, long enough and with
    /// the position as before: what the trade book shows under its own number
    /// holds it, though it is known to be somebody's; the trade and the row of
    /// another order that is known do not.
    #[tokio::test]
    async fn an_accepted_order_is_held_by_what_has_its_own_number() {
        let t0 = Utc.with_ymd_and_hms(2026, 10, 7, 4, 30, 0).unwrap();
        let accepted = Unconfirmed {
            net_before: Some(0),
            order_id: Some("A1"),
            ..u(None)
        };
        let working = |id: &str| BookOrder {
            status: "open".into(),
            ..row(id, "NIFTY24500CE", "BUY", 75, None, "")
        };
        let held = Absence::Hold { alert: false };
        for (traded, rows, want) in [
            ("A1", vec![], held),
            ("B2", vec![], Absence::NotPlaced),
            ("B2", vec![working("B2")], Absence::NotPlaced),
            ("B2", vec![working("A1")], held),
        ] {
            let corr = Corroboration::from_books(
                &json!({"data": [{"symbol": "NIFTY24500CE", "exchange": "NFO", "action": "BUY",
                    "quantity": 75, "orderid": traded, "timestamp": "2026-10-07 10:00:05"}]}),
                &json!({"data": []}),
            );
            let live = AbsenceTracker::new();
            for i in 0..=ABSENT_READS {
                let read = t0 + chrono::Duration::seconds(i64::from(i) * ABSENT_SPAN_SECS);
                let book = BookSnapshot::new(vec![], read);
                live.judge("l", "7", RunMode::Live, &book, &accepted).await;
            }
            let late = t0 + chrono::Duration::seconds(LIVE_RELEASE_SECS + 60);
            let case = format!("{traded} traded, {rows:?}");
            let book = BookSnapshot::new(rows, late).with_corroboration(corr);
            ["A1", "B2"].iter().for_each(|id| book.keep(id));
            let verdict = live.judge("l", "7", RunMode::Live, &book, &accepted);
            assert_eq!(verdict.await, want, "{case}");
        }
    }

    /// A row that leaves out what tells one order from another may be the
    /// order: it is never taken for it, and neither the trader's word nor
    /// OpenAlgo alone releases the order beside it. One that names something
    /// else holds nothing.
    #[tokio::test]
    async fn a_row_that_leaves_something_out_may_be_the_order() {
        let t0 = Utc.with_ymd_and_hms(2026, 10, 7, 4, 30, 0).unwrap();
        let flat = Corroboration::from_books(&json!({"data": []}), &json!({"data": []}));
        let sent = Unconfirmed {
            net_before: Some(0),
            ..u(None)
        };
        let with = |change: fn(&mut BookOrder)| {
            let at = "2026-10-07 10:00:02";
            let mut r = row("1", "NIFTY24500CE", "BUY", 75, None, at);
            change(&mut r);
            r
        };
        let mut wrong = Vec::new();
        for (shown, may_be) in [
            (with(|r| r.symbol.clear()), true),
            (with(|r| r.exchange.clear()), true),
            (with(|r| r.action.clear()), true),
            (with(|r| r.action = "UNKNOWN".into()), true),
            (with(|r| r.quantity = 0), true),
            (with(|r| r.order_id.clear()), true),
            // Its time cannot be read, or is a date that stands for none.
            (with(|r| r.row = json!({"timestamp": ""})), true),
            (with(|r| r.row = json!({"timestamp": "10:00:02"})), true),
            (
                with(|r| r.row = json!({"timestamp": "0001-01-01 00:00:00"})),
                true,
            ),
            // The broker's own word for a product, or its adapter's guess.
            (with(|r| r.product = "MIS".into()), true),
            (with(|r| r.symbol = "NIFTY24500PE".into()), false),
            (with(|r| r.exchange = "BFO".into()), false),
            (with(|r| r.action = "SELL".into()), false),
            (with(|r| r.quantity = 150), false),
        ] {
            let case = format!("{shown:?}");
            let rows = [shown];
            let free = |_: &str| false;
            assert_eq!(find_placed(&rows, &sent, &free, false), Found::Absent);
            if may_be_placed(&rows, &sent, &free) != may_be {
                wrong.push(format!("by the trader: {case}"));
            }
            let live = AbsenceTracker::new();
            let late = std::iter::once(LIVE_RELEASE_SECS + 60);
            let reads = (0..=i64::from(ABSENT_READS)).map(|i| i * ABSENT_SPAN_SECS);
            let mut verdict = Absence::Wait;
            for secs in reads.chain(late) {
                let read = t0 + chrono::Duration::seconds(secs);
                let book = BookSnapshot::new(rows.to_vec(), read).with_corroboration(flat.clone());
                verdict = live.judge("l", "7", RunMode::Live, &book, &sent).await;
            }
            if (verdict != Absence::NotPlaced) != may_be {
                wrong.push(format!("alone: {case}"));
            }
        }
        assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    }

    /// Where brokers count in lots, a row counts so when its contract is not
    /// known: 1 of it may be the order for 100. On the other exchanges it is
    /// another quantity.
    #[test]
    fn a_quantity_in_lots_is_not_another_quantity() {
        for (exchange, may_be) in [("MCX", true), ("CDS", true), ("NFO", false)] {
            let sent = Unconfirmed {
                exchange,
                quantity: 100,
                ..u(None)
            };
            let mut shown = row("1", "?", "BUY", 1, None, "2026-10-07 10:00:02");
            shown.exchange.clear();
            assert_eq!(
                may_be_placed(&[shown], &sent, &|_| false),
                may_be,
                "{exchange}"
            );
        }
    }

    /// Whose the book's orders are cannot be told: none of them is matched to
    /// a placement, and none releases one either. In Live the trader is asked;
    /// in Sandbox the reads begin to count once it can be told.
    #[tokio::test]
    async fn a_book_nobody_can_be_asked_about_releases_nothing() {
        let t0 = Utc.with_ymd_and_hms(2026, 10, 7, 4, 30, 0).unwrap();
        let owner = Arc::new(Holder::default());
        let owners: Vec<Arc<dyn OrderOwner>> = vec![owner.clone()];
        let flat = Corroboration::from_books(&json!({"data": []}), &json!({"data": []}));
        let order = Unconfirmed {
            net_before: Some(0),
            ..u(None)
        };
        let book = |i: u32| {
            let read = t0 + chrono::Duration::seconds(i64::from(i) * LIVE_RELEASE_SECS);
            let rows = vec![row("1", "BANKNIFTY", "BUY", 15, None, "")];
            let book = BookSnapshot::new(rows, read).with_corroboration(flat.clone());
            book.owned_by(&owners)
        };
        for mode in MODES {
            let tracker = AbsenceTracker::new();
            owner.unread.store(true, Ordering::SeqCst);
            for i in 0..2 * ABSENT_READS {
                let book = book(i).await;
                assert!(book.owned("1"), "{mode:?}: it may be anybody's");
                let verdict = tracker.judge("o", "7", mode, &book, &order).await;
                assert_ne!(verdict, Absence::NotPlaced, "{mode:?}, read {i}");
            }
            assert_eq!(tracker.held().len(), usize::from(mode == RunMode::Live));
            owner.unread.store(false, Ordering::SeqCst);
            let mut verdict = Absence::Wait;
            for i in 2 * ABSENT_READS..4 * ABSENT_READS {
                let book = book(i).await;
                assert!(!book.owned("1"), "{mode:?}");
                verdict = tracker.judge("o", "7", mode, &book, &order).await;
            }
            assert_eq!(verdict, Absence::NotPlaced, "{mode:?}");
        }
    }

    /// Held while no book could be read, and told of again once a book has
    /// missed it for as long as any other.
    #[test]
    fn an_order_held_without_a_book_is_told_of_again() {
        let t = AbsenceTracker::new();
        let t0 = Utc.with_ymd_and_hms(2026, 10, 7, 4, 30, 0).unwrap();
        let at = |s: i64| t0 + chrono::Duration::seconds(s);
        assert!(t.hold_unread("a", &u(None), at(0)));
        assert!(!t.hold_unread("a", &u(None), at(5)));
        assert_eq!(t.held().len(), 1);
        for s in [600, 605, 610, 615] {
            assert!(!t.absent("a", at(s)), "after {s} s");
        }
        assert!(t.absent("a", at(620)));
        assert!(t.hold("a", "a", &u(None), at(620)), "said once more");
        assert!(!t.hold("a", "a", &u(None), at(625)));
        assert_eq!(t.held().len(), 1);
    }

    #[test]
    fn absence_needs_several_reads_over_time() {
        let t = AbsenceTracker::new();
        let t0 = Utc.with_ymd_and_hms(2026, 10, 7, 4, 30, 0).unwrap();
        for i in 0..ABSENT_READS {
            assert!(!t.absent("a", t0 + chrono::Duration::seconds(i as i64)));
        }
        assert!(t.absent("a", t0 + chrono::Duration::seconds(ABSENT_SPAN_SECS)));
        t.retain(&HashSet::new());
        assert!(t.is_empty());
    }
}
