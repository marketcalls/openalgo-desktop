//! What an order has filled, as the book books it: from an order update, and
//! from what OpenAlgo read of the order itself.
//!
//! An order that was cancelled or rejected after part of it filled holds that
//! part, and so does an order that is still open. The web's book takes only
//! `complete` and `partial` (`subscribers/strategy_book_subscriber.py`), so
//! those shares were nobody's.

use super::super::dispatch::RunMode;
use super::{BookClose, BookFill, BookOrder, StrategyBook};
use crate::error::Result;
use crate::events::OrderUpdate;
use crate::quantity::Quantity;

/// Statuses whose quantity and price are taken as the web takes them.
const FILLABLE: &[&str] = &["complete", "filled", "partially filled", "partial"];
const COMPLETE: &[&str] = &["complete", "filled"];

/// The fill an order update reports, cumulative; `None` when it reports none
/// that can be booked.
///
/// Of an order that is not complete, only a quantity with the average price it
/// filled at counts. An adapter that works the quantity out from what is no
/// longer pending says "all of it" of an order cancelled unfilled, and a cost
/// of zero would read as all profit; the next update has the price.
pub(super) fn reported<'a>(u: &'a OrderUpdate, mode: RunMode) -> Option<BookFill<'a>> {
    let status = u.order_status.trim().to_ascii_lowercase().replace('_', " ");
    let (filled, average_price) = if FILLABLE.contains(&status.as_str()) {
        // Some brokers report a completed order without restating quantity.
        let filled = if u.filled_quantity == 0 {
            u.quantity
        } else {
            u.filled_quantity
        };
        let average = Some(u.average_price).filter(|price| *price != 0.0);
        (filled, average.unwrap_or(u.price))
    } else if u.average_price > 0.0 {
        (u.filled_quantity.max(Quantity::ZERO), u.average_price)
    } else {
        return None;
    };
    (filled != 0).then_some(BookFill {
        orderid: &u.orderid,
        mode,
        filled_quantity: filled.as_f64(),
        average_price,
        action: &u.action,
        completes_order: COMPLETE.contains(&status.as_str())
            && filled >= u.quantity
            && !u.fill_only,
    })
}

impl StrategyBook {
    /// Take over what a read of `order` found, where no order update said it:
    /// whose the order is first, then what it has filled. The book may have
    /// heard either already; a fill it knows adds nothing.
    ///
    /// A fill without a price is not booked: at a cost of zero the strategy's
    /// P&L would be the whole value of the order, and an update that has the
    /// price would no longer be heard.
    pub(crate) fn catch_up(&self, order: &BookOrder, found: &BookFill) -> Result<()> {
        self.record_order(order)?;
        self.book_found(order.strategy, found)
    }

    /// The same for an order that closes a whole position (`record_close`).
    pub(crate) fn catch_up_close(&self, close: &BookClose, found: &BookFill) -> Result<()> {
        self.record_close(close)?;
        self.book_found(close.placed_by, found)
    }

    fn book_found(&self, strategy: &str, found: &BookFill) -> Result<()> {
        if found.filled_quantity <= 0.0 {
            return Ok(());
        }
        if found.average_price <= 0.0 {
            tracing::warn!(
                "Strategy book: order {} of {} filled {} without a price; it is not booked until one is known",
                found.orderid,
                strategy,
                found.filled_quantity
            );
            return Ok(());
        }
        self.apply_fill(found).map(drop)
    }
}
