//! The Agent's backtests (the web's `services/agent/backtest`): a strategy the
//! model wrote in OpenScript, run over the trader's own bars.
//!
//! **There is one backtest engine, the chart's.** The run is a short job of
//! `trading::script_jobs`, whose page compiles and runs the script as the
//! chart's Backtest panel does (`src/runner/backtest.ts`), so the same inputs
//! give the same trades in both. What is here is the rest of a result: the
//! charges of the app's rate card on those trades ([`costs`]), the figures
//! after them ([`figures`]), the card and the chat app's lines ([`card`]), and
//! the runs that are kept ([`store`]).
//!
//! SECURITY: a backtest runs without an approval, because a script cannot place
//! an order, read a file or reach a key or the network: the engine walks it as
//! data, its page has the job's own secret and four routes, and none of them
//! takes an order. It ends at its time limit, at Stop, at a sign-out and when
//! OpenAlgo closes (`trading::script_jobs`).

pub mod benchmark;
pub mod card;
pub mod costs;
pub mod figures;
pub mod job;
pub mod limits;
pub mod notes;
pub mod order;
pub mod report;
pub mod result;
pub mod store;
#[cfg(test)]
pub(crate) mod tests;

use crate::state::AppState;
use crate::trading::script_jobs::Stop;
use job::{BacktestKind, Read};
use order::Order;
use result::{Done, Outcome, Problem};
use serde_json::Value;
use std::sync::Arc;
use tokio_util::sync::CancellationToken;

/// What a backtest came to.
#[derive(Debug)]
pub enum Ran {
    Done(Box<Done>, Read),
    /// The code is wrong, or what ran is not what was asked for.
    Code(Vec<Problem>),
    /// The script failed on a bar.
    Stopped(Box<result::Stopped>),
    /// There are no bars to run over, or more than fit; the sentence says which.
    NoBars(String),
    /// It was not run or not finished, and nothing in the code would change it.
    Not(String),
    /// Whoever asked ended it.
    Cancelled,
}

/// Run one order to what it comes to.
pub async fn run(app: &Arc<AppState>, order: &Order, cancel: &CancellationToken) -> Ran {
    if let Some(why) = limits::too_long(order) {
        return Ran::NoBars(why);
    }
    let asked = order.clone();
    let kind = app
        .blocking(move |app| Ok(Arc::new(BacktestKind::new(app, &asked))))
        .await;
    let kind = match kind {
        Ok(kind) => kind,
        Err(e) => {
            tracing::error!("A backtest could not be prepared: {}", e);
            return Ran::Not(Stop::Failed.sentence());
        }
    };
    let answer = app.trading.jobs.run(app, kind.clone(), cancel).await;
    let read = kind.read();
    if let Some(why) = read.refused {
        return Ran::NoBars(why);
    }
    match answer {
        Ok(value) => of_answer(value, read),
        Err(Stop::Cancelled) => Ran::Cancelled,
        Err(Stop::Busy(at_once)) => Ran::Not(busy(at_once)),
        Err(stop) => Ran::Not(stop.sentence()),
    }
}

/// The web's `BUSY`.
fn busy(at_once: usize) -> String {
    let running = match at_once {
        1 => "A backtest is running already.".to_string(),
        n => format!("{} backtests are running already.", n),
    };
    format!(
        "{} Run this one again in a minute; nothing was run.",
        running
    )
}

fn of_answer(value: Value, read: Read) -> Ran {
    match serde_json::from_value::<Outcome>(value) {
        Ok(Outcome::Done(done)) => Ran::Done(done, read),
        Ok(Outcome::Code { problems }) => Ran::Code(problems),
        Ok(Outcome::Stopped(stopped)) => Ran::Stopped(stopped),
        Ok(Outcome::NoData { message }) => Ran::NoBars(message),
        Ok(Outcome::Failed { message }) => Ran::Not(message),
        Err(e) => {
            tracing::error!("A backtest's answer could not be read: {}", e);
            Ran::Not(Stop::Failed.sentence())
        }
    }
}
