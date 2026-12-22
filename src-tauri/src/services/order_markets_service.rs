//! Gives each adapter the table it keeps its order markets in
//! (`Broker::keep_order_markets`), before a session starts, so an order
//! resting from before a restart is still found.

use crate::brokers::common::order_markets::{OrderMarket, OrderMarketStore};
use crate::db::sqlite::{order_markets, SqliteDb};
use crate::error::Result;
use crate::state::AppState;
use std::sync::Arc;

/// One broker's rows of `broker_order_markets`.
struct Table {
    db: Arc<SqliteDb>,
    broker: &'static str,
}

impl OrderMarketStore for Table {
    fn load(&self) -> Result<Vec<OrderMarket>> {
        order_markets::all(&*self.db.conn()?, self.broker)
    }

    fn save(&self, market: &OrderMarket) -> Result<()> {
        order_markets::save(&*self.db.conn()?, self.broker, market)
    }

    fn forget(&self, market: &str, used_at_ms: i64) -> Result<()> {
        order_markets::forget(&*self.db.conn()?, self.broker, market, used_at_ms)
    }
}

/// Give every adapter its store (at start-up).
pub fn start(state: &AppState) {
    for broker in state.brokers.list() {
        broker.keep_order_markets(Arc::new(Table {
            db: state.sqlite.clone(),
            broker: broker.id(),
        }));
    }
}
