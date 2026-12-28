//! An entry that fills on after part of it was counted, and that part was
//! closed: a restart leaves such an entry working beside a leg that can be
//! closed, and a broker can fill an entry it had cancelled. The leg takes up
//! what is new, never what it closed before.

use super::*;
use openalgo_desktop_lib::strategy::state::LegState;

/// Both ways to hold the leg: 10 asked for at 1000, the stop 20 away.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) enum Side {
    Long,
    Short,
}

use Side::{Long, Short};

impl Side {
    /// The price `points` in favour of the position (against it if below
    /// zero).
    fn at(self, points: f64) -> f64 {
        match self {
            Long => 1000.0 + points,
            Short => 1000.0 - points,
        }
    }

    fn word(self) -> &'static str {
        match self {
            Long => "long",
            Short => "short",
        }
    }

    fn other(self) -> Side {
        match self {
            Long => Short,
            Short => Long,
        }
    }

    /// The exit of `qty`, as `sent` reads it.
    fn exit(self, qty: i64, kind: &str) -> String {
        let action = if self == Long { "SELL" } else { "BUY" };
        format!("{action} {qty} {kind}")
    }
}

impl Flip {
    /// The run's first alert is out and the broker has filled 4 of its 10 at
    /// 1000. The rest works on.
    pub(super) async fn part_filled(side: Side) -> Flip {
        Self::part_filled_with(side, json!([signal_leg(1, "RELIANCE", "both")])).await
    }

    async fn part_filled_with(side: Side, legs: Value) -> Flip {
        Self::first_fill(side, legs, 4).await
    }

    /// The run's first entry has filled `filled` of its 10 at 1000, and the
    /// broker says that it works on.
    async fn first_fill(side: Side, legs: Value, filled: i64) -> Flip {
        let t = t();
        let sid = t.make(signal_config(legs, json!({})));
        let s = t.row(sid);
        let alert = format!("{}_entry", side.word());
        let r =
            t.m.handle_signal(&s, &alert, Some(&json!(1)), None, None)
                .await;
        assert!(r.acted(), "{r:?}");
        let run = t.row(sid).current_run_id.unwrap();
        let entry = t.orders(run).remove(0);
        let long = entry.position_ref.clone();
        let f = Flip { t, sid, run, long };
        f.broker(&entry, "open", filled, 1000.0).await;
        f.price(1000.0).await;
        f
    }

    /// The same after a restart, with the 4 closed by the leg's stop at 21
    /// points.
    async fn part_closed(side: Side) -> Flip {
        let f = Self::part_filled(side).await;
        f.restart().await;
        f.close_by("its stop", side, 4).await;
        f
    }

    /// Closes the leg `way`, and the broker fills that at 21 points against.
    async fn close_by(&self, way: &str, side: Side, qty: i64) {
        let n = self.count();
        let kind = match way {
            "its stop" => {
                self.price(side.at(-21.0)).await;
                "exit_sl"
            }
            "Close leg" => {
                assert!(self.t.m.close_leg(self.run, 1, USER).await.ok);
                "exit_leg_manual"
            }
            _ => {
                let r = self.alert(&format!("{}_exit", side.word())).await;
                assert!(r.acted(), "{r:?}");
                "exit_signal"
            }
        };
        assert_eq!(self.sent(n), vec![side.exit(qty, kind)], "{way}");
        self.fill_exits(side.at(-21.0)).await;
    }

    fn leg(&self) -> LegState {
        self.t.leg(self.run, 1)
    }

    /// Status, quantity, entry price and realized result of the leg.
    fn holds(&self) -> (String, i64, f64, f64) {
        let l = self.leg();
        (l.status, l.qty, l.entry_avg, l.realized_pnl)
    }
}

fn held(status: &str, qty: i64, entry: f64, realized: f64) -> (String, i64, f64, f64) {
    (status.to_string(), qty, entry, realized)
}

/// The broker ends the entry with the 4 that were closed: nothing is held,
/// so nothing goes out, whoever asks.
#[tokio::test]
async fn an_entry_cancelled_after_its_part_was_closed_is_not_closed_again() {
    let mut wrong = vec![];
    for side in [Long, Short] {
        for way in ["its stop", "Close leg", "an exit alert"] {
            let what = format!("{side:?}, closed by {way}");
            let f = Flip::part_filled(side).await;
            f.restart().await;
            f.close_by(way, side, 4).await;
            let n = f.count();
            f.broker(&f.last("entry"), "cancelled", 4, 1000.0).await;
            f.price(side.at(-25.0)).await;
            f.t.m.close_leg(f.run, 1, USER).await;
            f.stop_by("stop").await;
            if !f.sent(n).is_empty() {
                wrong.push(format!("{what}: {:?}", f.sent(n)));
                continue;
            }
            f.check(&what);
            let run = f.t.run(f.run);
            assert!(run.stopped_at.is_some(), "{what}: not ended");
            assert_eq!(run.pnl_realized, -84.0, "{what}");
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// The rest fills, at once or bit by bit: the leg holds the 6 that are new,
/// at the average the broker gives for the whole entry, and the result of
/// the 4 is counted from that average too. The next exit is for the 6.
#[tokio::test]
async fn the_rest_of_an_entry_is_held_beside_what_was_closed_of_it() {
    let mut wrong = vec![];
    for side in [Long, Short] {
        for steps in [vec![10], vec![7, 10]] {
            for restarted in [false, true] {
                let what = format!("{side:?} {steps:?}, restarted again {restarted}");
                let f = Flip::part_closed(side).await;
                assert_eq!(f.holds(), held("closed", 0, 1000.0, -84.0), "{what}");
                let mut got = vec![];
                for filled in &steps {
                    let status = if *filled == 10 { "complete" } else { "open" };
                    let avg = side.at(3.0);
                    f.broker(&f.last("entry"), status, *filled, avg).await;
                    if restarted {
                        f.restart().await;
                    }
                    got.push(f.holds());
                }
                let avg = side.at(3.0);
                let want: Vec<_> = steps
                    .iter()
                    .map(|filled| held("open", filled - 4, avg, -96.0))
                    .collect();
                if got != want {
                    wrong.push(format!("{what}: {got:?}"));
                    continue;
                }
                let n = f.count();
                f.price(side.at(3.0)).await;
                assert_eq!(f.total(), -96.0, "{what}");
                assert!(f.sent(n).is_empty(), "{what}");
                f.price(side.at(-21.0)).await;
                assert_eq!(f.sent(n), vec![side.exit(6, "exit_sl")], "{what}");
                f.fill_exits(side.at(-21.0)).await;
                assert_eq!(f.holds(), held("closed", 0, avg, -240.0), "{what}");
                f.price(side.at(-25.0)).await;
                assert_eq!(f.sent(n).len(), 1, "{what}: closed once");
                f.check(&what);
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// The entry fills on while the exit of its first part is at the broker, and
/// that exit fills in two steps: what each order adds or takes is counted
/// once.
#[tokio::test]
async fn an_entry_that_fills_on_while_its_part_is_closed_is_counted_once() {
    for side in [Long, Short] {
        let f = Flip::part_filled(side).await;
        f.restart().await;
        let n = f.count();
        f.price(side.at(-21.0)).await;
        assert_eq!(f.sent(n), vec![side.exit(4, "exit_sl")]);
        let (entry, exit) = (f.last("entry"), f.last("exit_sl"));
        let mut held = vec![];
        for (order, status, filled, points) in [
            (&entry, "open", 7, 0.0),
            (&exit, "open", 2, -21.0),
            (&entry, "complete", 10, 0.0),
            (&exit, "complete", 4, -21.0),
        ] {
            f.broker(order, status, filled, side.at(points)).await;
            held.push(f.leg().qty);
        }
        assert_eq!(held, vec![7, 5, 8, 6], "{side:?}");
        assert_eq!(f.leg().realized_pnl, -84.0, "{side:?}");
        f.price(side.at(-22.0)).await;
        assert_eq!(f.sent(n).len(), 2, "{side:?}: {:?}", f.sent(n));
        assert_eq!(f.last("exit_sl").qty, 6, "{side:?}");
        f.check(&format!("{side:?}"));
    }
}

/// The run was never closed: the broker cancels the entry with 4, those are
/// closed, and it reports the whole entry filled after all.
#[tokio::test]
async fn a_cancelled_entry_that_fills_after_all_adds_only_what_is_new() {
    for side in [Long, Short] {
        let f = Flip::part_filled(side).await;
        f.broker(&f.last("entry"), "cancelled", 4, 1000.0).await;
        f.close_by("its stop", side, 4).await;
        let n = f.count();
        f.broker(&f.last("entry"), "complete", 10, 1000.0).await;
        assert_eq!(f.holds(), held("open", 6, 1000.0, -84.0), "{side:?}");
        f.price(side.at(-22.0)).await;
        assert_eq!(f.sent(n), vec![side.exit(6, "exit_sl")], "{side:?}");
        f.check(&format!("{side:?}"));
    }
}

/// The same once the leg has turned to the other side: each position is held
/// for what it is and keeps its own stop. The one entered first is the old
/// side, so its stop leaves the other alone.
#[tokio::test]
async fn a_late_fill_is_held_beside_the_position_the_leg_went_on_to() {
    for side in [Long, Short] {
        for restarted in [false, true] {
            let what = format!("{side:?}, restarted {restarted}");
            let f = Flip::part_filled(side).await;
            let first = f.last("entry");
            f.broker(&first, "cancelled", 4, 1000.0).await;
            f.close_by("its stop", side, 4).await;
            let turned = f.alert(&format!("{}_entry", side.other().word())).await;
            assert!(turned.acted(), "{turned:?}");
            f.broker(&f.last("entry"), "complete", 10, 1000.0).await;
            f.broker(&first, "complete", 10, 1003.0).await;
            if restarted {
                f.restart().await;
            }
            let held: Vec<_> = f
                .leg()
                .sides()
                .map(|s| (s.position.clone(), s.qty))
                .collect();
            let (own, turned) = if side == Long { ("B", "S") } else { ("S", "B") };
            let want = vec![(turned.to_string(), 10), (own.to_string(), 6)];
            assert_eq!(held, want, "{what}");
            let said = f.messages("leg_entry_filled");
            let way_out = format!("A {}_exit alert closes it alone", side.word());
            assert_eq!(said.len(), 1, "{what}: {said:?}");
            assert!(said[0].contains(&way_out), "{what}: {}", said[0]);
            let sign = if side == Long { 1.0 } else { -1.0 };
            let closed = (side.at(-21.0) - 1003.0) * 4.0 * sign;
            assert_eq!(f.leg().realized_pnl, closed, "{what}");
            let n = f.count();
            f.price(1000.0 - 24.0 * sign).await;
            assert_eq!(f.sent(n), vec![side.exit(6, "exit_sl")], "{what}");
            f.check(&what);
        }
    }
}

/// The old side of a flip fills on while its exit is at the broker: what the
/// exit does not close is still held, and its stop closes it.
#[tokio::test]
async fn the_old_side_of_a_flip_holds_what_filled_after_its_exit_went_out() {
    for restarted in [false, true] {
        let f = Flip::part_filled(Long).await;
        let first = f.last("entry");
        f.broker(&first, "cancelled", 4, 1000.0).await;
        assert!(f.alert("short_entry").await.flipped);
        let (exit, entry) = (f.last("exit_signal"), f.last("entry"));
        assert_eq!(exit.qty, 4);
        f.broker(&entry, "complete", 10, 1000.0).await;
        f.broker(&first, "complete", 10, 1000.0).await;
        if restarted {
            f.restart().await;
        }
        f.broker(&exit, "complete", 4, 1000.0).await;
        let n = f.count();
        f.price(979.0).await;
        assert_eq!(f.sent(n), vec!["SELL 6 exit_sl"], "restarted {restarted}");
        f.fill_exits(979.0).await;
        assert_eq!(f.leg().realized_pnl, -126.0, "restarted {restarted}");
        f.price(1021.0).await;
        assert_eq!(f.sent(n), vec!["BUY 10 exit_sl", "SELL 6 exit_sl"]);
        f.check(&format!("restarted {restarted}"));
    }
}

/// A flip whose exit was refused and whose entry filled in part, read back
/// after a restart. The new side's stop takes the old side along, but the
/// broker refuses that again: the old side keeps its own stop while the rest
/// of the new entry works, and the new side is closed for what it is.
#[tokio::test]
async fn a_flips_new_side_that_fills_on_after_its_close_is_closed_for_the_rest() {
    for fills in [false, true] {
        let f = Flip::start(json!([signal_leg(1, "RELIANCE", "both")]), json!({})).await;
        f.flip(After::ExitRefusedEntryPartFilled, 990.0).await;
        f.restart().await;
        let n = f.count();
        f.t.gw.script.lock().push_back(DispatchResult {
            ok: true,
            broker_order_id: Some("SB-new-side".into()),
            response: json!({"status": "success", "orderid": "SB-new-side"}),
            ..Default::default()
        });
        f.t.gw.reject_next("No margin");
        f.price(1010.0).await;
        assert_eq!(f.sent(n), vec!["BUY 4 exit_sl", "SELL 10 exit_sl"]);
        f.fill_exits(1010.0).await;
        let entry = f.last("entry");
        let sides = |f: &Flip| -> Vec<(String, i64)> {
            let open = |s: &&LegState| s.status == "open";
            let of = |s: &LegState| (s.position.clone(), s.qty);
            f.leg().sides().filter(open).map(of).collect()
        };
        let long = ("B".to_string(), 10);
        assert_eq!(sides(&f), vec![long.clone()], "fills {fills}");
        let want = if fills {
            f.broker(&entry, "complete", 10, 990.0).await;
            assert_eq!(sides(&f), vec![("S".to_string(), 6), long]);
            f.price(1010.0).await;
            vec![
                "BUY 4 exit_sl",
                "BUY 6 exit_sl",
                "SELL 10 exit_sl",
                "SELL 10 exit_sl",
            ]
        } else {
            f.broker(&entry, "cancelled", 4, 990.0).await;
            f.price(1010.0).await;
            assert_eq!(f.sent(n).len(), 2, "nothing more to close");
            f.price(979.0).await;
            vec!["BUY 4 exit_sl", "SELL 10 exit_sl", "SELL 10 exit_sl"]
        };
        assert_eq!(f.sent(n), want, "fills {fills}");
        f.fill_exits(1010.0).await;
        assert_eq!(f.leg().sides().map(|s| s.qty).sum::<i64>(), 0);
        f.price(900.0).await;
        f.price(1100.0).await;
        assert_eq!(f.sent(n), want, "fills {fills}: closed once");
        f.check(&format!("fills {fills}"));
    }
}

/// While the rest of the entry may still fill, an alert sends no second
/// entry and does not turn the leg, whether or not the first part was closed
/// meanwhile. Once the entry has ended, alerts act as before.
#[tokio::test]
async fn an_alert_waits_while_the_rest_of_the_entry_may_still_fill() {
    let mut wrong = vec![];
    for side in [Long, Short] {
        for closed in [false, true] {
            let what = format!("{side:?}, closed {closed}");
            let f = Flip::part_filled(side).await;
            f.restart().await;
            if closed {
                f.close_by("its stop", side, 4).await;
            }
            let n = f.count();
            let (own, other) = (side.word(), side.other().word());
            let again = f.alert(&format!("{own}_entry")).await.note;
            let turn = f.alert(&format!("{other}_entry")).await.note;
            let want = (
                Some(format!("already_{own}")),
                Some("flip_pending".to_string()),
            );
            if (again.clone(), turn.clone()) != want || !f.sent(n).is_empty() {
                wrong.push(format!("{what}: {again:?} {turn:?} {:?}", f.sent(n)));
                continue;
            }
            f.broker(&f.last("entry"), "cancelled", 4, 1000.0).await;
            let turned = f.alert(&format!("{other}_entry")).await;
            assert!(turned.acted(), "{what}: {turned:?}");
            assert_eq!(turned.flipped, !closed, "{what}");
            f.check(&what);
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// Stop takes back the rest of the entry and sells nothing that is not held.
#[tokio::test]
async fn stop_cancels_the_rest_of_an_entry_whose_part_was_closed() {
    for way in ["stop", "kill switch", "square-off"] {
        for filled in [4, 7] {
            let f = Flip::part_closed(Long).await;
            f.when_cancelled(&f.last("entry"), filled, 1000.0);
            let n = f.count();
            f.stop_by(way).await;
            let cancelled = f.t.gw.cancels.lock().clone();
            assert_eq!(cancelled.len(), 1, "{way} {filled}: {cancelled:?}");
            let want = match filled {
                4 => vec![],
                _ => vec!["SELL 3 exit_close_all"],
            };
            assert_eq!(f.sent(n), want, "{way} {filled}");
            f.fill_exits(979.0).await;
            let run = f.t.run(f.run);
            assert!(run.stopped_at.is_some(), "{way} {filled}: not ended");
            assert_eq!(run.pnl_realized, -21.0 * filled as f64, "{way}");
            f.check(way);
        }
    }
}

/// The trader closed the leg, or read that its stop did, and more of its
/// entry fills: they are told what is held again and what watches it.
#[tokio::test]
async fn a_leg_that_fills_on_after_its_close_is_told_to_the_trader() {
    let with = json!([signal_leg(1, "RELIANCE", "both")]);
    let without = json!([bare_leg()]);
    for (legs, watched) in [
        (with, "its stop-loss at 980"),
        (without, "It has no stop-loss of its own"),
    ] {
        let f = Flip::part_filled_with(Long, legs).await;
        f.restart().await;
        f.close_by("Close leg", Long, 4).await;
        f.broker(&f.last("entry"), "open", 7, 1000.0).await;
        f.broker(&f.last("entry"), "complete", 10, 1000.0).await;
        let said = f.messages("leg_entry_filled");
        assert_eq!(said.len(), 1, "said once: {said:?}");
        for part in ["leg 1", "BUY 3 RELIANCE", "after", watched, "Close leg"] {
            assert!(said[0].contains(part), "{part}: {}", said[0]);
        }
    }
}

/// More of the entry fills while the exit of its first part is at the broker.
/// The trader asked for the leg to be closed, and it is not: once that exit is
/// through they are told what is left, once. An exit that closes the leg says
/// nothing, and a stop closes the rest by itself.
#[tokio::test]
async fn what_fills_while_the_first_part_is_closed_is_told_to_the_trader() {
    let with = json!([signal_leg(1, "RELIANCE", "both")]);
    let without = json!([bare_leg()]);
    for (legs, watched) in [
        (with, "its stop-loss at 980"),
        (without, "It has no stop-loss of its own"),
    ] {
        let f = Flip::part_filled_with(Long, legs).await;
        f.restart().await;
        assert!(f.t.m.close_leg(f.run, 1, USER).await.ok);
        let exit = f.last("exit_leg_manual");
        f.broker(&f.last("entry"), "complete", 10, 1000.0).await;
        assert!(f.messages("leg_entry_filled").is_empty(), "still closing");
        f.broker(&exit, "open", 4, 1005.0).await;
        f.broker(&exit, "complete", 4, 1005.0).await;
        let said = f.messages("leg_entry_filled");
        assert_eq!(said.len(), 1, "said once: {said:?}");
        for part in ["leg 1", "6 RELIANCE long is still open", watched] {
            assert!(said[0].contains(part), "{part}: {}", said[0]);
        }
        assert!(said[0].ends_with("Use Close leg to close it."), "{said:?}");
        f.close_by("Close leg", Long, 6).await;
        assert_eq!(f.messages("leg_entry_filled").len(), 1, "closed");
    }
    let f = Flip::part_filled(Long).await;
    f.restart().await;
    f.when_cancelled(&f.last("entry"), 4, 1000.0);
    f.stop_by("stop").await;
    f.broker(&f.last("entry"), "complete", 10, 1000.0).await;
    let n = f.count();
    f.fill_exits(1000.0).await;
    f.stop_by("stop").await;
    assert_eq!(f.sent(n), vec!["SELL 6 exit_close_all"]);
    let said = f.messages("leg_entry_filled");
    assert!(said.is_empty(), "the stop closes it: {said:?}");
}

/// The broker reports the exit of the first part as filled before it reports
/// it as ended, and more of the entry fills between the two. Until the exit has
/// ended no stop watches that quantity and Close leg cannot be used, so nothing
/// says that they do. Then the trader is told once.
#[tokio::test]
async fn what_fills_before_the_exits_last_report_is_told_once_and_only_then() {
    let f = Flip::part_filled(Long).await;
    f.restart().await;
    assert!(f.t.m.close_leg(f.run, 1, USER).await.ok);
    let exit = f.last("exit_leg_manual");
    f.broker(&exit, "open", 4, 1005.0).await;
    f.broker(&f.last("entry"), "complete", 10, 1000.0).await;
    let said = f.messages("leg_entry_filled");
    assert!(said.is_empty(), "the exit still blocks both: {said:?}");
    f.broker(&exit, "complete", 4, 1005.0).await;
    let said = f.messages("leg_entry_filled");
    assert_eq!(said.len(), 1, "{said:?}");
    for part in ["6 RELIANCE long is still open", "its stop-loss at 980"] {
        assert!(said[0].contains(part), "{part}: {}", said[0]);
    }
    f.close_by("Close leg", Long, 6).await;
}

/// The same on the old side of a flip: only an exit alert closes that side
/// alone.
#[tokio::test]
async fn what_an_old_side_fills_while_it_is_closed_is_told_to_the_trader() {
    let f = Flip::part_filled(Long).await;
    let first = f.last("entry");
    f.broker(&first, "cancelled", 4, 1000.0).await;
    assert!(f.alert("short_entry").await.flipped);
    f.broker(&f.last("entry"), "complete", 10, 1000.0).await;
    f.broker(&first, "complete", 10, 1000.0).await;
    f.broker(&f.last("exit_signal"), "complete", 4, 1000.0)
        .await;
    let said = f.messages("leg_entry_filled");
    assert_eq!(said.len(), 1, "{said:?}");
    for part in [
        "6 RELIANCE long is still open",
        "its stop-loss at 980",
        "A long_exit alert closes it alone",
    ] {
        assert!(said[0].contains(part), "{part}: {}", said[0]);
    }
}

/// The last report of an entry comes after everything it filled was counted
/// and closed. It adds nothing, so nothing is open again and nothing is said.
#[tokio::test]
async fn the_late_end_of_an_entry_whose_position_is_closed_says_nothing() {
    let legs = json!([signal_leg(1, "RELIANCE", "both")]);
    let f = Flip::first_fill(Long, legs, 10).await;
    let first = f.last("entry");
    f.restart().await;
    assert!(f.alert("short_entry").await.flipped);
    f.broker(&f.last("exit_signal"), "open", 10, 1000.0).await;
    f.broker(&first, "complete", 10, 1000.0).await;
    let said = f.messages("leg_entry_filled");
    assert!(said.is_empty(), "{said:?}");
    f.broker(&f.last("exit_signal"), "complete", 10, 1000.0)
        .await;
    assert!(f.leg().superseded.is_none());
    f.check("a late end");
}

/// The broker reported an exit as filled in full, and not yet as ended, when
/// OpenAlgo was closed. Nothing is left for that exit to do, so the run is
/// read back and its other leg keeps its stop. The late last report of the
/// exit changes nothing.
#[tokio::test]
async fn an_exit_that_had_filled_in_full_does_not_leave_the_run_unwatched() {
    let first = signal_leg(1, "RELIANCE", "both");
    for late in [false, true] {
        let f = Flip::start_beside_sbin(first.clone(), json!({})).await;
        assert!(f.alert("long_exit").await.acted());
        let exit = f.last("exit_signal");
        f.broker(&exit, "open", 10, 1005.0).await;
        f.restart().await;
        if late {
            f.broker(&exit, "complete", 10, 1005.0).await;
        }
        assert_eq!(f.holds(), held("closed", 0, 1000.0, 50.0), "late {late}");
        let n = f.count();
        f.price(979.0).await;
        assert!(f.sent(n).is_empty(), "late {late}: closed once");
        f.t.m.process_tick("SBIN", "NSE", 479.0).await;
        assert_eq!(f.sent(n), vec!["SELL 10 exit_sl"], "late {late}");
        assert_eq!(f.last("exit_sl").symbol, "SBIN", "late {late}");
        assert!(f.alert("long_entry").await.acted(), "late {late}");
        f.check(&format!("late {late}"));
    }
    // Alone in its run, it leaves a run that is finished.
    let f = Flip::start(json!([first]), json!({})).await;
    assert!(f.alert("long_exit").await.acted());
    f.broker(&f.last("exit_signal"), "open", 10, 1005.0).await;
    write_once(&f.t.m, Some(false));
    f.t.m.state.clear(f.run);
    let r = recover_run(&f.t.m, f.run).await;
    assert!(r.finalised, "{r:?}");
    assert_eq!(f.t.run(f.run).pnl_realized, 50.0);
}

/// A leg that held nothing when OpenAlgo was opened again gets no prices.
/// One that fills after all is watched, so it needs them.
#[tokio::test]
async fn a_leg_that_fills_on_gets_its_prices_again() {
    let key = ("RELIANCE".to_string(), "NSE".to_string());
    for ended in [false, true] {
        let legs = json!([
            signal_leg(1, "RELIANCE", "both"),
            signal_leg(2, "SBIN", "both")
        ]);
        let f = Flip::part_filled_with(Long, legs).await;
        let s = f.t.row(f.sid);
        f.t.m
            .handle_signal(&s, "long_entry", Some(&json!(2)), None, None)
            .await;
        let (entry, sbin) = (f.t.orders(f.run).remove(0), f.last("entry"));
        f.broker(&sbin, "complete", 10, 500.0).await;
        f.restart().await;
        f.close_by("its stop", Long, 4).await;
        if ended {
            f.broker(&entry, "cancelled", 4, 1000.0).await;
        }
        // The app is closed and opened: only what recovery asks for is held.
        write_once(&f.t.m, Some(false));
        f.t.m.state.clear(f.run);
        f.t.m.feed.remove_run(f.run).await;
        let r = recover_run(&f.t.m, f.run).await;
        assert!(r.ok, "{r:?}");
        assert_eq!(r.symbols.contains(&key), !ended, "ended {ended}");
        f.t.m.feed.add_run(f.run, &r.symbols).await;
        f.broker(&entry, "complete", 10, 1000.0).await;
        assert_eq!(f.holds(), held("open", 6, 1000.0, -84.0), "ended {ended}");
        assert!(f.t.m.feed.subscribed().contains(&key), "ended {ended}");
    }
}

/// A strategy started by hand or on schedule ends when nothing is held and
/// nothing may still fill: not while the rest of an entry works, and at once
/// when that ends.
#[tokio::test]
async fn a_run_waits_for_the_rest_of_an_entry_before_it_ends() {
    for fills in [false, true] {
        let t = t();
        let sid = t.default_strategy();
        let run = t.start(sid).await.run_id.unwrap();
        let entry = t.orders(run)[0].broker_order_id.clone().unwrap();
        t.frame(&entry, "open", 30, 100.0).await;
        t.m.process_tick(ATM_CE, "NFO", 100.0).await;
        write_once(&t.m, Some(false));
        t.m.state.clear(run);
        assert!(recover_run(&t.m, run).await.ok);
        t.m.process_tick(ATM_CE, "NFO", 121.0).await;
        assert_eq!(t.orders(run).last().unwrap().qty, 30);
        t.fill_last_exit(run, 121.0).await;
        assert!(t.run(run).stopped_at.is_none(), "the rest may still fill");
        if fills {
            t.frame(&entry, "complete", 65, 100.0).await;
            assert_eq!(t.leg(run, 1).qty, 35);
            t.m.process_tick(ATM_CE, "NFO", 122.0).await;
            assert_eq!(t.orders(run).last().unwrap().qty, 35);
            t.fill_last_exit(run, 121.0).await;
        } else {
            t.frame(&entry, "cancelled", 30, 100.0).await;
            assert_eq!(t.orders(run).len(), 2);
        }
        let ended = t.run(run);
        assert!(ended.stopped_at.is_some(), "fills {fills}");
        let closed = if fills { 65.0 } else { 30.0 };
        assert_eq!(ended.pnl_realized, -21.0 * closed, "fills {fills}");
    }
}

/// The end of an entry of an earlier day was never reported. Its day is
/// over, so its rest does not fill any more: a run that holds nothing else
/// is finished, not kept open for it.
#[tokio::test]
async fn an_entry_of_an_earlier_day_does_not_keep_the_run_open() {
    let f = Flip::part_closed(Long).await;
    f.t.m.state.clear(f.run);
    f.t.clock.set(ist(2026, 10, 8, 10, 0));
    let r = recover_run(&f.t.m, f.run).await;
    assert!(r.finalised, "{r:?}");
    assert!(f.t.run(f.run).stopped_at.is_some());
}

/// The same while OpenAlgo stayed open past the end of the day: the broker
/// has no word on the order any more. A stop, or the first alert of the new
/// day, does not wait for it, and the trader is told what is not known.
#[tokio::test]
async fn a_stop_on_a_later_day_does_not_wait_for_an_entry_of_the_day_before() {
    let mut wrong = vec![];
    for way in ["stop", "kill switch", "square-off", "retry", "an alert"] {
        let f = Flip::part_closed(Long).await;
        let n = f.count();
        if way == "retry" {
            f.stop_by("stop").await;
            assert!(f.t.run(f.run).stopped_at.is_none(), "it may still fill");
        }
        f.t.clock.set(ist(2026, 10, 8, 10, 0));
        match way {
            "retry" => {
                f.t.m.reconcile_pending_stops().await;
            }
            "an alert" => {
                let r = f.alert("long_entry").await;
                if !r.acted() || r.run_id == Some(f.run) {
                    wrong.push(format!("{way}: {r:?}"));
                }
            }
            _ => f.stop_by(way).await,
        }
        let run = f.t.run(f.run);
        if run.stopped_at.is_none() || !f.sent(n).is_empty() {
            wrong.push(format!("{way}: {:?} {:?}", run.stopped_at, f.sent(n)));
            continue;
        }
        assert_eq!(run.pnl_realized, -84.0, "{way}");
        let said = f.messages("leg_entry_filled");
        assert_eq!(said.len(), 1, "{way}: {said:?}");
        let id = f.last("entry").broker_order_id.unwrap();
        for part in [id.as_str(), "leg 1", "4 of 10", "at your broker"] {
            assert!(said[0].contains(part), "{way}, {part}: {}", said[0]);
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// The broker does know the order the next day: what it says counts.
#[tokio::test]
async fn a_stop_on_a_later_day_closes_what_the_broker_says_was_filled() {
    let f = Flip::part_closed(Long).await;
    f.t.clock.set(ist(2026, 10, 8, 10, 0));
    f.when_cancelled(&f.last("entry"), 7, 1000.0);
    let n = f.count();
    f.stop_by("stop").await;
    assert_eq!(f.sent(n), vec!["SELL 3 exit_close_all"]);
    f.fill_exits(979.0).await;
    let run = f.t.run(f.run);
    assert!(run.stopped_at.is_some());
    assert_eq!(run.pnl_realized, -147.0);
}
