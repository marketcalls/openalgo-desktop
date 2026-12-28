//! What OpenAlgo still manages, or may still owe, in Live (LOG-07, the
//! broker switch guard).
//!
//! A switch to another broker must not leave automation holding positions
//! it can no longer manage, nor an order whose fate is unknown. This counts
//! the open Live obligations on the connected broker so the switch can be
//! refused with a reason that names them (docs/codex-evaluation
//! 90-plus-roadmap, "Broker switching"):
//!
//! * running Live strategy runs bound to that broker;
//! * running Live OpenScript runs;
//! * active Live scalping stops;
//! * uncertain placements (LOG-08): strategy orders still `unconfirmed`,
//!   orders of a scalping leg (its exits and the page's own) without a
//!   definite answer, those an earlier version recorded
//!   (`scalping::unconfirmed`), OpenScript orders still `unconfirmed`, and
//!   scalping legs whose orders cannot be read back (counted, never assumed
//!   settled);
//! * partially filled exits still working.
//!
//! Live only (Sandbox runs keep running on the new broker's quotes).
//! Synchronous: SQLite reads and in-memory registries, nothing across an
//! await and no network call.
//!
//! [`OutcomesGuard`] is the broker switch's guard (`AppState::switch_guard`,
//! `services::broker_switch`): every way a broker session ends for another
//! broker asks it first.

use crate::error::Result;
use crate::scalping::monitor::{ChildState, ExitAttempt};
use crate::scalping::store::{SlState, MODE_LIVE};
use crate::services::broker_switch::{SwitchBlockers, SwitchGuard};
use crate::services::live_owner::LiveOwner;
use crate::state::AppState;
use crate::strategy::dispatch::RunMode;

/// Open Live obligations on one broker: what blocks a switch away from it.
pub type OpenObligations = SwitchBlockers;

/// The broker switch's guard: the open Live obligations on the logged-in
/// broker. A store that cannot be read is an error, and the switch is
/// refused on it (`broker_switch::refusal`).
pub struct OutcomesGuard;

impl SwitchGuard for OutcomesGuard {
    fn blockers(&self, state: &AppState, broker: &str) -> Result<SwitchBlockers> {
        open_live_obligations(state, broker)
    }

    fn held_brokers(&self, state: &AppState) -> Result<Vec<String>> {
        held_brokers(state)
    }
}

/// The brokers open Live obligations were recorded on: running Live
/// strategy runs, OpenScript runs and scalping stops (web
/// `live_run_brokers`, marketcalls/openalgo#2337). A strategy run not yet
/// bound to a broker (it records `live` until its first order) holds none.
fn held_brokers(state: &AppState) -> Result<Vec<String>> {
    let mut held = std::collections::BTreeSet::new();
    let mut hold = |owner: &LiveOwner| {
        if owner.knows_broker() {
            held.insert(owner.broker.to_ascii_lowercase());
        }
    };
    for run in state.strategy.store.list_open_runs()? {
        if RunMode::parse(&run.mode) == Some(RunMode::Live) {
            hold(&LiveOwner::new(run.broker, run.broker_account));
        }
    }
    for run in state.trading.runner.running() {
        if run.mode == RunMode::Live {
            hold(&run.destination.owner);
        }
    }
    for sl in state.scalping.store.open_legs(MODE_LIVE, state.now())? {
        match exit_orders(&sl) {
            // No stop, only exit orders: they need their broker while one
            // of them may fill. Ones that cannot be read may too.
            Some(Ok(a)) if !sl.is_active => {
                if a.may_fill(state.now()) {
                    hold(a.owner.as_ref().unwrap_or(&sl.owner));
                }
            }
            _ => hold(&sl.owner),
        }
    }
    Ok(held.into_iter().collect())
}

fn n(v: usize) -> u32 {
    u32::try_from(v).unwrap_or(u32::MAX)
}

/// The exit orders recorded on a leg's row, if any.
fn exit_orders(sl: &SlState) -> Option<serde_json::Result<ExitAttempt>> {
    let text = sl.exit_attempt.as_deref().filter(|t| !t.trim().is_empty());
    text.map(serde_json::from_str)
}

fn working(status: &str) -> bool {
    crate::strategy::recovery::order_is_working(status)
}

/// The open Live obligations on `broker_id` (the broker connected now).
pub fn open_live_obligations(state: &AppState, broker_id: &str) -> Result<OpenObligations> {
    let mut o = OpenObligations::default();

    // Strategy runs: Live, open, opened on this broker. A run with no
    // recorded broker counts (blank, or the `live` a signal run opened
    // before any login records): its orders can only be this one's, and
    // its next order binds it to this session (`strategy::run_owner`).
    let store = &state.strategy.store;
    for run in store.list_open_runs()? {
        if RunMode::parse(&run.mode) != Some(RunMode::Live) {
            continue;
        }
        let owner = LiveOwner::new(run.broker.clone(), "");
        if owner.knows_broker() && !owner.broker.eq_ignore_ascii_case(broker_id.trim()) {
            continue;
        }
        o.strategy_runs += 1;
        for order in store.list_orders(run.id)? {
            let has_id = order
                .broker_order_id
                .as_deref()
                .is_some_and(|b| !b.trim().is_empty());
            if !has_id && order.status.eq_ignore_ascii_case("unconfirmed") {
                o.uncertain_placements += 1;
            } else if order.kind != "entry"
                && has_id
                && working(&order.status)
                && order.filled_qty.unwrap_or(0) > 0
            {
                o.partial_exits += 1;
            }
        }
    }

    // OpenScript runs: Live runs in the registry.
    o.openscript_runs = n(state
        .trading
        .runner
        .running()
        .iter()
        .filter(|r| r.mode == RunMode::Live)
        .count());

    // Scalping: active Live stops, and the exit orders recorded with a stop
    // or, for a Close or a stop removed since, without one. Nothing on an
    // expired contract: it protects nothing and no order of it can fill.
    for sl in state.scalping.store.open_legs(MODE_LIVE, state.now())? {
        o.scalping_stops += u32::from(sl.is_active);
        let Some(orders) = exit_orders(&sl) else {
            continue;
        };
        match orders {
            Ok(a) if !sl.is_active && !a.may_fill(state.now()) => {}
            Ok(a) => {
                o.uncertain_placements += n(a
                    .children
                    .iter()
                    .filter(|c| {
                        c.state == ChildState::Unconfirmed
                            || (c.state == ChildState::Working && c.order_id.is_none())
                    })
                    .count());
                if a.working() && a.filled() > 0 {
                    o.partial_exits += 1;
                }
            }
            // Exit orders that cannot be read back may be anywhere.
            Err(_) => o.uncertain_placements += 1,
        }
    }

    // OpenScript orders still without a definite answer, and exits partly
    // filled and still working. A read that fails refuses the switch.
    let conn = state.sqlite.conn()?;
    let (unconfirmed, partial): (i64, i64) = conn.query_row(
        "SELECT
            COALESCE(SUM(CASE WHEN status = 'unconfirmed' THEN 1 ELSE 0 END), 0),
            COALESCE(SUM(CASE WHEN is_exit = 1 AND filled_quantity > 0
                AND filled_quantity < quantity
                AND status IN ('placed', 'working', 'triggerPending') THEN 1 ELSE 0 END), 0)
         FROM openscript_orders WHERE mode = 'live'",
        [],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?;
    o.uncertain_placements += u32::try_from(unconfirmed.max(0)).unwrap_or(u32::MAX);
    o.partial_exits += u32::try_from(partial.max(0)).unwrap_or(u32::MAX);

    // Orders of the scalping page that an earlier version recorded.
    let page: i64 = conn.query_row(
        "SELECT COUNT(*) FROM scalping_unconfirmed WHERE status = 'unconfirmed' AND mode = ?1",
        [MODE_LIVE],
        |r| r.get(0),
    )?;
    o.uncertain_placements = o
        .uncertain_placements
        .saturating_add(u32::try_from(page.max(0)).unwrap_or(u32::MAX));
    Ok(o)
}
