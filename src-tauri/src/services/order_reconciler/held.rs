//! The Live orders held for the trader (P0-3): what the Health page lists
//! under Unconfirmed Orders, and "Not placed", the trader's word that such an
//! order is not at the broker, which is checked against the broker's books
//! before its owner sends anything again.

use super::{
    leaves_out, may_be_placed, owners, BookSnapshot, Corroboration, OrderReconciler, Unconfirmed,
};
use crate::strategy::dispatch::RunMode;
use chrono::{DateTime, Utc};
use serde_json::Value;

/// What "Not placed" answers while the order's request is still on its way.
pub const STILL_ON_ITS_WAY: &str = "OpenAlgo is still waiting for the broker's answer to this order, and it may still be placed. Nothing was changed. Try again in a minute.";

/// What "Not placed" answers when an owner of orders could not say which of
/// the broker's are its own.
const OWNERS_UNKNOWN: &str = "OpenAlgo could not check this order against its other orders just now. Nothing was changed. Try again.";

/// What it answers when a book, or the part of it with the order's exchange,
/// could not be read.
const ORDERS_UNREAD: &str = "OpenAlgo could not read the broker's order book to check this order. Nothing was changed. Try again.";
const TRADES_UNREAD: &str = "OpenAlgo could not read the broker's trade book to check this order. Nothing was changed. Try again.";

/// What it answers when the order book shows an order that may be this one: by
/// what it says, by what it leaves out, or as its contract is not in OpenAlgo's
/// contract list.
const ORDER_MAY_MATCH: &str = "The broker's order book shows an order that may be this one, so nothing was changed. It matches this one, or it leaves out what would tell the two apart, or it is in a contract that OpenAlgo does not know. Look at that order in your broker's app. If OpenAlgo can tell that it is this one, it follows it from now on and this entry goes away. If the entry stays and it is this one, manage that order and its position at the broker yourself. Once the broker's books no longer show it, usually the next trading day, you can mark this one as not placed. If the position has a stop or a target on the scalping page, remove it there before you close it at the broker.";

/// What it answers when the trade book shows a trade that is this order's by
/// all it says, and when that trade leaves out its contract or its side
/// (IndMoney and Rupeezy take them from the order book), or is in a contract
/// that is not in OpenAlgo's contract list.
const TRADE_MATCHES: &str = "The broker's trade book shows a matching trade, so nothing was changed. Check that position at the broker and manage it there yourself; once the broker's books no longer show the trade, usually the next trading day, you can mark this one as not placed. If the position has a stop or a target on the scalping page, remove it there before you close it at the broker.";
const TRADE_MAY_MATCH: &str = "The broker's trade book shows a trade that may be this order's, so nothing was changed. It leaves out its contract, or whether it bought or sold, or it is in a contract that OpenAlgo does not know. Look at that trade in your broker's app. If it is this order's, manage its position at the broker yourself. If it is another order's, try again once the broker's order book shows that order. Otherwise you can mark this one as not placed once the broker's books no longer show the trade, usually the next trading day. If the position has a stop or a target on the scalping page, remove it there before you close it at the broker.";

/// A Live unconfirmed order whose absence from the broker's book is
/// confirmed but not proven: its claim is held until the trader decides
/// or corroboration releases it (P0-3).
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct HeldOrder {
    /// The owner's name (filled in by the reconciler).
    pub owner: String,
    /// The owner's id for the order, passed back to `confirm_not_placed`.
    pub id: String,
    pub symbol: String,
    pub exchange: String,
    pub action: String,
    pub quantity: i64,
    /// When its first read missed it.
    pub since: DateTime<Utc>,
    /// Trader-facing description.
    pub message: String,
    /// The rest of the order, for re-checking the broker's books before
    /// the trader's "not placed" is accepted (review P1-3). Not shown.
    #[serde(skip)]
    pub product: Option<String>,
    #[serde(skip)]
    pub client_tag: Option<String>,
    #[serde(skip)]
    pub placed_at: Option<DateTime<Utc>>,
    /// The broker's number, when it had accepted the order, and what of it is
    /// known to have filled.
    #[serde(skip)]
    pub order_id: Option<String>,
    #[serde(skip)]
    pub filled: i64,
}

impl HeldOrder {
    /// The order as the matcher reads it.
    pub fn unconfirmed(&self) -> Unconfirmed<'_> {
        Unconfirmed {
            symbol: &self.symbol,
            exchange: &self.exchange,
            action: &self.action,
            quantity: self.quantity,
            product: self.product.as_deref(),
            client_tag: self.client_tag.as_deref(),
            placed_at: self.placed_at,
            net_before: None,
            // Not kept: any shape matches, so the re-check is the stricter.
            pricetype: None,
            price: None,
            trigger_price: None,
            order_id: self.order_id.as_deref(),
            filled: self.filled,
        }
    }
}

/// What the trader is told of an order when the broker did not return the part
/// of the order book with `exchange`: whether it `came_true` is not known.
pub fn part_unread(exchange: &str, came_true: &str) -> String {
    format!(
        "OpenAlgo could not read the {} part of the broker's order book, so it does not know whether it {}. It is not sent again. Check it in your broker's app. OpenAlgo reads the book again every few seconds and looks for the order there; if it is not in it then, you can mark it as not placed on the Health page.",
        exchange, came_true
    )
}

/// The trader-facing text of an order held after the read `book`. It promises
/// nothing about the position: while an exit is held, its owner sends no other
/// one.
pub fn held_message(what: &str, u: &Unconfirmed<'_>, book: &BookSnapshot) -> String {
    held_message_saying(what, u, book, "")
}

/// The same with a sentence on what that means for its position.
pub fn held_message_saying(
    what: &str,
    u: &Unconfirmed<'_>,
    book: &BookSnapshot,
    meanwhile: &str,
) -> String {
    let gap = if meanwhile.is_empty() { "" } else { " " };
    if book.leaves_out(u.exchange) {
        return format!(
            "{}: the broker did not confirm the {} {} {} on {}, and {}{}{}",
            what,
            u.action,
            u.quantity,
            u.symbol,
            u.exchange,
            part_unread(u.exchange, "was placed"),
            gap,
            meanwhile
        );
    }
    format!(
        "{}: the broker did not confirm the {} {} {} on {}, and OpenAlgo did not find it in the order book. It may still be at the broker, so it is not sent again.{}{} Check the broker's order book and trade book. If the order is not there, mark it as not placed on the Health page to resume. If it is there, OpenAlgo cannot tell that it is this one: manage it and its position at the broker yourself.",
        what, u.action, u.quantity, u.symbol, u.exchange, gap, meanwhile
    )
}

/// The trader-facing text, said once, of an order followed as working behind
/// a refused cancel or change (`BookOrder::change_refused`). The broker may
/// leave that word on the row after the order has ended, which cannot be told
/// from here, and whoever waits for the order then waits for good:
/// `meanwhile` says what does not happen until it ends.
pub fn refused_change_message(whose: &str, order: &str, meanwhile: &str) -> String {
    let then = "Check the order at the broker: if it has ended and the position is still open, close the position yourself.";
    refused_change_saying(whose, order, meanwhile, then)
}

/// The same, with what the trader does about it in `then`: an owner that
/// still manages a position must not send the trader to close it.
pub(crate) fn refused_change_saying(
    whose: &str,
    order: &str,
    meanwhile: &str,
    then: &str,
) -> String {
    format!(
        "{}: the broker refused a cancel or a change of {} and shows the order as rejected, but it may still be working. {} {}",
        whose, order, meanwhile, then
    )
}

impl OrderReconciler {
    /// Every Live unconfirmed order held for the trader, across owners.
    pub fn held_orders(&self) -> Vec<HeldOrder> {
        let mut out = Vec::new();
        for o in self.owners() {
            for mut h in o.held_orders() {
                h.owner = o.name().to_string();
                out.push(h);
            }
        }
        out
    }

    /// The trader confirms that a held order was not placed (checked in the
    /// broker's order book and trade book): its owner releases the claim and
    /// manages the position again. Then a pass runs at once.
    pub async fn confirm_not_placed(&self, owner: &str, id: &str) -> Result<(), String> {
        let Some(o) = self.owners().into_iter().find(|o| o.name() == owner) else {
            return Err("That order is no longer held. Refresh the page.".into());
        };
        // Under the pass lock: no pass binds the order while it is released.
        let decided = {
            let _one = self.pass_lock.lock().await;
            let Some(held) = o.held_orders().into_iter().find(|h| h.id == id) else {
                return Err("That order is no longer held. Refresh the page.".into());
            };
            // Asked before the books are read: a request that is still on
            // its way could arrive after them.
            if let Some(why) = o.not_placed_refusal(id) {
                return Err(why);
            }
            // The trader's word is checked against the broker's books once
            // more: an order or a trade that has turned up since keeps it
            // held (review P1-3).
            self.recheck_not_placed(&held).await?;
            o.confirm_not_placed(id).await
        };
        match decided {
            Ok(true) => {
                tracing::warn!("Trader confirmed held {} order {} as not placed", owner, id);
                self.wake.notify_one();
                Ok(())
            }
            Ok(false) => Err("That order is no longer held. Refresh the page.".into()),
            Err(e) => Err(e),
        }
    }

    /// Read the order book and the trade book once, and refuse "not placed"
    /// when either shows the held order (a matching order, several, or a
    /// matching trade) or cannot be read for its exchange, or when nobody can
    /// say whose the orders in them are.
    async fn recheck_not_placed(&self, held: &HeldOrder) -> Result<(), String> {
        let u = held.unconfirmed();
        let read = self.gateway.order_book_read(RunMode::Live).await;
        let read = read.map_err(|e| {
            tracing::warn!("Order book unreadable while checking a held order: {}", e);
            ORDERS_UNREAD
        })?;
        if leaves_out(read.unread, u.exchange) {
            return Err(ORDERS_UNREAD.into());
        }
        let rows = read.rows;
        let ids = rows.iter().map(|r| r.order_id.clone()).collect();
        let owned = owners::owned(&self.owners(), ids).await;
        let owned = owned.ok_or(OWNERS_UNKNOWN)?;
        let bound = |oid: &str| owned.contains(oid);
        if may_be_placed(&rows, &u, &bound) {
            // An order that cannot be told from another one stays held.
            return Err(ORDER_MAY_MATCH.into());
        }
        let trades = self.gateway.trades(RunMode::Live).await;
        let trades = trades.map_err(|_| TRADES_UNREAD)?;
        let trades = Corroboration::from_books(&trades, &Value::Null);
        if trades.trades_left_out(u.exchange) {
            return Err(TRADES_UNREAD.into());
        }
        let owned = owners::owned(&self.owners(), trades.traded_orders()).await;
        let owned = owned.ok_or(OWNERS_UNKNOWN)?;
        let anothers = |oid: &str| owned.contains(oid);
        if !trades.trade_seen(&u, &anothers) {
            return Ok(());
        }
        let unsaid = trades.all_leave_something_out(&u, &anothers);
        Err(if unsaid {
            TRADE_MAY_MATCH.into()
        } else {
            TRADE_MATCHES.into()
        })
    }
}
