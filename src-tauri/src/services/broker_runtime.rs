//! What runs while a broker session is live, started on login (or resume)
//! and torn down on logout, at the daily boundary and on app shutdown.
//!
//! `activate` (web `handle_auth_success` plus `order_update_service`):
//! 1. tear down whatever the previous session left running;
//! 2. master contract: download when the smart rule says so, else load the
//!    stored one (`master_contract_service::ensure`), with the web's
//!    Socket.IO events;
//! 3. the feed bridge learns the broker's depth levels;
//! 4. the market feed (`create_feed`) on the shared manager, pooled over as
//!    many connections as the broker allows (`limits`, audit C07), a depth
//!    socket (`create_depth_feed`) when the broker streams deeper books,
//!    and the order feed (`create_order_feed`, a socket or the adapter's
//!    poller);
//! 5. order updates from any of them are published as `order.update` with
//!    the web payload, which the Socket.IO subscriber and the 8765 order
//!    stream consume; where the market feed is the session's only stream
//!    (Flattrade), the order book is read once after each of its connects
//!    for what a gap missed, and the feed does not reconnect after the daily
//!    boundary (`catch_up`).
//!
//! `teardown`: every task above is owned by one `JoinSet` and aborted; the
//! three managers are disconnected (sockets closed, subscriptions cleared);
//! the bridge forgets what it applied; the broker's `on_logout` stops what
//! the adapter runs itself (the 5paisa and Samco pollers).

use crate::brokers::common::streaming::{
    BrokerFeed, FeedEvent, FeedMode, FeedRefusal, FeedSubscription, MarketEvent, OrderFeed,
    OrderUpdate,
};
use crate::brokers::types::AuthToken;
use crate::brokers::Broker;
use crate::error::AppError;
use crate::events::{self, Event, EventBus};
use crate::feed::bridge;
use crate::feed::{InstrumentKey, Mode};
use crate::services::master_contract_service::cutoff_refresh::PendingCutoff;
use crate::services::master_contract_service::{self, DownloadClaims};
use crate::state::{AppState, BrokerSession};
use crate::websocket::{FeedFactory, WebSocketManager};
use parking_lot::Mutex;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::broadcast::error::RecvError;
use tokio::sync::{broadcast, mpsc};
use tokio::task::JoinSet;

mod catch_up;
mod limits;
use catch_up::SessionDay;
pub use catch_up::{catch_up_orders, CatchUpSession, OrderCatchUp};
pub use limits::{deep_book_silence, pool_limits};
#[cfg(test)]
mod relay_tests;

/// Where this session's order updates come from (health: an app asking
/// for order updates is not the broker's order feed running).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum OrderSource {
    /// No broker session, or the broker streams no order updates here.
    #[default]
    None,
    /// The broker's own order socket (`order_ws`).
    Socket,
    /// The market data feed carries them (Kite, the Noren family).
    MarketFeed,
    /// The adapter reads them itself, from its order book or a stream of
    /// its own (5paisa, Samco).
    Adapter,
    /// The broker has an order feed, and it did not start.
    NotStarted,
}

pub struct BrokerRuntime {
    /// The broker's order-update socket.
    pub order_ws: Arc<WebSocketManager>,
    /// The broker's deeper-book sockets, shallowest first (Fyers 50; Dhan
    /// 20 and 200).
    pub depth_ws: [Arc<WebSocketManager>; bridge::DEEP_SOCKETS],
    /// Master contract download claims (one per broker).
    pub claims: DownloadClaims,
    /// A refresh at the master contract cutoff waiting out a running
    /// download; dropped with the session.
    pub(crate) cutoff: Mutex<Option<PendingCutoff>>,
    tasks: Arc<Mutex<JoinSet<()>>>,
    active: Mutex<Option<Arc<dyn Broker>>>,
    /// When the session last activated was authenticated (the daily
    /// boundary ends only a session from before it, SES-02); read only
    /// while `active` holds a broker.
    started: Mutex<Option<chrono::DateTime<chrono::Utc>>>,
    /// Serialises activate / teardown.
    lifecycle: tokio::sync::Mutex<()>,
    /// Where the running session's order updates come from.
    order_source: Mutex<OrderSource>,
}

impl Default for BrokerRuntime {
    fn default() -> Self {
        Self::new()
    }
}

impl BrokerRuntime {
    pub fn new() -> Self {
        Self {
            order_ws: Arc::new(WebSocketManager::new()),
            depth_ws: std::array::from_fn(|_| Arc::new(WebSocketManager::new())),
            claims: DownloadClaims::default(),
            cutoff: Mutex::new(None),
            tasks: Arc::new(Mutex::new(JoinSet::new())),
            active: Mutex::new(None),
            started: Mutex::new(None),
            lifecycle: tokio::sync::Mutex::new(()),
            order_source: Mutex::new(OrderSource::None),
        }
    }

    /// Owned tasks still alive (finished ones are reaped first).
    pub fn task_count(&self) -> usize {
        let mut t = self.tasks.lock();
        while t.try_join_next().is_some() {}
        t.len()
    }

    /// Where the running session's order updates come from.
    pub fn order_source(&self) -> OrderSource {
        *self.order_source.lock()
    }

    /// Test hook: order updates come from `source`, with no feed started.
    #[cfg(test)]
    pub(crate) fn pretend_order_source(&self, source: OrderSource) {
        *self.order_source.lock() = source;
    }

    /// The broker whose session is running, if any.
    pub fn active_broker(&self) -> Option<String> {
        self.active.lock().as_ref().map(|b| b.id().to_string())
    }

    /// Stop what runs only if it is a daily-boundary session authenticated
    /// before `boundary` (SES-02): checked under the lifecycle lock, so a
    /// session activated after the boundary keeps running, and a continuous
    /// (crypto) session is never stopped here (SES-01). Returns whether a
    /// session was stopped.
    pub async fn teardown_started_before(
        &self,
        ctx: &AppState,
        boundary: chrono::DateTime<chrono::Utc>,
    ) -> bool {
        let _guard = self.lifecycle.lock().await;
        let daily = self
            .active
            .lock()
            .as_ref()
            .is_some_and(|b| crate::brokers::catalog::has_daily_boundary(b.id()));
        let old = daily && self.started.lock().is_some_and(|t| t < boundary);
        if old {
            self.teardown_locked(ctx).await;
        }
        old
    }

    /// Run `fut` as a task of the current session (aborted on teardown).
    pub fn spawn_task<F>(&self, fut: F)
    where
        F: std::future::Future<Output = ()> + Send + 'static,
    {
        Self::spawn(&self.tasks, fut);
    }

    fn spawn<F>(tasks: &Arc<Mutex<JoinSet<()>>>, fut: F)
    where
        F: std::future::Future<Output = ()> + Send + 'static,
    {
        let mut t = tasks.lock();
        while t.try_join_next().is_some() {}
        t.spawn(fut);
    }

    /// Start everything for a new broker session (returns once it is
    /// started; the master contract and the sockets come up in a task).
    pub async fn activate(&self, ctx: &Arc<AppState>, session: &BrokerSession) {
        let _guard = self.lifecycle.lock().await;
        let previous = self.teardown_locked(ctx).await;
        // Switching brokers without a logout: the master in memory is the
        // previous broker's, and its tokens must not reach this session's
        // feed or orders even if this broker's master fails to load.
        if previous.is_some_and(|p| p != session.broker_id) {
            ctx.clear_symbol_cache();
        }
        let Some(broker) = ctx.brokers.get(&session.broker_id) else {
            tracing::warn!("No adapter for {}; nothing to start", session.broker_id);
            return;
        };
        let auth = session.auth();
        *self.active.lock() = Some(broker.clone());
        *self.started.lock() = Some(session.authenticated_at);
        // Every order update this session relays carries its generation; one
        // from an earlier session is never delivered (EV-02).
        let generation = ctx.bus.begin_session();

        // Order updates: subscribe before any socket connects so none is
        // missed. Kite carries them on the market feed.
        let bus = ctx.bus.clone();
        let catch_up = self.single_stream(ctx, &broker, &auth, session, generation);
        for feed in [ctx.websocket.clone(), self.order_ws.clone()] {
            let rx = feed.subscribe_ticks();
            let bus = bus.clone();
            // The catch-up hears what the market feed pushed.
            let remember = if Arc::ptr_eq(&feed, &ctx.websocket) {
                catch_up.clone()
            } else {
                None
            };
            Self::spawn(
                &self.tasks,
                relay_socket_orders(
                    rx,
                    feed,
                    bus,
                    (broker.clone(), auth.clone(), generation),
                    remember,
                ),
            );
        }

        let weak = Arc::downgrade(ctx);
        let tasks = self.tasks.clone();
        Self::spawn(&self.tasks, async move {
            let Some(ctx) = weak.upgrade() else { return };
            start_session(ctx, broker, auth, tasks, generation).await;
        });
    }

    /// A broker whose market feed is its session's only stream
    /// (`Broker::single_session_stream`): the feed's connect gate for the
    /// session's day, and the order catch-up after each of its connects,
    /// watching its sessions from before it starts. Returns the catch-up the
    /// market feed's order relay tells of every update it pushes.
    fn single_stream(
        &self,
        ctx: &AppState,
        broker: &Arc<dyn Broker>,
        auth: &AuthToken,
        session: &BrokerSession,
        generation: u64,
    ) -> Option<Arc<OrderCatchUp>> {
        if !broker.single_session_stream() {
            return None;
        }
        let cfg = ctx.server_config();
        let day = SessionDay::new(
            ctx.clock.clone(),
            session.authenticated_at,
            cfg.session_expiry_hour,
            cfg.session_expiry_minute,
        );
        ctx.websocket
            .set_connect_gate(Some(day.clone().gate(broker.name())));
        let state = Arc::new(OrderCatchUp::default());
        let ready = ctx.websocket.watch_ready();
        let session = CatchUpSession {
            broker: broker.clone(),
            auth: auth.clone(),
            bus: ctx.bus.clone(),
            generation,
            current: Arc::new(move || day.current()),
        };
        Self::spawn(&self.tasks, catch_up_orders(state.clone(), ready, session));
        Some(state)
    }

    /// Stop everything the session runs. Idempotent.
    pub async fn teardown(&self, ctx: &AppState) {
        let _guard = self.lifecycle.lock().await;
        self.teardown_locked(ctx).await;
    }

    /// Returns the broker whose session was running, if any.
    async fn teardown_locked(&self, ctx: &AppState) -> Option<&'static str> {
        // Updates still queued from the ending session are stale from here.
        // So is a reference a holder takes for it, or for this generation,
        // in which no session runs (`activate` begins the next): the
        // managers end both as they forget the session's references
        // (`WebSocketManager::end_session`) and count none after.
        let ended = ctx.bus.begin_session();
        // A new session never inherits this one's refresh at the cutoff.
        *self.cutoff.lock() = None;
        let mut tasks = std::mem::take(&mut *self.tasks.lock());
        tasks.abort_all();
        while tasks.join_next().await.is_some() {}
        let _ = ctx.websocket.end_session(ended).await;
        let _ = self.order_ws.disconnect().await;
        for depth_ws in &self.depth_ws {
            let _ = depth_ws.end_session(ended).await;
        }
        // Only once the managers forgot what the bridge applied: what it
        // records from here is checked against the ended session.
        ctx.bridge.reset();
        *self.order_source.lock() = OrderSource::None;
        let broker = self.active.lock().take();
        let b = broker?;
        b.on_logout().await;
        tracing::info!("Broker streaming for {} stopped", b.id());
        Some(b.id())
    }
}

/// The session's start-up sequence (runs as an owned task).
async fn start_session(
    ctx: Arc<AppState>,
    broker: Arc<dyn Broker>,
    auth: AuthToken,
    tasks: Arc<Mutex<JoinSet<()>>>,
    generation: u64,
) {
    let id = broker.id();
    let master_ready = match master_contract_service::ensure(&ctx, &broker, &auth).await {
        Ok(_) => true,
        Err(e) => {
            tracing::error!("Master contract for {} is not available: {}", id, e);
            master_contract_service::report_unavailable(&ctx, id);
            false
        }
    };

    let caps = {
        let b = broker.clone();
        Arc::new(move |exchange: &str| b.feed_depth_levels(exchange))
    };
    ctx.bridge.set_depth_capability(caps);
    let refusal = {
        let b = broker.clone();
        Arc::new(move |exchange: &str| b.feed_refusal(exchange))
    };
    ctx.bridge.set_exchange_refusal(refusal);
    ctx.bridge.set_symbol_depths(broker.symbol_depths());

    // A feed that cannot stream makes feed subscribes say why (WS-01).
    match broker.create_feed(&auth) {
        Ok(feed) => {
            let more: FeedFactory = {
                let (b, auth) = (broker.clone(), auth.clone());
                Arc::new(move || b.create_feed(&auth).ok())
            };
            let limits = limits::pool_limits(id);
            install_market_hooks(&ctx.websocket, &broker, &auth);
            if let Err(e) = ctx.websocket.connect_pool(feed, more, limits).await {
                tracing::error!("Market data feed for {} did not start: {}", id, e);
                ctx.bridge.set_unavailable(bridge::FEED_NOT_STARTED);
            }
        }
        Err(AppError::Unsupported(_)) => {
            tracing::info!("{} has no live market data feed in OpenAlgo Desktop", id);
            ctx.bridge.set_unavailable(bridge::NO_LIVE_FEED);
        }
        Err(e) => {
            tracing::warn!("Market data feed for {} not started: {}", id, e);
            ctx.bridge.set_unavailable(bridge::FEED_NOT_STARTED);
        }
    }

    start_deep_feeds(&ctx, &broker, &auth).await;
    // Feed clients that were already subscribed are applied now that the
    // master and the sockets are in place. Without a master they wait: a
    // later download or cache reload resyncs them.
    if master_ready {
        ctx.bridge.resync();
    }

    let source = match broker.create_order_feed(&auth) {
        Ok(OrderFeed::Socket(feed)) => match ctx.runtime.order_ws.connect(feed).await {
            Ok(()) => OrderSource::Socket,
            Err(e) => {
                tracing::warn!("Order updates for {} not started: {}", id, e);
                OrderSource::NotStarted
            }
        },
        Ok(OrderFeed::Stream(rx)) => {
            let bus = ctx.bus.clone();
            BrokerRuntime::spawn(&tasks, relay_stream_orders(rx, bus, id, generation));
            OrderSource::Adapter
        }
        Err(AppError::Unsupported(_)) if broker.capabilities().order_feed => {
            OrderSource::MarketFeed
        }
        Err(AppError::Unsupported(_)) => OrderSource::None,
        Err(e) => {
            tracing::warn!("Order updates for {} not started: {}", id, e);
            OrderSource::NotStarted
        }
    };
    *ctx.runtime.order_source.lock() = source;
    tracing::info!("Broker session for {} is streaming", id);
}

/// The broker's deeper-book sockets (Fyers 50; Dhan 20 and 200), one for
/// each level it advertises above its market feed's. One that does not
/// start serves its depth a step down, acknowledged as the broker's web
/// adapter does (`feed::bridge::deep`).
async fn start_deep_feeds(ctx: &AppState, broker: &Arc<dyn Broker>, auth: &AuthToken) {
    let advertised = broker.capabilities().depth_levels.iter().copied();
    let deep = advertised.filter(|l| *l > crate::feed::source::DEFAULT_DEPTH);
    for (socket, (levels, depth_ws)) in deep.zip(&ctx.runtime.depth_ws).enumerate() {
        let make = {
            let (b, auth) = (broker.clone(), auth.clone());
            move || b.create_depth_feed(&auth, levels)
        };
        connect_deep_feed(depth_ws, &ctx.bridge, broker, (socket, levels), make).await;
    }
}

/// Start `broker`'s `socket`, for books of `levels`, on `depth_ws` with the
/// feeds `make` gives (one a connection) and tell `bridge` how its books are
/// served: on that socket while the broker has room for them
/// (`Broker::depth_feed_room`, `limits::depth_limits`), stepping down after
/// the broker's silence timeout (`limits::deep_book_silence`), or a step
/// down when the feed could not be made. Public so the feed corpus wires a
/// session's deep books as a session does.
pub async fn connect_deep_feed(
    depth_ws: &WebSocketManager,
    bridge: &bridge::BrokerBridge,
    broker: &Arc<dyn Broker>,
    (socket, levels): (usize, u8),
    make: impl Fn() -> Result<Box<dyn BrokerFeed>, AppError> + Send + Sync + 'static,
) {
    depth_ws.set_room(broker.depth_feed_room());
    let broker = broker.id();
    depth_ws.set_room_refusal(limits::depth_room_refusal(broker, levels));
    let started = match make() {
        Ok(feed) => {
            let more: FeedFactory = Arc::new(move || make().ok());
            let limits = limits::depth_limits(broker, levels);
            let started = depth_ws.connect_pool(feed, more, limits).await;
            started.map_err(|e| e.to_string())
        }
        Err(e) => Err(e.to_string()),
    };
    if let Err(e) = &started {
        tracing::warn!(
            "{}-level depth feed for {} not started: {}",
            levels,
            broker,
            e
        );
    }
    let feed = bridge::DeepFeed {
        levels,
        started: started.is_ok(),
        silence: limits::deep_book_silence(broker, levels),
    };
    bridge.set_deep_feed(socket, feed);
}

/// The web's `OrderUpdateEvent` payload, stamped with its session.
pub fn order_event(u: &OrderUpdate, broker: &str, generation: u64) -> Event {
    Event::OrderUpdate(events::OrderUpdate {
        session_generation: generation,
        mode: "live".into(),
        broker: broker.to_string(),
        orderid: u.orderid.clone(),
        symbol: u.symbol.clone(),
        exchange: u.exchange.clone(),
        action: u.action.clone(),
        quantity: u.quantity.into(),
        price: u.price,
        trigger_price: u.trigger_price,
        pricetype: u.pricetype.clone(),
        product: u.product.clone(),
        order_status: u.order_status.clone(),
        filled_quantity: u.filled_quantity.into(),
        pending_quantity: u.pending_quantity.into(),
        average_price: u.average_price,
        rejection_reason: u.rejection_reason.clone(),
        still_working: u.still_working,
        fill_only: u.fill_only,
    })
}

/// The session broker's hooks on its market data manager, before the pool
/// connects: what its feed refuses (`feed_refusal`), its step before a
/// new instrument (`Broker::feed_presubscribe`), its plan's room
/// (`Broker::feed_room`) and how many deeper books a connection carries
/// (`Broker::feed_deep_room`). Public so the feed corpus wires a session's
/// market feed as a session does.
pub fn install_market_hooks(
    websocket: &WebSocketManager,
    broker: &Arc<dyn Broker>,
    auth: &AuthToken,
) {
    websocket.set_refusal(Some(feed_refusal(broker)));
    websocket.set_presubscribe(broker.feed_presubscribe(auth));
    websocket.set_let_go(broker.feed_let_go());
    websocket.set_held(broker.feed_held());
    websocket.set_room(broker.feed_room());
    websocket.set_deep_room(broker.feed_deep_room());
}

/// What the session's broker refuses on its feed, for every consumer of it
/// (Flow and the sandbox as well as feed clients): the mode or depth its
/// web adapter refuses (`feed::refusals`), else the exchange
/// (`Broker::feed_refusal`).
fn feed_refusal(broker: &Arc<dyn Broker>) -> FeedRefusal {
    let b = broker.clone();
    Arc::new(move |s: &FeedSubscription| {
        let key = InstrumentKey::new(s.symbol.clone(), s.exchange.clone());
        let mode = match s.mode {
            FeedMode::Ltp => Mode::Ltp,
            FeedMode::Quote => Mode::Quote,
            FeedMode::Depth => Mode::Depth,
        };
        crate::feed::refusals::refusal(b.id(), &key, mode, i64::from(s.depth))
            .or_else(|| b.feed_refusal(&s.exchange))
    })
}

/// Longest an order update waits for the broker to complete it
/// (`Broker::complete_order_update`) before it is published as it came.
const ORDER_COMPLETION_DEADLINE: Duration = Duration::from_secs(5);

/// `update` as the broker completed it with the session's `auth`, or as it
/// came when the broker did not answer within the deadline (bk-b RB-11).
async fn completed(broker: &dyn Broker, auth: &AuthToken, update: OrderUpdate) -> OrderUpdate {
    let asked = broker.complete_order_update(auth, update.clone());
    match tokio::time::timeout(ORDER_COMPLETION_DEADLINE, asked).await {
        Ok(done) => done,
        Err(_) => {
            tracing::warn!(
                broker = broker.id(),
                "The broker did not complete an order update in time; publishing it as it came"
            );
            update
        }
    }
}

/// The order updates `feed` decodes, completed by the broker and published
/// as the session's; `remember` (the market feed's order catch-up) hears
/// each first.
async fn relay_socket_orders(
    mut rx: broadcast::Receiver<MarketEvent>,
    feed: Arc<WebSocketManager>,
    bus: Arc<EventBus>,
    (broker, auth, generation): (Arc<dyn Broker>, AuthToken, u64),
    remember: Option<Arc<OrderCatchUp>>,
) {
    loop {
        match rx.recv().await {
            Ok(ev) => {
                if let FeedEvent::OrderUpdate(u) = &*ev {
                    let u = completed(&*broker, &auth, u.clone()).await;
                    if let Some(catch_up) = &remember {
                        catch_up.remember(&u);
                    }
                    bus.publish(order_event(&u, broker.id(), generation));
                }
            }
            Err(RecvError::Lagged(n)) => {
                // Skipped events may include order updates: the order
                // reconciler repairs from the broker's book (ARCH-01).
                tracing::warn!("Order update relay fell behind; skipped {} events", n);
                bus.report_relay_lag(n);
                feed.stats()
                    .note_skipped(crate::websocket::Reader::OrderRelay, n);
            }
            Err(RecvError::Closed) => return,
        }
    }
}

async fn relay_stream_orders(
    mut rx: mpsc::Receiver<OrderUpdate>,
    bus: Arc<EventBus>,
    broker: &'static str,
    generation: u64,
) {
    while let Some(u) = rx.recv().await {
        bus.publish(order_event(&u, broker, generation));
    }
}
