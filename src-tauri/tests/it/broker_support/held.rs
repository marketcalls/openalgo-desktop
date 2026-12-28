//! An order whose answer was lost, held for the trader.

use openalgo_desktop_lib::error::AppError;
use openalgo_desktop_lib::services::order_reconciler::{BookSnapshot, HeldOrder, OrderOwner};
use openalgo_desktop_lib::state::AppState;
use openalgo_desktop_lib::strategy::dispatch::RunMode;
use std::collections::HashSet;
use std::sync::Arc;

/// Who sent it.
struct Holder(HeldOrder);

#[async_trait::async_trait]
impl OrderOwner for Holder {
    fn name(&self) -> &'static str {
        "holder"
    }
    fn has_open_orders(&self, _: RunMode) -> bool {
        false
    }
    fn owned_among(&self, _: &[String]) -> Result<HashSet<String>, AppError> {
        Ok(HashSet::new())
    }
    async fn reconcile(&self, _: RunMode, _: &BookSnapshot) -> Result<usize, AppError> {
        Ok(0)
    }
    fn held_orders(&self) -> Vec<HeldOrder> {
        vec![self.0.clone()]
    }
    async fn confirm_not_placed(&self, _: &str) -> Result<bool, String> {
        Ok(true)
    }
}

/// The trader marks a Buy of 1 `symbol` on CRYPTO, sent a minute ago, as not
/// placed: what the check of the broker's books says.
pub async fn marks_a_lost_buy(ctx: &AppState, symbol: &str) -> Result<(), String> {
    ctx.reconciler.stop();
    let placed_at = ctx.now() - chrono::Duration::minutes(1);
    ctx.reconciler.register(Arc::new(Holder(HeldOrder {
        owner: "holder".into(),
        id: "7".into(),
        symbol: symbol.into(),
        exchange: "CRYPTO".into(),
        action: "BUY".into(),
        quantity: 1,
        since: placed_at,
        message: String::new(),
        product: None,
        client_tag: None,
        placed_at: Some(placed_at),
        order_id: None,
        filled: 0,
    })));
    ctx.reconciler.confirm_not_placed("holder", "7").await
}
