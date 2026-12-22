//! The markets an adapter placed orders in, kept across a restart.
//!
//! CoinDCX has no call that lists every open spot order: each read names a
//! market. An order whose market was forgotten is out of the order book and
//! out of Cancel All while it still works at the broker, so the adapter
//! remembers its markets, and the app gives it a store to keep them in
//! (`Broker::keep_order_markets`).

use crate::error::Result;

/// One market, and when an order was last sent to it (epoch ms).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OrderMarket {
    pub market: String,
    pub used_at_ms: i64,
}

/// Where one broker's order markets are kept. Calls block on the database:
/// an adapter runs them off the async workers.
pub trait OrderMarketStore: Send + Sync {
    fn load(&self) -> Result<Vec<OrderMarket>>;
    fn save(&self, market: &OrderMarket) -> Result<()>;
    /// Drop `market`, unless it was used after `used_at_ms`.
    fn forget(&self, market: &str, used_at_ms: i64) -> Result<()>;
}
