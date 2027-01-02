//! A flip the broker does not carry out as asked: the exit of the old side,
//! the new entry, or both are refused, cut short or left without an answer.
//! Whatever the strategy still holds keeps its stop and counts in the run's
//! limits, and no share is ever sold twice.
//!
//! Every run here holds 10 RELIANCE long at 1000 (stop 980) when an alert
//! turns it short.

use super::*;
use openalgo_desktop_lib::clock::Clock;
use openalgo_desktop_lib::services::order_reconciler::{
    BookSnapshot, HeldOrder, ABSENT_READS, ABSENT_SPAN_SECS,
};
use openalgo_desktop_lib::strategy::checkpoint::write_once;
use openalgo_desktop_lib::strategy::dispatch::{DispatchResult, RunMode};
use openalgo_desktop_lib::strategy::recovery::recover_run;
use openalgo_desktop_lib::strategy::signals::SignalResult;
use openalgo_desktop_lib::strategy::store::OrderRow;
use std::sync::atomic::Ordering;
use std::sync::Arc;

mod close_leg;
mod late_fills;
mod refused_entry_change;
mod repeated_alert;
mod trail_to_entry;

/// How the broker answered the flip's two orders.
#[derive(Debug, Clone, Copy, PartialEq)]
enum After {
    BothRefused,
    /// The new entry first, then the old side's exit, cancelled.
    EntryThenExit,
    ExitRefusedEntryFilled,
    ExitRefusedEntryResting,
    ExitRefusedEntryPartFilled,
    /// 4 of the old side's 10 were closed before its exit was cancelled.
    ExitCutEntryRefused,
    ExitCutEntryFilled,
}

const STATES: [After; 7] = [
    After::BothRefused,
    After::EntryThenExit,
    After::ExitRefusedEntryFilled,
    After::ExitRefusedEntryResting,
    After::ExitRefusedEntryPartFilled,
    After::ExitCutEntryRefused,
    After::ExitCutEntryFilled,
];

impl After {
    /// What is held afterwards: the old long, the new short.
    fn held(self) -> (i64, i64) {
        match self {
            After::BothRefused | After::EntryThenExit | After::ExitRefusedEntryResting => (10, 0),
            After::ExitRefusedEntryFilled => (10, 10),
            After::ExitRefusedEntryPartFilled => (10, 4),
            After::ExitCutEntryRefused => (6, 0),
            After::ExitCutEntryFilled => (6, 10),
        }
    }

    /// The exits that close all of it, as `sent` reads them.
    fn exits(self, kind: &str) -> Vec<String> {
        let (long, short) = self.held();
        let mut out = vec![format!("SELL {long} {kind}")];
        if short > 0 {
            out.push(format!("BUY {short} {kind}"));
        }
        out.sort();
        out
    }
}

struct Flip {
    t: T,
    sid: i64,
    run: i64,
    /// The old side's position.
    long: Option<String>,
}

/// The leg with no level of its own: only the run's limits act.
fn bare_leg() -> Value {
    let mut leg = signal_leg(1, "RELIANCE", "both");
    leg["sl_pts"] = Value::Null;
    leg
}

impl Flip {
    /// 10 RELIANCE long at 1000.
    async fn start(legs: Value, settings: Value) -> Flip {
        Self::start_in(false, legs, settings).await
    }

    async fn start_in(live: bool, legs: Value, settings: Value) -> Flip {
        let t = t();
        let sid = t.make(signal_config(legs, settings));
        t.m.store.set_live_enabled(sid, USER, live).unwrap();
        let s = t.row(sid);
        let r =
            t.m.handle_signal(&s, "long_entry", Some(&json!(1)), None, None)
                .await;
        assert!(r.acted(), "{r:?}");
        let run = t.row(sid).current_run_id.unwrap();
        let entry = t.orders(run).remove(0);
        let long = entry.position_ref.clone();
        let f = Flip { t, sid, run, long };
        f.broker(&entry, "complete", 10, 1000.0).await;
        f.price(1000.0).await;
        f
    }

    /// The same beside leg 2, which holds 10 SBIN long at 500 (stop 480).
    async fn start_beside_sbin(first: Value, settings: Value) -> Flip {
        let legs = json!([first, signal_leg(2, "SBIN", "both")]);
        let f = Flip::start(legs, settings).await;
        let s = f.t.row(f.sid);
        f.t.m
            .handle_signal(&s, "long_entry", Some(&json!(2)), None, None)
            .await;
        f.broker(&f.last("entry"), "complete", 10, 500.0).await;
        f
    }

    async fn alert(&self, action: &str) -> SignalResult {
        let s = self.t.row(self.sid);
        self.t
            .m
            .handle_signal(&s, action, Some(&json!(1)), None, None)
            .await
    }

    async fn price(&self, ltp: f64) {
        self.t.m.process_tick("RELIANCE", "NSE", ltp).await;
    }

    /// The broker says this of one order.
    async fn broker(&self, order: &OrderRow, status: &str, filled: i64, price: f64) {
        let id = order.broker_order_id.as_deref().unwrap();
        self.t.frame(id, status, filled, price).await;
    }

    fn last(&self, kind: &str) -> OrderRow {
        let rows = self.t.orders(self.run);
        rows.into_iter().rev().find(|o| o.kind == kind).unwrap()
    }

    /// The alert turns the leg short, and the broker answers both orders;
    /// what trades, trades at `at`.
    async fn flip(&self, after: After, at: f64) {
        let r = self.alert("short_entry").await;
        assert!(r.ok && r.flipped, "{r:?}");
        self.answer(after, at).await;
    }

    /// The alert turns the leg short: its exit goes through, and the entry
    /// after it has no answer.
    async fn flip_with_a_lost_entry(&self) {
        self.t.gw.script.lock().push_back(DispatchResult {
            ok: true,
            broker_order_id: Some("SB-exit".into()),
            response: json!({"status": "success", "orderid": "SB-exit"}),
            ..Default::default()
        });
        self.t.gw.uncertain_next(None);
        assert!(!self.alert("short_entry").await.ok);
    }

    async fn answer(&self, after: After, at: f64) {
        let (exit, entry) = (self.last("exit_signal"), self.last("entry"));
        match after {
            After::BothRefused => {
                self.broker(&exit, "rejected", 0, 0.0).await;
                self.broker(&entry, "rejected", 0, 0.0).await;
            }
            After::EntryThenExit => {
                self.broker(&entry, "rejected", 0, 0.0).await;
                self.broker(&exit, "cancelled", 0, 0.0).await;
            }
            After::ExitRefusedEntryFilled => {
                self.broker(&exit, "rejected", 0, 0.0).await;
                self.broker(&entry, "complete", 10, at).await;
            }
            After::ExitRefusedEntryResting => {
                self.broker(&exit, "rejected", 0, 0.0).await;
                self.when_cancelled(&entry, 0, at);
            }
            After::ExitRefusedEntryPartFilled => {
                self.broker(&exit, "rejected", 0, 0.0).await;
                self.broker(&entry, "open", 4, at).await;
                self.when_cancelled(&entry, 4, at);
            }
            After::ExitCutEntryRefused => {
                self.broker(&exit, "cancelled", 4, at).await;
                self.broker(&entry, "rejected", 0, 0.0).await;
            }
            After::ExitCutEntryFilled => {
                self.broker(&entry, "complete", 10, at).await;
                self.broker(&exit, "open", 4, at).await;
                self.broker(&exit, "cancelled", 4, at).await;
            }
        }
    }

    /// What the broker's book says of a working entry once it is cancelled.
    fn when_cancelled(&self, entry: &OrderRow, filled: i64, at: f64) {
        let id = entry.broker_order_id.clone().unwrap();
        let row = json!({"orderid": id, "order_status": "cancelled",
                         "filled_quantity": filled, "average_price": at});
        self.t.gw.statuses.lock().insert(id, row);
    }

    /// OpenAlgo is closed and opened again.
    async fn restart(&self) {
        write_once(&self.t.m, Some(false));
        self.t.m.state.clear(self.run);
        let r = recover_run(&self.t.m, self.run).await;
        assert!(r.ok, "{r:?}");
    }

    /// The trader's Stop, the kill switch, or the square-off time.
    async fn stop_by(&self, way: &str) {
        let m = &self.t.m;
        match way {
            "stop" => {
                m.stop_run(self.run, USER, "manual").await;
            }
            "kill switch" => {
                m.kill_switch(&self.t.row(self.sid)).await.unwrap();
            }
            _ => m.run_scheduled_stop(self.sid).await,
        }
    }

    fn count(&self) -> usize {
        self.t.orders(self.run).len()
    }

    /// The orders after the first `n`, sorted.
    fn sent(&self, n: usize) -> Vec<String> {
        let rows = self.t.orders(self.run).split_off(n);
        let mut out: Vec<String> = rows
            .iter()
            .map(|o| format!("{} {} {}", o.action, o.qty, o.kind))
            .collect();
        out.sort();
        out
    }

    /// Exits of the old side sent after the first `n` orders.
    fn old_side_exits(&self, n: usize) -> Vec<String> {
        let rows = self.t.orders(self.run).split_off(n);
        rows.iter()
            .filter(|o| o.kind != "entry" && o.position_ref == self.long)
            .map(|o| format!("{} {} {}", o.action, o.qty, o.kind))
            .collect()
    }

    fn total(&self) -> f64 {
        self.t.m.state.snapshot(self.run).unwrap().pnl_total
    }

    fn stopped_by(&self) -> Option<String> {
        self.t.run(self.run).stop_requested_reason
    }

    /// Every exit still working is filled at `price`.
    async fn fill_exits(&self, price: f64) {
        for o in self.t.orders(self.run) {
            if o.kind != "entry" && o.status == "open" {
                self.broker(&o, "complete", o.qty, price).await;
            }
        }
    }

    /// The old side's exit without an answer was not placed: the sandbox
    /// book does not show it, read after read.
    async fn not_placed(&self) {
        let start = self.t.clock.now();
        for i in 0..=i64::from(ABSENT_READS) {
            let at = start + chrono::Duration::seconds(i * (ABSENT_SPAN_SECS + 1));
            let empty = BookSnapshot::new(vec![], at);
            let left = self.t.m.reconcile_book(RunMode::Sandbox, &empty).await;
            left.unwrap();
        }
    }

    /// The one Live order the broker's book does not show, held for the
    /// trader after enough reads.
    async fn held_live(&self) -> HeldOrder {
        let start = self.t.clock.now();
        for i in 0..=i64::from(ABSENT_READS) {
            let at = start + chrono::Duration::seconds(i * (ABSENT_SPAN_SECS + 1));
            let empty = BookSnapshot::new(vec![], at);
            let left = self.t.m.reconcile_book(RunMode::Live, &empty).await;
            assert_eq!(left.unwrap(), 1);
        }
        self.t.m.held_orders().remove(0)
    }

    fn messages(&self, kind: &str) -> Vec<String> {
        let events = self.t.events(self.sid);
        events
            .iter()
            .filter(|e| e["kind"] == kind)
            .map(|e| e["message"].as_str().unwrap().to_string())
            .collect()
    }

    /// No position has two exits at once, or one for more than it holds.
    fn check(&self, what: &str) {
        let rows = self.t.orders(self.run);
        for entry in rows.iter().filter(|o| o.kind == "entry") {
            let exits: Vec<&OrderRow> = rows
                .iter()
                .filter(|o| o.kind != "entry" && o.position_ref == entry.position_ref)
                .collect();
            let filled = |o: &OrderRow| o.filled_qty.unwrap_or(0);
            let held = filled(entry) - exits.iter().map(|o| filled(o)).sum::<i64>();
            assert!(held >= 0, "{what}: more was closed than was held");
            let ended = ["complete", "cancelled", "rejected"];
            let working: Vec<_> = exits
                .iter()
                .filter(|o| !ended.contains(&o.status.as_str()))
                .collect();
            assert!(working.len() <= 1, "{what}: two exits at once");
            for o in working {
                assert!(o.qty - filled(o) <= held, "{what}: an exit for too many");
            }
        }
    }
}

/// Both a run that stayed open and one read back after a restart.
fn every_state() -> Vec<(After, bool)> {
    let mut all = Vec::new();
    for after in STATES {
        all.push((after, false));
        all.push((after, true));
    }
    all
}

#[tokio::test]
async fn the_old_side_keeps_its_stop_in_every_state_of_a_flip() {
    let mut wrong = vec![];
    for (after, restarted) in every_state() {
        let f = Flip::start(json!([signal_leg(1, "RELIANCE", "both")]), json!({})).await;
        f.flip(after, 990.0).await;
        if restarted {
            f.restart().await;
        }
        let n = f.count();
        f.price(985.0).await;
        let early = f.sent(n);
        f.price(979.0).await;
        f.price(978.0).await;
        let sent = f.sent(n);
        let want = vec![format!("SELL {} exit_sl", after.held().0)];
        if !early.is_empty() || sent != want || f.old_side_exits(n) != want {
            wrong.push(format!(
                "{after:?}, restarted {restarted}: {early:?} {sent:?}"
            ));
            continue;
        }
        f.check(&format!("{after:?} {restarted}"));
        f.fill_exits(979.0).await;
        f.price(975.0).await;
        assert_eq!(f.sent(n), want, "{after:?}: closed once");
        // The new short, where there is one, is the leg and keeps its own.
        if after.held().1 == 10 {
            f.price(1010.0).await;
            assert_eq!(f.sent(n).len(), 2, "{after:?}: {:?}", f.sent(n));
            f.check(&format!("{after:?} {restarted}"));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// The run's own limits count the old side for as long as it is held: 10
/// long lose or make 100 on 10 points, whatever part of it was closed there.
async fn the_limit_counts_the_old_side(setting: &str, at: f64, reason: &str, kind: &str) {
    let mut wrong = vec![];
    for (after, restarted) in every_state() {
        let f = Flip::start(json!([bare_leg()]), json!({setting: 90})).await;
        f.flip(after, at).await;
        if restarted {
            f.restart().await;
        }
        let n = f.count();
        f.price(at).await;
        f.price(at).await;
        let (by, sent) = (f.stopped_by(), f.sent(n));
        if by.as_deref() != Some(reason) || sent != after.exits(kind) {
            wrong.push(format!(
                "{setting} {after:?}, restarted {restarted}: {by:?} {sent:?}"
            ));
            continue;
        }
        f.check(&format!("{setting} {after:?}"));
        f.fill_exits(at).await;
        let run = f.t.run(f.run);
        assert!(run.stopped_at.is_some(), "{setting} {after:?}: not ended");
        assert_eq!(run.pnl_realized, (at - 1000.0) * 10.0, "{after:?}");
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

#[tokio::test]
async fn the_runs_stop_counts_the_old_side_in_every_state_of_a_flip() {
    the_limit_counts_the_old_side("overall_sl_mtm", 990.0, "overall_sl", "exit_overall_sl").await;
}

#[tokio::test]
async fn the_runs_target_counts_the_old_side_in_every_state_of_a_flip() {
    let (setting, reason) = ("overall_target_mtm", "overall_target");
    the_limit_counts_the_old_side(setting, 1010.0, reason, "exit_overall_target").await;
}

#[tokio::test]
async fn the_daily_loss_limit_counts_the_old_side_in_every_state_of_a_flip() {
    let (setting, reason) = ("daily_loss_limit_inr", "daily_loss_limit");
    the_limit_counts_the_old_side(setting, 990.0, reason, "exit_daily_loss_limit").await;
}

/// The trailing stop the old side had reached is the one it keeps, also
/// over a restart: 1030 after 1040, not the 980 it began with.
#[tokio::test]
async fn the_old_side_keeps_its_trailing_stop_in_every_state_of_a_flip() {
    let mut wrong = vec![];
    for (after, restarted) in every_state() {
        let mut leg = signal_leg(1, "RELIANCE", "both");
        leg["trail"] = json!({"x": 10, "y": 0});
        let f = Flip::start(json!([leg]), json!({})).await;
        f.price(1040.0).await;
        f.flip(after, 1040.0).await;
        if restarted {
            f.restart().await;
        }
        let n = f.count();
        f.price(1035.0).await;
        let early = f.sent(n);
        f.price(1029.0).await;
        let sent = f.sent(n);
        let want = vec![format!("SELL {} exit_sl", after.held().0)];
        if !early.is_empty() || sent != want {
            wrong.push(format!(
                "{after:?}, restarted {restarted}: {early:?} {sent:?}"
            ));
        }
        f.check(&format!("{after:?} {restarted}"));
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

#[tokio::test]
async fn the_old_sides_stop_trails_on_after_the_flip() {
    for after in [After::BothRefused, After::ExitRefusedEntryResting] {
        let mut leg = signal_leg(1, "RELIANCE", "both");
        leg["trail"] = json!({"x": 10, "y": 0});
        let f = Flip::start(json!([leg]), json!({})).await;
        f.price(1040.0).await;
        f.flip(after, 1040.0).await;
        let n = f.count();
        f.price(1060.0).await;
        f.price(1051.0).await;
        assert!(f.sent(n).is_empty(), "{after:?}");
        f.price(1049.0).await;
        assert_eq!(f.sent(n), vec!["SELL 10 exit_sl"], "{after:?}");
    }
}

/// Stop, the kill switch and the square-off close what is held on both
/// sides, once each, and the run ends with the whole result.
async fn both_sides_are_closed_once_by(way: &str) {
    for (after, restarted) in every_state() {
        let what = format!("{way} {after:?}, restarted {restarted}");
        let f = Flip::start(json!([signal_leg(1, "RELIANCE", "both")]), json!({})).await;
        f.flip(after, 990.0).await;
        if restarted {
            f.restart().await;
        }
        let n = f.count();
        for _ in 0..2 {
            f.stop_by(way).await;
            // Through both stops while the exits are at the broker.
            f.price(900.0).await;
            f.price(1100.0).await;
            assert_eq!(f.sent(n), after.exits("exit_close_all"), "{what}");
            f.check(&what);
        }
        f.fill_exits(990.0).await;
        let run = f.t.run(f.run);
        assert!(run.stopped_at.is_some(), "{what}: not ended");
        assert_eq!(run.pnl_realized, -100.0, "{what}");
    }
}

#[tokio::test]
async fn stop_closes_both_sides_once_in_every_state() {
    both_sides_are_closed_once_by("stop").await;
}

#[tokio::test]
async fn the_kill_switch_closes_both_sides_once_in_every_state() {
    both_sides_are_closed_once_by("kill switch").await;
}

#[tokio::test]
async fn the_square_off_closes_both_sides_once_in_every_state() {
    both_sides_are_closed_once_by("square-off").await;
}

/// The old side with an exit under way is not exited again, however far the
/// price goes, and what that exit leaves is protected from the moment it
/// ends.
#[tokio::test]
async fn a_side_with_an_exit_under_way_is_not_exited_again() {
    let mut wrong = vec![];
    for entry_fills in [false, true] {
        for restarted in [false, true] {
            let f = Flip::start(json!([signal_leg(1, "RELIANCE", "both")]), json!({})).await;
            assert!(f.alert("short_entry").await.flipped);
            let (exit, entry) = (f.last("exit_signal"), f.last("entry"));
            if entry_fills {
                f.broker(&entry, "complete", 10, 990.0).await;
            } else {
                f.broker(&entry, "rejected", 0, 0.0).await;
            }
            if restarted {
                f.restart().await;
            }
            let n = f.count();
            f.price(979.0).await;
            f.broker(&exit, "open", 4, 979.0).await;
            f.price(978.0).await;
            assert!(f.sent(n).is_empty(), "an exit was under way");
            f.broker(&exit, "cancelled", 4, 979.0).await;
            f.price(977.0).await;
            let sent = f.sent(n);
            if sent != vec!["SELL 6 exit_sl"] {
                wrong.push(format!(
                    "entry filled {entry_fills}, restarted {restarted}: {sent:?}"
                ));
            }
            f.check("an exit under way");
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// The profit lock of the run follows the old side up and closes it on the
/// way down: 200 made at 1020 holds 140 of it, which 1013 no longer has.
#[tokio::test]
async fn the_trailing_profit_lock_counts_the_old_side_in_every_state_of_a_flip() {
    let lock = json!({"lock_profit": {"mode": "lock_and_trail", "if_profit_reaches": 100,
                                      "lock_profit": 50, "trail_step": 60}});
    let mut wrong = vec![];
    for (after, restarted) in every_state() {
        // A new short beside the long takes back what the long loses.
        if after.held().1 > 0 {
            continue;
        }
        let f = Flip::start(json!([bare_leg()]), lock.clone()).await;
        f.flip(after, 1000.0).await;
        if restarted {
            f.restart().await;
        }
        let (long, n) = (after.held().0, f.count());
        // The same profit whatever was closed at 1000.
        let made = |points: f64| 1000.0 + points * 10.0 / long as f64;
        f.price(made(20.0)).await;
        f.price(made(16.0)).await;
        let early = (f.stopped_by(), f.sent(n));
        f.price(made(13.0)).await;
        let (by, sent) = (f.stopped_by(), f.sent(n));
        let want = after.exits("exit_lock_profit");
        if early != (None, vec![]) || by.as_deref() != Some("lock_profit") || sent != want {
            wrong.push(format!(
                "{after:?}, restarted {restarted}: {early:?} {by:?} {sent:?}"
            ));
        }
        f.check(&format!("{after:?} {restarted}"));
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// Stop, the kill switch and the square-off send nothing for an exit that
/// may be at the broker, and close the position once it is settled.
#[tokio::test]
async fn stop_kill_switch_and_square_off_wait_for_an_exit_without_an_answer() {
    for way in ["stop", "kill switch", "square-off"] {
        for old_side in [false, true] {
            let what = format!("{way}, old side's own stop {old_side}");
            let f = Flip::start(json!([signal_leg(1, "RELIANCE", "both")]), json!({})).await;
            if old_side {
                f.flip(After::ExitRefusedEntryResting, 990.0).await;
                f.t.gw.uncertain_next(None);
                f.price(979.0).await;
            } else {
                f.t.gw.uncertain_next(None);
                assert!(!f.alert("short_entry").await.ok);
            }
            let n = f.count();
            f.stop_by(way).await;
            f.stop_by(way).await;
            assert!(f.sent(n).is_empty(), "{what}: {:?}", f.sent(n));
            assert!(f.t.run(f.run).stopped_at.is_none(), "{what}: ended early");
            f.not_placed().await;
            assert_eq!(f.sent(n), vec!["SELL 10 exit_close_all"], "{what}");
            f.check(&what);
            f.fill_exits(979.0).await;
            assert!(f.t.run(f.run).stopped_at.is_some(), "{what}: not ended");
            assert_eq!(f.t.run(f.run).pnl_realized, -210.0, "{what}");
        }
    }
}

/// The answer to the new entry is lost and the old side's exit refused: the
/// old side has its stop, and is the leg again once the entry turns out not
/// to have been placed.
#[tokio::test]
async fn the_old_side_keeps_its_stop_while_the_new_entry_has_no_answer() {
    for settled in [false, true] {
        for restarted in [false, true] {
            let what = format!("settled {settled}, restarted {restarted}");
            let f = Flip::start(json!([signal_leg(1, "RELIANCE", "both")]), json!({})).await;
            f.flip_with_a_lost_entry().await;
            assert_eq!(f.count(), 3, "{what}");
            f.broker(&f.last("exit_signal"), "rejected", 0, 0.0).await;
            if restarted {
                f.restart().await;
            }
            if settled {
                f.not_placed().await;
                let leg = f.t.leg(f.run, 1);
                assert_eq!((leg.position.as_str(), leg.qty), ("B", 10), "{what}");
            }
            let n = f.count();
            f.price(979.0).await;
            f.price(978.0).await;
            assert_eq!(f.sent(n), vec!["SELL 10 exit_sl"], "{what}");
            f.check(&what);
        }
    }
}

/// A flip saved by 1.0.15, which kept less of the old side: after the update
/// it has the stop its leg is configured with.
#[tokio::test]
async fn an_old_side_saved_before_the_update_has_its_configured_stop() {
    let f = Flip::start(json!([signal_leg(1, "RELIANCE", "both")]), json!({})).await;
    f.flip(After::ExitRefusedEntryFilled, 990.0).await;
    write_once(&f.t.m, Some(false));
    let mut saved = f.t.m.store.latest_checkpoint(f.run).unwrap().unwrap();
    let old = saved["leg_state"]["1"]["superseded"].as_object_mut();
    let kept = [
        "exit_order_id",
        "exit_claim_token",
        "exit_kind",
        "entry_order_id",
        "position_ref",
        "position",
        "entry_avg",
        "qty",
    ];
    old.unwrap().retain(|key, _| kept.contains(&key.as_str()));
    f.t.m.store.write_checkpoint(f.run, &saved).unwrap();
    f.t.m.state.clear(f.run);
    let r = recover_run(&f.t.m, f.run).await;
    assert!(r.ok, "{r:?}");
    let n = f.count();
    f.price(985.0).await;
    assert!(f.sent(n).is_empty());
    f.price(979.0).await;
    assert_eq!(f.sent(n), vec!["SELL 10 exit_sl"]);
}

/// The profit of the old side is there until its exit fills, so a flip on
/// its way does not read as a run that fell from 100 to 0.
#[tokio::test]
async fn a_flip_on_its_way_does_not_set_off_the_profit_lock() {
    let lock = json!({"lock_profit": {"mode": "lock", "if_profit_reaches": 90,
                                      "lock_profit": 50}});
    let f = Flip::start(json!([bare_leg()]), lock).await;
    f.price(1010.0).await;
    assert!(f.alert("short_entry").await.flipped);
    f.price(1010.0).await;
    assert_eq!((f.stopped_by(), f.total()), (None, 100.0));
    let (exit, entry) = (f.last("exit_signal"), f.last("entry"));
    f.broker(&exit, "complete", 10, 1010.0).await;
    f.broker(&entry, "complete", 10, 1010.0).await;
    f.price(1010.0).await;
    assert_eq!((f.stopped_by(), f.total()), (None, 100.0));
    assert_eq!(f.count(), 3);
}

/// The answer to the flip's own exit is lost: the new entry is not sent, and
/// nothing else is until the order is settled. Then the stop works again.
#[tokio::test]
async fn a_flip_whose_exit_has_no_answer_sends_nothing_until_it_is_settled() {
    for restarted in [false, true] {
        let f = Flip::start(json!([signal_leg(1, "RELIANCE", "both")]), json!({})).await;
        f.t.gw.uncertain_next(None);
        assert!(!f.alert("short_entry").await.ok);
        let n = f.count();
        assert_eq!(n, 2, "the new entry was not sent");
        if restarted {
            f.restart().await;
        }
        f.price(979.0).await;
        assert!(!f.t.m.close_leg(f.run, 1, USER).await.ok);
        assert!(f.sent(n).is_empty(), "it may be at the broker");
        assert_eq!(f.total(), -210.0, "its loss counts all the same");
        let said = f.messages("order_unconfirmed").remove(0);
        assert!(
            said.contains("no stop-loss, target or square-off is sent for this position"),
            "{said}"
        );
        f.not_placed().await;
        f.price(978.0).await;
        assert_eq!(f.sent(n), vec!["SELL 10 exit_sl"]);
        f.check("the exit was not placed");
    }
}

/// The old side's own stop is sent and its answer lost, with the new side
/// open: not sent again, counted, and watched again once it is settled.
#[tokio::test]
async fn a_lost_answer_to_the_old_sides_stop_is_not_sent_twice() {
    for after in [
        After::BothRefused,
        After::ExitRefusedEntryFilled,
        After::ExitRefusedEntryResting,
    ] {
        for restarted in [false, true] {
            let what = format!("{after:?}, restarted {restarted}");
            let f = Flip::start(json!([signal_leg(1, "RELIANCE", "both")]), json!({})).await;
            f.flip(after, 990.0).await;
            let n = f.count();
            f.t.gw.uncertain_next(None);
            f.price(979.0).await;
            assert_eq!(f.sent(n), vec!["SELL 10 exit_sl"], "{what}");
            if restarted {
                f.restart().await;
            }
            f.price(978.0).await;
            assert_eq!(f.sent(n).len(), 1, "{what}: it may be at the broker");
            let short = (990.0 - 978.0) * after.held().1 as f64;
            assert_eq!(f.total(), -220.0 + short, "{what}");
            f.not_placed().await;
            f.price(977.0).await;
            assert_eq!(f.sent(n).len(), 2, "{what}: {:?}", f.sent(n));
            f.check(&what);
        }
    }
}

/// Live, the trader settles it, and what is said names what does not happen
/// meanwhile and where to go.
#[tokio::test]
async fn a_live_exit_without_an_answer_says_that_no_stop_goes_out() {
    let legs = json!([signal_leg(1, "RELIANCE", "both")]);
    let f = Flip::start_in(true, legs, json!({})).await;
    f.flip(After::ExitRefusedEntryFilled, 990.0).await;
    f.t.gw.uncertain_next(None);
    f.price(979.0).await;
    let held = f.held_live().await;
    for part in [
        "Until that is settled, no stop-loss, target or square-off is sent for this position.",
        "Health page",
    ] {
        assert!(held.message.contains(part), "{}", held.message);
    }
    assert_eq!(f.t.m.confirm_not_placed(&held.id).await, Ok(true));
    let n = f.count();
    f.price(978.0).await;
    assert_eq!(f.sent(n), vec!["SELL 10 exit_sl"]);
}

/// The same for the new entry: if it filled, nothing here watches it.
#[tokio::test]
async fn a_live_entry_without_an_answer_says_that_nothing_watches_it() {
    let legs = json!([signal_leg(1, "RELIANCE", "both")]);
    let f = Flip::start_in(true, legs, json!({})).await;
    f.flip_with_a_lost_entry().await;
    let held = f.held_live().await;
    assert_eq!(held.action, "SELL");
    for said in [f.messages("order_unconfirmed").remove(0), held.message] {
        let part =
            "If it was filled, no stop-loss, target or square-off is sent for it until that is settled.";
        assert!(said.contains(part), "{said}");
        assert!(!said.contains("managed as it is"), "{said}");
    }
}

/// A second alert while the first flip is unsettled opens nothing.
#[tokio::test]
async fn a_second_flip_waits_while_the_first_is_unsettled() {
    for (after, again, back) in [
        (
            After::ExitRefusedEntryResting,
            "already_short",
            "flip_pending",
        ),
        (
            After::ExitRefusedEntryPartFilled,
            "already_short",
            "flip_pending",
        ),
        (
            After::ExitRefusedEntryFilled,
            "already_short",
            "flip_pending",
        ),
    ] {
        let f = Flip::start(json!([signal_leg(1, "RELIANCE", "both")]), json!({})).await;
        f.flip(after, 990.0).await;
        let n = f.count();
        let note = f.alert("short_entry").await.note;
        assert_eq!(note.as_deref(), Some(again), "{after:?}");
        let note = f.alert("long_entry").await.note;
        assert_eq!(note.as_deref(), Some(back), "{after:?}");
        assert!(f.sent(n).is_empty(), "{after:?}");
        f.price(979.0).await;
        assert_eq!(f.sent(n), vec!["SELL 10 exit_sl"], "{after:?}");
    }
}

/// A flip that was refused as a whole leaves the leg as it was: the same
/// alert turns it again, and a second refusal leaves it protected again.
#[tokio::test]
async fn a_refused_flip_can_be_asked_for_again() {
    let f = Flip::start(json!([signal_leg(1, "RELIANCE", "both")]), json!({})).await;
    f.flip(After::BothRefused, 990.0).await;
    let leg = f.t.leg(f.run, 1);
    assert_eq!(
        (leg.position.as_str(), leg.status.as_str(), leg.qty),
        ("B", "open", 10)
    );
    assert_eq!(
        (leg.position_ref.clone(), leg.superseded),
        (f.long.clone(), None)
    );
    let note = f.alert("long_entry").await.note;
    assert_eq!(note.as_deref(), Some("already_long"));

    f.flip(After::EntryThenExit, 990.0).await;
    let n = f.count();
    assert_eq!(n, 5);
    f.flip(After::ExitRefusedEntryFilled, 990.0).await;
    f.price(979.0).await;
    assert_eq!(
        f.old_side_exits(n),
        vec!["SELL 10 exit_signal", "SELL 10 exit_sl"]
    );
    f.fill_exits(979.0).await;
    let leg = f.t.leg(f.run, 1);
    assert_eq!((leg.position.as_str(), leg.qty), ("S", 10));
    assert_eq!(leg.realized_pnl, -210.0);
    f.check("three flips");
}

/// The new side is closed by its own alert while the old one is still held:
/// the old side is the leg again.
#[tokio::test]
async fn the_old_side_is_the_leg_again_once_the_new_one_is_closed() {
    let f = Flip::start(json!([signal_leg(1, "RELIANCE", "both")]), json!({})).await;
    f.flip(After::ExitRefusedEntryFilled, 990.0).await;
    let n = f.count();
    assert!(f.alert("short_exit").await.acted());
    f.fill_exits(985.0).await;
    let leg = f.t.leg(f.run, 1);
    assert_eq!(
        (leg.position.as_str(), leg.status.as_str(), leg.qty),
        ("B", "open", 10)
    );
    assert_eq!(leg.realized_pnl, 50.0, "the new side's result stays");
    f.price(979.0).await;
    assert_eq!(f.sent(n), vec!["BUY 10 exit_signal", "SELL 10 exit_sl"]);
    assert_eq!(f.total(), 50.0 - 210.0);
}

/// The broker refuses the new entry and fills it after all: both sides are
/// held and each keeps its stop.
#[tokio::test]
async fn an_entry_that_fills_after_it_was_refused_is_protected_beside_the_old_side() {
    for restarted in [false, true] {
        let f = Flip::start(json!([signal_leg(1, "RELIANCE", "both")]), json!({})).await;
        f.flip(After::BothRefused, 990.0).await;
        f.price(990.0).await;
        if restarted {
            f.restart().await;
        }
        f.broker(&f.last("entry"), "complete", 10, 990.0).await;
        f.price(990.0).await;
        assert_eq!(f.total(), -100.0);
        let n = f.count();
        f.price(979.0).await;
        assert_eq!(f.old_side_exits(n), vec!["SELL 10 exit_sl"]);
        assert_eq!(f.sent(n).len(), 1);
        f.fill_exits(979.0).await;
        f.price(1010.0).await;
        assert_eq!(f.sent(n), vec!["BUY 10 exit_sl", "SELL 10 exit_sl"]);
        f.fill_exits(1010.0).await;
        assert_eq!(f.total(), -210.0 - 200.0);
        f.check("a late entry");
    }
}

/// The same with the leg turned again meanwhile: a leg cannot follow three
/// positions, so the trader is told of the one nothing watches.
#[tokio::test]
async fn a_late_entry_the_leg_cannot_hold_is_told_to_the_trader() {
    let f = Flip::start(json!([signal_leg(1, "RELIANCE", "both")]), json!({})).await;
    f.flip(After::BothRefused, 990.0).await;
    let late = f.last("entry");
    f.flip(After::ExitRefusedEntryFilled, 990.0).await;
    let n = f.count();
    f.broker(&late, "complete", 10, 989.0).await;
    let id = late.broker_order_id.unwrap();
    let said = f.messages("leg_entry_filled");
    assert_eq!(said.len(), 1, "{said:?}");
    for part in [
        id.as_str(),
        "SELL 10 RELIANCE",
        "OpenAlgo does not watch it",
        "Close it at your broker",
    ] {
        assert!(said[0].contains(part), "{part}: {}", said[0]);
    }
    // The two it can follow are as they were.
    f.price(979.0).await;
    assert_eq!(f.sent(n), vec!["SELL 10 exit_sl"]);
}

/// Three positions of one leg cannot be read back after a restart. Nothing
/// watches the run then, and that is what the trader reads.
#[tokio::test]
async fn a_run_that_cannot_be_read_back_says_that_nothing_watches_it() {
    let f = Flip::start(json!([signal_leg(1, "RELIANCE", "both")]), json!({})).await;
    f.flip(After::BothRefused, 990.0).await;
    let late = f.last("entry");
    f.flip(After::ExitRefusedEntryFilled, 990.0).await;
    f.broker(&late, "complete", 10, 989.0).await;
    f.t.m.state.clear(f.run);
    assert!(!recover_run(&f.t.m, f.run).await.ok);
    let said = f.messages("recovery_failed").remove(0);
    for part in [
        "OpenAlgo does not watch it",
        "no stop-loss, target or square-off is sent for its positions",
        "at your broker and close them there",
    ] {
        assert!(said.contains(part), "{part}: {said}");
    }
}

/// The old side's exit is at the broker, not answered yet, while the broker
/// refuses the new entry, or fills the one it had refused. The exit is then
/// refused: the old side is watched again, not left with a claim no order
/// has.
#[tokio::test]
async fn an_exit_refused_after_the_sides_changed_frees_the_old_side() {
    for (after, says, filled) in [
        (After::ExitRefusedEntryResting, "rejected", 0),
        (After::BothRefused, "complete", 10),
    ] {
        let f = Flip::start(json!([signal_leg(1, "RELIANCE", "both")]), json!({})).await;
        f.flip(after, 990.0).await;
        let entry = f.last("entry");
        let n = f.count();
        let gate = Arc::new(Gate::default());
        *f.t.gw.place_gate.lock() = Some(gate.clone());
        f.t.gw.reject_next("No margin");
        let m = f.t.m.clone();
        let acting = tokio::spawn(async move { m.process_tick("RELIANCE", "NSE", 979.0).await });
        gate.entered().await;
        *f.t.gw.place_gate.lock() = None;
        f.broker(&entry, says, filled, 990.0).await;
        gate.release();
        acting.await.unwrap();
        assert_eq!(f.old_side_exits(n).len(), 1, "{after:?}");
        f.price(978.0).await;
        assert_eq!(
            f.old_side_exits(n),
            vec!["SELL 10 exit_sl", "SELL 10 exit_sl"],
            "{after:?}: tried again"
        );
        f.check(&format!("{after:?}"));
    }
}

/// Its stop, Close leg and Stop at the same moment send one exit.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_old_side_is_sold_once_whoever_asks() {
    for after in [After::BothRefused, After::ExitRefusedEntryFilled] {
        for _ in 0..10 {
            let f = Flip::start(json!([signal_leg(1, "RELIANCE", "both")]), json!({})).await;
            f.flip(after, 990.0).await;
            let n = f.count();
            f.t.gw.delay_ms.store(20, Ordering::SeqCst);
            let barrier = Arc::new(tokio::sync::Barrier::new(3));
            let (m1, m2, m3) = (f.t.m.clone(), f.t.m.clone(), f.t.m.clone());
            let (b1, b2, b3) = (barrier.clone(), barrier.clone(), barrier);
            let run = f.run;
            let a = tokio::spawn(async move {
                b1.wait().await;
                m1.process_tick("RELIANCE", "NSE", 979.0).await;
            });
            let b = tokio::spawn(async move {
                b2.wait().await;
                m2.close_leg(run, 1, USER).await;
            });
            let c = tokio::spawn(async move {
                b3.wait().await;
                m3.stop_run(run, USER, "manual").await;
            });
            let _ = tokio::join!(a, b, c);
            assert_eq!(f.old_side_exits(n).len(), 1, "{after:?}");
            f.check(&format!("{after:?}"));
        }
    }
}

/// A stop on another leg moves the old side's stop to its entry like that of
/// any open position: from then on the overall stop is off.
#[tokio::test]
async fn another_legs_stop_moves_the_old_sides_stop_to_its_entry() {
    let first = signal_leg(1, "RELIANCE", "both");
    let f = Flip::start_beside_sbin(first, json!({"trail_sl_to_entry": true})).await;
    f.price(1015.0).await;
    f.flip(After::ExitRefusedEntryFilled, 1015.0).await;
    f.price(1014.0).await;
    f.t.m.process_tick("SBIN", "NSE", 479.0).await;
    let n = f.count();
    f.price(1001.0).await;
    assert!(f.sent(n).is_empty());
    f.price(999.0).await;
    assert_eq!(f.sent(n), vec!["SELL 10 exit_sl"]);
    assert_eq!(f.old_side_exits(n).len(), 1);
}

/// The same stop while an ordinary flip is on its way: the old side is
/// leaving, so nothing is moved for it, and the overall stop still limits
/// what the run holds afterwards. 150 made and 210 lost leave the new short
/// 240 of the 300.
#[tokio::test]
async fn another_legs_stop_during_a_flip_leaves_the_overall_stop_on() {
    for restarted in [false, true] {
        let settings = json!({"trail_sl_to_entry": true, "overall_sl_mtm": 300});
        let f = Flip::start_beside_sbin(bare_leg(), settings).await;
        f.price(1015.0).await;
        assert!(f.alert("short_entry").await.flipped);
        let (exit, entry) = (f.last("exit_signal"), f.last("entry"));
        f.t.m.process_tick("SBIN", "NSE", 479.0).await;
        assert_eq!(f.last("exit_sl").symbol, "SBIN");
        let said = f.messages("trail_to_entry_activated");
        assert!(said.is_empty(), "{said:?}");
        f.broker(&exit, "complete", 10, 1015.0).await;
        f.broker(&entry, "complete", 10, 1015.0).await;
        f.fill_exits(479.0).await;
        if restarted {
            f.restart().await;
        }
        let n = f.count();
        f.price(1038.0).await;
        assert_eq!((f.stopped_by(), f.total()), (None, -290.0));
        f.price(1040.0).await;
        assert_eq!(f.stopped_by().as_deref(), Some("overall_sl"));
        assert_eq!(f.sent(n), vec!["BUY 10 exit_overall_sl"]);
        f.check("another leg's stop during a flip");
    }
}

/// What the trader reads: what is still open and what watches it. A leg
/// without a stop is not told that it has one.
#[tokio::test]
async fn a_refused_exit_of_the_old_side_says_what_protects_it() {
    let with = json!([signal_leg(1, "RELIANCE", "both")]);
    let without = json!([bare_leg()]);
    for (legs, says) in [
        (with, "its stop-loss at 980"),
        (without, "It has no stop-loss of its own"),
    ] {
        for after in [
            After::BothRefused,
            After::EntryThenExit,
            After::ExitRefusedEntryFilled,
            After::ExitCutEntryRefused,
        ] {
            let f = Flip::start(legs.clone(), json!({})).await;
            f.flip(after, 990.0).await;
            let said = f.messages("flip_outgoing_exit_rejected");
            assert_eq!(said.len(), 1, "{after:?}: {said:?}");
            let still = format!("{} RELIANCE long", after.held().0);
            for part in [still.as_str(), says] {
                assert!(said[0].contains(part), "{after:?}, {part}: {}", said[0]);
            }
        }
    }
}
