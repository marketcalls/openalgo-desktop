//! Orders that are watched: the broker's own update of one that ended brings
//! its bot back (the web's `order_watches.py`).
//!
//! How an order ended is remembered here ([`Orders`]), whatever said so, and
//! [`settle`] fires the watches on it. A watch is stored before it looks here,
//! and an ending is remembered before the watches are read, so an order that
//! ends while its watch is being set is caught by one of the two, and firing
//! claims the row, so never by both.
//!
//! The broker is asked for its order book only where an update may have been
//! missed: after a sign-in, a new broker session, a stream that was down, an
//! update that was lost, a sleep, and when a paused watch goes on.
//!
//! **An order belongs to the account it was placed in.** The sandbox's and a
//! broker's may carry one number, and so may two brokers', so a watch is
//! settled only by its own book ([`WatchedOrder`]).
//!
//! How it ended is the account's to tell: a bot whose account tools were
//! switched off since comes back, as it said it would, and hears only that
//! the order has ended ([`saw`]).

use super::order_state::OrderState;
use super::store::{self, Saw, Target, WatchedOrder};
use super::{fired, Watching};
use crate::agent::bots;
use crate::agent::tools::account::account_allowed;
use crate::agent::unattended::ties::account_now;
use crate::error::{AppError, Result};
use crate::events::bus::{Lane, Subscriber};
use crate::events::{Event, OrderUpdate, Topic};
use crate::services::account_service;
use crate::services::broker_runtime::OrderSource;
use crate::services::feed_state;
use crate::state::AppState;
use async_trait::async_trait;
use indexmap::IndexMap;
use parking_lot::Mutex;
use rusqlite::Connection;
use serde_json::{json, Value};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Weak};
use std::time::Duration;
use tokio::sync::Notify;
use tokio::time::Instant;
use tokio_util::sync::CancellationToken;

/// Endings remembered (the web's `REMEMBERED`).
const REMEMBERED: usize = 500;
/// How often the sign-in and the broker's order stream are looked at.
const LOOK_EVERY: Duration = Duration::from_secs(2);
/// An order book that could not be read is asked for again after this long.
const READ_AGAIN: Duration = Duration::from_secs(30);

/// How the orders of the day ended, owned by the Agent module.
#[derive(Default)]
pub struct Orders {
    endings: Mutex<IndexMap<WatchedOrder, OrderState>>,
    /// Rung when an order ended or a watch was set.
    bell: Notify,
    /// The book has to be read: an ending may have been missed.
    unsure: AtomicBool,
}

impl Orders {
    /// Settle what is known now.
    pub fn look(&self) {
        self.bell.notify_one();
    }

    /// An ending may have been missed: read the order books again.
    pub fn read_again(&self) {
        self.unsure.store(true, Ordering::SeqCst);
        self.bell.notify_one();
    }

    fn remember(&self, order: WatchedOrder, state: OrderState) {
        let mut endings = self.endings.lock();
        endings.shift_remove(&order);
        endings.insert(order, state);
        while endings.len() > REMEMBERED {
            endings.shift_remove_index(0);
        }
    }

    fn ending(&self, order: &WatchedOrder) -> Option<OrderState> {
        self.endings.lock().get(order).cloned()
    }

    /// The broker, or the sandbox, said how an order stands.
    fn heard(&self, app: &AppState, update: &OrderUpdate) {
        // A cancel the broker refused shows as the order's status.
        if update.orderid.is_empty() || update.still_working {
            return;
        }
        let state = OrderState::of_update(update);
        if !state.has_ended() {
            return;
        }
        if update.fill_only {
            // One fill of it is complete, which says nothing of the order.
            self.read_again();
            return;
        }
        let sandbox = update.mode == "analyze";
        let account = if sandbox { None } else { account_now(app) };
        if !sandbox && account.is_none() {
            return;
        }
        let order = WatchedOrder {
            orderid: update.orderid.clone(),
            sandbox,
            account,
        };
        self.remember(order, state);
        self.look();
    }
}

/// Whether the broker sends OpenAlgo its order updates.
pub fn updates_reach(app: &AppState) -> bool {
    !matches!(
        app.runtime.order_source(),
        OrderSource::None | OrderSource::NotStarted
    )
}

struct Updates(Weak<AppState>);

#[async_trait]
impl Subscriber for Updates {
    fn name(&self) -> &'static str {
        "AgentOrderWatches"
    }

    fn topics(&self) -> Vec<Topic> {
        vec![Topic::OrderUpdate]
    }

    async fn handle(&self, event: Arc<Event>) {
        if let (Event::OrderUpdate(update), Some(app)) = (event.as_ref(), self.0.upgrade()) {
            app.agent.watches().orders.heard(&app, update);
        }
    }
}

pub(super) fn start(app: &Arc<AppState>) {
    let me = Arc::downgrade(app);
    app.bus
        .subscribe(Arc::new(Updates(me.clone())), Lane::Critical);
    let (watching, quit) = (app.agent.watches().clone(), app.shutdown.clone());
    app.spawn(run(me, watching, quit));
}

/// What an update can be missed by: when one of these is another, the order
/// books are read.
#[derive(Debug, Clone, Default, PartialEq)]
struct Seen {
    user: Option<String>,
    broker_session: u64,
    streams: bool,
    lost: u64,
}

impl Seen {
    fn now(app: &AppState) -> Seen {
        Seen {
            user: crate::session::of_the_app(app).map(|(_, user)| user),
            broker_session: app.bus.session_generation(),
            streams: feed_state::order_updates(app)["connected"] != json!(false),
            lost: app.bus.gap_count(),
        }
    }
}

async fn run(app: Weak<AppState>, watching: Arc<Watching>, quit: CancellationToken) {
    let orders = &watching.orders;
    let (mut seen, mut again) = (Seen::default(), None);
    loop {
        let mut rang = tokio::select! {
            _ = quit.cancelled() => return,
            _ = orders.bell.notified() => true,
            _ = tokio::time::sleep(LOOK_EVERY) => false,
        };
        let Some(app) = app.upgrade() else { return };
        let now = Seen::now(&app);
        // A stream that went down tells nothing yet; the read is for when it
        // is back. What ended while nobody was signed in is not waited for: a
        // stream that never starts, or the sandbox's order, would not be told.
        if now != seen && (now.streams || now.user != seen.user) {
            orders.unsure.store(true, Ordering::SeqCst);
        }
        seen = now;
        let Some(user) = seen.user.clone() else {
            orders.endings.lock().clear();
            continue;
        };
        if again.is_some_and(|at: Instant| at <= Instant::now()) {
            orders.unsure.store(true, Ordering::SeqCst);
        }
        tokio::select! {
            _ = quit.cancelled() => return,
            _ = async {
                if orders.unsure.swap(false, Ordering::SeqCst) {
                    again = match read_books(&app, &user).await {
                        Ok(()) => None,
                        Err(e) => {
                            tracing::warn!("Whether a watched order has ended could not be read: {}", e);
                            Some(Instant::now() + READ_AGAIN)
                        }
                    };
                    rang = true;
                }
                if rang && !settle(&app, &user).await {
                    // Tried again at the next look.
                    orders.look();
                    tokio::time::sleep(LOOK_EVERY).await;
                }
            } => {}
        }
    }
}

/// The orders that are watched and not known to have ended.
async fn unknown(app: &Arc<AppState>, user: &str) -> Result<Vec<WatchedOrder>> {
    let user = user.to_string();
    let rows = app.blocking(move |ctx| store::orders(&*ctx.sqlite.conn()?, &user, ctx.now()));
    let mut orders = Vec::new();
    for row in rows.await? {
        if let Target::Order(order) = row.target {
            let known = app.agent.watches().orders.ending(&order).is_some();
            if !known && !orders.contains(&order) {
                orders.push(order);
            }
        }
    }
    Ok(orders)
}

/// Look for the watched orders in the books they are in, and remember the
/// ones that ended. An order its book does not show says nothing: its watch
/// goes on until its time.
async fn read_books(app: &Arc<AppState>, user: &str) -> Result<()> {
    let (sandbox, live): (Vec<_>, Vec<_>) = unknown(app, user)
        .await?
        .into_iter()
        .partition(|order| order.sandbox);
    let orders = &app.agent.watches().orders;
    for order in sandbox {
        let Ok(reply) = app.sandbox.order_status(&order.orderid).await else {
            continue;
        };
        let state = OrderState::of_row(&serde_json::to_value(&reply.data)?);
        if state.has_ended() {
            orders.remember(order, state);
        }
    }
    let account = account_now(app);
    let ours: Vec<WatchedOrder> = live
        .into_iter()
        .filter(|order| account.is_some() && order.account == account)
        .collect();
    if ours.is_empty() {
        return Ok(());
    }
    let ended = ended_in_the_book(app, ours).await?;
    // Another account was connected while its book was read.
    if account_now(app) == account {
        for (order, state) in ended {
            orders.remember(order, state);
        }
    }
    Ok(())
}

/// Which of the connected account's `orders` have ended, read from its book
/// once. While analyzer mode is on the broker is not asked, and the next
/// update or start tells.
async fn ended_in_the_book(
    app: &Arc<AppState>,
    orders: Vec<WatchedOrder>,
) -> Result<Vec<(WatchedOrder, OrderState)>> {
    let book = account_service::orderbook(app).await;
    if is_the_sandboxs(&book.body) {
        return Ok(Vec::new());
    }
    if book.status != 200 {
        let why = format!("the order book answered {}", book.status);
        return Err(AppError::Internal(why));
    }
    let rows = book.body["data"]["orders"].as_array();
    let rows = rows.map(Vec::as_slice).unwrap_or_default();
    let mut ended = Vec::new();
    for order in orders {
        let Some(row) = rows.iter().find(|row| row["orderid"] == order.orderid) else {
            continue;
        };
        let mut state = OrderState::of_row(row);
        if !state.has_ended() {
            continue;
        }
        // The book's row names no price it traded at.
        let asked = json!({"orderid": order.orderid});
        let told = account_service::order_status(app, &asked).await;
        if told.status == 200 && !is_the_sandboxs(&told.body) {
            let fuller = OrderState::of_row(&told.body["data"]);
            if fuller.has_ended() {
                state = fuller;
            }
        }
        ended.push((order, state));
    }
    Ok(ended)
}

fn is_the_sandboxs(answer: &Value) -> bool {
    answer["mode"] == "analyze"
}

/// Whether the bot `id` has its account tools on now; one that cannot be read
/// has not.
fn reads_account(app: &AppState, conn: &Connection, id: Option<i64>, user: &str) -> bool {
    bots::service::of_turn(conn, id, user)
        .is_ok_and(|bot| account_allowed(&bot.scope(app.agent.toolkits(), false)))
}

/// What the watch on `order` tells its bot of how it ended.
fn saw(order: &WatchedOrder, state: &OrderState, reads_account: bool) -> Saw {
    if !reads_account {
        return Saw {
            price: None,
            words: format!("Order {} has ended, and this bot's account tools are off, so how it ended is not told here. You watched it for", order.orderid),
            outside: false,
        };
    }
    Saw {
        price: state.price(),
        words: state.ended_words(&order.orderid),
        outside: state.quotes_the_broker(),
    }
}

/// Fire the watches on the orders that are known to have ended; false when
/// one could not be stored.
async fn settle(app: &Arc<AppState>, user: &str) -> bool {
    let user = user.to_string();
    let read = app.blocking(move |ctx| {
        let conn = ctx.sqlite.conn()?;
        let rows = store::orders(&conn, &user, ctx.now())?.into_iter();
        let told = rows.map(|row| {
            let allowed = reads_account(ctx, &conn, row.bot, &user);
            (row, allowed)
        });
        Ok(told.collect::<Vec<_>>())
    });
    let rows = match read.await {
        Ok(rows) => rows,
        Err(e) => {
            tracing::error!("The watched orders could not be read: {}", e);
            return false;
        }
    };
    let orders = &app.agent.watches().orders;
    let met = rows.iter().filter_map(|(row, reads_account)| {
        let Target::Order(order) = &row.target else {
            return None;
        };
        let ended = orders.ending(order)?;
        let state = ended.of(&row.symbol, &row.exchange);
        Some((row.id, saw(order, &state, *reads_account)))
    });
    fired(app, met.collect()).await.is_empty()
}
