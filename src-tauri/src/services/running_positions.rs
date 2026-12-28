//! Which running strategies and OpenScript runs hold a position (desktop
//! only). A close from the Positions page, a chart or the Agent sends one
//! order for the whole position, and neither a strategy that runs on the
//! Strategies page nor a running script hears of it: a stop-loss, target or
//! square-off can sell the same quantity again, which opens a new position
//! the other way. So the page asks first, and names them.
//!
//! What they hold is read where it is decided, from the engine's own state
//! (`strategy::held`) and the runner's own orders (`trading::runner::held`),
//! never from the names in the strategy book. What cannot be read is told as
//! `unread` or fails the answer; it is never left out.

use crate::services::core::Reply;
use crate::state::AppState;
use crate::strategy::RunMode;
use serde::Serialize;
use serde_json::{json, Value};
use std::sync::Arc;

/// What of one contract is held.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub(crate) struct HeldContract {
    pub symbol: String,
    pub exchange: String,
    pub product: String,
    /// Negative when short. `None`: an order for it was sent and never
    /// answered, so it may hold something or nothing.
    pub quantity: Option<i64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum RunKind {
    /// One that runs on the Strategies page.
    Strategy,
    OpenScript,
}

/// A strategy or a script that runs, as the trader knows it.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub(crate) struct Running {
    pub kind: RunKind,
    pub name: String,
    /// The strategy's page; a script has none.
    pub strategy_id: Option<i64>,
}

/// What a running strategy or script holds.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Holds {
    pub run: Running,
    /// `None` when that cannot be told now.
    pub held: Option<Vec<HeldContract>>,
}

/// `GET /positions/running`.
pub async fn running_positions(ctx: &Arc<AppState>, mode: RunMode) -> Reply {
    let read = ctx.blocking(move |ctx| {
        let mut runs = ctx.strategy.held_by_runs(mode)?;
        runs.extend(ctx.trading.runner.held_by_runs(mode));
        Ok(runs)
    });
    match read.await {
        Ok(runs) => Reply::ok(answer(mode, &runs)),
        Err(e) => {
            tracing::error!("Could not read what the running strategies hold: {}", e);
            Reply::error(
                503,
                "OpenAlgo could not read whether a running strategy holds this position. Try again in a moment.",
            )
        }
    }
}

fn answer(mode: RunMode, runs: &[Holds]) -> Value {
    #[derive(Serialize)]
    struct Held<'a> {
        #[serde(flatten)]
        run: &'a Running,
        #[serde(flatten)]
        contract: &'a HeldContract,
    }
    let held: Vec<Held> = runs
        .iter()
        .flat_map(|Holds { run, held }| {
            let contracts = held.iter().flatten();
            contracts.map(move |contract| Held { run, contract })
        })
        .collect();
    let unread = runs.iter().filter(|r| r.held.is_none()).map(|r| &r.run);
    json!({
        "status": "success",
        "mode": mode.as_str(),
        "held": held,
        "unread": unread.collect::<Vec<_>>(),
    })
}
