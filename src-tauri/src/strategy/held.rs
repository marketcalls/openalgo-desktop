//! What the open runs hold, from the engine's own state, for a page that is
//! about to close a position they do not hear of
//! (`services::running_positions`).

use super::dispatch::{product_for_exchange, RunMode};
use super::reconcile::unconfirmed;
use super::state::{LegState, RunState};
use super::store::{OrderRow, RunRow, StrategyRow};
use super::StrategyModule;
use crate::error::Result;
use crate::services::live_owner::LiveOwner;
use crate::services::running_positions::{HeldContract, Holds, RunKind, Running};

impl StrategyModule {
    /// What each open run of `mode` holds. A Live run of another broker or
    /// account is left out: the positions a page shows are not its own, and
    /// it sends nothing through the session connected now. A run without a
    /// state in memory may hold anything, so it is told as unread.
    pub(crate) fn held_by_runs(&self, mode: RunMode) -> Result<Vec<Holds>> {
        let active = LiveOwner::active(self.gateway.as_ref());
        let mut found = Vec::new();
        for run in self.store.list_open_runs()? {
            if RunMode::parse(&run.mode) != Some(mode) || elsewhere(&run, mode, active.as_ref()) {
                continue;
            }
            let state = self.state.snapshot(run.id);
            let strategy = self.store.get_strategy_unscoped(run.strategy_id)?;
            let held = match (&strategy, state) {
                (Some(strategy), Some(state)) => {
                    let orders = self.store.list_orders(run.id)?;
                    Some(held_by(&state, &orders, strategy))
                }
                _ => None,
            };
            let name = strategy.map_or(format!("Strategy {}", run.strategy_id), |s| s.name);
            found.push(Holds {
                held,
                run: Running {
                    kind: RunKind::Strategy,
                    name,
                    strategy_id: Some(run.strategy_id),
                },
            });
        }
        Ok(found)
    }
}

/// Whether a run is another broker's or account's than the one logged in.
fn elsewhere(run: &RunRow, mode: RunMode, active: Option<&LiveOwner>) -> bool {
    let owner = LiveOwner::new(&run.broker, &run.broker_account);
    mode == RunMode::Live && owner.refusal(active).is_some()
}

/// One entry for each position of the run's legs, the old side of a signal
/// flip among them, until its exit has filled; and one of unknown size for
/// each entry whose answer was lost.
fn held_by(state: &RunState, orders: &[OrderRow], strategy: &StrategyRow) -> Vec<HeldContract> {
    let contract = |symbol: &str, exchange: &str, quantity| HeldContract {
        symbol: symbol.to_string(),
        exchange: exchange.to_string(),
        product: product_for_exchange(&strategy.product, exchange),
        quantity,
    };
    let sides = state.legs.values().flat_map(LegState::sides);
    let held = sides.filter(|s| holds(s)).map(|side| {
        let quantity = if side.position == "S" {
            -side.qty
        } else {
            side.qty
        };
        contract(&side.symbol, &side.exchange, Some(quantity))
    });
    let unanswered = orders
        .iter()
        .filter(|o| o.kind == "entry" && unconfirmed(o));
    held.chain(unanswered.map(|o| contract(&o.symbol, &o.exchange, None)))
        .collect()
}

/// Whether this side of a leg is a position: something of its entry has
/// filled, and it has not been closed.
fn holds(side: &LegState) -> bool {
    side.status == "open" && side.qty > 0 && (side.entry_filled() || side.entry_filled_qty > 0)
}
