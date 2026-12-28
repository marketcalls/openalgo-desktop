//! Recording fills against the exact position they belong to, and the
//! run's realized P&L (web `engine.py` `apply_fill`).

use super::{exit_fill_quantities, FillOpts, StrategyModule};
use crate::strategy::risk_adapter;
use crate::strategy::state::{LegState, RunState, ENTRY_FILLS_ON};
use futures_util::future::BoxFuture;

/// Whether an exit fill settles the leg's flip-outgoing (superseded)
/// position: it names that position, or that position's exit order, or
/// nothing while the live position has no exit in flight.
fn settles_superseded(leg: &LegState, opts: &FillOpts, is_entry: bool) -> bool {
    !is_entry
        && leg.superseded.as_ref().is_some_and(|sup| {
            is_position(sup, opts)
                || (opts.position_ref.is_none()
                    && opts.order_row_id.is_some()
                    && sup.exit_order_id == opts.order_row_id)
                || (opts.position_ref.is_none()
                    && opts.order_row_id.is_none()
                    && leg.exit_order_id.is_none())
        })
}

/// Settles the outgoing position from its own entry and size; the live
/// position is untouched. Once its terminal exit is applied it has no exit
/// under way any more, and `LegState::settle_flip` says what is left of it.
fn settle_superseded(leg: &mut LegState, opts: &FillOpts, price: Option<f64>) {
    let Some(sup) = leg.superseded.as_deref_mut() else {
        return;
    };
    let entry = sup.entry_avg;
    let (applied, remaining) = exit_fill_quantities(opts.filled_qty, sup.qty);
    let sign = if sup.position == "B" { 1.0 } else { -1.0 };
    let realized = match price {
        Some(p) if entry > 0.0 => (p - entry) * applied as f64 * sign,
        _ => 0.0,
    };
    let owns = opts.order_row_id.is_none() || sup.exit_order_id == opts.order_row_id;
    sup.qty = remaining;
    if opts.order_terminal && owns {
        sup.drop_exit();
    }
    leg.realized_pnl += realized;
}

/// Why a fill does not belong to the live position: another position, an
/// order this leg is not waiting on (an incarnation already replaced), or
/// an exit fill with no exit in flight. `None` when it belongs.
fn stale_fill(leg: &LegState, leg_id: i64, opts: &FillOpts, is_entry: bool) -> Option<String> {
    if opts.position_ref.is_some() && leg.position_ref != opts.position_ref {
        return Some(format!(
            "Ignoring a fill for position {:?} on leg {}: the live position is {:?}",
            opts.position_ref, leg_id, leg.position_ref
        ));
    }
    // A fill naming an order this leg is not waiting on
    // belongs to an incarnation already replaced.
    if let Some(row) = opts.order_row_id {
        let expected = if is_entry {
            leg.entry_order_id
        } else {
            leg.exit_order_id
        };
        if let Some(exp) = expected {
            if exp != row && !opts.allow_prior_order_correction {
                return Some(format!(
                    "Ignoring a fill for order {} on leg {}: the leg is waiting on {}",
                    row, leg_id, exp
                ));
            }
        }
        if !is_entry
            && leg.exit_kind.is_none()
            && leg.exit_order_id.is_none()
            && !opts.allow_prior_order_correction
        {
            return Some(format!(
                "Ignoring exit fill for order {} on leg {}: it has no exit in flight",
                row, leg_id
            ));
        }
    }
    None
}

/// Whether the fill names this position.
fn is_position(leg: &LegState, opts: &FillOpts) -> bool {
    opts.position_ref.is_some() && leg.position_ref == opts.position_ref
}

/// An entry fill: the entry price, the quantity held and the entry's status.
///
/// The broker states an entry order as a whole, and part of what it filled
/// may be closed by then: after a restart an entry can fill on once its first
/// part was exited, and a broker can fill an entry it had cancelled. So a
/// position takes up only what this fill adds to what was counted
/// (`entry_filled_qty`), never the order's whole quantity: that would close
/// what is not held. The price is the average of the whole order, so the
/// result of the part already closed is counted from it too, as the order
/// rows say it (`recovery`).
fn apply_entry_fill(
    leg: &mut LegState,
    opts: &FillOpts,
    price: Option<f64>,
    (leg_id, run_id): (i64, i64),
    warnings: &mut Vec<String>,
) {
    let counted = leg.entry_filled_qty;
    // Before its first fill a leg carries the quantity it asked for.
    let held = if counted > 0 { leg.qty } else { 0 };
    let filled = match (opts.cumulative_filled_qty, opts.filled_qty) {
        (Some(whole), _) => whole.max(counted),
        (None, Some(new)) => counted + new,
        (None, None) if counted > 0 => counted,
        (None, None) => leg.qty,
    };
    match price {
        Some(p) => {
            let closed = (counted - held) as f64;
            if closed > 0.0 && leg.entry_avg > 0.0 {
                let sign = if leg.position == "B" { 1.0 } else { -1.0 };
                leg.realized_pnl -= (p - leg.entry_avg) * closed * sign;
            }
            leg.entry_avg = p;
        }
        None => warnings.push(format!(
            "Leg {} on run {} filled without a usable average price; managing its quantity with valuation unavailable",
            leg_id, run_id
        )),
    }
    let now = held + filled - counted;
    if now != leg.qty {
        warnings.push(format!(
            "Leg {} on run {}: its entry has filled {}; managing {} (was {})",
            leg_id, run_id, filled, now, leg.qty
        ));
        leg.qty = now;
    }
    leg.entry_filled_qty = filled;
    leg.entry_status = if opts.order_terminal {
        "complete".into()
    } else if leg.entry_filled() {
        ENTRY_FILLS_ON.into()
    } else {
        "open".into()
    };
    leg.status = if now > 0 { "open" } else { "closed" }.into();
}

/// An exit fill: the realized P&L on the quantity it closed, the quantity
/// left (closed at zero), and the exit claim released once its own order
/// is terminal.
fn apply_exit_fill(
    leg: &mut LegState,
    opts: &FillOpts,
    price: Option<f64>,
    (leg_id, run_id): (i64, i64),
    warnings: &mut Vec<String>,
) {
    if let Some(p) = price {
        leg.exit_avg = Some(p);
    }
    let entry = leg.entry_avg;
    let (applied, remaining) = exit_fill_quantities(opts.filled_qty, leg.qty);
    let sign = if leg.position == "B" { 1.0 } else { -1.0 };
    if applied > 0 {
        match price {
            Some(p) if entry > 0.0 => {
                leg.realized_pnl += (p - entry) * applied as f64 * sign;
            }
            _ => warnings.push(format!(
                "Leg {} on run {} exited without complete fill pricing; booking no realized P&L for that quantity",
                leg_id, run_id
            )),
        }
    }
    let owns = opts.order_row_id.is_none() || leg.exit_order_id == opts.order_row_id;
    let release = opts.order_terminal && owns;
    if remaining > 0 {
        leg.qty = remaining;
        leg.status = "open".into();
    } else {
        leg.qty = 0;
        leg.status = "closed".into();
        leg.mtm = 0.0;
    }
    if release {
        leg.drop_exit();
    }
}

/// The run's realized, unrealized and total P&L, with its peak and trough.
fn refresh_run_pnl(run: &mut RunState) {
    if let Ok((realized, unrealized)) = risk_adapter::run_pnl(run) {
        run.pnl_realized = realized;
        run.pnl_unrealized = unrealized;
        run.pnl_total = realized + unrealized;
        if run.pnl_total > run.pnl_peak {
            run.pnl_peak = run.pnl_total;
        }
        if run.pnl_total < run.pnl_trough {
            run.pnl_trough = run.pnl_total;
        }
    }
}

/// What a fill did to the run's live state.
pub(crate) enum FillOutcome {
    NoState,
    Ignored,
    Applied {
        went_flat: bool,
        /// The fill of an entry that has ended.
        entry_applied: bool,
        /// The position held nothing before this fill of its entry.
        opened: bool,
        strategy_id: i64,
    },
}

impl StrategyModule {
    /// Record a fill against the exact position it belongs to. Returns
    /// whether the run went flat.
    pub fn apply_fill<'a>(
        &'a self,
        run_id: i64,
        leg_id: i64,
        avg_price: Option<f64>,
        is_entry: bool,
        opts: FillOpts,
    ) -> BoxFuture<'a, bool> {
        Box::pin(async move {
            let outcome = self.fill_state(run_id, leg_id, avg_price, is_entry, &opts);
            self.after_fill(run_id, is_entry, outcome).await
        })
    }

    /// The fill applied to the run's live state, at once and in memory
    /// only: what [`Self::after_fill`] then acts on.
    pub(crate) fn fill_state(
        &self,
        run_id: i64,
        leg_id: i64,
        avg_price: Option<f64>,
        is_entry: bool,
        opts: &FillOpts,
    ) -> FillOutcome {
        let mut warnings: Vec<String> = Vec::new();
        let price = avg_price.filter(|p| p.is_finite() && *p > 0.0);
        let outcome = self
            .state
            .with_run(run_id, |run| {
                let strategy_id = run.strategy_id;
                let Some(leg) = run.leg_mut(leg_id) else {
                    return FillOutcome::Ignored;
                };
                let mut opened = is_entry && leg.status != "open";
                let ids = (leg_id, run_id);
                if settles_superseded(leg, opts, is_entry) {
                    // Settle the outgoing position from its own entry and
                    // size; the live position is untouched.
                    settle_superseded(leg, opts, price);
                } else if let Some(old) = leg
                    .superseded
                    .as_deref_mut()
                    .filter(|old| is_entry && is_position(old, opts))
                {
                    // The broker had ended the old side's entry and fills
                    // more of it. The leg keeps the realized result.
                    opened = old.qty <= 0;
                    apply_entry_fill(old, opts, price, ids, &mut warnings);
                    opened &= old.qty > 0;
                    leg.realized_pnl += std::mem::take(&mut old.realized_pnl);
                } else {
                    if let Some(w) = stale_fill(leg, leg_id, opts, is_entry) {
                        warnings.push(w);
                        return FillOutcome::Ignored;
                    }
                    if is_entry {
                        apply_entry_fill(leg, opts, price, ids, &mut warnings);
                        opened &= leg.qty > 0;
                    } else {
                        apply_exit_fill(leg, opts, price, ids, &mut warnings);
                    }
                }
                leg.settle_flip();
                // Recompute the run totals while the lock is held.
                refresh_run_pnl(run);
                FillOutcome::Applied {
                    went_flat: !run.requires_management(),
                    entry_applied: is_entry && opts.order_terminal,
                    opened,
                    strategy_id,
                }
            })
            .unwrap_or(FillOutcome::NoState);
        for w in warnings {
            tracing::warn!("{}", w);
        }
        outcome
    }

    /// What follows a fill applied by [`Self::fill_state`]: a late exit
    /// after the run was finalised reconciles its P&L from the rows, an
    /// entry may complete a pending stop, and a run left flat (by its last
    /// exit, or by an entry that ended when its filled part was closed) is
    /// finished.
    /// True when the run went flat.
    pub(crate) async fn after_fill(
        &self,
        run_id: i64,
        is_entry: bool,
        outcome: FillOutcome,
    ) -> bool {
        let (went_flat, entry_applied, strategy_id) = match outcome {
            FillOutcome::NoState => {
                // A late terminal update after another worker finalised:
                // reconcile from the durable rows instead.
                if !is_entry {
                    self.reconcile_run_pnl(run_id);
                }
                return false;
            }
            FillOutcome::Ignored => return false,
            FillOutcome::Applied {
                went_flat,
                entry_applied,
                strategy_id,
                ..
            } => (went_flat, entry_applied, strategy_id),
        };

        if entry_applied {
            // The entry may have filled after a stop reported it unfilled.
            self.reconcile_pending_stop(run_id).await;
        }
        if !went_flat {
            return false;
        }
        self.finish_if_done(run_id, strategy_id).await
    }

    /// A run that went flat: finished, unless it already was or it is a
    /// signal run with no stop requested (a signal run is a trading day: a
    /// leg exiting does not end it). True when the run is done.
    async fn finish_if_done(&self, run_id: i64, strategy_id: i64) -> bool {
        let Ok(Some(run_row)) = self.store.get_run(run_id) else {
            return true;
        };
        if run_row.stopped_at.is_some() {
            return true;
        }
        let strategy = self.store.get_strategy_unscoped(strategy_id).ok().flatten();
        let user_id = strategy
            .as_ref()
            .map(|s| s.user_id.clone())
            .unwrap_or_default();
        let kind = strategy.as_ref().map(|s| s.strategy_kind.clone());
        // A signal run is a trading day: a leg exiting does not end it.
        if run_row.stop_requested_reason.is_none() && kind.as_deref() == Some("signal") {
            return true;
        }
        let (reason, message) = match &run_row.stop_requested_reason {
            Some(r) => (r.clone(), format!("Run stopped ({})", r)),
            None => ("manual".to_string(), "All legs closed".to_string()),
        };
        self.finalise(run_id, strategy_id, &user_id, &reason, &message)
            .await;
        true
    }

    /// Recompute provable realized P&L from durable owner facts (FIFO per
    /// exact position reference). Leaves the row alone when ownership is
    /// ambiguous or no priced round trip exists.
    pub fn reconcile_run_pnl(&self, run_id: i64) -> Option<f64> {
        let orders = self.store.list_orders(run_id).ok()?;
        let mut owners: std::collections::BTreeMap<
            (i64, Option<String>),
            Vec<&crate::strategy::store::OrderRow>,
        > = Default::default();
        for o in &orders {
            owners
                .entry((o.leg_id, o.position_ref.clone()))
                .or_default()
                .push(o);
        }
        let mut realized = 0.0;
        let mut settled = 0;
        for facts in owners.values() {
            let mut lots: Vec<(String, f64, i64)> = Vec::new();
            for o in facts {
                let status = o.status.to_ascii_lowercase();
                let qty = match status.as_str() {
                    "complete" => o.filled_qty.filter(|q| *q > 0).unwrap_or(o.qty),
                    "cancelled" | "rejected" => o.filled_qty.unwrap_or(0),
                    _ => 0,
                };
                if qty <= 0 {
                    continue;
                }
                let Some(price) = o.avg_fill_price.filter(|p| *p > 0.0) else {
                    lots.clear();
                    break;
                };
                if o.kind == "entry" {
                    lots.push((o.action.to_ascii_uppercase(), price, qty));
                    continue;
                }
                let mut left = qty;
                let mut matched = false;
                for lot in lots.iter_mut().filter(|l| l.2 > 0) {
                    let expected = if lot.0 == "BUY" { "SELL" } else { "BUY" };
                    if !o.action.eq_ignore_ascii_case(expected) {
                        return None;
                    }
                    let applied = left.min(lot.2);
                    let sign = if lot.0 == "BUY" { 1.0 } else { -1.0 };
                    realized += (price - lot.1) * applied as f64 * sign;
                    lot.2 -= applied;
                    left -= applied;
                    matched = true;
                    if left <= 0 {
                        break;
                    }
                }
                if matched {
                    settled += 1;
                }
            }
        }
        if settled == 0 {
            return None;
        }
        let realized = (realized * 100.0).round() / 100.0;
        if let Err(e) = self.store.set_run_realized(run_id, realized) {
            tracing::warn!(
                "Run {}: the reconciled realized P&L was not saved: {}",
                run_id,
                e
            );
        }
        Some(realized)
    }
}
