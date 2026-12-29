//! A run's share in the strategy book, kept from what the run reads of its
//! own orders: the status reads that follow an order, and the order book
//! that settles one whose answer was lost. No order update announces either,
//! and without one the Positions page said that the run held nothing.

use super::{orders, store, Runner};
use crate::strategy::book::{BookFill, BookOrder};
use crate::strategy::dispatch::RunMode;

impl Runner {
    /// Tell the strategy book that order `oid` is this deployment's, and what
    /// it has filled by `now`. The book may have heard either already; it
    /// counts nothing twice.
    pub(super) async fn tell_book(
        &self,
        o: &store::OrderRow,
        oid: &str,
        now: Option<&orders::Progress>,
    ) {
        let Some(mode) = RunMode::parse(&o.mode) else {
            return;
        };
        let (o, oid, now) = (o.clone(), oid.to_string(), now.cloned());
        let told = self
            .blocking(move |me| {
                let filled = now.as_ref().map_or(0, |p| p.filled);
                let price = now.as_ref().and_then(|p| p.average_price);
                let order = BookOrder {
                    orderid: &oid,
                    mode,
                    user_id: "",
                    strategy: &o.deployment,
                    symbol: &o.symbol,
                    exchange: &o.exchange,
                    product: &o.product,
                };
                let fill = BookFill {
                    orderid: &oid,
                    mode,
                    filled_quantity: filled as f64,
                    average_price: price.or(o.average_price).unwrap_or(0.0),
                    action: &o.action,
                    completes_order: now.is_some_and(|p| p.status == "filled")
                        && filled >= o.quantity,
                };
                me.services().tell_book(&order, &fill)
            })
            .await;
        if let Err(e) = told {
            tracing::error!("Strategy book: an OpenScript order was not told to it: {e}");
        }
    }
}
