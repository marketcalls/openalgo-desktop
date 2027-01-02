//! Whose an order is.
//!
//! SECURITY: **an automation never starts an automation.** An order of the
//! Agent's, whichever bot or automation it was for, starts none, also when a
//! broker tells of it late or again after a restart. Whose an order is, is
//! read from what OpenAlgo wrote down when it was placed, in this order:
//!
//! 1. The Agent's audit trail (`ag_audit`) has a row for every call of its
//!    that places, changes, cancels or closes, written before it is sent,
//!    and one with the numbers that came back. An order one of them names is
//!    the Agent's, or was touched by it.
//! 2. The strategy book (`strategy_order_tags`) has every order OpenAlgo
//!    sent, by number and mode, with the name it was sent under. The Agent's
//!    carry its own ([`AGENT_STRATEGY`]).
//! 3. An order that OpenAlgo sent while a call of the Agent's was under way
//!    may be that call's, whatever name it has: closing every position places
//!    orders that carry none. So it is not known to be the trader's. The same
//!    holds while a connector's tool runs, which may call OpenAlgo itself.
//! 4. An order that is in neither was not sent by OpenAlgo, or its number was
//!    lost: one the trader placed in their broker's own app, and equally one
//!    of the Agent's whose answer never came.
//!
//! A cancelled order is the trader's only when no call of the Agent's asked
//! for every order to be cancelled after it was placed.
//!
//! **What is not known starts nothing.** Only an order of the strategy book
//! that none of the above speaks against starts an automation. All of it is
//! on disk, so it holds after a restart too.

use super::heard::Happening;
use crate::agent::routines::store::calls as rows;
use crate::agent::routines::triggers::On;
use crate::agent::safety::audit::store::{self as audit, Call};
use crate::agent::tools::orders::{is_the_agents, AGENT_STRATEGY};
use crate::error::Result;
use crate::state::AppState;
use crate::strategy::dispatch::RunMode;
use chrono::{DateTime, Duration, Utc};
use std::future::Future;
use std::sync::Arc;

/// How far back the trail is read for the order itself.
const TRAIL: Duration = Duration::days(30);
/// How far back for the calls that were under way when it was placed: an
/// order of the day before may be told of today.
const CALLS: Duration = Duration::days(7);
/// A call's orders may be written down this long after its answer.
const AFTER_IT: Duration = Duration::seconds(5);
/// A call whose answer never came may still place orders this long after.
const UNANSWERED: Duration = Duration::minutes(10);

const CANCELS_ALL: &str = "cancel_all_orders";

/// Whose the order of a [`Happening`] is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Origin {
    /// The trader's, or a program of theirs: known to be none of the Agent's.
    Traders,
    /// The Agent's, or it may be.
    Agents,
    /// Nothing is written of it, yet.
    NotWritten,
}

/// When a call was under way.
#[derive(Debug, Clone, Copy, PartialEq)]
struct UnderWay {
    from: DateTime<Utc>,
    to: DateTime<Utc>,
}

impl UnderWay {
    fn new(from: DateTime<Utc>, answered: Option<DateTime<Utc>>) -> UnderWay {
        UnderWay {
            from,
            to: answered.map_or(from + UNANSWERED, |at| at + AFTER_IT),
        }
    }

    fn of(call: &Call) -> UnderWay {
        UnderWay::new(call.at, call.answered_at.filter(|_| call.known))
    }

    fn covers(&self, at: DateTime<Utc>) -> bool {
        self.from <= at && at <= self.to
    }
}

/// Whose the order of `happening` is, by what is written now.
pub fn of(app: &AppState, happening: &Happening) -> Result<Origin> {
    let at = happening.at;
    let (calls, named) = {
        let logs = app.logs.conn()?;
        let named = match &happening.order {
            Some(order) => audit::names_order(&logs, order, at - TRAIL)?,
            None => false,
        };
        (audit::calls_since(&logs, at - CALLS)?, named)
    };
    if named || happening.sent_by.as_deref().is_some_and(is_the_agents) {
        return Ok(Origin::Agents);
    }
    let connectors = rows::connector_calls(&*app.sqlite.conn()?, at - CALLS)?;
    let connectors = connectors
        .into_iter()
        .map(|(from, answered)| UnderWay::new(from, answered));
    let under_way: Vec<UnderWay> = calls.iter().map(UnderWay::of).chain(connectors).collect();
    let during_one = |at| under_way.iter().any(|call| call.covers(at));
    let traders = match &happening.order {
        // Orders to close every position have no number here.
        None => !during_one(at),
        Some(order) => {
            let mode = match happening.sandbox {
                true => RunMode::Sandbox,
                false => RunMode::Live,
            };
            let book = &app.strategy.book;
            let sent = book.tagged_orders(mode, std::slice::from_ref(order))?;
            let Some(sent) = sent.get(order) else {
                return Ok(Origin::NotWritten);
            };
            let cancelled_by_it = |placed: DateTime<Utc>| {
                let all = calls.iter().filter(|call| call.tool == CANCELS_ALL);
                let mut ended = all.map(|call| UnderWay::of(call).to);
                happening.on == On::OrderCancelled && ended.any(|ended| placed <= ended)
            };
            !is_the_agents(&sent.strategy)
                && sent
                    .placed_at
                    .is_some_and(|placed| !during_one(placed) && !cancelled_by_it(placed))
        }
    };
    Ok(if traders {
        Origin::Traders
    } else {
        Origin::Agents
    })
}

/// Ask a connector's tool by `called`, noting when it began and when it was
/// answered: what the tool does there may reach OpenAlgo's own API.
/// **Every call of a connector's tool goes through here**, the model's, one
/// the trader approved and a view's. One that is cut off counts as
/// [`UNANSWERED`].
pub async fn connector_runs<F: Future>(app: &Arc<AppState>, called: F) -> F::Output {
    let begins = app.blocking(|ctx| rows::connector_begins(&*ctx.sqlite.conn()?, ctx.now()));
    let noted = begins
        .await
        .inspect_err(|e| tracing::error!("A connector's call could not be noted: {}", e));
    let answered = called.await;
    if let Ok(call) = noted {
        let ends =
            move |ctx: &AppState| rows::connector_ended(&*ctx.sqlite.conn()?, call, ctx.now());
        if let Err(e) = app.blocking(ends).await {
            tracing::error!("The end of a connector's call could not be noted: {}", e);
        }
    }
    answered
}
