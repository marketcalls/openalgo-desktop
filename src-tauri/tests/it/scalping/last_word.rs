//! What the trader was told last of the rest of a position is what the stop
//! does for it. Told that the stop still protects 130 of 260, they lean on it:
//! a stop that sends nothing for them says so, also when that came later, and
//! one that protects them again says that too. The review of 28 December,
//! fourth round.

use super::closes::Page;
use super::watched::connect_feed;
use super::*;

const PROTECTS_130: &str = "The stop still protects the other 130";
const NOTHING_MORE: &str = "othing more is sent for this position";
/// What helps when the order was there and has filled: looking for it alone
/// gives the trader no reason to act.
const CLOSE_IT_THERE: &str = "the position is still open, close the position there";

impl M {
    /// Passes without an order book beside a price beyond the stop.
    async fn beyond_in_the_dark(&self, secs: i64) {
        for _ in 0..secs / 5 {
            self.dark_for(5).await;
            self.price_after(0, 94.0).await;
        }
    }

    /// Passes with this order book beside a price beyond the stop.
    async fn beyond_with(&self, secs: i64, rows: &[Value]) {
        for _ in 0..secs / 5 {
            self.clock.advance(chrono::Duration::seconds(5));
            self.order_book(rows.to_vec()).await;
            self.price_after(0, 94.0).await;
        }
    }
}

/// 260 held, no order book, and the answer to a Sell of 130 is lost. It has
/// filled, and the position book shows it only after the trader was told that
/// the stop still protects the other 130. From then on nobody can say whether
/// the order may still take the 130 in the book, so the stop sends nothing for
/// them. The trader is told, before the price is there and when it is.
#[tokio::test]
async fn a_rest_the_stop_does_not_protect_any_more_is_told() {
    let p = Page::open().await;
    // The stop protects only while its prices come.
    let _wire = connect_feed(&p.h).await;
    p.is_long(260).await;
    let mon = &p.h.ctx.scalping.monitor;
    let key = mon.exit_leg("live", OPT, "NFO", "MIS").key();
    let is_watched = || mon.watching(&key).0 == Some(true);
    assert!(within(Duration::from_secs(10), is_watched).await);
    p.blind_pass(5).await;
    p.sells_without_an_answer(130).await;
    p.dark_for(15).await;
    let told = p.hears(&[OPT, "no answer", PROTECTS_130]).await;
    assert!(told, "the book still shows 260: {:?}", p.alerts());
    p.holds(&[(OPT, 130)]);
    p.dark_for(20).await;
    let told = p.hears(&[OPT, "SELL of 130", NOTHING_MORE]).await;
    assert!(told, "the book shows 130: {:?}", p.alerts());
    p.price(94.0).await;
    let words = [OPT, "stop was reached", "SELL of 130", NOTHING_MORE];
    assert!(p.hears(&words).await, "at the hit: {:?}", p.alerts());
    assert_eq!(p.sold(OPT), 130, "nothing is sent beside the Sell");
}

/// The same with a position book that is in time: no message comes before the
/// hit, and the ones at the hit and after 5 and 15 minutes say that nothing
/// more is sent, and what to do when the order has filled.
#[tokio::test]
async fn the_hit_and_the_reminders_say_that_nothing_more_is_sent() {
    let m = monitor();
    *m.gw.net.lock() = 260;
    m.save_stop().await;
    m.dark_for(5).await;
    m.presses("SELL", 130, None).await;
    *m.gw.net.lock() = 130;
    m.beyond_in_the_dark(960).await;
    assert!(m.sent().is_empty(), "nothing is sent beside the Sell");
    for words in [
        "stop was reached",
        "sent 5 minutes ago",
        "sent 15 minutes ago",
    ] {
        let words = [OPT, words, "SELL of 130", NOTHING_MORE, CLOSE_IT_THERE];
        let said = m.heard(0, &words);
        assert_eq!(said, 1, "{words:?}: {:?}", m.alerts.lock());
    }
    assert_eq!(m.heard(0, &["still protects"]), 0, "{:?}", m.alerts.lock());
}

/// A Close in two orders: the answer to the first is lost, so the second does
/// not go out. The first has filled, and the position book shows it, at the
/// latest when the stop is hit and asks for it.
#[tokio::test]
async fn a_hit_beside_a_close_without_an_answer_says_what_is_left_for_the_stop() {
    let f = freeze_chunk();
    for dark in [true, false] {
        let m = monitor();
        *m.gw.net.lock() = 2 * f;
        m.save_stop().await;
        m.gw.script.lock().push_back(Some(UNCERTAIN));
        m.close_row(2 * f).await;
        *m.gw.net.lock() = f;
        if dark {
            m.beyond_in_the_dark(30).await;
        } else {
            m.beyond_with(30, &[]).await;
        }
        assert_eq!(m.sent(), [-f], "dark {dark}");
        let close = format!("Close of {f}");
        let said = m.heard(0, &[OPT, &close, NOTHING_MORE]);
        assert_eq!(said, 1, "dark {dark}: {:?}", m.alerts.lock());
    }
}

/// No answer is lost, and the order book is back. The position before the
/// first order is not known, so the first Sell, which rests, may still take
/// all that the position book shows. The message that the stop still protects
/// 130 came while that book was behind.
#[tokio::test]
async fn a_rest_beside_a_sell_that_rests_is_told_when_it_falls_to_nothing() {
    let m = monitor();
    *m.gw.net.lock() = 260;
    *m.gw.trades_unread.lock() = true;
    m.save_stop().await;
    m.presses_on_a_slow_book("BUY", 130, "E1").await;
    m.dark_for(20).await;
    *m.gw.net.lock() = 390;
    m.presses("SELL", 130, Some("E2")).await;
    m.dark_for(20).await;
    m.presses("SELL", 130, Some("E3")).await;
    m.dark_for(15).await;
    let told = m.alerts.lock().len();
    let said = m.heard(0, &[OPT, "E2", PROTECTS_130]);
    assert_eq!(said, 1, "the book shows 390: {:?}", m.alerts.lock());
    *m.gw.net.lock() = 260;
    let done = |id, action| order_row(id, action, 130, "complete");
    let rests = order_row("E2", "SELL", 130, "open");
    let rows = [done("E1", "BUY"), rests, done("E3", "SELL")];
    m.beyond_with(60, &rows).await;
    assert!(m.sent().is_empty(), "nothing is sent beside the first Sell");
    let said = m.heard(told, &[OPT, "E2", NOTHING_MORE]);
    assert_eq!(said, 1, "{:?}", m.alerts.lock());
}

/// The other way round: told that nothing is sent beside a Sell that may still
/// close all of it, the trader buys as much again. The stop protects what was
/// added, and would sell it beside a Close at the broker.
#[tokio::test]
async fn a_rest_the_stop_protects_again_is_told() {
    let m = monitor();
    *m.gw.net.lock() = 130;
    m.save_stop().await;
    m.presses("SELL", 130, Some("E1")).await;
    m.dark_for(40).await;
    let said = m.heard(0, &[OPT, "E1", "No Close, no stop and no target"]);
    assert_eq!(said, 1, "{:?}", m.alerts.lock());
    m.presses("BUY", 130, Some("E2")).await;
    *m.gw.net.lock() = 260;
    let rests = order_row("E1", "SELL", 130, "open");
    let rows = [rests, order_row("E2", "BUY", 130, "complete")];
    for _ in 0..6 {
        m.clock.advance(chrono::Duration::seconds(5));
        // The page reads its list.
        drop(m.mon.positions("live").await);
        m.order_book(rows.to_vec()).await;
    }
    let said = m.heard(0, &[OPT, "E1", "it protects 130 of the position now"]);
    assert_eq!(said, 1, "{:?}", m.alerts.lock());
    m.price_after(0, 94.0).await;
    assert_eq!(m.sent(), [-130], "as the message says");
}

/// Without a stop it is a Close that sends the rest, or does not any more.
#[tokio::test]
async fn a_rest_without_a_stop_is_told_as_what_a_close_sends() {
    let m = monitor();
    *m.gw.net.lock() = 260;
    m.presses("SELL", 130, None).await;
    m.clock.advance(chrono::Duration::seconds(11));
    m.order_book(vec![]).await;
    let said = m.heard(0, &[OPT, "A Close still sends the other 130"]);
    assert_eq!(said, 1, "{:?}", m.alerts.lock());
    *m.gw.net.lock() = 130;
    for _ in 0..4 {
        m.clock.advance(chrono::Duration::seconds(5));
        // The page reads its list.
        drop(m.mon.positions("live").await);
        m.order_book(vec![]).await;
    }
    let words = [OPT, "SELL of 130", NOTHING_MORE, "a Close sends nothing"];
    assert_eq!(m.heard(0, &words), 1, "{:?}", m.alerts.lock());
}

/// Bought from flat, and the answer to a Sell of a part is lost. The position
/// book was read last before the Buy, so by it nothing is left for the stop.
/// The stop reads it again when it is hit, and sends the rest: the trader is
/// told that, not that nothing is sent, or they would sell it a second time.
#[tokio::test]
async fn the_hit_is_told_by_the_position_book_the_stop_has_just_read() {
    let m = monitor();
    *m.gw.net.lock() = 0;
    m.presses("BUY", 130, Some("E1")).await;
    m.save_stop().await;
    m.presses("SELL", 65, None).await;
    *m.gw.net.lock() = 130;
    m.clock.advance(chrono::Duration::seconds(6));
    let bought = order_row("E1", "BUY", 130, "complete");
    m.order_book(vec![bought]).await;
    m.price_after(0, 94.0).await;
    assert_eq!(m.sent(), [-65], "the rest");
    let words = [OPT, "stop was reached", "SELL of 65"];
    let the_rest = "The stop still protects the other 65";
    let said = m.heard(0, &[words[0], words[1], words[2], the_rest]);
    assert_eq!(said, 1, "{:?}", m.alerts.lock());
    assert_eq!(m.heard(0, &[NOTHING_MORE]), 0, "{:?}", m.alerts.lock());
}

/// A stop of a long is there while the position is short, and a Buy that may
/// close a part of it rests: that stop sends nothing for a short, and no
/// message leans on it.
#[tokio::test]
async fn a_stop_for_the_other_side_is_not_said_to_protect_the_rest() {
    let m = monitor();
    m.save_stop().await;
    *m.gw.net.lock() = -260;
    m.presses("BUY", 130, Some("E1")).await;
    m.dark_for(40).await;
    let told = m.alerts.lock().clone();
    assert_eq!(m.heard(0, &["The stop still protects"]), 0, "{told:?}");
    let said = m.heard(0, &[OPT, "E1", "A Close still sends the other 130"]);
    assert_eq!(said, 1, "{told:?}");
}
