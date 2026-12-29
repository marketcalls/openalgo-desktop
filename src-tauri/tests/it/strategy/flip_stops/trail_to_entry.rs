//! "Trail SL to entry" beside a leg whose exit is at the broker. That leg is
//! leaving, so its stop is not moved: the move would protect nothing and
//! would still switch the overall stop off for everything else. If the exit
//! ends and the position is still held, its stop moves then.

use super::*;

const TRAILED: &str = "trail_to_entry_activated";

/// RELIANCE's future: a third leg, on an instrument of its own.
const FUTURE: &str = "RELIANCE27OCT26FUT";

impl Flip {
    async fn sbin(&self, ltp: f64) {
        self.t.m.process_tick("SBIN", "NSE", ltp).await;
    }

    async fn enter(&self, leg: i64, price: f64) {
        let s = self.t.row(self.sid);
        let r = self
            .t
            .m
            .handle_signal(&s, "long_entry", Some(&json!(leg)), None, None)
            .await;
        assert!(r.acted(), "{r:?}");
        let entry = self.last("entry");
        self.broker(&entry, "complete", entry.qty, price).await;
    }

    fn overall_stop_is_off(&self) -> bool {
        let run = self.t.m.state.snapshot(self.run).unwrap();
        run.trail_to_entry_active
    }
}

/// The flip's exit is on its way to the broker when leg 2 stops: the leg is
/// still the old long then. 150 made and 210 lost leave the new short 240 of
/// the 300.
#[tokio::test]
async fn a_stop_while_the_flips_exit_is_sent_leaves_the_overall_stop_on() {
    let mut wrong = vec![];
    for restarted in [false, true] {
        let settings = json!({"trail_sl_to_entry": true, "overall_sl_mtm": 300});
        let f = Flip::start_beside_sbin(bare_leg(), settings).await;
        f.price(1015.0).await;
        let gate = Arc::new(Gate::default());
        *f.t.gw.place_gate.lock() = Some(gate.clone());
        let (m, s) = (f.t.m.clone(), f.t.row(f.sid));
        let flipping = tokio::spawn(async move {
            m.handle_signal(&s, "short_entry", Some(&json!(1)), None, None)
                .await
        });
        gate.entered().await;
        *f.t.gw.place_gate.lock() = None;
        f.sbin(479.0).await;
        assert_eq!(f.last("exit_sl").symbol, "SBIN");
        gate.release();
        assert!(flipping.await.unwrap().flipped);
        f.broker(&f.last("exit_signal"), "complete", 10, 1015.0)
            .await;
        f.broker(&f.last("entry"), "complete", 10, 1015.0).await;
        f.fill_exits(479.0).await;
        if restarted {
            f.restart().await;
        }
        let n = f.count();
        f.price(1038.0).await;
        assert_eq!(f.total(), -290.0);
        f.price(1040.0).await;
        let (said, by, sent) = (f.messages(TRAILED), f.stopped_by(), f.sent(n));
        let want = vec!["BUY 10 exit_overall_sl"];
        if !said.is_empty() || by.as_deref() != Some("overall_sl") || sent != want {
            wrong.push(format!("restarted {restarted}: {said:?} {by:?} {sent:?}"));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// Leg 1 is at its target, its exit at the broker, when leg 2 stops. Leg 3
/// is losing, so no stop can move to its entry: the overall stop is what
/// limits it, and it has to stay on.
#[tokio::test]
async fn a_leg_leaving_at_its_target_leaves_the_overall_stop_on_for_the_others() {
    let mut target = signal_leg(1, "RELIANCE", "both");
    target["target_pts"] = json!(10);
    let mut future = signal_leg(3, FUTURE, "both");
    future["exchange"] = json!("NFO");
    future["qty"] = json!(500);
    future["sl_pts"] = Value::Null;
    let legs = json!([target, signal_leg(2, "SBIN", "both"), future]);
    let settings = json!({"trail_sl_to_entry": true, "overall_sl_mtm": 1000});
    let f = Flip::start(legs, settings).await;
    f.enter(2, 500.0).await;
    f.enter(3, 1000.0).await;
    f.t.m.process_tick(FUTURE, "NFO", 999.0).await;
    let n = f.count();
    f.price(1010.0).await;
    f.sbin(479.0).await;
    assert_eq!(f.sent(n), vec!["SELL 10 exit_sl", "SELL 10 exit_target"]);
    let said = f.messages(TRAILED);
    assert!(said.is_empty() && !f.overall_stop_is_off(), "{said:?}");
    f.broker(&f.last("exit_target"), "complete", 10, 1010.0)
        .await;
    f.broker(&f.last("exit_sl"), "complete", 10, 479.0).await;
    let n = f.count();
    f.t.m.process_tick(FUTURE, "NFO", 998.0).await;
    assert_eq!(f.stopped_by().as_deref(), Some("overall_sl"));
    assert_eq!(f.sent(n), vec!["SELL 500 exit_overall_sl"]);
}

/// How an exit that was at the broker ends without closing its position.
const ENDS: [&str; 4] = [
    "refused at once",
    "refused later",
    "cut short",
    "not placed",
];

/// The exit of leg 1 is under way when leg 2 stops, and ends without closing
/// it. Leg 1 is held again, so its stop moves to its entry, as it would have
/// at once: 999 closes it, where its own stop is at 980.
#[tokio::test]
async fn a_refused_exit_brings_the_leg_back_into_trail_to_entry() {
    let mut wrong = vec![];
    for ends in ENDS {
        for restarted in [false, true] {
            if restarted && ends == "refused at once" {
                continue;
            }
            let what = format!("{ends}, restarted {restarted}");
            let first = signal_leg(1, "RELIANCE", "both");
            let f = Flip::start_beside_sbin(first, json!({"trail_sl_to_entry": true})).await;
            f.price(1015.0).await;
            let before = f.leaving(ends).await;
            if restarted {
                f.restart().await;
            }
            let left = f.end(ends).await;
            let n = f.count();
            f.price(1005.0).await;
            let after = f.messages(TRAILED).len();
            if !before.is_empty() || after != 1 || !f.overall_stop_is_off() {
                wrong.push(format!("{what}: {before:?}, then {after}"));
                continue;
            }
            assert_eq!(f.t.leg(f.run, 1).effective_sl, Some(1000.0), "{what}");
            assert!(f.sent(n).is_empty(), "{what}");
            f.price(999.0).await;
            let exit = f.last("exit_sl");
            assert_eq!((exit.leg_id, exit.qty), (1, left), "{what}");
            assert_eq!(f.messages(TRAILED).len(), 1, "{what}: said once");
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

impl Flip {
    /// An exit alert sends leg 1 to the broker, and leg 2 stops while it is
    /// there. What was said of the other legs' stops.
    async fn leaving(&self, ends: &str) -> Vec<String> {
        if ends == "refused at once" {
            let gate = Arc::new(Gate::default());
            *self.t.gw.place_gate.lock() = Some(gate.clone());
            let (m, s) = (self.t.m.clone(), self.t.row(self.sid));
            let leaving = tokio::spawn(async move {
                m.handle_signal(&s, "long_exit", Some(&json!(1)), None, None)
                    .await
            });
            gate.entered().await;
            *self.t.gw.place_gate.lock() = None;
            self.sbin(479.0).await;
            let said = self.messages(TRAILED);
            self.t.gw.reject_next("No margin");
            gate.release();
            assert!(!leaving.await.unwrap().ok);
            return said;
        }
        if ends == "not placed" {
            self.t.gw.uncertain_next(None);
        }
        self.alert("long_exit").await;
        self.sbin(479.0).await;
        self.messages(TRAILED)
    }

    /// The exit ends; what leg 1 still holds.
    async fn end(&self, ends: &str) -> i64 {
        let exit = self.last("exit_signal");
        match ends {
            "refused later" => self.broker(&exit, "rejected", 0, 0.0).await,
            "cut short" => self.broker(&exit, "cancelled", 4, 1015.0).await,
            "not placed" => self.not_placed().await,
            _ => {}
        }
        if ends == "cut short" {
            6
        } else {
            10
        }
    }
}

/// The same for the old side of a flip: its exit is refused after leg 2 has
/// stopped.
#[tokio::test]
async fn a_refused_flip_brings_the_old_side_back_into_trail_to_entry() {
    for (after, restarted) in [
        (After::BothRefused, false),
        (After::BothRefused, true),
        (After::ExitRefusedEntryFilled, false),
        (After::ExitRefusedEntryFilled, true),
    ] {
        let what = format!("{after:?}, restarted {restarted}");
        let first = signal_leg(1, "RELIANCE", "both");
        let f = Flip::start_beside_sbin(first, json!({"trail_sl_to_entry": true})).await;
        f.price(1015.0).await;
        assert!(f.alert("short_entry").await.flipped);
        f.sbin(479.0).await;
        assert!(f.messages(TRAILED).is_empty(), "{what}");
        if restarted {
            f.restart().await;
        }
        f.answer(after, 1015.0).await;
        let n = f.count();
        f.price(1005.0).await;
        assert_eq!(f.messages(TRAILED).len(), 1, "{what}");
        assert!(f.sent(n).is_empty(), "{what}");
        f.price(999.0).await;
        assert_eq!(f.old_side_exits(n), vec!["SELL 10 exit_sl"], "{what}");
        assert_eq!(f.sent(n).len(), 1, "{what}");
    }
}

/// An exit that goes through leaves nothing to move: nothing is said, and
/// the leg taken again later starts with its own stop.
#[tokio::test]
async fn a_leg_that_did_close_is_not_trailed_when_it_is_entered_again() {
    let first = signal_leg(1, "RELIANCE", "both");
    let f = Flip::start_beside_sbin(first, json!({"trail_sl_to_entry": true})).await;
    f.price(1015.0).await;
    f.leaving("closes").await;
    f.fill_exits(1015.0).await;
    f.enter(1, 1000.0).await;
    let n = f.count();
    f.price(1015.0).await;
    f.price(990.0).await;
    assert!(f.sent(n).is_empty(), "{:?}", f.sent(n));
    assert!(f.messages(TRAILED).is_empty() && !f.overall_stop_is_off());
}

/// A RELIANCE leg with its target 10 points away, and its stop 20.
fn with_target(id: i64) -> Value {
    let mut leg = signal_leg(id, "RELIANCE", "both");
    leg["target_pts"] = json!(10);
    leg
}

/// Leg 1 is at its target and its exit is out when leg 2 stops; the broker
/// then refuses that exit. Its stop is at its entry for the very next price,
/// as if it had moved at once, so a price that jumps past the entry closes it.
/// So does one that fell past the entry while the exit was out.
#[tokio::test]
async fn a_leg_refused_at_its_target_has_its_stop_at_entry_for_the_next_price() {
    let mut wrong = vec![];
    for (meanwhile, next) in [(None, 1005.0), (None, 995.0), (Some(995.0), 994.0)] {
        for restarted in [false, true] {
            let what = format!("{meanwhile:?} then {next}, restarted {restarted}");
            let settings = json!({"trail_sl_to_entry": true});
            let f = Flip::start_beside_sbin(with_target(1), settings).await;
            f.price(1010.0).await;
            let exit = f.last("exit_target");
            f.sbin(479.0).await;
            if let Some(ltp) = meanwhile {
                f.price(ltp).await;
            }
            if restarted {
                f.restart().await;
            }
            f.broker(&exit, "rejected", 0, 0.0).await;
            assert!(!f.overall_stop_is_off(), "{what}");
            let n = f.count();
            f.price(next).await;
            let said = f.messages(TRAILED).len();
            let stop = f.t.leg(f.run, 1).effective_sl;
            if (said, stop) != (1, Some(1000.0)) {
                wrong.push(format!("{what}: said {said}, stop {stop:?}"));
                continue;
            }
            if next > 1000.0 {
                assert!(f.sent(n).is_empty(), "{what}");
                f.price(999.0).await;
            }
            assert_eq!(f.sent(n), vec!["SELL 10 exit_sl"], "{what}");
            assert_eq!(f.last("exit_sl").leg_id, 1, "{what}");
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// Refused at its target and at its target again: it is asked to leave again,
/// and nothing is moved for it.
#[tokio::test]
async fn a_leg_at_its_target_again_is_leaving_again() {
    let settings = json!({"trail_sl_to_entry": true, "overall_sl_mtm": 1000});
    let f = Flip::start_beside_sbin(with_target(1), settings).await;
    f.price(1010.0).await;
    f.sbin(479.0).await;
    f.broker(&f.last("exit_target"), "rejected", 0, 0.0).await;
    let n = f.count();
    f.price(1011.0).await;
    assert_eq!(f.sent(n), vec!["SELL 10 exit_target"]);
    assert!(f.messages(TRAILED).is_empty() && !f.overall_stop_is_off());
}

/// Leg 1 was below its entry when leg 2 stopped, so no stop could move there
/// then. It does not move later either, when its exit is refused.
#[tokio::test]
async fn a_leg_below_its_entry_then_keeps_its_own_stop() {
    let first = signal_leg(1, "RELIANCE", "both");
    let f = Flip::start_beside_sbin(first, json!({"trail_sl_to_entry": true})).await;
    f.price(995.0).await;
    assert!(f.alert("long_exit").await.acted());
    f.sbin(479.0).await;
    f.broker(&f.last("exit_signal"), "rejected", 0, 0.0).await;
    let n = f.count();
    f.price(1005.0).await;
    f.price(999.0).await;
    assert!(f.sent(n).is_empty() && f.messages(TRAILED).is_empty());
    assert!(!f.overall_stop_is_off());
    f.price(979.0).await;
    assert_eq!(f.sent(n), vec!["SELL 10 exit_sl"]);
}

/// Legs 1 and 3 reach their target on one price. The exit of leg 1 is held up
/// at the broker, so that of leg 3 is decided and not sent yet when leg 2
/// stops. Leg 3 is leaving all the same, also when its price falls back.
#[tokio::test]
async fn a_leg_whose_exit_waits_for_its_turn_is_leaving() {
    let legs = json!([
        with_target(1),
        signal_leg(2, "SBIN", "both"),
        with_target(3)
    ]);
    let settings = json!({"trail_sl_to_entry": true, "overall_sl_mtm": 1000});
    let f = Flip::start(legs, settings).await;
    f.enter(2, 500.0).await;
    f.enter(3, 1000.0).await;
    let n = f.count();
    let gate = Arc::new(Gate::default());
    *f.t.gw.place_gate.lock() = Some(gate.clone());
    let m = f.t.m.clone();
    let leaving = tokio::spawn(async move { m.process_tick("RELIANCE", "NSE", 1010.0).await });
    gate.entered().await;
    *f.t.gw.place_gate.lock() = None;
    f.sbin(479.0).await;
    for ltp in [1005.0, 1004.0, 1003.0] {
        f.price(ltp).await;
    }
    let said = f.messages(TRAILED);
    assert!(said.is_empty() && !f.overall_stop_is_off(), "{said:?}");
    gate.release();
    leaving.await.unwrap();
    assert_eq!(
        f.sent(n),
        vec![
            "SELL 10 exit_sl",
            "SELL 10 exit_target",
            "SELL 10 exit_target"
        ]
    );
}

/// The exit at the target could not be sent, because there was no broker
/// session. Nothing is under way then, so once the price has left the target
/// the stop is at the entry.
#[tokio::test]
async fn an_exit_that_could_not_be_sent_does_not_keep_the_leg_leaving() {
    let legs = json!([with_target(1), signal_leg(2, "SBIN", "both")]);
    let f = Flip::start_in(true, legs, json!({"trail_sl_to_entry": true})).await;
    f.enter(2, 500.0).await;
    let n = f.count();
    f.t.gw.unauthorised.store(true, Ordering::SeqCst);
    f.price(1010.0).await;
    f.sbin(479.0).await;
    assert!(f.sent(n).is_empty(), "no session");
    assert!(f.messages(TRAILED).is_empty(), "at its target");
    f.t.gw.unauthorised.store(false, Ordering::SeqCst);
    f.price(995.0).await;
    assert_eq!(f.sent(n), vec!["SELL 10 exit_sl"]);
    assert_eq!(f.last("exit_sl").leg_id, 1);
    assert_eq!(f.messages(TRAILED).len(), 1);
}
