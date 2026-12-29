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
//!
//! A position is told by the product that the broker's books show for it. One
//! sent as MIS is an NRML position at Motilal Oswal, and the page that closes
//! that one would otherwise find nobody who holds it.

use crate::scalping::store::MODE_LIVE;
use crate::services::core::Reply;
use crate::state::AppState;
use crate::strategy::{OrderGateway, RunMode};
use serde::Serialize;
use serde_json::{json, Value};
use std::sync::Arc;

/// How far a strategy is with a position. It decides what the question before
/// a close can truly say: what the strategy may still send, and what closes the
/// position there.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Stage {
    /// Its exits go out when they are due, and it can be closed there.
    Holds,
    /// An order for it has not been seen to fill completely. Stop cancels the
    /// rest and closes what filled; Close leg waits for the entry.
    Entering,
    /// Its exit was sent and has not been seen to fill completely, so no
    /// second one is sent.
    Leaving,
    /// An order has no answer. Until that is settled nothing more is sent for
    /// the position, and neither Close leg nor Stop closes it.
    Unanswered,
    /// An OpenScript order waits for approval. The run sends its next orders
    /// meanwhile, and its Stop closes nothing until that one is settled.
    Waiting,
    /// The run could not be read back from its orders, so OpenAlgo sends
    /// nothing for it.
    Unwatched,
}

/// What of one contract is held.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub(crate) struct HeldContract {
    pub symbol: String,
    pub exchange: String,
    pub product: String,
    /// Negative when short. `None`: it may hold something or nothing.
    pub quantity: Option<i64>,
    pub stage: Stage,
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
        if mode == RunMode::Sandbox {
            return Ok((runs, Vec::new()));
        }
        as_the_books_have_it(&mut runs, ctx.strategy.gateway.as_ref());
        Ok((runs, ctx.scalping.monitor.nrml_only(MODE_LIVE)))
    });
    match read.await {
        Ok((runs, nrml_only)) => Reply::ok(answer(mode, &runs, &nrml_only)),
        Err(e) => {
            tracing::error!("Could not read what the running strategies hold: {}", e);
            Reply::error(
                503,
                "OpenAlgo could not read whether a running strategy holds this position. Try again in a moment.",
            )
        }
    }
}

/// Names what the runs hold in Live by the products of the broker's books.
fn as_the_books_have_it(runs: &mut [Holds], gateway: &dyn OrderGateway) {
    for contract in runs
        .iter_mut()
        .flat_map(|run| run.held.iter_mut().flatten())
    {
        contract.product =
            gateway.book_product(RunMode::Live, &contract.exchange, &contract.product);
    }
}

/// `nrml_only`: the exchanges on which the broker has no MIS, so that a close
/// of it there is one of the NRML position.
fn answer(mode: RunMode, runs: &[Holds], nrml_only: &[&str]) -> Value {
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
        "nrml_only": nrml_only,
    })
}
