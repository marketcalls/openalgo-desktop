//! What the stop does and what the trader is told of it come from one rule:
//! a stop that sends nothing names the order it waits for, on the row and in
//! a message, also when nobody knows what was held before the first order.
//! And no order is sent beside one that may still fill. The review of 28
//! December, second reading.

use super::server_stop::long_65;
use super::*;
use openalgo_desktop_lib::scalping::monitor::{Answer, NewOrder};

const PROTECTS_THE_REST: &str = "The stop still protects the other 65";

impl M {
    /// A key pressed on the page: the broker accepts it as `id`, or its
    /// answer is lost.
    pub(super) async fn presses(&self, action: &str, quantity: i64, id: Option<&str>) {
        let leg = self.mon.exit_leg("live", OPT, "NFO", "MIS");
        let order = NewOrder {
            action: action.into(),
            quantity,
            levels: None,
        };
        let placing = self.mon.begin_order(&leg, order).await.unwrap();
        let answer = match id {
            Some(id) => Answer::Accepted(Some(id)),
            None => Answer::Unconfirmed(None),
        };
        placing.answered(answer).await;
    }

    /// The same while the position book takes longer than the half second an
    /// order waits for it: what was held before it is not known.
    pub(super) async fn presses_on_a_slow_book(&self, action: &str, quantity: i64, id: &str) {
        let slow = self.gw.gate();
        self.presses(action, quantity, Some(id)).await;
        self.gw.release();
        slow.notify_waiters();
        let record = self.mon.exit_attempt("live", OPT, "NFO", "MIS");
        assert!(record.is_some_and(|a| a.net0_unknown), "not known before");
    }

    /// `secs` of passes without an order book, one every five seconds.
    pub(super) async fn dark_for(&self, secs: i64) {
        for _ in 0..secs / 5 {
            self.clock.advance(chrono::Duration::seconds(5));
            self.mon.order_book_unread(RunMode::Live).await;
            self.mon.sync().await;
        }
    }

    /// The order the row says the stop waits for.
    fn row(&self) -> String {
        let leg = self.mon.exit_leg("live", OPT, "NFO", "MIS");
        self.mon.waits_for(&leg.key()).unwrap_or_default()
    }

    /// The messages from the `from`th on, that name each of `words`.
    pub(super) fn heard(&self, from: usize, words: &[&str]) -> usize {
        let told = self.alerts.lock();
        let named = told.iter().skip(from);
        named
            .filter(|t| words.iter().all(|w| t.contains(w)))
            .count()
    }
}

/// Finding 2: 65 long with a stop, and Sell 65 pressed while the position book
/// is slow. The order is accepted and rests, and the price is beyond the stop
/// for five minutes. The stop sent nothing beside it and said nothing at all.
#[tokio::test]
async fn a_stop_behind_a_sell_on_a_position_not_known_says_so() {
    let p = long_65().await;
    let slow = p.hold_positions();
    p.order("SELL", 65).await;
    slow.release.notify_one();
    let monitor = p.h.ctx.scalping.monitor.clone();
    let record = monitor.exit_attempt("live", OPT, "NFO", "MIS");
    assert!(record.is_some_and(|a| a.net0_unknown), "not known before");
    for _ in 0..30 {
        p.pass(5, &[("MOCK-1", "SELL", 65, "open")]).await;
        p.price_after(5, 90.0).await;
    }
    assert_eq!(p.sold(OPT), 65, "nothing is sent beside it");
    let told = p.hears(&[OPT, "MOCK-1", "beyond the stop"]).await;
    assert!(told, "{:?}", p.alerts());
    let row = p.listed().await;
    let waits_for = row["waits_for"].as_str().unwrap_or_default();
    assert!(waits_for.contains("MOCK-1"), "{row}");
}

/// The same, and what is said a moment later of the stop that came with the
/// Sell: it is not set yet. On every page and on the Health page that message
/// takes the place of the one before it, so it does not say that the stop that
/// is there stays as it is, which sends nothing while the Sell may still fill.
#[tokio::test]
async fn the_word_on_the_new_stop_says_that_the_one_there_waits() {
    let p = long_65().await;
    let slow = p.hold_positions();
    p.order("SELL", 65).await;
    slow.release.notify_one();
    p.pass(5, &[("MOCK-1", "SELL", 65, "open")]).await;
    p.price_after(6, 90.0).await;
    let not_set = "predefined stop-loss is not set";
    for words in ["beyond the stop", not_set] {
        assert!(p.hears(&[OPT, words]).await, "{words}: {:?}", p.alerts());
    }
    let told = p.notices.needing_the_trader();
    let last: Vec<_> = told.iter().filter(|text| text.contains(not_set)).collect();
    let [last] = last[..] else {
        panic!("told once: {told:#?}");
    };
    let waits = "No stop and no target on this contract sends anything while order MOCK-1 may still close the position";
    assert!(last.contains(waits), "{last}");
    assert!(!last.contains("stays as it is"), "{last}");
    assert_eq!(p.sold(OPT), 65, "nothing is sent beside it");
}

/// Finding 2: bought from flat while the position book is slow, sold with a
/// Close, and bought again two minutes later, with an order book that cannot
/// be read. Nothing says whether the Close has filled, so the stop sends
/// nothing beside it: the row says so, and the trader is told once more, for
/// the message came while nothing was held.
#[tokio::test]
async fn a_new_position_behind_an_order_nobody_can_see_is_told_anew() {
    let m = monitor();
    *m.gw.net.lock() = 0;
    *m.gw.trades_unread.lock() = true;
    m.presses_on_a_slow_book("BUY", 65, "E1").await;
    *m.gw.net.lock() = 65;
    m.dark_for(5).await;
    m.save_stop().await;
    assert_eq!(m.close_row(65).await, "sent 65");
    *m.gw.net.lock() = 0;
    m.dark_for(120).await;
    let told = m.alerts.lock().len();
    m.presses("BUY", 65, Some("E2")).await;
    *m.gw.net.lock() = 65;
    m.save_stop().await;
    for _ in 0..12 {
        m.dark_for(5).await;
        m.price_after(0, 94.0).await;
    }
    assert_eq!(m.sent(), [-65], "the Close may still fill");
    assert!(m.row().contains("X1"), "the row says: {}", m.row());
    let anew = m.heard(told, &[OPT, "X1"]);
    assert_eq!(anew, 1, "{:?}", m.alerts.lock());
}

/// Finding 3: 130 held, and an order that may have closed 65 of them. The stop
/// goes on with the other 65, so no message says that nothing is sent. It says
/// so of an order for all of the position.
#[tokio::test]
async fn a_message_says_what_the_stop_still_protects() {
    for held in [130, 65] {
        for trouble in ["no answer", "no answer, price beyond", "no order book"] {
            let m = monitor();
            *m.gw.net.lock() = held;
            m.save_stop().await;
            let id = (trouble == "no order book").then_some("E1");
            m.presses("SELL", 65, id).await;
            match trouble {
                "no answer" => {
                    m.clock.advance(chrono::Duration::seconds(11));
                    m.order_book(vec![]).await;
                }
                "no order book" => m.dark_for(40).await,
                _ => m.price_after(6, 94.0).await,
            }
            let told = m.alerts.lock().clone();
            let of_a_part = m.heard(0, &[OPT, PROTECTS_THE_REST]);
            let nothing_is_sent = m.heard(0, &["no Close, no stop and no target"]);
            let nothing_is_sent =
                nothing_is_sent + m.heard(0, &["No Close, no stop and no target"]);
            if held == 130 {
                assert_eq!(of_a_part, 1, "{trouble}: {told:?}");
                assert_eq!(nothing_is_sent, 0, "{trouble}: {told:?}");
            } else {
                assert_eq!(of_a_part, 0, "{trouble}: {told:?}");
                assert!(!told.is_empty(), "{trouble}");
            }
        }
    }
}

/// Finding 1, the reviewer's sequences: a Buy that comes to nothing, before or
/// after the exit it stands beside, does not make that exit look filled. The
/// position book shows the 65 for a minute, and nothing is sold again.
#[tokio::test]
async fn a_buy_that_came_to_nothing_releases_no_exit() {
    for by_the_stop in [true, false] {
        for buy_first in [true, false] {
            for trades_unread in [true, false] {
                let m = monitor();
                *m.gw.trades_unread.lock() = trades_unread;
                m.save_stop().await;
                m.dark_for(5).await;
                if buy_first {
                    m.presses("BUY", 65, Some("E1")).await;
                }
                if by_the_stop {
                    m.price_after(1, 94.0).await;
                } else {
                    m.close_row(65).await;
                }
                if !buy_first {
                    // Beyond the stop the key sends nothing.
                    m.price_after(1, 99.0).await;
                    m.presses("BUY", 65, Some("E1")).await;
                }
                for _ in 0..12 {
                    m.dark_for(5).await;
                    m.price_after(0, 94.0).await;
                    m.close_row(65).await;
                }
                let how = format!(
                    "by the stop: {by_the_stop}, the Buy first: {buy_first}, trade book gone: {trades_unread}"
                );
                assert_eq!(m.sent(), [-65], "{how}");
            }
        }
    }
}

/// Finding 1: 260 held, Sell 130 fills 65 and rests, Buy 130 fills 65 and is
/// rejected. The position book shows 260 throughout. 195 may be sold beside
/// the 65 that are still being sold, and not the 260 a Close asks for.
#[tokio::test]
async fn orders_that_filled_in_part_are_not_sold_beside() {
    for trades_unread in [true, false] {
        let m = monitor();
        *m.gw.net.lock() = 260;
        m.save_stop().await;
        m.presses("SELL", 130, Some("E1")).await;
        m.presses("BUY", 130, Some("E2")).await;
        let trade = |order: &str, action: &str| {
            json!({"orderid": order, "tradeid": order, "symbol": OPT, "exchange": "NFO",
                "product": "MIS", "action": action, "quantity": 130, "fill": 65})
        };
        *m.gw.trades.lock() = vec![trade("E1", "SELL"), trade("E2", "BUY")];
        *m.gw.trades_unread.lock() = trades_unread;
        m.dark_for(60).await;
        m.close_row(260).await;
        m.price_after(1, 94.0).await;
        let sold: i64 = m.sent().iter().map(|q| -q).sum();
        assert!(sold <= 195, "trade book gone: {trades_unread}, sold {sold}");
    }
}
