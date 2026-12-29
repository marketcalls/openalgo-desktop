//! A leg that holds two positions: a signal flip closes the old side and
//! opens the new one at once, so until the closing order fills the old side
//! is kept under the leg's `superseded`, as the leg was.
//!
//! The broker can refuse either order, or cut it short. What is held then
//! stays protected, whichever side it is on:
//!
//! * the old side is judged by its own stop, target and trail and counts in
//!   the run's P&L for as long as it is held (`engine::ticks`,
//!   `risk_adapter::run_pnl`); while an exit of it is under way no second
//!   one is sent;
//! * a leg that holds nothing itself any more gives way: the old side is the
//!   leg again ([`LegState::settle_flip`]), as it is after a restart
//!   (`recovery`);
//! * an exit's claim is found by its token or its order row on whichever
//!   side it is by then, so sides that changed while the broker was asked
//!   never leave a claim that nothing releases.

use super::{
    new_leg_state, ClaimId, ExitClaim, ExitScope, LegSpec, LegState, RunState, StateRegistry,
};
use crate::strategy::store::{OrderFactFold, OrderRow};

impl LegState {
    /// The leg and, while a flip has one, its old side.
    pub fn sides(&self) -> impl Iterator<Item = &LegState> {
        std::iter::once(self).chain(self.superseded.as_deref())
    }

    /// The side that is this position, to change it.
    pub(super) fn side_mut(&mut self, position_ref: Option<&str>) -> Option<&mut LegState> {
        if self.position_ref.as_deref() == position_ref {
            return Some(self);
        }
        let old = self.superseded.as_deref_mut()?;
        (old.position_ref.as_deref() == position_ref).then_some(old)
    }

    /// This position takes the leg over from `previous`: one that is still
    /// open is kept as the old side, and the leg's realized P&L is carried
    /// forward.
    pub(crate) fn replacing(mut self, mut previous: LegState) -> LegState {
        self.realized_pnl = std::mem::take(&mut previous.realized_pnl);
        self.superseded = (previous.status == "open").then(|| Box::new(previous));
        self
    }

    /// Settles what a flip left once one of its orders has ended. An old
    /// side with nothing left is forgotten. When the leg itself holds
    /// nothing and waits for nothing (its entry ended unfilled, or it was
    /// closed and its entry has ended), the old side is the leg again, unless
    /// an exit of it is under way: that one's end settles it.
    pub(crate) fn settle_flip(&mut self) {
        let over = matches!(self.status.as_str(), "rejected" | "closed")
            && !self.exit_in_flight()
            && !self.entry_fills_on();
        let Some(mut old) = self.superseded.take_if(|old| !old.exit_in_flight()) else {
            return;
        };
        if old.qty <= 0 {
            return;
        }
        if over {
            old.realized_pnl = self.realized_pnl;
            *self = *old;
        } else {
            self.superseded = Some(old);
        }
    }

    /// Marks an exit of this position as under way, before it is sent.
    pub(super) fn claim_exit(&mut self, kind: &str) -> ExitClaim {
        let token = super::new_position_ref();
        self.exit_kind = Some(kind.to_string());
        self.exit_claim_token = Some(token.clone());
        self.exit_decided = false;
        ExitClaim {
            leg: self.clone(),
            claim_token: token,
        }
    }

    /// No exit of this position is under way any more.
    pub(crate) fn drop_exit(&mut self) {
        self.exit_kind = None;
        self.exit_claim_token = None;
        self.exit_order_id = None;
    }

    fn holds_claim(&self, claim: &ClaimId) -> bool {
        claim.matches(self.exit_claim_token.as_deref(), self.exit_order_id)
    }

    /// The side this exit claim is on, and its name (`live`, or
    /// `superseded` for the old side).
    fn claimed_side(&mut self, claim: &ClaimId) -> Option<(&mut LegState, &'static str)> {
        if self.holds_claim(claim) {
            return Some((self, "live"));
        }
        let old = self.superseded.as_deref_mut()?;
        old.holds_claim(claim).then_some((old, "superseded"))
    }
}

impl ExitScope<'_> {
    /// Whether an exit of this scope closes the old side too. One decided
    /// on the leg's own position does: the strategy already chose to close
    /// the old side.
    pub(crate) fn takes_old_side(self, leg: &LegState, old: &LegState) -> bool {
        match self {
            ExitScope::Held => true,
            ExitScope::DecidedOn(decided) => {
                decided == leg.position_ref.as_deref() || decided == old.position_ref.as_deref()
            }
        }
    }
}

impl StateRegistry {
    /// Claim a flip's old side for a fresh exit, if it is the one `wanted`
    /// (given the leg and its old side), still held, and no exit of it is
    /// under way.
    pub(crate) fn claim_superseded_exit(
        &self,
        run_id: i64,
        leg_id: i64,
        kind: &str,
        wanted: impl FnOnce(&LegState, &LegState) -> bool,
    ) -> Option<ExitClaim> {
        self.with_run(run_id, |run| {
            let leg = run.leg_mut(leg_id)?;
            let old = leg.superseded.as_deref()?;
            if old.qty <= 0 || old.exit_in_flight() || !wanted(leg, old) {
                return None;
            }
            let old = leg.superseded.as_deref_mut()?;
            Some(old.claim_exit(kind))
        })
        .flatten()
    }

    /// Bind a durable order row to the exact exit claim before dispatch.
    pub(crate) fn bind_exit(
        &self,
        run_id: i64,
        leg_id: i64,
        claim_token: &str,
        order_row_id: i64,
    ) -> bool {
        let claim = ClaimId::Token(claim_token.to_string());
        self.with_run(run_id, |run| {
            match run.leg_mut(leg_id).and_then(|l| l.claimed_side(&claim)) {
                Some((side, _)) if side.exit_order_id.is_none() => {
                    side.exit_order_id = Some(order_row_id);
                    true
                }
                _ => false,
            }
        })
        .unwrap_or(false)
    }

    /// Undo only the exact exit claim whose order was refused or ended, and
    /// say which side it was on (`live` or `superseded`).
    pub fn release_exit(&self, run_id: i64, leg_id: i64, claim: &ClaimId) -> Option<&'static str> {
        self.with_run(run_id, |run| {
            let leg = run.leg_mut(leg_id)?;
            let (side, owner) = leg.claimed_side(claim)?;
            side.drop_exit();
            leg.settle_flip();
            Some(owner)
        })
        .flatten()
    }

    /// An entry that `ended` with nothing filled never becomes a position:
    /// the leg waits for it no more.
    pub(crate) fn end_unfilled_entry(
        &self,
        run_id: i64,
        leg_id: i64,
        position_ref: Option<&str>,
        ended: &str,
    ) {
        self.with_run(run_id, |run| {
            let Some(leg) = run.leg_mut(leg_id) else {
                return;
            };
            let owns = position_ref.is_none() || leg.position_ref.as_deref() == position_ref;
            if owns && leg.entry_status != "complete" {
                leg.entry_status = ended.into();
                leg.status = "rejected".into();
                leg.settle_flip();
            }
        });
    }

    /// The rest of an entry that filled in part will not fill any more, though
    /// its end was never reported: this position waits for it no longer.
    /// False when it did not wait.
    pub(crate) fn stop_waiting_for_entry(
        &self,
        run_id: i64,
        leg_id: i64,
        position_ref: Option<&str>,
    ) -> bool {
        self.with_run(run_id, |run| {
            let Some(leg) = run.leg_mut(leg_id) else {
                return false;
            };
            let waits = |s: &&mut LegState| s.entry_fills_on();
            let Some(side) = leg.side_mut(position_ref).filter(waits) else {
                return false;
            };
            side.entry_status = "complete".into();
            leg.settle_flip();
            true
        })
        .unwrap_or(false)
    }

    /// An entry the broker had ended fills after all (`fold`), when the leg
    /// has gone on without it: its position is the leg again. If the leg
    /// holds one on the other side, the older of the two is the old side, as
    /// recovery reads them back. Nothing changes when the leg follows it
    /// still, or cannot follow it (the leg holds two positions, or one on the
    /// same side): that fill is then ignored.
    pub(crate) fn take_back_entry(&self, row: &OrderRow, fold: &OrderFactFold) {
        self.with_run(row.run_id, |run| take_back(run, row, fold));
    }
}

fn take_back(run: &mut RunState, row: &OrderRow, fold: &OrderFactFold) {
    let Some(leg) = run.leg_mut(row.leg_id) else {
        return;
    };
    let followed = leg.sides().any(|s| s.position_ref == row.position_ref);
    if row.position_ref.is_none() || followed {
        return;
    }
    let position = if row.action.eq_ignore_ascii_case("BUY") {
        "B"
    } else {
        "S"
    };
    let other_side = leg.status == "open"
        && leg.entry_filled()
        && leg.superseded.is_none()
        && leg.position != position;
    if leg.requires_management() && !other_side {
        return;
    }
    // A running strategy cannot be changed, so the leg's rules are the
    // entry's too.
    let taken = new_leg_state(&LegSpec {
        leg_id: leg.leg_id,
        position: position.into(),
        symbol: row.symbol.clone(),
        exchange: row.exchange.clone(),
        lots: leg.lots,
        quantity: row.qty,
        position_ref: row.position_ref.clone(),
        sl_pts: leg.sl_pts,
        target_pts: leg.target_pts,
        trail_x: leg.trail_x,
        trail_y: leg.trail_y,
        risk_unit: leg.risk_unit.clone(),
        ..Default::default()
    });
    if let Ok(mut entry) = taken {
        entry.entry_order_id = Some(row.id);
        // Nothing is held of it yet: what it had filled before was closed
        // before the leg went on.
        entry.qty = 0;
        entry.entry_filled_qty = fold.previous_filled_qty;
        entry.entry_avg = fold.previous_average_fill_price.unwrap_or(0.0);
        if other_side && leg.entry_order_id.is_some_and(|newer| newer > row.id) {
            leg.superseded = Some(Box::new(entry));
        } else {
            *leg = entry.replacing(leg.clone());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 10 long, open, with a stop that trailed to 1030.
    fn long() -> LegState {
        let mut leg = new_leg_state(&LegSpec {
            leg_id: 1,
            position: "B".into(),
            symbol: "RELIANCE".into(),
            exchange: "NSE".into(),
            quantity: 10,
            position_ref: Some("long".into()),
            sl_pts: Some(20.0),
            ..Default::default()
        })
        .unwrap();
        leg.status = "open".into();
        leg.entry_status = "complete".into();
        leg.entry_avg = 1000.0;
        leg.effective_sl = Some(1030.0);
        leg.realized_pnl = 50.0;
        leg
    }

    /// The leg turned short, its new entry `status`, the long under it.
    fn flipped(status: &str) -> LegState {
        let mut short = new_leg_state(&LegSpec {
            leg_id: 1,
            position: "S".into(),
            position_ref: Some("short".into()),
            quantity: 10,
            ..Default::default()
        })
        .unwrap();
        short.status = status.into();
        short.replacing(long())
    }

    #[test]
    fn the_realized_result_stays_with_the_leg_and_is_counted_once() {
        let leg = flipped("open");
        assert_eq!(leg.realized_pnl, 50.0);
        assert_eq!(leg.sides().map(|s| s.realized_pnl).sum::<f64>(), 50.0);
    }

    #[test]
    fn the_old_side_is_the_leg_again_as_it_was() {
        for over in ["rejected", "closed"] {
            let mut leg = flipped(over);
            leg.realized_pnl = 80.0;
            leg.settle_flip();
            let mut want = long();
            want.realized_pnl = 80.0;
            assert_eq!(leg, want, "{over}");
        }
    }

    #[test]
    fn a_leg_that_holds_or_waits_keeps_its_old_side_under_it() {
        for status in ["open", "configured"] {
            let mut leg = flipped(status);
            leg.settle_flip();
            assert_eq!(leg, flipped(status), "{status}");
        }
        // An exit of either side under way: its end settles the flip.
        let mut leg = flipped("rejected");
        leg.superseded.as_mut().unwrap().claim_exit("exit_sl");
        leg.settle_flip();
        assert_eq!(leg.position, "S");
        let mut leg = flipped("closed");
        leg.claim_exit("exit_sl");
        leg.settle_flip();
        assert_eq!(leg.position, "S");
    }

    #[test]
    fn an_old_side_with_nothing_left_is_forgotten() {
        let mut leg = flipped("open");
        leg.superseded.as_mut().unwrap().qty = 0;
        leg.settle_flip();
        assert!(leg.superseded.is_none());
        assert_eq!(leg.position, "S");
    }

    #[test]
    fn a_claim_is_released_on_whichever_side_it_is() {
        let reg = StateRegistry::new();
        reg.install(RunState::new(7, 1, vec![long()]));
        let claim = reg.claim_leg_exit(7, 1, "exit_sl").unwrap();
        // The leg turns while the broker is asked.
        reg.with_run(7, |run| {
            let leg = run.leg_mut(1).unwrap();
            let mut short = flipped("open");
            short.superseded = None;
            *leg = short.replacing(leg.clone());
        });
        assert!(reg.bind_exit(7, 1, &claim.claim_token, 42));
        assert!(!reg.bind_exit(7, 1, &claim.claim_token, 43));
        assert_eq!(
            reg.release_exit(7, 1, &ClaimId::Row(42)),
            Some("superseded")
        );
        assert_eq!(reg.release_exit(7, 1, &ClaimId::Row(42)), None);
        let any = |_: &LegState, _: &LegState| true;
        assert!(reg.claim_superseded_exit(7, 1, "exit_sl", any).is_some());
        assert!(reg.claim_superseded_exit(7, 1, "exit_sl", any).is_none());
    }

    #[test]
    fn a_decided_exit_leaves_an_old_side_it_was_not_decided_on() {
        let leg = flipped("open");
        let old = leg.superseded.as_deref().unwrap();
        for (scope, takes) in [
            (ExitScope::Held, true),
            (ExitScope::DecidedOn(Some("long")), true),
            (ExitScope::DecidedOn(Some("short")), true),
            (ExitScope::DecidedOn(Some("before")), false),
        ] {
            assert_eq!(scope.takes_old_side(&leg, old), takes, "{scope:?}");
        }
    }
}
