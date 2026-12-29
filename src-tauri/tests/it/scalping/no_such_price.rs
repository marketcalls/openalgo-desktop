//! A predefined level that is no price: a target 10 points below 8. On a short
//! it was saved as 0, which means none, and nobody was told: the order's own
//! target was not there, and neither was the one the trader had set before. The
//! row that was left with neither a stop-loss nor a target was said to have a
//! stop. The recheck of 29 December, second round.

use super::closes::Page;
use super::leftover::quote;
use super::server_stop::{long, short, Stop};
use super::*;
use openalgo_desktop_lib::scalping::monitor::{Answer, Distance, Levels};

/// What the stop of a short with a target alone is kept as.
const NO_STOP_ABOVE: f64 = 9_007_199_254_740_991.0;
const NOT_SET: &str = "its predefined target is not set, because";

/// Levels measured from 8.
fn at_8(sl: Option<f64>, target: (f64, &str)) -> Value {
    let sl = sl.map(|points| json!({"value": points, "unit": "PTS"}));
    json!({"sl": sl, "target": {"value": target.0, "unit": target.1}, "price": 8})
}

impl Page {
    /// 65 short with this stop and this target, set from the row.
    async fn is_short_with(&self, sl: f64, target: f64) {
        quote(&self.h, 8.0);
        self.holds(&[(OPT, -65)]);
        let row = SlUpsert {
            side: Some("SELL".into()),
            entry_price: Some(8.0),
            initial_sl: Some(sl),
            target: Some(target),
            ..leg("live")
        };
        let scalping = &self.h.ctx.scalping;
        scalping.store.upsert_sl(&row).unwrap();
        scalping.monitor.sync().await;
    }

    /// One order of 65 more on that side, which fills.
    async fn adds(&self, action: &str, held: i64, levels: Value) {
        let (s, b) = self.sends(action, 65, levels).await;
        assert_eq!(s, StatusCode::OK, "{b}");
        self.holds(&[(OPT, held)]);
        self.pass(1, &[("MOCK-1", action, 65, "complete")]).await;
    }

    /// Told once, with all of `words` in it, and nothing else is.
    async fn is_told_only(&self, words: &[&str], case: &str) {
        assert!(self.hears(words).await, "{case}: {:?}", self.alerts());
        assert_eq!(self.alerts().len(), 1, "{case}: {:?}", self.alerts());
    }
}

/// Only a target, and a Sell at 8: 10 points, all 8 of them, or 100 percent and
/// more leave no price. Nothing is saved, and the trader is told why and what to
/// do.
#[tokio::test]
async fn a_target_that_is_no_price_is_told_and_nothing_is_saved() {
    for (target, says) in [
        ((10.0, "PTS"), "a target 10 points below the price of 8.00"),
        ((8.0, "PTS"), "a target 8 points below the price of 8.00"),
        ((100.0, "PCT"), "a target 100% below the price of 8.00"),
        ((120.0, "PCT"), "a target 120% below the price of 8.00"),
    ] {
        let p = Page::open().await;
        p.holds(&[]);
        p.adds("SELL", -65, at_8(None, target)).await;
        let next = "If you hold the position, set it on its row yourself.";
        p.is_told_only(&[OPT, NOT_SET, says, "is not above 0", next], says)
            .await;
        assert_eq!(p.stop(), None, "{says}: a row with nothing set");
        let told = p.alerts().join("\n");
        assert!(!told.contains("stop"), "{says}: {told}");
    }
}

/// With a stop-loss beside it: that one is set, and the trader is told that the
/// target is not.
#[tokio::test]
async fn the_stop_beside_such_a_target_is_set_and_the_target_is_told() {
    let p = Page::open().await;
    p.holds(&[]);
    p.adds("SELL", -65, at_8(Some(5.0), (10.0, "PTS"))).await;
    assert_eq!(p.stop(), short(13.0));
    let words = [
        OPT,
        NOT_SET,
        "a target 10 points below the price of 8.00 is not above 0",
        "Its stop-loss is set at 13.00.",
        "If you want a target, set it on the row of the position yourself.",
    ];
    p.is_told_only(&words, "a stop-loss beside it").await;
    p.price_after(4, 14.0).await;
    assert_eq!(p.sold(OPT), 0, "65 sold, and bought back by the stop");
}

/// The trader's own target stays when one more is sold with such a target, and
/// so does their stop-loss unless the order brings one.
#[tokio::test]
async fn such_a_target_leaves_the_one_that_is_there() {
    let row = |sl, target| -> Option<Stop> { Some(("SELL".into(), sl, target)) };
    for (there, sl, want, says) in [
        (
            NO_STOP_ABOVE,
            None,
            row(NO_STOP_ABOVE, 4.0),
            "The target that is there stays as it is.",
        ),
        (
            12.0,
            None,
            row(12.0, 4.0),
            "The stop and the target that are there stay as they are.",
        ),
        (
            12.0,
            Some(5.0),
            row(13.0, 4.0),
            "Its stop-loss is set at 13.00, and the target that is there stays as it is.",
        ),
    ] {
        let p = Page::open().await;
        p.is_short_with(there, 4.0).await;
        p.adds("SELL", -130, at_8(sl, (10.0, "PTS"))).await;
        assert_eq!(p.stop(), want, "{says}");
        p.is_told_only(&[OPT, NOT_SET, says], says).await;
    }
}

/// An order that brings a stop-loss alone leaves the target of the position, as
/// one that brings a target alone leaves its stop. One that turns the position
/// takes nothing over from the other side.
#[tokio::test]
async fn a_stop_alone_leaves_the_target_that_is_there() {
    let sl = json!({"sl": {"value": 2, "unit": "PTS"}, "price": 8});
    for (quantity, held, want) in [
        (65, -130, Some(("SELL".into(), 10.0, 4.0))),
        (130, 65, long(6.0)),
    ] {
        let p = Page::open().await;
        p.is_short_with(12.0, 4.0).await;
        let action = if held < 0 { "SELL" } else { "BUY" };
        let (s, b) = p.sends(action, quantity, sl.clone()).await;
        assert_eq!(s, StatusCode::OK, "{b}");
        p.holds(&[(OPT, held)]);
        p.pass(1, &[("MOCK-1", action, quantity, "complete")]).await;
        assert_eq!(p.stop(), want, "{action} {quantity}");
    }
}

/// A stop-loss that is no price on a long: neither it nor the target beside it
/// is set, and both are named.
#[tokio::test]
async fn a_stop_that_is_no_price_is_told_with_its_target() {
    let p = Page::open().await;
    p.holds(&[]);
    p.adds("BUY", 65, at_8(Some(8.0), (10.0, "PTS"))).await;
    let words = [
        OPT,
        "its predefined stop-loss and target are not set, because",
        "a stop-loss 8 points below the price of 8.00 is not above 0",
        "If you hold the position, set them on its row yourself.",
    ];
    p.is_told_only(&words, "a long").await;
    assert_eq!(p.stop(), None);
}

/// It was told that the levels are not set yet, as nobody had seen the order fill.
/// Then the stop-loss is set, and that is not said of the target too: that the
/// target is not set is said after it.
#[tokio::test]
async fn what_comes_of_late_levels_is_said_of_each_of_them() {
    let points = |value| Distance {
        value,
        percent: false,
    };
    let m = monitor();
    // Something is held already: the order alone proves nothing.
    *m.gw.net.lock() = -65;
    let row = m.mon.exit_leg("live", OPT, "NFO", "MIS");
    let order = NewOrder {
        action: "SELL".into(),
        quantity: 65,
        levels: Some(Levels::new(
            Some(points(5.0)),
            Some(points(10.0)),
            Some(8.0),
        )),
    };
    let placing = m.mon.begin_order(&row, order).await.unwrap();
    placing.answered(Answer::Accepted(Some("E1"))).await;
    // The look for the proof is the running monitor's.
    m.mon.start();
    m.dark_for(20).await;
    let late = "its predefined stop-loss and target are not set, because";
    let is_late = || m.heard(0, &[OPT, late]) == 1;
    assert!(within(Duration::from_secs(5), is_late).await);
    *m.gw.net.lock() = -130;
    m.passes_with(5, &[order_row("E1", "SELL", 65, "complete")])
        .await;
    let words = [OPT, NOT_SET, "Its stop-loss is set at 13.00."];
    let is_told = || m.heard(0, &words) == 1;
    let told = within(Duration::from_secs(5), is_told).await;
    m.mon.stop().await;
    let over = m.over.lock().join("\n");
    assert!(told, "{:?}, over: {over}", m.alerts.lock());
    assert!(over.contains("stop-loss is set at 13.00."), "{over}");
    assert!(!over.contains("target"), "{over}");
}

/// A level is said as the row of the position shows it, with two decimals, or
/// four on a currency contract: 10% above 7.95 is 8.745000000000001.
#[tokio::test]
async fn a_level_is_said_with_the_decimals_of_its_row() {
    let points = |value| Distance {
        value,
        percent: false,
    };
    let percent = |value| Distance {
        value,
        percent: true,
    };
    let future = ("USDINR28OCT26FUT", "CDS");
    for ((symbol, exchange), price, sl, says) in [
        ((OPT, "NFO"), 7.95, percent(10.0), ["7.95", "8.75"]),
        ((OPT, "NFO"), 8.15, percent(20.0), ["8.15", "9.78"]),
        // Exactly a half, which the row rounds up.
        ((OPT, "NFO"), 7.5, points(0.625), ["7.50", "8.13"]),
        (future, 83.0525, points(0.25), ["83.0525", "83.3025"]),
        (future, 83.1, points(0.2), ["83.1000", "83.3000"]),
    ] {
        let m = monitor();
        *m.gw.net.lock() = 0;
        let row = m.mon.exit_leg("live", symbol, exchange, "NRML");
        let levels = Levels::new(Some(sl), Some(percent(100.0)), Some(price));
        let order = NewOrder {
            action: "SELL".into(),
            quantity: 65,
            levels: Some(levels),
        };
        let placing = m.mon.begin_order(&row, order).await.unwrap();
        placing.answered(Answer::Accepted(Some("E1"))).await;
        let why = format!(
            "a target 100% below the price of {} is not above 0",
            says[0]
        );
        let set = format!("Its stop-loss is set at {}. ", says[1]);
        let told = m.alerts.lock().clone();
        assert_eq!(m.heard(0, &[symbol, &why, &set]), 1, "{told:?}");
    }
}

// ------------------------------------- a row with neither, from before

impl M {
    /// `held`, and a row on which neither a stop-loss nor a target is set.
    async fn with_nothing_set_on(held: i64) -> Self {
        let m = monitor();
        *m.gw.net.lock() = held;
        let row = SlUpsert {
            side: Some(if held > 0 { "BUY" } else { "SELL" }.into()),
            quantity: Some(held.abs()),
            initial_sl: Some(if held > 0 { 0.0 } else { NO_STOP_ABOVE }),
            target: Some(0.0),
            ..leg("live")
        };
        m.store.upsert_sl(&row).unwrap();
        m.mon.sync().await;
        m
    }

    /// Nothing the trader reads speaks of a stop or a target as one that is
    /// set.
    fn names_no_level(&self, case: &str) {
        self.names_no_stop(case);
        let all = self.everything();
        for words in ["the target", "The target", "Scalping target", "Only a"] {
            assert!(!all.contains(words), "{case}: {words}: {all}");
        }
    }
}

/// A row like that is a position without a stop: the message, the row, the
/// Health page and the reminders say what a Close still sends, with and without
/// prices.
#[tokio::test]
async fn a_row_with_neither_level_is_not_said_to_have_one() {
    for held in [260, -260] {
        for feed in [Streaming::Live, Streaming::Down] {
            let case = format!("{held} held, {feed:?}");
            let m = M::with_nothing_set_on(held).await;
            m.feed_is(feed).await;
            let closing = if held > 0 { "SELL" } else { "BUY" };
            m.presses(closing, 130, None).await;
            m.passes(false, 15, &[]).await;
            let sends = "A Close still sends the other 130.";
            let told = m.alerts.lock().clone();
            assert_eq!(m.heard(0, &[OPT, "of 130", sends]), 1, "{case}: {told:?}");
            let row = m.on_the_row();
            assert!(row.contains(sends), "{case}: {row}");
            m.passes(false, 900, &[]).await;
            let listed = m.listed_there();
            assert!(listed.contains(sends), "{case}: Health page: {listed}");
            for minutes in ["sent 5 minutes ago", "sent 15 minutes ago"] {
                let told = m.alerts.lock().clone();
                let said = m.heard(0, &[OPT, minutes, sends]);
                assert_eq!(said, 1, "{case}, {minutes}: {told:?}");
            }
            for price in [1.0, 500.0] {
                m.price_after(20, price).await;
            }
            assert!(m.sent().is_empty(), "{case}: nothing is set");
            m.names_no_level(&case);
        }
    }
}

/// Nor is it for the other side once the position has turned, nor does it wait
/// for an order.
#[tokio::test]
async fn a_row_with_neither_level_is_for_no_side() {
    let m = M::with_nothing_set_on(130).await;
    m.presses("SELL", 260, Some("E1")).await;
    m.passes_with(15, &[order_row("E1", "SELL", 260, "open")])
        .await;
    let leg = m.mon.exit_leg("live", OPT, "NFO", "MIS");
    assert_eq!(m.mon.waits_for(&leg.key()), None, "nothing waits");
    *m.gw.net.lock() = -130;
    m.passes_with(60, &[order_row("E1", "SELL", 260, "complete")])
        .await;
    m.names_no_level("turned");
}

/// No price is needed for it, so none is asked for, and nobody is told that its
/// prices do not come.
#[tokio::test]
async fn a_row_with_neither_level_needs_no_prices() {
    let m = M::with_nothing_set_on(130).await;
    assert!(m.mon.subscribed().is_empty(), "{:?}", m.mon.subscribed());
    m.save_stop().await;
    assert_eq!(m.mon.subscribed().len(), 1, "with a stop-loss it is");
}
