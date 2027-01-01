//! What a read of a strategy's order finds is told to the strategy book too:
//! the order reconciler's row of the order book, and the status a Stop reads
//! back after a cancel. No `order.update` announces either, and an order whose
//! answer was lost never had an `order.placed` that said whose it is.

use super::{canonical_status, normalise, OrderUpdate, StrategyModule};
use crate::strategy::book::{BookFill, BookOrder};
use crate::strategy::dispatch::{product_for_exchange, RunMode};
use crate::strategy::store::OrderRow;

impl StrategyModule {
    /// Tell the book that `row` is this strategy's order and what it has
    /// filled. Before the row itself is folded: the book hears the same fill
    /// again without counting it twice, while a row that already says it is
    /// not read again, so a failure between the two loses nothing.
    pub(super) async fn tell_book(&self, row: &OrderRow, found: &OrderUpdate) {
        let Some((run, strategy)) = self.run_and_strategy(row.run_id).await else {
            return;
        };
        let Some(mode) = RunMode::parse(&run.mode) else {
            return;
        };
        let (book, row, found) = (self.book.clone(), row.clone(), found.clone());
        let told = self
            .store
            .blocking(move |_| {
                let product = row
                    .product
                    .unwrap_or_else(|| product_for_exchange(&strategy.product, &row.exchange));
                let order = BookOrder {
                    orderid: &found.orderid,
                    mode,
                    // As `order.placed` tells of a strategy's orders: a name
                    // here would open a second leg beside theirs.
                    user_id: "",
                    strategy: &strategy.name,
                    symbol: &row.symbol,
                    exchange: &row.exchange,
                    product: &product,
                };
                let complete = canonical_status(&normalise(&found.order_status)) == "complete";
                let filled = match found.filled_quantity.whole() {
                    0 if complete => row.qty,
                    filled => filled,
                };
                let fill = BookFill {
                    orderid: &found.orderid,
                    mode,
                    filled_quantity: filled as f64,
                    average_price: found.average_price,
                    action: &row.action,
                    completes_order: complete && filled >= row.qty,
                };
                book.catch_up(&order, &fill)
            })
            .await;
        if let Err(e) = told {
            tracing::error!("Strategy book: a fill that was read could not be booked: {e}");
        }
    }
}
