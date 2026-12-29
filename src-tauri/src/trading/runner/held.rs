//! What the running scripts hold, from their own orders, for a page that is
//! about to close a position they do not hear of
//! (`services::running_positions`).

use super::{store, RunInfo, Runner};
use crate::services::running_positions::{HeldContract, Holds, RunKind, Running, Stage};
use crate::strategy::dispatch::RunMode;

impl Runner {
    /// What each run of `mode` holds, one whose Stop did not finish among
    /// them. A run of another broker or account than the one logged in is
    /// left out: it sends nothing through this one. A run whose orders cannot
    /// be read is told as unread.
    pub(crate) fn held_by_runs(&self, mode: RunMode) -> Vec<Holds> {
        self.running()
            .into_iter()
            .filter(|run| run.mode == mode && self.session_refusal(run).is_none())
            .map(|run| Holds {
                held: self.read_own(&run).ok().map(|orders| held_by(&orders)),
                run: Running {
                    kind: RunKind::OpenScript,
                    name: name_of(&run),
                    strategy_id: None,
                },
            })
            .collect()
    }
}

/// A run as the Positions page names it: its script and interval.
fn name_of(run: &RunInfo) -> String {
    format!("{} ({})", store::stem(&run.script), run.interval)
}

/// One entry for each position, and one of unknown size for each other
/// contract with an order that may have filled since the run last read it.
///
/// One order without a number keeps the run's Stop from closing anything
/// (`Runner::settle`). It keeps the run from sending anything too, unless it
/// only waits for approval (`Runner::bar_gate`).
fn held_by(orders: &[store::OrderRow]) -> Vec<HeldContract> {
    let open = orders
        .iter()
        .filter(|o| !store::TERMINAL.contains(&o.status.as_str()));
    let unnumbered = open.clone().filter(|o| o.orderid.is_none());
    let waits = |o: &store::OrderRow| o.status == "working" && o.pending_order_id.is_some();
    let stuck = match unnumbered.map(waits).reduce(|all, one| all && one) {
        Some(true) => Some(Stage::Waiting),
        Some(false) => Some(Stage::Unanswered),
        None => None,
    };
    let stage = |otherwise| stuck.unwrap_or(otherwise);
    let held = store::holdings(orders);
    let held = held
        .into_iter()
        .filter(|h| h.quantity != 0)
        .map(|h| HeldContract {
            symbol: h.symbol,
            exchange: h.exchange,
            product: h.product,
            quantity: Some(h.quantity),
            stage: stage(Stage::Holds),
        });
    let mut found: Vec<HeldContract> = held.collect();
    for o in open {
        let is_named = found
            .iter()
            .any(|h| h.symbol == o.symbol && h.exchange == o.exchange && h.product == o.product);
        if !is_named {
            found.push(HeldContract {
                symbol: o.symbol.clone(),
                exchange: o.exchange.clone(),
                product: o.product.clone(),
                quantity: None,
                stage: stage(Stage::Entering),
            });
        }
    }
    found
}
