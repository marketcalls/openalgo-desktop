//! In-process runtime state for strategy runs (web
//! `services/strategy_module/state.py`).
//!
//! One `Mutex<RunState>` per run, in a registry keyed by run id. The stored
//! shape serialises to exactly the checkpoint's `leg_state` JSON, so a
//! snapshot round-trips through the database without translation.
//!
//! **A critical section holds in-memory bookkeeping only.** No database, no
//! broker, no emit, no await. Callers read what they need, release, and then
//! do the slow work. Every claim below checks and marks in ONE hold of the
//! run's lock: that is the whole defence against two decisions becoming two
//! orders.

use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

mod flip;

/// A fresh opaque identity for one position incarnation or one claim.
pub fn new_position_ref() -> String {
    uuid::Uuid::new_v4().simple().to_string()
}

/// The `entry_status` of a leg read back after a restart with part of its
/// entry filled and the rest still working at the broker. What has filled can
/// be exited like any position. The leg waits for the rest all the same, also
/// once that part is closed: its run stays open, it takes no second entry, and
/// what fills later is held and watched (`engine::fills`).
pub(crate) const ENTRY_FILLS_ON: &str = "partial";

/// One leg's live state. Field names are the checkpoint's `leg_state` keys.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LegState {
    pub leg_id: i64,
    /// `B` or `S`, always. A leg without a side is refused, never defaulted.
    pub position: String,
    pub symbol: String,
    pub exchange: String,
    pub lots: i64,
    pub qty: i64,
    pub position_ref: Option<String>,
    pub entry_order_id: Option<i64>,
    pub entry_status: String,
    pub entry_filled_qty: i64,
    pub entry_avg: f64,
    pub exit_order_id: Option<i64>,
    pub exit_claim_token: Option<String>,
    pub exit_kind: Option<String>,
    pub exit_avg: Option<f64>,
    pub ltp: Option<f64>,
    pub mtm: f64,
    pub realized_pnl: f64,
    pub status: String,
    pub tick_source: String,
    pub risk_unit: String,
    pub sl_pts: Option<f64>,
    pub target_pts: Option<f64>,
    pub trail_x: f64,
    pub trail_y: f64,
    pub effective_sl: Option<f64>,
    pub effective_target: Option<f64>,
    pub trail_active: bool,
    pub highest_price: Option<f64>,
    pub lowest_price: Option<f64>,
    /// The leg whose stop asked for this one's stop at its entry while this
    /// one was leaving: it moves if the position is held after all
    /// (`risk_adapter::trail_due_to_entry`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub entry_stop_due: Option<i64>,
    /// Risk has decided an exit of this position, and it waits for its turn
    /// to be sent. Not kept: a decision does not outlive the process.
    #[serde(skip)]
    pub exit_decided: bool,
    /// The old side of a signal flip while it is still held, as the leg was
    /// (`flip`).
    pub superseded: Option<Box<LegState>>,
}

impl LegState {
    pub fn exit_in_flight(&self) -> bool {
        self.exit_kind.is_some() || self.exit_claim_token.is_some() || self.exit_order_id.is_some()
    }

    /// Whether this leg's entry may still become a position, or add to one.
    pub(super) fn awaits_entry(&self) -> bool {
        self.entry_status == "pending" || self.entry_status == "open" || self.entry_fills_on()
    }

    /// Whether the entry has filled in part and works on ([`ENTRY_FILLS_ON`]).
    fn entry_fills_on(&self) -> bool {
        self.entry_status == ENTRY_FILLS_ON
    }

    /// Whether what the entry filled is confirmed, so that it can be exited.
    pub(crate) fn entry_filled(&self) -> bool {
        self.entry_status == "complete" || self.entry_fills_on()
    }

    /// Whether this leg still owns exposure, or an entry that may become one.
    pub fn requires_management(&self) -> bool {
        self.superseded.is_some()
            || self.exit_order_id.is_some()
            || self.exit_claim_token.is_some()
            || self.status == "open"
            || self.awaits_entry()
    }
}

/// The resolved description of a leg to seed into run state.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct LegSpec {
    pub leg_id: i64,
    pub position: String,
    pub symbol: String,
    pub exchange: String,
    pub lots: i64,
    pub quantity: i64,
    pub position_ref: Option<String>,
    pub sl_pts: Option<f64>,
    pub target_pts: Option<f64>,
    pub trail_x: f64,
    pub trail_y: f64,
    pub risk_unit: String,
    pub expiry: Option<String>,
    pub expiry_fallback: bool,
    pub expiry_rank: Option<String>,
}

/// One leg's starting state. `position` must be `B` or `S`: the original
/// left it unset on signal legs, and its evaluator then read every such leg
/// as a short, so the stop fired on a favourable move.
pub fn new_leg_state(spec: &LegSpec) -> Result<LegState, String> {
    let position = spec.position.trim().to_ascii_uppercase();
    if position != "B" && position != "S" {
        return Err(format!(
            "Leg {} has an unusable position: {:?}",
            spec.leg_id, spec.position
        ));
    }
    Ok(LegState {
        leg_id: spec.leg_id,
        position,
        symbol: spec.symbol.clone(),
        exchange: spec.exchange.clone(),
        lots: spec.lots,
        qty: spec.quantity,
        position_ref: spec.position_ref.clone(),
        entry_order_id: None,
        entry_status: "pending".into(),
        entry_filled_qty: 0,
        entry_avg: 0.0,
        exit_order_id: None,
        exit_claim_token: None,
        exit_kind: None,
        exit_avg: None,
        ltp: None,
        mtm: 0.0,
        realized_pnl: 0.0,
        status: "configured".into(),
        tick_source: "ws".into(),
        risk_unit: if spec.risk_unit.is_empty() {
            "points".into()
        } else {
            spec.risk_unit.clone()
        },
        sl_pts: spec.sl_pts,
        target_pts: spec.target_pts,
        trail_x: spec.trail_x,
        trail_y: spec.trail_y,
        effective_sl: None,
        effective_target: None,
        trail_active: false,
        highest_price: None,
        lowest_price: None,
        entry_stop_due: None,
        exit_decided: false,
        superseded: None,
    })
}

/// One in-flight signal entry decision for a leg.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EntryClaim {
    pub claim_token: String,
    pub position_ref: String,
    pub position: String,
    pub held_position: Option<String>,
    pub expected_position_ref: Option<String>,
    /// The order row of an entry whose placement had no definite answer: the
    /// claim is kept (a repeated alert must not send a second entry) until
    /// the order reconciler settles that row (LOG-08).
    #[serde(default)]
    pub unconfirmed_row: Option<i64>,
}

/// What `claim_signal_entry` decided.
#[derive(Debug, Clone, PartialEq)]
pub enum EntryDecision {
    Claimed(EntryClaim),
    /// A no-op (`already_long`, `already_short`) or a refusal
    /// (`flip_pending`, `run_stopping`), named.
    Note(&'static str),
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RunState {
    pub run_id: i64,
    pub strategy_id: i64,
    pub pnl_realized: f64,
    pub pnl_unrealized: f64,
    pub pnl_total: f64,
    pub pnl_peak: f64,
    pub pnl_trough: f64,
    pub lock_armed: bool,
    pub lock_floor: Option<f64>,
    pub trail_to_entry_active: bool,
    pub tick_source_degraded: bool,
    /// Set after the stop request is durable; gates new entries.
    pub stopping: bool,
    pub signal_entry_claims: BTreeMap<String, EntryClaim>,
    pub legs: BTreeMap<String, LegState>,
}

impl RunState {
    pub fn new(run_id: i64, strategy_id: i64, legs: Vec<LegState>) -> Self {
        Self {
            run_id,
            strategy_id,
            pnl_realized: 0.0,
            pnl_unrealized: 0.0,
            pnl_total: 0.0,
            pnl_peak: 0.0,
            pnl_trough: 0.0,
            lock_armed: false,
            lock_floor: None,
            trail_to_entry_active: false,
            tick_source_degraded: false,
            stopping: false,
            signal_entry_claims: BTreeMap::new(),
            legs: legs
                .into_iter()
                .map(|l| (l.leg_id.to_string(), l))
                .collect(),
        }
    }

    pub fn leg(&self, leg_id: i64) -> Option<&LegState> {
        self.legs.get(&leg_id.to_string())
    }

    pub fn leg_mut(&mut self, leg_id: i64) -> Option<&mut LegState> {
        self.legs.get_mut(&leg_id.to_string())
    }

    pub fn open_legs(&self) -> Vec<&LegState> {
        self.legs.values().filter(|l| l.status == "open").collect()
    }

    /// Whether any actual or still-working position keeps this run managed.
    pub fn requires_management(&self) -> bool {
        !self.signal_entry_claims.is_empty()
            || self.legs.values().any(LegState::requires_management)
    }

    /// Leg ids whose live or superseded position still keeps the run active.
    pub fn managed_leg_ids(&self) -> Vec<i64> {
        self.legs
            .values()
            .filter(|l| l.requires_management())
            .map(|l| l.leg_id)
            .collect()
    }

    /// Every `(symbol, exchange)` the run needs ticks for: what it holds, and
    /// what an entry may still open.
    pub fn subscribed_symbols(&self) -> Vec<(String, String)> {
        let mut v: Vec<(String, String)> = self
            .legs
            .values()
            .filter(|l| {
                l.status == "configured"
                    || l.status == "open"
                    || l.awaits_entry()
                    || l.superseded.is_some()
            })
            .map(|l| (l.symbol.clone(), l.exchange.clone()))
            .collect();
        v.sort();
        v.dedup();
        v
    }

    /// The state reduced to what a checkpoint row stores.
    pub fn snapshot_for_checkpoint(&self) -> Value {
        serde_json::json!({
            "pnl_realized": self.pnl_realized,
            "pnl_unrealized": self.pnl_unrealized,
            "pnl_total": self.pnl_total,
            "pnl_peak": self.pnl_peak,
            "pnl_trough": self.pnl_trough,
            "lock_floor": self.lock_floor,
            "trail_to_entry_active": self.trail_to_entry_active,
            "leg_state": serde_json::to_value(&self.legs).unwrap_or(Value::Null),
        })
    }
}

/// How far a leg has moved in its favour, in points, for display.
pub fn favorable_peak_points(leg: &LegState) -> f64 {
    if leg.entry_avg <= 0.0 {
        return 0.0;
    }
    if leg.position == "B" {
        leg.highest_price
            .map(|p| (p - leg.entry_avg).max(0.0))
            .unwrap_or(0.0)
    } else {
        leg.lowest_price
            .map(|p| (leg.entry_avg - p).max(0.0))
            .unwrap_or(0.0)
    }
}

/// A claim on one position (the leg's own, or a flip's old side), to
/// dispatch an exit from outside the lock.
#[derive(Debug, Clone, PartialEq)]
pub struct ExitClaim {
    pub leg: LegState,
    pub claim_token: String,
}

/// The registry of live run states. Bounded by the number of open runs: an
/// entry and its lock go together when the run ends.
#[derive(Default)]
pub struct StateRegistry {
    runs: Mutex<HashMap<i64, Arc<Mutex<RunState>>>>,
}

impl StateRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    fn get(&self, run_id: i64) -> Option<Arc<Mutex<RunState>>> {
        self.runs.lock().get(&run_id).cloned()
    }

    /// Run `f` under the run's lock. `None` when the run has no state, which
    /// is the normal answer for a run that has already stopped.
    pub fn with_run<R>(&self, run_id: i64, f: impl FnOnce(&mut RunState) -> R) -> Option<R> {
        let cell = self.get(run_id)?;
        let mut guard = cell.lock();
        Some(f(&mut guard))
    }

    /// Install a whole state (a fresh run, or recovery's rebuild).
    pub fn install(&self, state: RunState) {
        let run_id = state.run_id;
        self.runs.lock().insert(run_id, Arc::new(Mutex::new(state)));
    }

    /// Recovery's install, refused when live state already exists so a
    /// second recovery cannot overwrite a run that is trading.
    pub fn hydrate_if_absent(&self, state: RunState) -> bool {
        let mut runs = self.runs.lock();
        if runs.contains_key(&state.run_id) {
            return false;
        }
        runs.insert(state.run_id, Arc::new(Mutex::new(state)));
        true
    }

    /// A copy of the run's state, safe to read outside the lock.
    pub fn snapshot(&self, run_id: i64) -> Option<RunState> {
        self.with_run(run_id, |s| s.clone())
    }

    /// Drop a finished run's state and its lock, together.
    pub fn clear(&self, run_id: i64) {
        self.runs.lock().remove(&run_id);
    }

    pub fn active_run_ids(&self) -> Vec<i64> {
        let mut ids: Vec<i64> = self.runs.lock().keys().copied().collect();
        ids.sort_unstable();
        ids
    }

    pub fn len(&self) -> usize {
        self.runs.lock().len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Claim one leg for exit, or `None` if it must not be exited (again).
    ///
    /// The check and the claim marker (`exit_kind` plus a unique token) are
    /// written in ONE hold, before any dispatch: two rules firing on one leg
    /// cannot both get through, and a refused dispatch releases exactly this
    /// claim. A leg whose entry was accepted but has not filled is refused:
    /// there is no confirmed quantity to close.
    pub fn claim_leg_exit(&self, run_id: i64, leg_id: i64, kind: &str) -> Option<ExitClaim> {
        self.with_run(run_id, |run| {
            let leg = run.leg_mut(leg_id)?;
            if leg.status != "open" || !leg.entry_filled() || leg.exit_in_flight() {
                return None;
            }
            Some(leg.claim_exit(kind))
        })
        .flatten()
    }

    /// Claim every exitable leg and name the unfilled ones, in one hold.
    /// A risk decision's exit claims only the position it was decided on,
    /// checked in the same hold (`ExitScope::DecidedOn`).
    pub fn claim_legs_for_exit(
        &self,
        run_id: i64,
        leg_ids: &[i64],
        kind: &str,
        scope: ExitScope<'_>,
    ) -> (Vec<ExitClaim>, Vec<LegState>) {
        self.with_run(run_id, |run| {
            let mut claimed = Vec::new();
            let mut unfilled = Vec::new();
            for leg_id in leg_ids {
                let Some(leg) = run.leg_mut(*leg_id) else {
                    continue;
                };
                if let ExitScope::DecidedOn(decided) = scope {
                    if leg.position_ref.as_deref() != decided {
                        continue;
                    }
                }
                if leg.status != "open" || leg.exit_in_flight() {
                    continue;
                }
                if !leg.entry_filled() {
                    unfilled.push(leg.clone());
                    continue;
                }
                claimed.push(leg.claim_exit(kind));
            }
            (claimed, unfilled)
        })
        .unwrap_or_default()
    }

    /// These decided exits have had their turn: one that was not sent (no
    /// broker session, say) is no longer on its way.
    pub(crate) fn exits_had_their_turn(&self, run_id: i64, exits: &[(i64, Option<String>)]) {
        self.with_run(run_id, |run| {
            for (leg_id, position_ref) in exits {
                let leg = run.leg_mut(*leg_id);
                if let Some(side) = leg.and_then(|l| l.side_mut(position_ref.as_deref())) {
                    side.exit_decided = false;
                }
            }
        });
    }

    /// Block new entries for a durably requested stop.
    pub fn mark_stopping(&self, run_id: i64) -> bool {
        self.with_run(run_id, |run| {
            run.stopping = true;
        })
        .is_some()
    }

    /// Whether a stop was asked for. A run no longer here has ended.
    pub(crate) fn is_stopping(&self, run_id: i64) -> bool {
        self.with_run(run_id, |run| run.stopping).unwrap_or(true)
    }

    /// Claim one bounded signal-entry decision before any external I/O.
    pub fn claim_signal_entry(
        &self,
        run_id: i64,
        leg_id: i64,
        position: &str,
    ) -> Option<EntryDecision> {
        self.with_run(run_id, |run| {
            if run.stopping {
                return EntryDecision::Note("run_stopping");
            }
            let key = leg_id.to_string();
            if run.signal_entry_claims.contains_key(&key) {
                return EntryDecision::Note("flip_pending");
            }
            let requested = position.trim().to_ascii_uppercase();
            let leg = run.legs.get(&key);
            let live_position = leg
                .filter(|l| l.status == "open")
                .map(|l| l.position.clone());
            let superseded = leg.and_then(|l| l.superseded.clone());
            let already = if requested == "B" {
                "already_long"
            } else {
                "already_short"
            };
            if live_position.as_deref() == Some(requested.as_str()) {
                return EntryDecision::Note(already);
            }
            // After a restart no claim holds a leg whose entry works on or
            // has no answer (`recovery`): a repeated alert must not send that
            // entry a second time. Nor can the leg turn while more of its
            // entry may fill: the flip's exit is for what is held now.
            let waits =
                |l: &&LegState| l.awaits_entry() && (l.status != "open" || l.entry_fills_on());
            if let Some(l) = leg.filter(waits) {
                return EntryDecision::Note(if l.position == requested {
                    already
                } else {
                    "flip_pending"
                });
            }
            if live_position.is_some() && superseded.is_some() {
                return EntryDecision::Note("flip_pending");
            }
            if let Some(sup) = &superseded {
                if sup.position == requested {
                    return EntryDecision::Note(already);
                }
                return EntryDecision::Note("flip_pending");
            }
            if live_position.is_some() && leg.map(LegState::exit_in_flight).unwrap_or(false) {
                return EntryDecision::Note("flip_pending");
            }
            let claim = EntryClaim {
                claim_token: new_position_ref(),
                position_ref: new_position_ref(),
                position: requested,
                held_position: live_position,
                expected_position_ref: leg.and_then(|l| l.position_ref.clone()),
                unconfirmed_row: None,
            };
            run.signal_entry_claims.insert(key, claim.clone());
            EntryDecision::Claimed(claim)
        })
    }

    /// Release only the signal-entry decision carrying this token. A claim
    /// held by an unconfirmed entry is kept: only its settlement releases it.
    pub fn release_signal_entry_claim(&self, run_id: i64, leg_id: i64, claim_token: &str) -> bool {
        self.with_run(run_id, |run| {
            let key = leg_id.to_string();
            match run.signal_entry_claims.get(&key) {
                Some(c) if c.claim_token == claim_token && c.unconfirmed_row.is_none() => {
                    run.signal_entry_claims.remove(&key);
                    true
                }
                _ => false,
            }
        })
        .unwrap_or(false)
    }

    /// Keep a signal-entry claim for the unconfirmed entry on `row_id`.
    pub fn hold_signal_entry_claim(
        &self,
        run_id: i64,
        leg_id: i64,
        claim_token: &str,
        row_id: i64,
    ) -> bool {
        self.with_run(run_id, |run| {
            match run.signal_entry_claims.get_mut(&leg_id.to_string()) {
                Some(c) if c.claim_token == claim_token => {
                    c.unconfirmed_row = Some(row_id);
                    true
                }
                _ => false,
            }
        })
        .unwrap_or(false)
    }

    /// Settle an entry whose placement had no definite answer, once the
    /// broker's order book has: `placed` when the order was found (its
    /// fills then arrive through the fold), otherwise it was never placed.
    /// Releases a signal-entry claim the row held.
    pub fn settle_unconfirmed_entry(
        &self,
        run_id: i64,
        leg_id: i64,
        row_id: i64,
        placed: bool,
    ) -> bool {
        self.with_run(run_id, |run| {
            let key = leg_id.to_string();
            if run
                .signal_entry_claims
                .get(&key)
                .is_some_and(|c| c.unconfirmed_row == Some(row_id))
            {
                run.signal_entry_claims.remove(&key);
            }
            let Some(leg) = run.leg_mut(leg_id) else {
                return false;
            };
            // `open` too: recovery reads an unconfirmed row as working.
            if leg.entry_order_id != Some(row_id) || !leg.awaits_entry() {
                return false;
            }
            let s = if placed { "open" } else { "rejected" };
            leg.entry_status = s.into();
            leg.status = s.into();
            leg.settle_flip();
            true
        })
        .unwrap_or(false)
    }

    /// Install a claimed signal leg only over its exact expected owner.
    ///
    /// A flip squares the held side and opens the other at once, so until the
    /// closing order fills one leg id names two positions: the outgoing one is
    /// kept under `superseded` and settles from its own entry and size. The
    /// leg's realized P&L is carried forward across incarnations.
    pub fn add_leg(
        &self,
        run_id: i64,
        spec: &LegSpec,
        claim_token: &str,
        expected_position_ref: Option<&str>,
        entry_order_id: i64,
    ) -> Option<LegState> {
        self.with_run(run_id, |run| {
            if run.stopping {
                return None;
            }
            let key = spec.leg_id.to_string();
            let claim = run.signal_entry_claims.get(&key)?.clone();
            if claim.claim_token != claim_token
                || Some(claim.position_ref.as_str()) != spec.position_ref.as_deref()
                || claim.expected_position_ref.as_deref() != expected_position_ref
            {
                return None;
            }
            let previous = run.legs.get(&key).cloned();
            let current_ref = previous.as_ref().and_then(|p| p.position_ref.clone());
            if current_ref.as_deref() != expected_position_ref {
                return None;
            }
            if previous
                .as_ref()
                .map(|p| p.superseded.is_some())
                .unwrap_or(false)
            {
                return None;
            }
            let mut leg = new_leg_state(spec).ok()?;
            leg.entry_order_id = Some(entry_order_id);
            if let Some(prev) = previous {
                // An open position is replaced only by a flip that has
                // claimed its exit.
                let leaving = claim.held_position.is_some()
                    && prev.exit_kind.is_some()
                    && prev.exit_claim_token.is_some();
                if prev.status == "open" && !leaving {
                    return None;
                }
                leg = leg.replacing(prev);
            }
            run.legs.insert(key, leg.clone());
            Some(leg)
        })
        .flatten()
    }

    /// Apply one entry acknowledgement only to its installed incarnation and
    /// release its claim.
    pub fn finish_signal_entry(
        &self,
        run_id: i64,
        leg_id: i64,
        position_ref: &str,
        claim_token: &str,
        accepted: bool,
    ) -> bool {
        self.with_run(run_id, |run| {
            let key = leg_id.to_string();
            let claim_ok = run
                .signal_entry_claims
                .get(&key)
                .map(|c| c.claim_token == claim_token)
                .unwrap_or(false);
            let Some(leg) = run.legs.get_mut(&key) else {
                return false;
            };
            if leg.position_ref.as_deref() != Some(position_ref) || !claim_ok {
                return false;
            }
            if leg.entry_status == "pending" {
                let s = if accepted { "open" } else { "rejected" };
                leg.entry_status = s.into();
                leg.status = s.into();
                leg.settle_flip();
            }
            run.signal_entry_claims.remove(&key);
            true
        })
        .unwrap_or(false)
    }

    /// Make one exact batch placeholder non-managed when its intent could not
    /// be persisted (the broker was never called).
    pub fn reject_entry_intent(
        &self,
        run_id: i64,
        leg_id: i64,
        position_ref: Option<&str>,
    ) -> bool {
        self.with_run(run_id, |run| {
            let Some(leg) = run.leg_mut(leg_id) else {
                return false;
            };
            if leg.position_ref.as_deref() != position_ref || leg.entry_status == "complete" {
                return false;
            }
            leg.entry_order_id = None;
            leg.entry_status = "rejected".into();
            leg.status = "rejected".into();
            true
        })
        .unwrap_or(false)
    }
}

/// Which of a leg's positions an exit closes.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ExitScope<'a> {
    /// Whatever the leg holds when it is claimed: a stop, an operator's
    /// close.
    Held,
    /// Only the position risk decided on (its `position_ref`). Acting can
    /// come long after deciding (another leg's exit is placed first), and a
    /// leg re-entered meanwhile holds another position, which that decision
    /// must not close.
    DecidedOn(Option<&'a str>),
}

/// What identifies an exit claim: the token taken before dispatch, or the
/// durable order row it was bound to.
#[derive(Debug, Clone, PartialEq)]
pub enum ClaimId {
    Token(String),
    Row(i64),
}

impl ClaimId {
    fn matches(&self, token: Option<&str>, row: Option<i64>) -> bool {
        match self {
            ClaimId::Token(t) => token == Some(t.as_str()),
            ClaimId::Row(r) => row == Some(*r),
        }
    }
}
