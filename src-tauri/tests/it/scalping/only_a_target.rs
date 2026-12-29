//! A position that has a target and no stop-loss is not said to be protected:
//! the target closes it when the price goes its way, and nothing does when it
//! goes the other way, however far. Untick the predefined stop-loss, tick only
//! the target, and every message, the row, the Health page and the reminders
//! said that the stop protects the rest. The recheck of 29 December.

use super::closes::Page;
use super::leftover::quote;
use super::true_words::{protects_the_other, two_alike, NOTHING_MORE, PROTECTS_ALL};
use super::*;
use openalgo_desktop_lib::scalping::monitor::{Answer, Distance, Levels};

const ONLY: &str = "Only a target is set for this position, no stop-loss.";
const CLOSES_ALL: &str = "The target still closes the position when it is reached.";
const NO_PRICES: &str = "No prices reach OpenAlgo for this contract";
/// What the stop of a short with a target alone is kept as: no price reaches it.
const NO_STOP_ABOVE: f64 = 9_007_199_254_740_991.0;

fn closes_the_other(quantity: i64) -> String {
    format!("The target still closes the other {quantity} when it is reached.")
}

/// The price that is `points` to the good of a position of `held`.
fn better(held: i64, points: f64) -> f64 {
    100.0 + held.signum() as f64 * points
}

/// What closes a part of a position of `held`.
fn closing(held: i64) -> &'static str {
    if held > 0 {
        "SELL"
    } else {
        "BUY"
    }
}

impl M {
    /// `held` with a target 10 points away, and a stop-loss 5 points away or
    /// none.
    async fn with_a_target_on(held: i64, has_stop: bool) -> Self {
        let m = monitor();
        *m.gw.net.lock() = held;
        let no_stop = if held > 0 { 0.0 } else { NO_STOP_ABOVE };
        let stop = if has_stop {
            better(held, -5.0)
        } else {
            no_stop
        };
        let row = SlUpsert {
            side: Some(if held > 0 { "BUY" } else { "SELL" }.into()),
            quantity: Some(held.abs()),
            initial_sl: Some(stop),
            target: Some(better(held, 10.0)),
            ..leg("live")
        };
        m.store.upsert_sl(&row).unwrap();
        m.mon.sync().await;
        m
    }

    /// Everything the trader reads now, or was told.
    pub(super) fn everything(&self) -> String {
        let mut all = self.alerts.lock().clone();
        all.extend(self.over.lock().clone());
        all.extend([self.on_the_row(), self.listed_there()]);
        all.join("\n")
    }

    /// Nothing the trader reads speaks of a stop as one that is set.
    pub(super) fn names_no_stop(&self, case: &str) {
        let all = self.everything();
        for words in ["the stop", "The stop", "this stop", "Scalping stop"] {
            assert!(!all.contains(words), "{case}: {words}: {all}");
        }
    }
}

/// 260 long, or short, with a target alone, and the answer to an order that
/// closes 130 is lost. The message, the row, the Health page and the reminders
/// after 5 and 15 minutes say that there is no stop-loss and what the target
/// does. No price against the position closes it; the target closes the rest.
#[tokio::test]
async fn a_target_alone_is_not_said_to_protect_the_rest() {
    for held in [260, -260] {
        for dark in [true, false] {
            let case = format!("{held} held, dark {dark}");
            let m = M::with_a_target_on(held, false).await;
            m.presses(closing(held), 130, None).await;
            m.passes(dark, 15, &[]).await;
            let the_other = closes_the_other(130);
            let told = m.alerts.lock().clone();
            let words = [OPT, "of 130", ONLY, &the_other];
            assert_eq!(m.heard(0, &words), 1, "{case}: {told:?}");
            let row = m.on_the_row();
            assert!(row.contains(ONLY) && row.contains(&the_other), "{row}");
            m.passes(dark, 60, &[]).await;
            let listed = m.listed_there();
            for w in [ONLY, &the_other] {
                assert!(listed.contains(w), "{case}: Health page: {listed}");
            }
            m.passes(dark, 840, &[]).await;
            for minutes in ["sent 5 minutes ago", "sent 15 minutes ago"] {
                let told = m.alerts.lock().clone();
                let said = m.heard(0, &[OPT, minutes, ONLY, &the_other]);
                assert_eq!(said, 1, "{case}, {minutes}: {told:?}");
            }
            for worse in [5.0, 50.0, 99.0] {
                m.price_after(20, better(held, -worse)).await;
            }
            assert!(m.sent().is_empty(), "{case}: no stop-loss is set");
            m.price_after(20, better(held, 10.0)).await;
            assert_eq!(m.sent(), [-held / 2], "{case}: the target is reached");
            let words = [OPT, "the target was reached", &the_other];
            let told = m.alerts.lock().clone();
            assert_eq!(m.heard(0, &words), 1, "{case}: {told:?}");
            m.names_no_stop(&case);
        }
    }
}

/// The same beside an order that adds to the position: "The stop still protects
/// the position" was not so.
#[tokio::test]
async fn a_target_alone_is_not_said_to_protect_beside_an_order_that_adds() {
    for held in [130, -130] {
        let m = M::with_a_target_on(held, false).await;
        let adds = closing(-held);
        m.presses(adds, 130, None).await;
        m.passes_with(5, &two_alike(adds, 130)).await;
        m.is_told_and_listed(&[OPT, ONLY, CLOSES_ALL], adds);
        m.price_after(0, better(held, -50.0)).await;
        assert!(m.sent().is_empty(), "{held}: no stop-loss is set");
        m.names_no_stop(adds);
    }
}

/// No prices reach the contract: what sends nothing is what is set, the target,
/// the stop, or both of them.
#[tokio::test]
async fn without_prices_it_says_what_sends_nothing() {
    for (has_stop, says) in [
        (false, "so the target sends nothing until they do"),
        (
            true,
            "so the stop and the target send nothing until they do",
        ),
    ] {
        let m = M::with_a_target_on(260, has_stop).await;
        m.feed_is(Streaming::Down).await;
        m.presses("SELL", 130, None).await;
        m.passes(true, 60, &[]).await;
        let words = [NO_PRICES, says, "A Close still sends the other 130."];
        m.is_told_and_listed(&words, says);
        let row = m.on_the_row();
        assert!(row.contains(says), "{row}");
        if !has_stop {
            m.names_no_stop(says);
        }
    }
}

/// Beside a Sell that rests nothing was sent for 130 held; then 130 more are
/// bought. The target closes these, and no more: "it protects 130 of the
/// position now" was not so.
#[tokio::test]
async fn a_rest_that_only_a_target_closes_is_told_as_that() {
    let m = M::with_a_target_on(130, false).await;
    m.presses("SELL", 130, Some("E1")).await;
    m.dark_for(40).await;
    let words = [OPT, "E1", "No Close, no stop and no target"];
    assert_eq!(m.heard(0, &words), 1, "{:?}", m.alerts.lock());
    m.presses("BUY", 130, Some("E2")).await;
    *m.gw.net.lock() = 260;
    let rests = order_row("E1", "SELL", 130, "open");
    let rows = [rests, order_row("E2", "BUY", 130, "complete")];
    m.passes_with(30, &rows).await;
    let words = [OPT, "E1", ONLY, "It closes 130 of the position now"];
    assert_eq!(m.heard(0, &words), 1, "{:?}", m.alerts.lock());
    m.price_after(0, 50.0).await;
    assert!(m.sent().is_empty(), "no stop-loss is set");
    m.price_after(0, 110.0).await;
    assert_eq!(m.sent(), [-130], "as the message says");
    m.names_no_stop("a rest");
}

/// A stop-loss and a target: the stop protects the rest, and the one that the
/// price has reached is the one that is said to be reached.
#[tokio::test]
async fn with_both_the_one_that_is_reached_is_named() {
    for held in [260, -260] {
        for (points, reached, other) in [(10.0, "target", "stop"), (-5.0, "stop", "target")] {
            let m = M::with_a_target_on(held, true).await;
            m.presses(closing(held), 130, None).await;
            m.passes(true, 15, &[]).await;
            let protects = protects_the_other(130);
            assert_eq!(m.heard(0, &[OPT, &protects]), 1, "{:?}", m.alerts.lock());
            assert!(m.on_the_row().contains(&protects), "{}", m.on_the_row());
            m.price_after(0, better(held, points)).await;
            assert_eq!(m.sent(), [-held / 2], "{held}: the {reached}");
            let told = m.alerts.lock().clone();
            let was = |level: &str| m.heard(0, &[OPT, &format!("the {level} was reached")]);
            assert_eq!((was(reached), was(other)), (1, 0), "{held}: {told:?}");
            assert!(!m.everything().contains(ONLY), "{held}: {told:?}");
        }
    }
}

/// A stop-loss without a target, and one that trails, are said to protect: no
/// word of a target.
#[tokio::test]
async fn a_stop_without_a_target_is_said_to_protect() {
    for trails in [false, true] {
        let m = monitor();
        *m.gw.net.lock() = 260;
        let row = SlUpsert {
            trailing_enabled: Some(trails),
            trailing_step: trails.then_some(5.0),
            ..leg("live")
        };
        m.store.upsert_sl(&row).unwrap();
        m.mon.sync().await;
        m.presses("SELL", 130, None).await;
        m.passes(true, 15, &[]).await;
        m.price_after(1, 94.0).await;
        assert_eq!(m.sent(), [-130], "trails {trails}");
        for words in ["no answer", "the stop was reached"] {
            let said = m.heard(0, &[OPT, words, &protects_the_other(130)]);
            assert_eq!(said, 1, "trails {trails}: {:?}", m.alerts.lock());
        }
        let all = m.everything();
        for words in ["the target", "The target", "Scalping target", ONLY] {
            assert!(!all.contains(words), "trails {trails}: {words}: {all}");
        }
    }
}

/// The broker refuses the exit of a target, or takes it and does not fill it:
/// the message and the row say when it is tried again, by the target.
#[tokio::test]
async fn the_exit_of_a_target_speaks_of_the_target() {
    let again = "tried again while the price is beyond the target";
    let m = M::with_a_target_on(130, false).await;
    m.gw.script.lock().push_back(Some("No margin"));
    m.price_after(0, 110.0).await;
    let words = [OPT, "No margin", again, "remove the target here first"];
    assert_eq!(m.heard(0, &words), 1, "{:?}", m.alerts.lock());
    let row = m.on_the_row();
    assert!(row.contains("No margin") && row.contains(again), "{row}");
    m.price_after(4, 110.0).await;
    let rests = [order_row("X2", "SELL", 130, "open")];
    m.passes_with(15, &rests).await;
    m.price_after(0, 111.0).await;
    let words = [OPT, "the price is beyond the target", "X2", again];
    assert_eq!(m.heard(0, &words), 1, "{:?}", m.alerts.lock());
    assert_eq!(m.sent(), [-130, -130]);
    m.names_no_stop("its exit");
}

/// A Sell of all of it: nothing more is sent, also when the target is reached.
#[tokio::test]
async fn beside_a_sell_of_all_of_it_the_target_sends_nothing() {
    let m = M::with_a_target_on(130, false).await;
    m.presses("SELL", 130, None).await;
    m.passes(true, 40, &[]).await;
    m.price_after(0, 110.0).await;
    let words = [OPT, "the target was reached", NOTHING_MORE];
    assert_eq!(m.heard(0, &words), 1, "{:?}", m.alerts.lock());
    assert!(m.sent().is_empty(), "nothing beside the Sell");
    m.names_no_stop("a Sell of all of it");
}

/// An order that brought a target alone has no answer, or no proof: what is not
/// set is its target. With a stop-loss as well, both are named.
#[tokio::test]
async fn what_an_order_brought_is_named_while_it_is_not_set() {
    let points = |value| Distance {
        value,
        percent: false,
    };
    for (sl, says) in [
        (None, "its predefined target is not set"),
        (
            Some(points(5.0)),
            "its predefined stop-loss and target are not set",
        ),
    ] {
        for answer in [Answer::Unconfirmed(None), Answer::Accepted(Some("E1"))] {
            let m = monitor();
            // Something is held already: the order alone proves nothing.
            *m.gw.net.lock() = 65;
            let row = m.mon.exit_leg("live", OPT, "NFO", "MIS");
            let order = NewOrder {
                action: "BUY".into(),
                quantity: 130,
                levels: Some(Levels::new(sl, Some(points(10.0)), Some(100.0))),
            };
            let placing = m.mon.begin_order(&row, order).await.unwrap();
            placing.answered(answer).await;
            // The look for the proof is the running monitor's.
            m.mon.start();
            m.dark_for(20).await;
            let is_told = || m.heard(0, &[OPT, says]) == 1;
            let told = within(Duration::from_secs(5), is_told).await;
            m.mon.stop().await;
            assert!(told, "{says}: {:?}", m.alerts.lock());
        }
    }
}

/// Beside a stop-loss that is set nothing about the words has changed.
#[tokio::test]
async fn both_are_said_to_protect_beside_a_buy() {
    let m = M::with_a_target_on(130, true).await;
    m.presses("BUY", 130, None).await;
    m.passes_with(5, &two_alike("BUY", 130)).await;
    m.is_told_and_listed(&[OPT, PROTECTS_ALL], "both");
}

/// A target alone, saved as the page does it (`SetSLDialog`): on a position with
/// nothing set, on one whose row is for the other side, with a stop-loss or
/// without, and in place of its own stop-loss. The stop that no price reaches is
/// for the side that is held, so no price closes the position before the target.
#[tokio::test]
async fn a_target_alone_is_taken_whatever_the_row_was() {
    let row = |held: i64, has_stop: bool| SlUpsert {
        side: Some(closing(-held).into()),
        initial_sl: Some(match (has_stop, held > 0) {
            (true, _) => better(held, -12.0),
            (false, true) => 0.0,
            (false, false) => NO_STOP_ABOVE,
        }),
        target: Some(better(held, 14.0)),
        trailing_enabled: Some(has_stop),
        trailing_step: has_stop.then_some(20.0),
        ..leg("live")
    };
    for held in [65, -65] {
        for (there, was) in [
            ("nothing", None),
            ("the other side's stop", Some(row(-held, true))),
            ("the other side's target", Some(row(-held, false))),
            ("its own stop", Some(row(held, true))),
        ] {
            let case = format!("{held} held, {there}");
            let p = Page::open().await;
            quote(&p.h, 100.0);
            p.holds(&[(OPT, held)]);
            let scalping = &p.h.ctx.scalping;
            if let Some(was) = was {
                scalping.store.upsert_sl(&was).unwrap();
            }
            scalping.monitor.sync().await;
            let none = if held > 0 { 0.0 } else { NO_STOP_ABOVE };
            let side = closing(-held);
            // The page sends the largest number as a whole one.
            let sent = none as i64;
            let body = json!({"symbol": OPT, "exchange": "NFO", "product": "MIS",
                "side": side, "entry_price": 100, "quantity": 65, "initial_sl": sent,
                "trailing_enabled": false, "trailing_step": 0, "highest_price": 100,
                "lowest_price": 100, "current_sl": sent, "target": better(held, 10.0),
                "is_active": true});
            let (s, b) = p.post("/scalping/api/sl", body).await;
            assert_eq!(s, StatusCode::OK, "{case}: {b}");
            scalping.monitor.sync().await;
            let want = (side.to_string(), none, better(held, 10.0));
            assert_eq!(p.stop(), Some(want), "{case}");
            for points in [0.0, -50.0, -99.0, 9.0] {
                p.price_after(1, better(held, points)).await;
                assert_eq!(p.sold(OPT), 0, "{case}: closed at {points}");
            }
            p.price_after(1, better(held, 10.0)).await;
            assert_eq!(p.sold(OPT), held, "{case}: the target");
        }
    }
}
