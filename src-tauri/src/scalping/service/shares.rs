//! The strategy book's side of what the monitor tells it (`monitor::shares`).

use crate::events::ClosingOrder;
use crate::scalping::monitor::{ReadOrder, ToBook, SCALPING_STRATEGY};
use crate::state::AppState;
use crate::strategy::book::{BookClose, BookFill, BookOrder, StrategyBook, SCALPING_EXIT};

/// Tell the strategy book of the terminal's orders.
pub(crate) fn tell_book(ctx: &AppState, what: ToBook) {
    let read = match what {
        ToBook::Closing(event) => {
            ctx.bus.publish(*event);
            return;
        }
        ToBook::Read(read) => read,
    };
    if let Err(e) = record(&ctx.strategy.book, &read) {
        let id = &read.order_id;
        tracing::error!("Strategy book: scalping order {id} could not be booked: {e}");
    }
}

/// Whose the order is first, then what it has filled.
fn record(book: &StrategyBook, read: &ReadOrder) -> crate::error::Result<()> {
    let fill = BookFill {
        orderid: &read.order_id,
        mode: read.mode,
        filled_quantity: read.filled as f64,
        average_price: read.average_price,
        action: &read.action,
        completes_order: read.complete,
    };
    let Some(beside) = read.closes_beside else {
        let order = BookOrder {
            orderid: &read.order_id,
            mode: read.mode,
            // As its `order.placed` tells of it.
            user_id: "",
            strategy: SCALPING_STRATEGY,
            symbol: &read.symbol,
            exchange: &read.exchange,
            product: &read.product,
        };
        return book.catch_up(&order, &fill);
    };
    let of = |orderid: &str, quantity: i64| ClosingOrder {
        orderid: orderid.to_string(),
        quantity: quantity as f64,
    };
    let orders = [of(&read.order_id, read.quantity), of("", beside)];
    let close = BookClose {
        mode: read.mode,
        placed_by: SCALPING_EXIT,
        symbol: &read.symbol,
        exchange: &read.exchange,
        product: &read.product,
        orders: &orders[..if beside > 0 { 2 } else { 1 }],
    };
    book.catch_up_close(&close, &fill)
}
