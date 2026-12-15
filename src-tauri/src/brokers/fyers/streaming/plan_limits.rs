//! Fyers market data limits per API plan (web `broker/fyers/fyers_ws_limits.toml`
//! and `streaming/fyers_plan_limits.py`, openalgo#2735).
//!
//! Fyers counts Data Socket symbols per user, across all connections: 100
//! on Standard and 5,000 on Prime. Past that it acknowledged a subscribe
//! and streamed nothing for the extra symbols, with no message. The plan is
//! the one saved on Broker Configuration (Standard until one is chosen),
//! read at every subscribe, so a change applies to the next one; nothing
//! already streaming is dropped by a downgrade.
//!
//! HSM has no unsubscribe, so an instrument let go of stays counted at
//! Fyers until its socket closes; the market data manager counts it too
//! (`BrokerFeed::releases_linger`) and the refusal says how many.
//!
//! The 50-level (TBT) socket carries 1 symbol on Standard and 5 on Prime
//! (one connection: the web's adapter opens one TBT socket); a 50-level
//! Depth subscribe past that streams 5 levels (`feed::bridge`).
//!
//! The web reads these numbers from a TOML file an operator can edit; the
//! desktop has no such file, and the numbers are Fyers' published ones.

use super::super::ratelimit::{FyersLimiter, FyersPlan};
use crate::brokers::common::streaming::{FeedRoom, FeedSubscription, Occupancy};
use parking_lot::Mutex;
use std::sync::Arc;

/// The Data Socket limits of one plan (web `PlanProfile`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PlanProfile {
    pub plan: FyersPlan,
    /// Symbols one user may stream, all connections together.
    pub total_symbols: usize,
    /// Symbols the one 50-level (TBT) connection may carry.
    pub tbt_symbols: usize,
}

/// The limits of `plan` (web `fyers_ws_limits.toml`).
pub const fn profile(plan: FyersPlan) -> PlanProfile {
    match plan {
        FyersPlan::Standard => PlanProfile {
            plan,
            total_symbols: 100,
            tbt_symbols: 1,
        },
        FyersPlan::Prime => PlanProfile {
            plan,
            total_symbols: 5000,
            tbt_symbols: 5,
        },
    }
}

/// Instruments the one market data connection may carry: the largest
/// plan's total, as the web sizes its Fyers pool (5,000 on one connection,
/// `FyersWebSocketAdapter.pool_limits`). The plan is asked first, so a
/// trader past it reads the plan's words, never the pool's.
pub const POOL_SIZE: usize = profile(FyersPlan::Prime).total_symbols;

/// The market feed's rule for the trader's plan, read at every subscribe,
/// so a plan chosen on Broker Configuration applies to the next one; it
/// says once when a change leaves more in use than the new plan allows
/// (web `_note_plan_change`).
pub(crate) fn market_room(limiter: Arc<FyersLimiter>) -> FeedRoom {
    let seen: Mutex<Option<FyersPlan>> = Mutex::new(None);
    Arc::new(move |s: &FeedSubscription, count: Occupancy| {
        let plan = limiter.plan();
        let changed = seen.lock().replace(plan).is_some_and(|was| was != plan);
        if changed {
            if let Some(warning) = downgrade_warning(plan, count.held + count.lingering) {
                tracing::warn!("{}", warning);
            }
        }
        plan_refusal(plan, s, count)
    })
}

/// The 50-level socket's rule for the trader's plan (web
/// `_tbt_cap_reached`); the bridge serves a refused book 5 levels.
pub(crate) fn tbt_room(limiter: Arc<FyersLimiter>) -> FeedRoom {
    Arc::new(move |s: &FeedSubscription, count: Occupancy| tbt_refusal(limiter.plan(), s, count))
}

/// The plan's name as Broker Configuration shows it.
fn display(plan: FyersPlan) -> &'static str {
    plan.label()
}

/// The instrument as the web's budget names it (`_instrument_key`).
fn instrument(s: &FeedSubscription) -> String {
    format!("{}:{}", s.exchange, s.symbol)
}

/// Why a new instrument cannot stream on the market feed under `plan`, in
/// the web's FYERS_PLAN_LIMIT words (`Refusal.message`): `held` instruments
/// are subscribed now and `lingering` were let go of and are still counted
/// by Fyers. `None` takes it.
pub fn plan_refusal(plan: FyersPlan, s: &FeedSubscription, count: Occupancy) -> Option<String> {
    let p = profile(plan);
    let used = count.held + count.lingering;
    if used < p.total_symbols {
        return None;
    }
    let upgrade = match plan {
        FyersPlan::Standard => {
            " or choose Prime on Broker Configuration if your Fyers API subscription is Prime"
        }
        FyersPlan::Prime => "",
    };
    let held = if count.lingering > 0 {
        format!(
            " ({} subscribed, {} unsubscribed but still held by Fyers until the feed reconnects)",
            count.held, count.lingering
        )
    } else {
        String::new()
    };
    Some(format!(
        "Fyers {} plan streams at most {} symbols per user, all connections together. \
         {} are in use{}, so {} was not subscribed. Unsubscribe other symbols{}.",
        display(plan),
        p.total_symbols,
        used,
        held,
        instrument(s),
        upgrade
    ))
}

/// Why a new instrument's 50-level book cannot go on the TBT connection
/// under `plan` (web `_tbt_cap_reached`, which logs these words when it
/// serves the book 5 levels instead). `None` takes it.
pub fn tbt_refusal(plan: FyersPlan, s: &FeedSubscription, count: Occupancy) -> Option<String> {
    let cap = profile(plan).tbt_symbols;
    (count.held >= cap).then(|| {
        format!(
            "Fyers {} plan allows {} symbol(s) of 50-level depth on a connection; \
             {} in use, so {} gets 5-level depth.",
            display(plan),
            cap,
            count.held,
            instrument(s)
        )
    })
}

/// The web's one warning when a plan change leaves more in use than the new
/// plan allows (`_note_plan_change`): nothing is dropped, new symbols are
/// refused until the count is below it.
pub fn downgrade_warning(plan: FyersPlan, used: usize) -> Option<String> {
    let total = profile(plan).total_symbols;
    (used > total).then(|| {
        format!(
            "Fyers plan changed to {}, which streams at most {} symbols per user. {} are \
             already in use and keep streaming; new symbols are refused until the count is \
             below the limit.",
            display(plan),
            total,
            used
        )
    })
}

#[cfg(test)]
mod tests;
