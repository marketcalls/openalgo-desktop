//! Prices and orders a bot watches for in a chat, with no model running (the
//! web's `services/agent/watches.py` and `order_watches.py`).
//!
//! - The bot sets one with `watch_price` or `watch_order` ([`set_price`],
//!   [`set_order`]); the trader sees it above the message box and cancels it
//!   there ([`page`]). [`store`] keeps them; [`level`] and [`order_state`]
//!   read what is waited for and say it.
//! - [`prices`] judges every price of the market data feed as it comes, and
//!   [`follower`] is the tasks around it; [`orders`] hears how orders end.
//! - A watch that is met becomes a check-back due at once, in one
//!   transaction ([`store::fire`]), so its bot comes back the way
//!   [`crate::agent::check_backs`] brings it: once, through the waiting line,
//!   with a word in the Inbox when it cannot.
//! - [`expiry`] ends the ones whose time is over.
//!
//! **A watch places no order.** What the bot then asks for waits for the
//! trader, as in every answer.

pub mod expiry;
mod follower;
pub mod level;
mod notice;
pub mod order_state;
pub mod orders;
pub mod page;
pub mod prices;
pub mod store;

#[cfg(test)]
mod tests;

use crate::agent::also_send::SendTo;
use crate::agent::check_backs::times::{checked_note, label};
use crate::agent::check_backs::{stored, Setter, Told};
use crate::agent::events;
use crate::agent::prompts::PromptSection;
use crate::agent::unattended::ties::account_now;
use crate::error::Result;
use crate::state::AppState;
use level::{price_text, until, Level};
use order_state::OrderState;
use rusqlite::Connection;
use serde_json::Value;
use std::future::Future;
use std::sync::Arc;
use store::{NewWatch, Saw, Target, Watch, WatchedOrder};
use tokio::sync::Notify;

/// The toolkit of both tools.
pub const TOOLKIT: &str = "watch";

pub const NOT_FOUND: &str = "No such watch in this chat.";
pub const ENDED: &str = "This watch has already fired, expired or been cancelled.";

/// How long one lasts where the call does not say.
const PRICE_DAYS: i64 = 7;
const ORDER_DAYS: i64 = 1;

const PAUSED_MARK: &str = " (paused by the trader: not checked until they resume it)";
const NO_NOTE: &str = "Say what to do when the price gets there.";
const NO_ORDER_NOTE: &str = "Say what to do when the order ends.";
const NO_SEND_TO: &str = "Give send_to: the channels to also send its answer to, or [] for none.";
const NO_UPDATES: &str = "The broker sends OpenAlgo no order updates, so nothing would bring you back when it ends. Use check_back to look at it again at a set time.";

/// What is watched now, owned by the Agent module.
#[derive(Default)]
pub struct Watching {
    pub prices: prices::Prices,
    pub orders: orders::Orders,
    /// Rung when a watch was set, changed or ended.
    changed: Notify,
}

impl Watching {
    /// What is watched has changed: read it again now.
    pub fn changed(&self) {
        self.changed.notify_one();
    }
}

/// Start the tasks that watch, once, at startup. They are the app's and end
/// with it.
pub fn start(app: &Arc<AppState>) {
    follower::start(app);
    orders::start(app);
}

/// Store what watches saw, each with the check-back it becomes, and start
/// them: the ones that could not be stored. One that had ended before is
/// done with.
async fn fired(app: &Arc<AppState>, saw: Vec<(i64, Saw)>) -> Vec<i64> {
    if saw.is_empty() {
        return Vec::new();
    }
    let ids: Vec<i64> = saw.iter().map(|(id, _)| *id).collect();
    let stored = app.blocking(move |ctx| {
        let (conn, now) = (ctx.sqlite.conn()?, ctx.now());
        let fire = |(id, saw): &(i64, Saw)| (*id, store::fire(&conn, *id, saw, now));
        Ok(saw.iter().map(fire).collect::<Vec<_>>())
    });
    let stored = match stored.await {
        Ok(stored) => stored,
        Err(e) => {
            tracing::error!("What the watches saw could not be stored: {}", e);
            return ids;
        }
    };
    let (mut chats, mut unstored) = (Vec::new(), Vec::new());
    for (id, fired) in stored {
        match fired {
            Ok(chat) => chats.extend(chat),
            Err(e) => {
                tracing::error!("What watch {} saw could not be stored: {}", id, e);
                unstored.push(id);
            }
        }
    }
    if !chats.is_empty() {
        for chat in chats {
            events::watches_changed(app, chat);
            events::check_backs_changed(app, chat);
        }
        app.agent.unattended().ring();
        app.agent.watches().changed();
    }
    unstored
}

/// What a call wants of either kind of watch.
#[derive(Debug, Clone, Default)]
pub struct Wanted {
    pub note: String,
    /// 0 where the call does not say.
    pub days: i64,
    /// None where the call names no channels.
    pub send_to: Option<Value>,
}

/// A watch whose words were checked, to be stored.
struct Ready {
    symbol: String,
    exchange: String,
    target: Target,
    price: Option<f64>,
    note: String,
    expires_at: chrono::DateTime<chrono::Utc>,
    send_to: Option<Value>,
}

/// Watch for a price. `price_now` is asked for only once the call holds.
pub async fn set_price(
    app: &Arc<AppState>,
    by: Setter,
    (symbol, exchange): (String, String),
    when: &str,
    wanted: Wanted,
    price_now: impl Future<Output = Option<f64>>,
) -> Told {
    let level = Level::parse(when)?;
    let note = checked_note(&wanted.note, NO_NOTE)?;
    let expires_at = until(wanted.days, PRICE_DAYS, app.now())?;
    let price = price_now.await;
    if let Some(price) = price.filter(|price| level.is_met_by(*price)) {
        return Err(format!(
            "{} is at {}, already {}.",
            symbol,
            price_text(price),
            level.words()
        ));
    }
    let seen = price.map_or(String::new(), |p| format!(" (now {})", price_text(p)));
    let what = format!("{} {}{}", symbol, level.words(), seen);
    let ready = Ready {
        symbol,
        exchange,
        target: Target::Price(level),
        price,
        note,
        expires_at,
        send_to: wanted.send_to,
    };
    let comes_back = "You come back to this chat when it is met; the trader can cancel it.";
    let told = set(app, by, ready, what, comes_back).await;
    app.agent.watches().changed();
    told
}

/// An order as its book shows it, and whether that book is the sandbox's.
#[derive(Debug, Clone)]
pub struct Found {
    pub state: OrderState,
    pub sandbox: bool,
}

/// Watch an order. `read` is asked for only once the call holds.
pub async fn set_order(
    app: &Arc<AppState>,
    by: Setter,
    orderid: String,
    wanted: Wanted,
    read: impl Future<Output = std::result::Result<Found, String>>,
) -> Told {
    let note = checked_note(&wanted.note, NO_ORDER_NOTE)?;
    let expires_at = until(wanted.days, ORDER_DAYS, app.now())?;
    // Before the book is read: an order of another account is not in it.
    let account = account_now(app);
    let Found { state, sandbox } = read.await?;
    let named = state.named(&orderid);
    if state.has_ended() {
        return Err(format!(
            "The order {} is already {}.",
            named,
            state.outcome()
        ));
    }
    if !sandbox && (account.is_none() || !orders::updates_reach(app)) {
        return Err(NO_UPDATES.into());
    }
    let what = format!("the order {}, {} now", named, state.status);
    let order = WatchedOrder {
        orderid,
        sandbox,
        account: account.filter(|_| !sandbox),
    };
    let ready = Ready {
        symbol: state.symbol,
        exchange: state.exchange,
        target: Target::Order(order),
        price: None,
        note,
        expires_at,
        send_to: wanted.send_to,
    };
    let comes_back = "You come back to this chat when it completes, is rejected or is cancelled; the trader can cancel the watch.";
    let told = set(app, by, ready, what, comes_back).await;
    // It may have ended while its watch was being set.
    app.agent.watches().orders.look();
    told
}

async fn set(
    app: &Arc<AppState>,
    by: Setter,
    ready: Ready,
    what: String,
    comes_back: &'static str,
) -> Told {
    let chat = by.chat;
    let told = stored(app, "Could not store the watch", move |ctx, conn| {
        let named = ready.send_to.unwrap_or_default();
        let chosen = match by.chooser.choose(ctx, conn, &named, &SendTo::default())? {
            Ok(chosen) => chosen,
            Err(why) => return Ok(Err(why)),
        };
        let new = NewWatch {
            user: &by.user,
            bot: by.bot,
            conversation: by.chat,
            symbol: &ready.symbol,
            exchange: &ready.exchange,
            target: &ready.target,
            note: &ready.note,
            price: ready.price,
            expires_at: ready.expires_at,
            set_with: &by.set_with(chosen.to.clone()),
            outside: by.chooser.has_read_outside(),
        };
        Ok(store::add(conn, &new, ctx.now())?.map(|id| {
            format!(
                "Watch #{}: {}, until {}. {}{}",
                id,
                what,
                label(ready.expires_at),
                comes_back,
                chosen.line()
            )
        }))
    });
    told_of(app, chat, told.await)
}

/// The page of a chat reads its watches again where something came of a call.
fn told_of(app: &Arc<AppState>, chat: i64, told: Told) -> Told {
    if told.is_ok() {
        events::watches_changed(app, chat);
    }
    told
}

/// Drop one of the chat's.
pub async fn cancel(app: &Arc<AppState>, user: &str, chat: i64, id: i64) -> Told {
    let user = user.to_string();
    let told = stored(app, "Could not cancel the watch", move |ctx, conn| {
        Ok(if store::cancel(conn, id, chat, &user, ctx.now())? {
            Ok(format!("Watch #{} is dropped.", id))
        } else {
            Err(NOT_FOUND.into())
        })
    });
    let told = told_of(app, chat, told.await);
    app.agent.watches().changed();
    told
}

/// Change only where the answer of one of the chat's also goes.
pub async fn change_send_to(
    app: &Arc<AppState>,
    by: Setter,
    id: i64,
    send_to: Option<Value>,
) -> Told {
    let Some(named) = send_to else {
        return Err(NO_SEND_TO.into());
    };
    let chat = by.chat;
    let told = stored(app, "Could not change the watch", move |ctx, conn| {
        let Some(row) = store::get(conn, id, &by.user)?.filter(|row| row.conversation == chat)
        else {
            return Ok(Err(NOT_FOUND.into()));
        };
        let chosen = match by.chooser.choose(ctx, conn, &named, &row.set_with.to)? {
            Ok(chosen) => chosen,
            Err(why) => return Ok(Err(why)),
        };
        if !store::change_send_to(conn, id, chat, &by.user, &chosen.to)? {
            return Ok(Err(ENDED.into()));
        }
        let mut said = chosen.line();
        if chosen.to.is_empty() {
            said = format!(" Its answer stays in this chat.{}", said);
        }
        Ok(Ok(format!("Watch #{} is changed.{}", id, said)))
    });
    told_of(app, chat, told.await)
}

/// What the question at quit says of them; none while nothing is watched.
pub fn at_quit(conn: &Connection) -> Result<Option<String>> {
    let count = |n: i64, what: &str| match n {
        0 => None,
        1 => Some(format!("1 {}", what)),
        n => Some(format!("{} {}s", n, what)),
    };
    let (prices, orders) = store::watching(conn)?;
    let watched: Vec<String> = [count(prices, "price"), count(orders, "order")]
        .into_iter()
        .flatten()
        .collect();
    Ok((!watched.is_empty()).then(|| {
        format!(
            "The Agent watches {} for you, and sees nothing of what happens while OpenAlgo is closed.",
            watched.join(" and ")
        )
    }))
}

fn line(row: &Watch) -> String {
    let paused = if row.is_paused() { PAUSED_MARK } else { "" };
    let until = format!("{}{}", label(row.expires_at), paused);
    match &row.target {
        Target::Price(level) => {
            let seen = row.last_price;
            let seen = seen.map_or(String::new(), |p| format!(", last seen {}", price_text(p)));
            format!(
                "- #{} {} ({}) {}{}, until {}: {}",
                row.id,
                row.symbol,
                row.exchange,
                level.words(),
                seen,
                until,
                row.note
            )
        }
        Target::Order(order) => format!(
            "- #{} order {} ({}, {}), until it ends or {}: {}",
            row.id, order.orderid, row.symbol, row.exchange, until, row.note
        ),
    }
}

/// The chat's watches that are on, so the bot knows what it set.
pub fn section(conn: &Connection, chat: i64, user: &str) -> Result<Option<PromptSection>> {
    let rows = store::of_chat(conn, chat, user)?;
    let mut lines: Vec<String> = rows.iter().filter(|row| row.is_on()).map(line).collect();
    if lines.is_empty() {
        return Ok(None);
    }
    lines.push(
        "Plain code reads each price as it comes, and an order's own update ends its watch; either brings you back to this chat. A watch places no order. To drop one, call watch_price with its number as cancel."
            .into(),
    );
    Ok(Some(PromptSection::new(
        "watches",
        "WATCHES YOU SET IN THIS CHAT",
        &lines.join("\n"),
        996,
    )))
}
