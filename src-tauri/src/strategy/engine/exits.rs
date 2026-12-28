//! Exiting legs at market from the symbol each leg holds, and folding the
//! broker's facts for working entries and exits (web `engine.py`
//! `_exit_legs`).

use super::{ev, StrategyModule, UNFILLED_EXIT};
use crate::strategy::dispatch::{
    build_order, exit_action, DispatchResult, OrderPayload, RunMode, EXIT_PRICETYPE,
};
use crate::strategy::reconcile::of_earlier_session;
use crate::strategy::risk_adapter;
use crate::strategy::state::{ClaimId, ExitClaim, ExitScope, LegState};
use crate::strategy::store::{NewOrder, OrderRow, StrategyRow};
use serde_json::{json, Value};

/// One position an exit is placed for: a live leg, or a flip's outgoing
/// (superseded) position, with its claim token and its owner.
struct ExitTarget {
    lid: i64,
    position: String,
    symbol: String,
    exchange: String,
    quantity: i64,
    position_ref: Option<String>,
    token: String,
    owner: &'static str,
}

impl ExitTarget {
    fn of(c: ExitClaim, owner: &'static str) -> Self {
        ExitTarget {
            lid: c.leg.leg_id,
            position: c.leg.position,
            symbol: c.leg.symbol,
            exchange: c.leg.exchange,
            quantity: c.leg.qty,
            position_ref: c.leg.position_ref,
            token: c.claim_token,
            owner,
        }
    }
}

fn side_word(leg: &LegState) -> &'static str {
    if leg.position == "B" {
        "long"
    } else {
        "short"
    }
}

/// What a trader reads of the stop that is watched for a position, if it has
/// one.
fn watched_by(leg: &LegState) -> String {
    let risk = risk_adapter::leg_to_position_risk(leg);
    match risk.ok().and_then(|r| r.stop_price) {
        Some(stop) => format!(
            "OpenAlgo watches it with its stop-loss at {}.",
            crate::risk::format_price(stop)
        ),
        None => "It has no stop-loss of its own.".to_string(),
    }
}

/// A position as a trader names it: "10 RELIANCE long".
fn position_words(leg: &LegState) -> String {
    format!("{} {} {}", leg.qty, leg.symbol, side_word(leg))
}

/// The same of a position whose exit did not go through, with its size and
/// side.
fn still_open(leg: &LegState) -> String {
    format!("{} is still open. {}", position_words(leg), watched_by(leg))
}

/// How to close the old side of a flip that is still open. Close leg closes
/// whatever the leg holds, so only an old side that is `alone` can be left
/// to it without a word about the new one.
fn way_out(old: &LegState, alone: bool) -> String {
    if alone {
        return "Use Close leg to close it now.".into();
    }
    format!(
        "A {}_exit alert closes it alone; Close leg closes the new side too, if that has filled.",
        side_word(old)
    )
}

/// The side of `leg` that is this position, and how to close it.
fn side_and_way_out<'a>(
    leg: &'a LegState,
    position_ref: Option<&str>,
) -> Option<(&'a LegState, String)> {
    let of = |s: &&LegState| s.position_ref.as_deref() == position_ref;
    let side = leg.sides().find(of)?;
    let way_out = if leg.sides().any(|s| !of(&s) && s.status == "open") {
        format!(
            "A {}_exit alert closes it alone; Close leg closes the other side of the leg too.",
            side_word(side)
        )
    } else {
        "Use Close leg to close it.".to_string()
    };
    Some((side, way_out))
}

/// What a trader reads of a position of `leg` that filled on after it was
/// closed: the stop that is watched for it, and how to close it again. `None`
/// until the exit that closed it has ended: neither works before, and
/// `left_open` tells what is left then.
pub(crate) fn open_again(leg: &LegState, position_ref: Option<&str>) -> Option<String> {
    let (side, way_out) = side_and_way_out(leg, position_ref)?;
    (!side.exit_in_flight()).then(|| format!("{} {}", watched_by(side), way_out))
}

/// What a trader reads of a position of `leg` that filled on while its exit
/// was at the broker: what is left of it. `None` when nothing is, or when it
/// is being closed already.
pub(crate) fn left_open(leg: &LegState, position_ref: Option<&str>) -> Option<String> {
    let (side, way_out) = side_and_way_out(leg, position_ref)?;
    let left = side.status == "open" && side.qty > 0 && !side.exit_in_flight();
    left.then(|| format!("{} {}", still_open(side), way_out))
}

/// What a trader reads of an entry (`position_ref`) whose cancel or change
/// the broker refused, while its leg holds something that is watched: the old
/// side of a flip, or what a restart found the entry had filled. What happens
/// meanwhile, and what to do. `None` when nothing is: the leg waits for the
/// entry then, and sends no exit.
pub(crate) fn beside_refused_entry(
    leg: &LegState,
    position_ref: Option<&str>,
) -> Option<(String, String)> {
    let is_its = |s: &LegState| s.position_ref.as_deref() == position_ref;
    let followed = leg.sides().any(|s| is_its(s) && s.entry_filled());
    let is_held = |s: &&LegState| s.status == "open" && s.qty > 0 && (followed || !is_its(s));
    let held: Vec<&LegState> = leg.sides().filter(is_held).collect();
    if held.is_empty() && !followed {
        return None;
    }
    let mut meanwhile = if followed {
        "What more it fills is added to the leg and watched with it.".to_string()
    } else {
        "Until it ends, what it fills is not closed, not by its stop-loss or target either."
            .to_string()
    };
    for side in &held {
        let said = match side.exit_in_flight() {
            true => format!("{} is being closed.", position_words(side)),
            false => still_open(side),
        };
        meanwhile = format!("{meanwhile} {said}");
    }
    let mut then = String::new();
    // A flip's old side first: what closes it is said of both.
    if let Some(side) = held.iter().rev().find(|s| !s.exit_in_flight()) {
        then = format!(
            "Do not close that position at the broker: OpenAlgo still manages it and would close it a second time. {} ",
            way_out(side, std::ptr::eq(*side, leg))
        );
    }
    then += "Check the order at the broker";
    then += if followed {
        "."
    } else {
        ": if it has ended after a part of it filled, close only that part yourself."
    };
    Some((meanwhile, then))
}

impl StrategyModule {
    /// Exit the named legs at market, from the symbol each leg HOLDS: the
    /// position `scope` names, and a flip's outgoing position (one the
    /// strategy already chose to close).
    pub(crate) async fn exit_legs(
        &self,
        run_id: i64,
        strategy: &StrategyRow,
        (leg_ids, scope): (&[i64], ExitScope<'_>),
        kind: &str,
        mode: RunMode,
        user_id: &str,
    ) -> Vec<Value> {
        // A quit waits for every one of them (`StrategyModule::finish`).
        let _sending = self.exiting.token();
        // Claimed and classified in ONE hold of the run lock.
        let (live, unfilled) = self.state.claim_legs_for_exit(run_id, leg_ids, kind, scope);
        let targets = self.exit_targets(run_id, (leg_ids, scope), kind, live);
        let mut outcomes = Vec::new();
        for t in &targets {
            outcomes.push(
                self.place_exit(run_id, strategy, t, (kind, mode), user_id)
                    .await,
            );
        }
        for leg in unfilled {
            outcomes.push(json!({
                "leg_id": leg.leg_id,
                "ok": false,
                "symbol": leg.symbol,
                "broker_order_id": null,
                "position_ref": leg.position_ref,
                "exit_owner": "live",
                "error": UNFILLED_EXIT,
            }));
        }
        outcomes
    }

    /// What the exit is placed for: the live legs claimed, then each named
    /// leg's flip-outgoing position the scope takes along, claimed for exit.
    fn exit_targets(
        &self,
        run_id: i64,
        (leg_ids, scope): (&[i64], ExitScope<'_>),
        kind: &str,
        live: Vec<ExitClaim>,
    ) -> Vec<ExitTarget> {
        let live = live.into_iter().map(|c| ExitTarget::of(c, "live"));
        let old_sides = leg_ids.iter().filter_map(|leg_id| {
            self.state
                .claim_superseded_exit(run_id, *leg_id, kind, |leg, old| {
                    scope.takes_old_side(leg, old)
                })
                .map(|c| ExitTarget::of(c, "superseded"))
        });
        live.chain(old_sides).collect()
    }

    /// One exit: recorded and bound to its claim before it is sent, then
    /// sent, and the broker's answer recorded. Answers its outcome.
    async fn place_exit(
        &self,
        run_id: i64,
        strategy: &StrategyRow,
        t: &ExitTarget,
        (kind, mode): (&str, RunMode),
        user_id: &str,
    ) -> Value {
        let action = match exit_action(&t.position) {
            Ok(a) => a,
            Err(e) => {
                tracing::error!("Run {} leg {}: {}", run_id, t.lid, e);
                return json!({"leg_id": t.lid, "ok": false, "error": e,
                    "position_ref": t.position_ref, "exit_owner": t.owner});
            }
        };
        let order = build_order(
            &t.symbol,
            &t.exchange,
            action,
            t.quantity,
            &strategy.product,
            &strategy.name,
            EXIT_PRICETYPE,
        );
        let row_id = match self
            .record_exit(run_id, strategy, t, (kind, &order, action), user_id)
            .await
        {
            Ok(id) => id,
            Err(outcome) => return outcome,
        };
        let claim = ClaimId::Row(row_id);

        let result = self.place_for_run(run_id, mode, &order).await;
        self.record_acknowledgement(row_id, &result, strategy.id, user_id, run_id, t.lid)
            .await;
        if result.uncertain {
            // The exit may be at the broker: the claim stays with its row
            // so no tick, stop retry or close sends a second one. Only the
            // order reconciler releases it (LOG-08).
            return json!({
                "leg_id": t.lid,
                "ok": false,
                "unconfirmed": true,
                "error": result.error,
                "position_ref": t.position_ref,
                "exit_owner": t.owner,
            });
        }
        if !result.ok {
            // Release the claim so a later attempt is not mistaken for a
            // duplicate and the leg skipped for the rest of the session.
            self.release_refused_exit(run_id, t, &claim, result.broker_order_id.as_deref())
                .await;
        }
        self.emit_exit_answer((strategy, user_id), run_id, t, (action, kind), &result)
            .await;
        if result.ok {
            self.replay_for(result.broker_order_id.as_deref()).await;
        }
        json!({
            "leg_id": t.lid,
            "ok": result.ok,
            "error": result.error,
            "position_ref": t.position_ref,
            "exit_owner": t.owner,
        })
    }

    /// Records the exit's order and binds it to the target's claim before it
    /// is sent. An exit with no row is not sent (P2-6): it could not be
    /// found again if its answer were lost, so it could be sent twice; the
    /// claim is released and the leg stays managed, so the next breach,
    /// stop retry or close tries again. A claim that changed before
    /// dispatch rejects the row. `Err` is the exit's outcome.
    async fn record_exit(
        &self,
        run_id: i64,
        strategy: &StrategyRow,
        t: &ExitTarget,
        (kind, order, action): (&str, &OrderPayload, &str),
        user_id: &str,
    ) -> Result<i64, Value> {
        let lid = t.lid;
        let row = self.store.record_order(
            run_id,
            lid,
            kind,
            &NewOrder {
                symbol: t.symbol.clone(),
                exchange: t.exchange.clone(),
                action: action.into(),
                qty: t.quantity,
                product: Some(order.product.clone()),
                pricetype: EXIT_PRICETYPE.into(),
                status: "pending".into(),
                position_ref: t.position_ref.clone(),
                broker_order_id: None,
            },
        );
        let claim = ClaimId::Token(t.token.clone());
        let row_id = match row {
            Ok(id) => id,
            Err(e) => {
                tracing::error!("Exit row for run {} leg {} not written: {}", run_id, lid, e);
                self.state.release_exit(run_id, lid, &claim);
                self.emit(
                    strategy.id,
                    user_id,
                    "leg_exit_rejected",
                    &format!(
                        "Exit for leg {} was not sent: its order could not be recorded. The leg stays managed and the exit is tried again; check the disk and the app's data folder.",
                        lid
                    ),
                    ev(Some(run_id), Some(lid), "critical"),
                )
                .await;
                return Err(json!({"leg_id": lid, "ok": false,
                    "position_ref": t.position_ref, "exit_owner": t.owner,
                    "error": "The exit could not be recorded, so it was not sent"}));
            }
        };
        if !self.state.bind_exit(run_id, lid, &t.token, row_id) {
            let reason = if t.owner == "superseded" {
                "Outgoing position exit claim changed before dispatch"
            } else {
                "Live position exit claim changed before dispatch"
            };
            let _ = self
                .store
                .update_order(row_id, Some("rejected"), None, Some(reason));
            self.state.release_exit(run_id, lid, &claim);
            self.emit(
                strategy.id,
                user_id,
                "leg_exit_rejected",
                &format!(
                    "{} exit claim changed on leg {} before dispatch",
                    if t.owner == "superseded" {
                        "Superseded"
                    } else {
                        "Live"
                    },
                    lid
                ),
                ev(Some(run_id), Some(lid), "critical"),
            )
            .await;
            return Err(json!({"leg_id": lid, "ok": false,
                "position_ref": t.position_ref, "exit_owner": t.owner,
                "error": format!("The {} position changed before its exit could be placed", t.owner)}));
        }
        Ok(row_id)
    }

    /// A refused exit's claim goes back; a flip-outgoing exit refused is
    /// reported.
    async fn release_refused_exit(
        &self,
        run_id: i64,
        t: &ExitTarget,
        claim: &ClaimId,
        broker_order_id: Option<&str>,
    ) {
        let released = self.state.release_exit(run_id, t.lid, claim);
        if released == Some("superseded") || (released.is_some() && t.owner == "superseded") {
            let position = (t.lid, t.position_ref.as_deref());
            self.report_flip_outgoing_exit_rejected(run_id, position, "refused", broker_order_id)
                .await;
        }
    }

    /// The `leg_exit_placed` or `leg_exit_rejected` event for an answered
    /// exit.
    async fn emit_exit_answer(
        &self,
        (strategy, user_id): (&StrategyRow, &str),
        run_id: i64,
        t: &ExitTarget,
        (action, kind): (&str, &str),
        result: &DispatchResult,
    ) {
        self.emit(
            strategy.id,
            user_id,
            if result.ok {
                "leg_exit_placed"
            } else {
                "leg_exit_rejected"
            },
            &if result.ok {
                format!(
                    "Exit {} {} {} placed ({})",
                    action, t.quantity, t.symbol, kind
                )
            } else {
                format!(
                    "Exit rejected on leg {}: {}",
                    t.lid,
                    result.error.clone().unwrap_or_default()
                )
            },
            ev(
                Some(run_id),
                Some(t.lid),
                if result.ok { "info" } else { "critical" },
            ),
        )
        .await;
    }

    /// The exit of a flip's old side `ended` without closing it: says what is
    /// still open, what watches it and how to close it. Nothing is said once
    /// it is closed.
    pub(crate) async fn report_flip_outgoing_exit_rejected(
        &self,
        run_id: i64,
        (leg_id, position_ref): (i64, Option<&str>),
        ended: &str,
        broker_order_id: Option<&str>,
    ) {
        let held = self.state.with_run(run_id, |run| {
            let leg = run.leg(leg_id)?;
            let it = |s: &&LegState| {
                s.status == "open" && s.qty > 0 && s.position_ref.as_deref() == position_ref
            };
            let alone = it(&leg);
            let old = leg.sides().find(it)?;
            Some(format!("{} {}", still_open(old), way_out(old, alone)))
        });
        let Some(held) = held.flatten() else {
            return;
        };
        let Ok(Some(run)) = self.store.get_run(run_id) else {
            return;
        };
        if run.stopped_at.is_some() {
            return;
        }
        let Ok(Some(strategy)) = self.store.get_strategy_unscoped(run.strategy_id) else {
            return;
        };
        let order = broker_order_id
            .map(|b| format!(" order {}", b))
            .unwrap_or_default();
        self.emit(
            run.strategy_id,
            &strategy.user_id,
            "flip_outgoing_exit_rejected",
            &format!(
                "The exit{} of the old side of leg {} was {}. {}",
                order, leg_id, ended, held
            ),
            ev(Some(run_id), Some(leg_id), "critical"),
        )
        .await;
    }

    /// Cancel each accepted working entry through the run's pipe, then fold
    /// one broker status fact. Cancellation is intent, never proof.
    pub(super) async fn cancel_and_reconcile_working_entries(&self, run_id: i64, mode: RunMode) {
        let working = [
            "pending",
            "open",
            "working",
            "trigger pending",
            "trigger_pending",
        ];
        let rows = self.store.list_orders(run_id).unwrap_or_default();
        for row in rows.iter().filter(|r| {
            r.kind == "entry" && working.contains(&r.status.trim().to_ascii_lowercase().as_str())
        }) {
            let Some(bid) = row.broker_order_id.clone().filter(|b| !b.is_empty()) else {
                continue;
            };
            let c = self.cancel_for_run(run_id, mode, &bid).await;
            if !c.ok {
                tracing::warn!(
                    "Working entry {} on run {} could not be cancelled: {}",
                    bid,
                    run_id,
                    c.error.unwrap_or_default()
                );
            }
            let status = self.order_status_for_run(run_id, mode, &bid).await;
            if status.ok {
                self.apply_order_snapshot(&bid, &status.order).await;
            } else if of_earlier_session(row, self.session_start()) {
                self.stop_waiting_for(row, &bid).await;
            }
        }
    }

    /// An entry of an earlier session that had filled in part, and of which
    /// the broker has no word any more: its day is over, so the stop does not
    /// wait for the rest, as recovery does not. Whether more of it filled is
    /// not known, and the trader is told that, once.
    async fn stop_waiting_for(&self, row: &OrderRow, broker_order_id: &str) {
        let position = row.position_ref.as_deref();
        let state = &self.state;
        if !state.stop_waiting_for_entry(row.run_id, row.leg_id, position) {
            return;
        }
        let message = format!(
            "The end of order {} ({} {} {}, leg {}) was never reported: {} of {} had filled when OpenAlgo last heard of it. It was sent on an earlier day, so OpenAlgo does not wait for the rest. If more of it did fill, OpenAlgo does not watch that: check your positions at your broker.",
            broker_order_id,
            row.action,
            row.qty,
            row.symbol,
            row.leg_id,
            row.filled_qty.unwrap_or(0),
            row.qty
        );
        self.tell_of_entry(row, broker_order_id, message).await;
    }

    /// Fold one broker fact for each accepted exit still awaiting a frame.
    pub(super) async fn reconcile_working_exits(&self, run_id: i64, mode: RunMode) {
        let working = [
            "pending",
            "open",
            "working",
            "trigger pending",
            "trigger_pending",
        ];
        let rows = self.store.list_orders(run_id).unwrap_or_default();
        for row in rows.iter().filter(|r| {
            r.kind != "entry" && working.contains(&r.status.trim().to_ascii_lowercase().as_str())
        }) {
            let Some(bid) = row.broker_order_id.clone().filter(|b| !b.is_empty()) else {
                continue;
            };
            let status = self.order_status_for_run(run_id, mode, &bid).await;
            if status.ok {
                self.apply_order_snapshot(&bid, &status.order).await;
            }
        }
    }
}
