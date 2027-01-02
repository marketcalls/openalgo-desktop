//! Typed in-process events, mirroring the web's `events/` package.
//!
//! Services publish; subscribers (registered once at startup) do the side
//! effects: order and analyzer logging, Socket.IO pushes, alerts. A new side
//! effect is a new subscriber, never a line in the order path.

pub mod bus;
pub mod subscribers;

use crate::messaging::channels::ChannelName;
use crate::quantity::Quantity;
use serde::Serialize;
use serde_json::Value;

pub use bus::{BusStats, EventBus, Lane, Subscriber};

/// Topic names, byte-identical to the web.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Topic {
    OrderPlaced,
    OrderFailed,
    /// A live placement with no definite answer from the broker (LOG-08,
    /// desktop only: the web reports it as failed).
    OrderUnconfirmed,
    OrderNoAction,
    OrderModified,
    OrderModifyFailed,
    OrderCancelled,
    OrderCancelFailed,
    OrderUpdate,
    AllOrdersCancelled,
    PositionClosed,
    /// Orders that close the whole position in a contract were sent (desktop
    /// topic; the web reads it from the order's name and its fields).
    PositionClosing,
    /// Close All in Live placed these orders.
    ClosingOrdersPlaced,
    BasketCompleted,
    SplitCompleted,
    OptionsCompleted,
    MultiOrderCompleted,
    AnalyzerError,
    /// An analyzer-mode answer the web logs without an order event
    /// (`openposition_service.py` writes it inline; desktop topic).
    AnalyzerRequest,
    SandboxOrderFilled,
    SandboxAutoSquareoff,
    SandboxT1Settlement,
    /// The sandbox's positions were cleared by a reset (desktop topic).
    SandboxCleared,
    /// Analyzer (sandbox) mode was changed, by any path: the app, the API,
    /// MCP or Telegram (desktop topic, UI-01; the web has no such event).
    AnalyzerModeChanged,
    GttPlaced,
    GttFailed,
    GttModified,
    GttModifyFailed,
    GttCancelled,
    GttCancelFailed,
    GttTriggered,
    GttExpired,
    BrokerConnected,
    BrokerSessionEnded,
    MasterContractDownload,
    CacheLoaded,
    ForceLogout,
    PendingOrderCreated,
    PendingOrderUpdated,
    /// Historify download, job and schedule progress.
    Historify,
    /// WhatsApp logged out the linked device OpenAlgo sends from (web
    /// `events/channel_events.py`).
    WhatsAppLoggedOut,
    /// What the trader has to know about a scalping stop's exit (web
    /// `events/scalping_events.py`).
    ScalpingStopExit,
    /// Something waits on the trader in the Agent's Inbox (web
    /// `events/agent_events.py`).
    AgentNeedsYou,
}

impl Topic {
    pub fn as_str(&self) -> &'static str {
        match self {
            Topic::OrderPlaced => "order.placed",
            Topic::OrderFailed => "order.failed",
            Topic::OrderUnconfirmed => "order.unconfirmed",
            Topic::OrderNoAction => "order.no_action",
            Topic::OrderModified => "order.modified",
            Topic::OrderModifyFailed => "order.modify_failed",
            Topic::OrderCancelled => "order.cancelled",
            Topic::OrderCancelFailed => "order.cancel_failed",
            Topic::OrderUpdate => "order.update",
            Topic::AllOrdersCancelled => "orders.all_cancelled",
            Topic::PositionClosed => "position.closed",
            Topic::PositionClosing => "position.closing",
            Topic::ClosingOrdersPlaced => "closing_order.placed",
            Topic::BasketCompleted => "basket.completed",
            Topic::SplitCompleted => "split.completed",
            Topic::OptionsCompleted => "options.completed",
            Topic::MultiOrderCompleted => "multiorder.completed",
            Topic::AnalyzerError => "analyzer.error",
            Topic::AnalyzerRequest => "analyzer.request",
            Topic::SandboxOrderFilled => "sandbox.order_filled",
            Topic::SandboxAutoSquareoff => "sandbox.auto_squareoff",
            Topic::SandboxT1Settlement => "sandbox.t1_settlement",
            Topic::SandboxCleared => "sandbox.cleared",
            Topic::AnalyzerModeChanged => "analyzer.mode_changed",
            Topic::GttPlaced => "gtt.placed",
            Topic::GttFailed => "gtt.failed",
            Topic::GttModified => "gtt.modified",
            Topic::GttModifyFailed => "gtt.modify_failed",
            Topic::GttCancelled => "gtt.cancelled",
            Topic::GttCancelFailed => "gtt.cancel_failed",
            Topic::GttTriggered => "gtt.triggered",
            Topic::GttExpired => "gtt.expired",
            Topic::BrokerConnected => "broker.connected",
            Topic::BrokerSessionEnded => "broker.session_ended",
            Topic::MasterContractDownload => "master_contract.download",
            Topic::CacheLoaded => "cache.loaded",
            Topic::ForceLogout => "session.force_logout",
            Topic::PendingOrderCreated => "action_center.pending_order_created",
            Topic::PendingOrderUpdated => "action_center.pending_order_updated",
            Topic::Historify => "historify.update",
            Topic::WhatsAppLoggedOut => "whatsapp.logged_out",
            Topic::ScalpingStopExit => "scalping.stop_exit",
            Topic::AgentNeedsYou => "agent.needs_you",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Mode {
    Live,
    Analyze,
}

impl Mode {
    pub fn as_str(&self) -> &'static str {
        match self {
            Mode::Live => "live",
            Mode::Analyze => "analyze",
        }
    }
}

/// Fields every order event carries (web `OrderEvent` base).
#[derive(Debug, Clone)]
pub struct OrderMeta {
    pub mode: Mode,
    pub api_type: String,
    pub request_data: Value,
    pub response_data: Value,
}

#[derive(Debug, Clone, Default)]
pub struct OrderUpdate {
    pub mode: String,
    pub broker: String,
    pub orderid: String,
    pub symbol: String,
    pub exchange: String,
    pub action: String,
    pub quantity: Quantity,
    pub price: f64,
    pub trigger_price: f64,
    pub pricetype: String,
    pub product: String,
    pub order_status: String,
    pub filled_quantity: Quantity,
    pub pending_quantity: Quantity,
    pub average_price: f64,
    pub rejection_reason: String,
    /// The broker refused a cancel or a change of this order, shows that as
    /// its status, and the order works on (`TaggedOrder::still_working`).
    pub still_working: bool,
    /// The broker's message describes one fill, sized as that fill, and not
    /// the order: its "complete" does not say the order is.
    pub fill_only: bool,
    /// The broker session this update came from (EV-02); 0 for updates not
    /// tied to a session (the sandbox). The bus does not deliver one from an
    /// earlier session.
    pub session_generation: u64,
}

/// The order a sandbox GTT placed when it triggered.
#[derive(Debug, Clone, PartialEq)]
pub struct TriggeredOrder {
    pub orderid: String,
    /// Whose it is: who placed the GTT, or "GTT" where that has no name.
    pub strategy: String,
    pub product: String,
}

/// One order of a close.
#[derive(Debug, Clone, PartialEq)]
pub struct ClosingOrder {
    /// Empty for one that was refused, or whose answer was lost: its share of
    /// the position stays open.
    pub orderid: String,
    /// What it was sent for. Only read when a close went out in several
    /// orders, to tell what of the position each of them ends.
    pub quantity: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GttKind {
    Placed,
    Failed,
    Modified,
    ModifyFailed,
    Cancelled,
    CancelFailed,
    Triggered,
    Expired,
}

impl GttKind {
    pub fn name(&self) -> &'static str {
        match self {
            GttKind::Placed => "placed",
            GttKind::Failed => "failed",
            GttKind::Modified => "modified",
            GttKind::ModifyFailed => "modify_failed",
            GttKind::Cancelled => "cancelled",
            GttKind::CancelFailed => "cancel_failed",
            GttKind::Triggered => "triggered",
            GttKind::Expired => "expired",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SessionEndReason {
    Logout,
    DailyExpiry,
    PasswordChanged,
}

#[derive(Debug, Clone)]
pub enum Event {
    OrderPlaced {
        meta: OrderMeta,
        strategy: String,
        symbol: String,
        exchange: String,
        action: String,
        quantity: Quantity,
        pricetype: String,
        product: String,
        orderid: String,
    },
    OrderFailed {
        meta: OrderMeta,
        symbol: String,
        exchange: String,
        error_message: String,
    },
    /// The broker gave no definite answer: the order may exist. Never
    /// "failed": a client acting on that could place it twice.
    OrderUnconfirmed {
        meta: OrderMeta,
        symbol: String,
        exchange: String,
        message: String,
    },
    OrderNoAction {
        meta: OrderMeta,
        symbol: String,
        exchange: String,
        message: String,
    },
    OrderModified {
        meta: OrderMeta,
        symbol: String,
        exchange: String,
        orderid: String,
    },
    OrderModifyFailed {
        meta: OrderMeta,
        symbol: String,
        orderid: String,
        error_message: String,
    },
    OrderCancelled {
        meta: OrderMeta,
        orderid: String,
        status: String,
    },
    OrderCancelFailed {
        meta: OrderMeta,
        orderid: String,
        error_message: String,
    },
    OrderUpdate(OrderUpdate),
    AllOrdersCancelled {
        meta: OrderMeta,
        canceled_count: i64,
        failed_count: i64,
    },
    PositionClosed {
        meta: OrderMeta,
        message: Option<String>,
    },
    /// Orders that close the whole position in a contract, published before
    /// their `order.placed`, or after it when they carry the name
    /// `strategy::book::SCALPING_EXIT`. They are nobody's trade: the strategy
    /// book ends with them what every strategy held in the position, whoever
    /// pressed Close and whatever name the orders carry.
    PositionClosing {
        mode: Mode,
        /// The name the orders carry, which the books show.
        placed_by: String,
        symbol: String,
        exchange: String,
        product: String,
        orders: Vec<ClosingOrder>,
    },
    /// The numbers of orders that Close All in Live has just placed. They do
    /// not say what they close, so the strategy book keeps only whose they
    /// are.
    ClosingOrdersPlaced {
        mode: Mode,
        orderids: Vec<String>,
    },
    BasketCompleted {
        meta: OrderMeta,
        strategy: Option<String>,
        successful: i64,
        total: i64,
    },
    SplitCompleted {
        meta: OrderMeta,
        symbol: Option<String>,
        action: Option<String>,
        exchange: Option<String>,
        pricetype: Option<String>,
        product: Option<String>,
        successful: i64,
        total: i64,
    },
    OptionsCompleted {
        meta: OrderMeta,
        symbol: String,
        action: String,
        exchange: String,
        pricetype: Option<String>,
        product: Option<String>,
        successful: i64,
        total: i64,
    },
    MultiOrderCompleted {
        meta: OrderMeta,
        underlying: String,
        strategy: Option<String>,
        exchange: String,
        successful_legs: i64,
        failed_legs: i64,
        total: i64,
    },
    AnalyzerError {
        meta: OrderMeta,
    },
    /// Logged to `analyzer_logs` and pushed as `analyzer_update`, nothing
    /// else (no alert): the web's analyzer-mode `openposition`.
    AnalyzerRequest {
        meta: OrderMeta,
    },
    SandboxOrderFilled {
        meta: OrderMeta,
    },
    SandboxAutoSquareoff {
        meta: OrderMeta,
    },
    /// The sandbox's positions and holdings were cleared by a reset, which
    /// also deleted its orders or kept them as history.
    SandboxCleared {
        orders_deleted: bool,
    },
    SandboxT1Settlement {
        meta: OrderMeta,
    },
    /// The analyzer mode now stored, published after every change under the
    /// change's own lock (`AnalyzerService`), so the last event names the
    /// mode that holds.
    AnalyzerModeChanged {
        analyze_mode: bool,
    },
    Gtt {
        kind: GttKind,
        meta: OrderMeta,
        symbol: String,
        exchange: String,
        trigger_id: String,
        /// The order a sandbox GTT placed when it triggered. Of the order a
        /// broker places for its own GTT, OpenAlgo is not told.
        triggered: Option<TriggeredOrder>,
    },
    BrokerConnected {
        broker: String,
        user_id: Option<String>,
    },
    BrokerSessionEnded {
        reason: SessionEndReason,
    },
    MasterContractDownload {
        broker: String,
        status: String,
        message: String,
    },
    CacheLoaded {
        payload: Value,
    },
    ForceLogout {
        message: String,
    },
    /// An order queued for approval in the Action Center (Semi-Auto mode);
    /// the payload is the web's `pending_order_created` Socket.IO body.
    PendingOrderCreated {
        payload: Value,
    },
    /// An Action Center order approved, rejected, deleted or returned; the
    /// payload is the web's `pending_order_updated` Socket.IO body.
    PendingOrderUpdated {
        payload: Value,
    },
    /// A Historify push: the web's Socket.IO event name and its payload
    /// (`historify_progress`, `historify_job_complete`, ...).
    Historify {
        event: &'static str,
        payload: Value,
    },
    /// WhatsApp logged out the linked device OpenAlgo sends from, so its
    /// alerts stopped. Published once per logout
    /// (`messaging::channels::notice`); every other alert channel that is
    /// on delivers it, whatever its event groups. `link` is the full
    /// address of the /whatsapp page, where the device is paired again.
    WhatsAppLoggedOut {
        link: String,
    },
    /// Something about a scalping stop, or a Close, that the trader has to
    /// know with or without a page open. Told once per cause, never per
    /// price.
    ScalpingStop(StopNotice),
    /// An item opened in the Agent's Inbox for an answer nobody asked for.
    /// Published once per item; the channels the trader ticked "Needs you"
    /// for deliver it.
    AgentNeedsYou(NeedsYou),
}

/// What waits on the trader, as it may leave OpenAlgo.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct NeedsYou {
    /// The bot's name; empty when none is known.
    pub bot: String,
    /// The item's kind: `approval`, `question`, `sign_in` or `failed`.
    pub kind: &'static str,
    /// What started the answer: `check_back`, `watch` or `routine`.
    pub origin: &'static str,
    /// What it is about, on one line.
    pub subject: String,
    /// What it asks or says.
    pub text: String,
    /// Channels that do not carry it: an automation's report took the question
    /// there, or the alert went out to them before.
    pub skip: Vec<ChannelName>,
}

/// What the trader is told about one leg's stop, or about every stop (then
/// it names no contract).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct StopNotice {
    /// `live` or `analyze`.
    pub mode: String,
    pub symbol: String,
    pub exchange: String,
    pub product: String,
    /// The whole message: it names the contract itself. Empty when there is
    /// nothing to say (`is_quiet`).
    pub text: String,
    /// False for the word that it is over.
    pub needs_trader: bool,
}

impl StopNotice {
    /// The position is closed and nobody was told of a problem since the
    /// start: it only ends an alert the Health page still lists from before.
    pub fn is_quiet(&self) -> bool {
        self.text.is_empty() && !self.needs_trader
    }

    /// The leg the notice is about; none when it is about every stop.
    pub fn leg(&self) -> Option<String> {
        (!self.symbol.is_empty()).then(|| {
            crate::scalping::monitor::slkey(&self.mode, &self.symbol, &self.exchange, &self.product)
        })
    }
}

impl Event {
    pub fn topic(&self) -> Topic {
        match self {
            Event::OrderPlaced { .. } => Topic::OrderPlaced,
            Event::OrderFailed { .. } => Topic::OrderFailed,
            Event::OrderUnconfirmed { .. } => Topic::OrderUnconfirmed,
            Event::OrderNoAction { .. } => Topic::OrderNoAction,
            Event::OrderModified { .. } => Topic::OrderModified,
            Event::OrderModifyFailed { .. } => Topic::OrderModifyFailed,
            Event::OrderCancelled { .. } => Topic::OrderCancelled,
            Event::OrderCancelFailed { .. } => Topic::OrderCancelFailed,
            Event::OrderUpdate(_) => Topic::OrderUpdate,
            Event::AllOrdersCancelled { .. } => Topic::AllOrdersCancelled,
            Event::PositionClosed { .. } => Topic::PositionClosed,
            Event::PositionClosing { .. } => Topic::PositionClosing,
            Event::ClosingOrdersPlaced { .. } => Topic::ClosingOrdersPlaced,
            Event::BasketCompleted { .. } => Topic::BasketCompleted,
            Event::SplitCompleted { .. } => Topic::SplitCompleted,
            Event::OptionsCompleted { .. } => Topic::OptionsCompleted,
            Event::MultiOrderCompleted { .. } => Topic::MultiOrderCompleted,
            Event::AnalyzerError { .. } => Topic::AnalyzerError,
            Event::AnalyzerRequest { .. } => Topic::AnalyzerRequest,
            Event::SandboxOrderFilled { .. } => Topic::SandboxOrderFilled,
            Event::SandboxAutoSquareoff { .. } => Topic::SandboxAutoSquareoff,
            Event::SandboxT1Settlement { .. } => Topic::SandboxT1Settlement,
            Event::SandboxCleared { .. } => Topic::SandboxCleared,
            Event::AnalyzerModeChanged { .. } => Topic::AnalyzerModeChanged,
            Event::Gtt { kind, .. } => match kind {
                GttKind::Placed => Topic::GttPlaced,
                GttKind::Failed => Topic::GttFailed,
                GttKind::Modified => Topic::GttModified,
                GttKind::ModifyFailed => Topic::GttModifyFailed,
                GttKind::Cancelled => Topic::GttCancelled,
                GttKind::CancelFailed => Topic::GttCancelFailed,
                GttKind::Triggered => Topic::GttTriggered,
                GttKind::Expired => Topic::GttExpired,
            },
            Event::BrokerConnected { .. } => Topic::BrokerConnected,
            Event::BrokerSessionEnded { .. } => Topic::BrokerSessionEnded,
            Event::MasterContractDownload { .. } => Topic::MasterContractDownload,
            Event::CacheLoaded { .. } => Topic::CacheLoaded,
            Event::ForceLogout { .. } => Topic::ForceLogout,
            Event::PendingOrderCreated { .. } => Topic::PendingOrderCreated,
            Event::PendingOrderUpdated { .. } => Topic::PendingOrderUpdated,
            Event::Historify { .. } => Topic::Historify,
            Event::WhatsAppLoggedOut { .. } => Topic::WhatsAppLoggedOut,
            Event::ScalpingStop(_) => Topic::ScalpingStopExit,
            Event::AgentNeedsYou(_) => Topic::AgentNeedsYou,
        }
    }

    /// The order-event base fields, for events that carry them.
    pub fn meta(&self) -> Option<&OrderMeta> {
        match self {
            Event::OrderPlaced { meta, .. }
            | Event::OrderFailed { meta, .. }
            | Event::OrderUnconfirmed { meta, .. }
            | Event::OrderNoAction { meta, .. }
            | Event::OrderModified { meta, .. }
            | Event::OrderModifyFailed { meta, .. }
            | Event::OrderCancelled { meta, .. }
            | Event::OrderCancelFailed { meta, .. }
            | Event::AllOrdersCancelled { meta, .. }
            | Event::PositionClosed { meta, .. }
            | Event::BasketCompleted { meta, .. }
            | Event::SplitCompleted { meta, .. }
            | Event::OptionsCompleted { meta, .. }
            | Event::MultiOrderCompleted { meta, .. }
            | Event::AnalyzerError { meta }
            | Event::AnalyzerRequest { meta }
            | Event::SandboxOrderFilled { meta }
            | Event::SandboxAutoSquareoff { meta }
            | Event::SandboxT1Settlement { meta }
            | Event::Gtt { meta, .. } => Some(meta),
            _ => None,
        }
    }
}
