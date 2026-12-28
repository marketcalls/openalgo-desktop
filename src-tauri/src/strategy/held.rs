//! What the open runs hold, from the engine's own state, for a page that is
//! about to close a position they do not hear of
//! (`services::running_positions`).

use super::dispatch::{product_for_exchange, RunMode};
use super::reconcile::unconfirmed;
use super::recovery::{order_is_dead, order_is_working};
use super::state::{LegState, RunState};
use super::store::{OrderRow, RunRow, StrategyRow};
use super::StrategyModule;
use crate::error::Result;
use crate::services::live_owner::LiveOwner;
use crate::services::running_positions::{HeldContract, Holds, RunKind, Running, Stage};

impl StrategyModule {
    /// What each open run of `mode` holds. A Live run of another broker or
    /// account is left out: the positions a page shows are not its own, and
    /// it sends nothing through the session connected now. A run that could
    /// not be read back is told by the contracts it traded; one without a
    /// state for another reason may hold anything, so it is told as unread.
    pub(crate) fn held_by_runs(&self, mode: RunMode) -> Result<Vec<Holds>> {
        let active = LiveOwner::active(self.gateway.as_ref());
        let mut found = Vec::new();
        for run in self.store.list_open_runs()? {
            if RunMode::parse(&run.mode) != Some(mode) || elsewhere(&run, mode, active.as_ref()) {
                continue;
            }
            // The orders first: an entry that fills in between is in the state
            // then, and not in neither of them.
            let orders = self.store.list_orders(run.id)?;
            let state = self.state.snapshot(run.id);
            let strategy = self.store.get_strategy_unscoped(run.strategy_id)?;
            let held = match (&strategy, state) {
                (Some(strategy), Some(state)) => Some(held_by(&state, &orders, strategy)),
                (Some(strategy), None) if self.is_unwatched(run.id) => {
                    Some(left_unwatched(&orders, strategy))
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

fn contract(
    strategy: &StrategyRow,
    (symbol, exchange): (&str, &str),
    quantity: Option<i64>,
    stage: Stage,
) -> HeldContract {
    HeldContract {
        symbol: symbol.to_string(),
        exchange: exchange.to_string(),
        product: product_for_exchange(&strategy.product, exchange),
        quantity,
        stage,
    }
}

/// One entry for each position of the run's legs, the old side of a signal
/// flip among them, until its exit has filled; and one of unknown size for
/// each entry at the broker of which no leg counts anything yet.
fn held_by(state: &RunState, orders: &[OrderRow], strategy: &StrategyRow) -> Vec<HeldContract> {
    let sides = state.legs.values().flat_map(LegState::sides);
    let held = sides.filter(|s| holds(s)).map(|side| {
        let quantity = if side.position == "S" {
            -side.qty
        } else {
            side.qty
        };
        let at = (side.symbol.as_str(), side.exchange.as_str());
        contract(strategy, at, Some(quantity), stage_of(side))
    });
    let uncounted = orders.iter().filter_map(|o| {
        let stage = uncounted_entry(o, state)?;
        Some(contract(strategy, (&o.symbol, &o.exchange), None, stage))
    });
    held.chain(uncounted).collect()
}

/// Whether this side of a leg is a position: something of its entry has
/// filled, and it has not been closed.
fn holds(side: &LegState) -> bool {
    side.status == "open" && side.qty > 0 && (side.entry_filled() || side.entry_filled_qty > 0)
}

fn stage_of(side: &LegState) -> Stage {
    if side.exit_in_flight() {
        Stage::Leaving
    } else if side.entry_filled() {
        Stage::Holds
    } else {
        Stage::Entering
    }
}

/// Where an entry stands that may have filled without its leg counting it: one
/// whose answer was lost, or one the broker has and may have filled a moment
/// ago. `None` for one that its leg counts, or that has ended.
fn uncounted_entry(o: &OrderRow, state: &RunState) -> Option<Stage> {
    if o.kind != "entry" {
        return None;
    }
    if unconfirmed(o) {
        return Some(Stage::Unanswered);
    }
    let mut sides = state.legs.values().flat_map(LegState::sides);
    let waits = match sides.find(|s| s.position_ref == o.position_ref) {
        Some(side) => side.awaits_entry() && !holds(side) && !order_is_dead(&o.status),
        // Not its leg's yet, or a leg that went on without it.
        None => order_is_working(&o.status) && o.filled_qty.unwrap_or(0) == 0,
    };
    waits.then_some(Stage::Entering)
}

/// What a run that could not be read back may hold: something in each contract
/// it sent an entry for, unless that was refused.
fn left_unwatched(orders: &[OrderRow], strategy: &StrategyRow) -> Vec<HeldContract> {
    let mut found: Vec<HeldContract> = Vec::new();
    let refused = |o: &OrderRow| order_is_dead(&o.status) && o.filled_qty.unwrap_or(0) == 0;
    for o in orders.iter().filter(|o| o.kind == "entry" && !refused(o)) {
        let at = (o.symbol.as_str(), o.exchange.as_str());
        let may_hold = contract(strategy, at, None, Stage::Unwatched);
        if !found.contains(&may_hold) {
            found.push(may_hold);
        }
    }
    found
}
