//! The page sends an order with its predefined levels, and the server does
//! the rest: the order counts from the moment it is accepted, whoever else
//! sells, and its stop is set for the side that is really held, once that is
//! proven. Against the real app with the mock broker, without a page.

use super::closes::Page;
use super::leftover::quote;
use super::old_stops::{why, ORDER};
use super::*;

/// 5 points of stop-loss, measured from 100.
pub(super) fn stop_5() -> Value {
    json!({"sl": {"value": 5, "unit": "PTS"}, "price": 100})
}

/// A stop's side, level and target.
pub(super) type Stop = (String, f64, f64);

pub(super) fn long(sl: f64) -> Option<Stop> {
    Some(("BUY".into(), sl, 0.0))
}

pub(super) fn short(sl: f64) -> Option<Stop> {
    Some(("SELL".into(), sl, 0.0))
}

impl Page {
    pub(super) async fn sends(&self, action: &str, qty: i64, levels: Value) -> (StatusCode, Value) {
        let body = json!({"symbol": OPT, "exchange": "NFO", "product": "MIS",
            "action": action, "quantity": qty, "predefined": levels});
        self.post(ORDER, body).await
    }

    /// An order with the predefined stop on, which the broker accepts.
    pub(super) async fn order(&self, action: &str, qty: i64) {
        let (s, b) = self.sends(action, qty, stop_5()).await;
        assert_eq!(s, StatusCode::OK, "{b}");
    }

    pub(super) fn stop(&self) -> Option<Stop> {
        let stops = self.h.ctx.scalping.store.active_sl(None).unwrap();
        assert!(stops.len() < 2, "{stops:?}");
        let level = |v: Option<f64>| v.unwrap_or_default();
        let s = stops.into_iter().next()?;
        Some((
            s.side,
            level(s.current_sl.or(s.initial_sl)),
            level(s.target),
        ))
    }

    /// The stop is `want` within two seconds.
    pub(super) async fn stop_becomes(&self, want: Option<Stop>, when: &str) {
        within(Duration::from_secs(2), || self.stop() == want).await;
        assert_eq!(self.stop(), want, "{when}");
        self.h.ctx.scalping.monitor.sync().await;
    }

    /// `qty` held with its stop.
    pub(super) async fn is_long(&self, qty: i64) {
        quote(&self.h, 100.0);
        self.holds(&[(OPT, qty)]);
        self.save_stop("live").await;
    }

    /// One pass of the order reconciler, `secs` later, on this order book.
    pub(super) async fn pass(&self, secs: i64, rows: &[(&str, &str, i64, &str)]) {
        self.h.clock.advance(chrono::Duration::seconds(secs));
        self.order_book(rows);
        self.h.ctx.reconciler.pass().await;
        self.h.ctx.scalping.monitor.sync().await;
    }

    /// The trader was told something with all of `words` in it. Every page and
    /// the Health page keep the last message about a position only, and the
    /// look at every second can bring the next one at any moment. So this goes
    /// by all that was said, once the Health page has the last of it.
    pub(super) async fn hears(&self, words: &[&str]) -> bool {
        let is_it = |text: &String| words.iter().all(|w| text.contains(w));
        let heard = || {
            let told = self.notices.needing_the_trader();
            let last = told.last();
            told.iter().any(is_it) && last.is_some_and(|text| self.alerts().contains(text))
        };
        within(Duration::from_secs(10), heard).await
    }
}

/// 65 long with a stop at 95.
pub(super) async fn long_65() -> Page {
    holding(65).await
}

/// `qty` long with a stop at 95.
pub(super) async fn holding(qty: i64) -> Page {
    let p = Page::open().await;
    p.is_long(qty).await;
    p
}

// ------------------------------------------------------- a flat position

/// Nothing held: the stop is there as soon as the entry is accepted, from the
/// order alone, and nothing of it is left once the book shows the position.
#[tokio::test]
async fn an_entry_from_flat_has_its_stop_at_once() {
    for (action, want) in [("BUY", long(95.0)), ("SELL", short(105.0))] {
        let p = Page::open().await;
        p.holds(&[]);
        p.order(action, 65).await;
        p.stop_becomes(want.clone(), "accepted").await;
        p.holds(&[(OPT, if action == "BUY" { 65 } else { -65 })]);
        p.pass(1, &[("MOCK-1", action, 65, "complete")]).await;
        assert_eq!(p.stop(), want);
        assert!(p.alerts().is_empty(), "{:?}", p.alerts());
    }
}

/// The broker rejects the entry after it accepted it: its stop goes with it.
#[tokio::test]
async fn the_stop_of_a_rejected_entry_goes_again() {
    let p = Page::open().await;
    p.holds(&[]);
    p.order("BUY", 65).await;
    p.stop_becomes(long(95.0), "accepted").await;
    p.pass(1, &[("MOCK-1", "BUY", 65, "rejected")]).await;
    assert_eq!(p.stop(), None);
}

/// Refused outright: nothing is set.
#[tokio::test]
async fn a_refused_entry_sets_nothing() {
    let p = Page::open().await;
    p.holds(&[]);
    p.answers(&[Err("No margin")]);
    let (s, _) = p.sends("BUY", 65, stop_5()).await;
    assert!(!s.is_success());
    p.pass(1, &[]).await;
    assert_eq!(p.stop(), None);
}

/// The page had no fresh price: the server asks for one.
#[tokio::test]
async fn levels_without_a_price_are_measured_from_the_servers() {
    let p = Page::open().await;
    p.holds(&[]);
    quote(&p.h, 200.0);
    let levels =
        json!({"sl": {"value": 10, "unit": "PCT"}, "target": {"value": 20, "unit": "PTS"}});
    let (s, b) = p.sends("BUY", 65, levels).await;
    assert_eq!(s, StatusCode::OK, "{b}");
    p.stop_becomes(Some(("BUY".into(), 180.0, 220.0)), "from 200")
        .await;
}

/// 150 points below 100 is no price: the entry goes, and the trader reads why
/// it has no stop.
#[tokio::test]
async fn levels_that_make_no_price_are_told() {
    let p = Page::open().await;
    p.holds(&[]);
    let levels = json!({"sl": {"value": 150, "unit": "PTS"}, "price": 100});
    let (s, b) = p.sends("BUY", 65, levels).await;
    assert_eq!(s, StatusCode::OK, "{b}");
    assert!(
        p.hears(&[OPT, "stop-loss", "not set"]).await,
        "{:?}",
        p.alerts()
    );
    assert_eq!(p.stop(), None);
}

/// Neither the page nor the broker has a price: the order goes, the trader is
/// told, and the stop is set as soon as there is one.
#[tokio::test]
async fn an_order_without_any_price_is_told_and_gets_its_stop_with_one() {
    let p = Page::open().await;
    p.holds(&[]);
    quote(&p.h, 0.0);
    let levels = json!({"sl": {"value": 5, "unit": "PTS"}});
    let (s, b) = p.sends("BUY", 65, levels).await;
    assert_eq!(s, StatusCode::OK, "{b}");
    let told = p.hears(&[OPT, "not set", "no current price"]).await;
    assert!(told, "{:?}", p.alerts());
    assert_eq!(p.stop(), None);
    quote(&p.h, 200.0);
    p.pass(1, &[("MOCK-1", "BUY", 65, "complete")]).await;
    assert_eq!(p.stop(), long(195.0));
}

// ------------------------------------------- the Sell key beside the stop

/// findings-combine 1: the Sell key sells the position, the book is late and
/// the price goes through the stop. The stop sold it a second time.
#[tokio::test]
async fn the_stop_does_not_sell_what_the_sell_key_is_selling() {
    let p = long_65().await;
    p.order("SELL", 65).await;
    p.price_after(1, 94.0).await;
    p.price_after(4, 93.0).await;
    assert_eq!(p.sold(OPT), 65);
    assert_eq!(
        p.stop(),
        long(95.0),
        "it stays until the position is closed"
    );
    p.holds(&[(OPT, 0)]);
    p.pass(1, &[("MOCK-1", "SELL", 65, "complete")]).await;
    assert_eq!(p.stop(), None, "and goes with it");
    p.price_after(1, 93.0).await;
    assert_eq!(p.sold(OPT), 65);
    assert!(p.alerts().is_empty(), "{:?}", p.alerts());
}

/// The same with the Sell rejected after it was accepted: the stop has all of
/// the position again.
#[tokio::test]
async fn the_stop_sells_when_the_sell_keys_order_was_rejected() {
    let p = long_65().await;
    p.order("SELL", 65).await;
    p.price_after(1, 94.0).await;
    assert_eq!(p.sold(OPT), 65, "only the page's");
    p.pass(1, &[("MOCK-1", "SELL", 65, "rejected")]).await;
    p.price_after(4, 93.0).await;
    assert_eq!(p.sold(OPT), 130, "the stop's own beside the rejected one");
}

/// Half is sold by key, then the row is closed before the book has caught up:
/// the Close sells the other half, whether or not the first has filled.
#[tokio::test]
async fn a_close_after_the_sell_key_sells_the_rest_only() {
    for filled in [false, true] {
        let p = holding(130).await;
        p.order("SELL", 65).await;
        if filled {
            p.pass(1, &[("MOCK-1", "SELL", 65, "complete")]).await;
        }
        let (s, b) = p.close(OPT, 130).await;
        assert_eq!(s, StatusCode::OK, "{b}");
        assert_eq!(p.sold(OPT), 130, "filled: {filled}");
    }
}

/// The answer to the Sell is lost. It may be at the broker: the stop sends
/// nothing beside it, a Close is refused, and the order book settles it.
#[tokio::test]
async fn a_sell_without_an_answer_counts_until_the_order_book_settles_it() {
    use openalgo_desktop_lib::brokers::mock::AfterSend;
    let p = long_65().await;
    p.h.mock
        .after_send
        .lock()
        .push_back((AfterSend::Dropped, "open"));
    let (s, b) = p.sends("SELL", 65, stop_5()).await;
    assert_eq!(s, StatusCode::INTERNAL_SERVER_ERROR, "{b}");
    p.price_after(1, 94.0).await;
    assert_eq!(p.sold(OPT), 65, "the stop sold it too");
    let (s, b) = p.close(OPT, 65).await;
    assert_eq!(s, StatusCode::CONFLICT, "{b}");
    assert!(why(&b).contains("was not confirmed"), "{b}");
    p.pass(1, &[("MOCK-1", "SELL", 65, "rejected")]).await;
    p.price_after(4, 93.0).await;
    assert_eq!(p.sold(OPT), 130, "rejected: the stop's again");
}

/// An order that cannot be written down first is not sent.
#[tokio::test]
async fn an_order_that_cannot_be_saved_is_not_sent() {
    let p = long_65().await;
    let refuse = "CREATE TRIGGER full BEFORE UPDATE ON scalping_sl_state
        BEGIN SELECT RAISE(FAIL, 'database or disk is full'); END";
    p.h.ctx
        .sqlite
        .conn()
        .unwrap()
        .execute_batch(refuse)
        .unwrap();
    let (s, b) = p.sends("SELL", 65, stop_5()).await;
    assert_eq!(p.sold(OPT), 0, "{b}");
    assert_eq!(s, StatusCode::SERVICE_UNAVAILABLE, "{b}");
    for w in ["Nothing was sent", "disk"] {
        assert!(why(&b).contains(w), "{b}");
    }
    assert_eq!(b["unannounced"], true, "the page has to say it");
}

// --------------------------------------------- which side gets the stop

/// Getting out by key with the predefined stop on: no stop is put on the
/// other side, not even when the book takes its time.
#[tokio::test]
async fn getting_out_by_key_sets_no_stop_on_the_other_side() {
    let p = long_65().await;
    p.order("SELL", 65).await;
    let filled = [("MOCK-1", "SELL", 65, "complete")];
    for _ in 0..3 {
        p.pass(5, &filled).await;
        assert_eq!(p.stop(), long(95.0), "the book still shows the position");
    }
    p.holds(&[(OPT, 0)]);
    p.pass(5, &filled).await;
    assert_eq!(p.stop(), None);
    p.pass(60, &filled).await;
    assert_eq!(p.stop(), None);
    assert!(p.alerts().is_empty(), "{:?}", p.alerts());
}

/// Turned from 65 long to 65 short: the long's stop stays until the order
/// book, or the position book, shows it, and then the short has its own.
#[tokio::test]
async fn a_turned_position_gets_its_stop_once_it_is_proven() {
    for by_the_order_book in [true, false] {
        let p = long_65().await;
        p.order("SELL", 130).await;
        p.pass(1, &[("MOCK-1", "SELL", 130, "open")]).await;
        assert_eq!(p.stop(), long(95.0), "not filled yet");
        if by_the_order_book {
            p.pass(1, &[("MOCK-1", "SELL", 130, "complete")]).await;
        } else {
            p.holds(&[(OPT, -65)]);
            p.pass(1, &[("MOCK-1", "SELL", 130, "open")]).await;
        }
        assert_eq!(p.stop(), short(105.0), "order book: {by_the_order_book}");
    }
}

/// Adding to a position: its stop stays until the order has filled, and when
/// that order is rejected it stays for good.
#[tokio::test]
async fn adding_replaces_the_stop_only_when_the_order_fills() {
    let levels = json!({"sl": {"value": 5, "unit": "PTS"}, "price": 110});
    for (end, want) in [("complete", 105.0), ("rejected", 95.0)] {
        let p = long_65().await;
        let (s, b) = p.sends("BUY", 65, levels.clone()).await;
        assert_eq!(s, StatusCode::OK, "{b}");
        p.pass(1, &[("MOCK-1", "BUY", 65, "open")]).await;
        assert_eq!(p.stop(), long(95.0), "not filled yet");
        p.pass(1, &[("MOCK-1", "BUY", 65, end)]).await;
        assert_eq!(p.stop(), long(want), "{end}");
    }
}

/// review-page-2, 7: with only a target ticked, adding to a position took the
/// trader's own stop away.
#[tokio::test]
async fn a_target_alone_keeps_the_stop_of_the_same_side() {
    let p = long_65().await;
    let levels = json!({"target": {"value": 10, "unit": "PTS"}, "price": 100});
    p.sends("BUY", 65, levels).await;
    p.pass(1, &[("MOCK-1", "BUY", 65, "complete")]).await;
    assert_eq!(p.stop(), Some(("BUY".into(), 95.0, 110.0)));
}

/// The trader sets a stop from the row while the order fills: theirs stays.
#[tokio::test]
async fn a_stop_the_trader_set_meanwhile_stays() {
    let p = long_65().await;
    p.order("BUY", 65).await;
    let own = json!({"symbol": OPT, "exchange": "NFO", "product": "MIS", "side": "BUY",
        "quantity": 130, "entry_price": 100, "initial_sl": 97, "current_sl": 97});
    let (s, b) = p.post("/scalping/api/sl", own).await;
    assert_eq!(s, StatusCode::OK, "{b}");
    p.pass(1, &[("MOCK-1", "BUY", 65, "complete")]).await;
    assert_eq!(p.stop(), long(97.0));
}

/// Sent with the predefined stop off: nothing is set by it, nor by an exit
/// before it (review-page-3b, 6).
#[tokio::test]
async fn an_order_without_levels_sets_nothing() {
    let p = long_65().await;
    p.order("SELL", 65).await;
    let (s, b) = p.sends("BUY", 65, Value::Null).await;
    assert_eq!(s, StatusCode::OK, "{b}");
    let rows = [
        ("MOCK-1", "SELL", 65, "complete"),
        ("MOCK-2", "BUY", 65, "complete"),
    ];
    p.pass(1, &rows).await;
    p.pass(50, &rows).await;
    assert_eq!(p.stop(), long(95.0));
}

/// The stop was hit and its exit is not filled yet: an entry now would be sold
/// by that stop at once, so it is not sent.
#[tokio::test]
async fn an_entry_beside_the_stops_own_exit_is_refused() {
    let p = long_65().await;
    p.price_after(1, 94.0).await;
    assert_eq!(p.sold(OPT), 65);
    let (s, b) = p.sends("BUY", 65, stop_5()).await;
    assert_eq!(s, StatusCode::CONFLICT, "{b}");
    assert!(why(&b).contains("Nothing was sent"), "{b}");
    assert_eq!(p.sold(OPT), 65, "nothing bought");
}

// ------------------------------------------------- no proof, and a restart

/// The order book cannot be read: after ten seconds the trader is told, once,
/// what to check. The stop comes when the fill is seen, and that is said.
#[tokio::test]
async fn an_order_nobody_can_see_is_told_once_and_still_gets_its_stop() {
    let p = long_65().await;
    p.order("SELL", 130).await;
    *p.h.mock.order_book.lock() = Some(Err("Too many requests".into()));
    let mon = p.h.ctx.scalping.monitor.clone();
    for _ in 0..4 {
        p.h.clock.advance(chrono::Duration::seconds(4));
        p.h.ctx.reconciler.pass().await;
        within(Duration::from_millis(1200), || false).await;
    }
    assert!(
        p.hears(&[OPT, "stop-loss", "order book"]).await,
        "{:?}",
        p.alerts()
    );
    assert_eq!(p.alerts().len(), 1, "{:?}", p.alerts());
    assert_eq!(p.stop(), long(95.0), "never for a side nobody has proved");
    p.pass(1, &[("MOCK-1", "SELL", 130, "complete")]).await;
    assert_eq!(p.stop(), short(105.0));
    assert_eq!(mon.leg_count(), 1);
    assert_eq!(p.alerts().len(), 1, "{:?}", p.alerts());
}

/// OpenAlgo is closed right after the order was accepted: the first pass after
/// the start sets the stop from the row.
#[tokio::test]
async fn a_restart_sets_the_stop_of_an_order_that_filled_meanwhile() {
    let p = long_65().await;
    p.order("SELL", 130).await;
    let mon = p.h.ctx.scalping.monitor.clone();
    mon.stop().await;
    assert_eq!(mon.leg_count(), 0);
    mon.start();
    wait_for(|| mon.leg_count() == 1).await;
    p.pass(1, &[("MOCK-1", "SELL", 130, "complete")]).await;
    assert_eq!(p.stop(), short(105.0));
}

/// The answer to the Sell was lost and OpenAlgo was closed. After the start the
/// order still counts: the stop sells nothing beside it, and once the order
/// book shows it filled, the other side has its stop.
#[tokio::test]
async fn an_order_without_an_answer_still_counts_after_a_restart() {
    use openalgo_desktop_lib::brokers::mock::AfterSend;
    let p = long_65().await;
    let lost = (AfterSend::Dropped, "open");
    p.h.mock.after_send.lock().push_back(lost);
    let (s, b) = p.sends("SELL", 130, stop_5()).await;
    assert_eq!(s, StatusCode::INTERNAL_SERVER_ERROR, "{b}");
    let mon = p.h.ctx.scalping.monitor.clone();
    mon.stop().await;
    mon.start();
    wait_for(|| mon.leg_count() == 1).await;
    p.price_after(1, 94.0).await;
    assert_eq!(p.sold(OPT), 130, "the stop sold beside it");
    assert_eq!(p.stop(), long(95.0));
    p.pass(1, &[("MOCK-1", "SELL", 130, "complete")]).await;
    assert_eq!(p.stop(), short(105.0));
}

/// The same rules in the sandbox, with its own engine: in, more, out by key.
#[tokio::test]
async fn the_sandbox_has_the_same_rules() {
    let p = Page::open().await;
    p.h.analyze(true);
    quote(&p.h, 100.0);
    p.order("BUY", 65).await;
    p.stop_becomes(long(95.0), "in").await;
    p.h.ctx.reconciler.pass().await;
    let levels = json!({"sl": {"value": 2, "unit": "PTS"}, "price": 100});
    p.sends("BUY", 65, levels).await;
    p.h.ctx.reconciler.pass().await;
    p.stop_becomes(long(98.0), "more").await;
    p.order("SELL", 130).await;
    p.h.ctx.reconciler.pass().await;
    p.stop_becomes(None, "out by key").await;
    assert!(p.alerts().is_empty(), "{:?}", p.alerts());
    assert!(placed(&p.h).is_empty(), "nothing went to the broker");
}
