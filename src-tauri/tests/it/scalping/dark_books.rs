//! The broker's order book cannot be read, so nobody sees what became of an
//! order: what the position book settles in its place, and what the trader is
//! told of a stop that sends nothing meanwhile. The first findings of the
//! review of 28 December, against the real app with the mock broker.

use super::behind_books::WAYS;
use super::closes::Page;
use super::leftover::quote;
use super::old_stops::why;
use super::server_stop::{long, long_65, short, stop_5};
use super::*;
use openalgo_desktop_lib::brokers::mock::AfterSend;

const DONE: &str = "complete";

impl Page {
    /// `secs` of passes without an order book, one every five seconds.
    pub(super) async fn dark_for(&self, secs: i64) {
        for _ in 0..secs / 5 {
            self.blind_pass(5).await;
        }
    }

    /// The next order is sent, and its answer is lost on the way back.
    pub(super) fn loses_an_answer(&self) {
        let lost = (AfterSend::Dropped, "open");
        self.h.mock.after_send.lock().push_back(lost);
    }

    /// The Sell key's order, whose answer is lost on the way back.
    pub(super) async fn sells_without_an_answer(&self, quantity: i64) {
        self.loses_an_answer();
        let (s, b) = self.sends("SELL", quantity, stop_5()).await;
        assert!(!s.is_success(), "{b}");
    }

    /// The stop as the page lists it.
    pub(super) async fn listed(&self) -> Value {
        let (cookie, csrf) = session(&self.h);
        let get = req(
            Method::GET,
            "/scalping/api/sl",
            None,
            Some(&cookie),
            Some(&csrf),
        );
        let (s, b) = call(&self.h, get).await;
        assert_eq!(s, StatusCode::OK, "{b}");
        b["data"][0].clone()
    }
}

/// Finding 1: out with a Close and in again 5 or 25 seconds later. Both have
/// filled, and the trade book shows it: the new position can be closed, and
/// its stop sells it.
#[tokio::test]
async fn in_again_soon_after_a_close_can_be_sold_after_half_a_minute() {
    for way in WAYS {
        for pause in [5, 25] {
            let p = long_65().await;
            p.lists(&[OPT], "live");
            p.sells_by("Close", 65).await;
            p.holds(&[(OPT, 0)]);
            p.dark_for(pause).await;
            p.order("BUY", 65).await;
            p.holds(&[(OPT, 65)]);
            p.trades(&[("MOCK-1", "T1", "SELL", 65), ("MOCK-2", "T2", "BUY", 65)]);
            p.dark_for(40).await;
            assert_eq!(p.stop(), long(95.0), "{way}, in after {pause} s");
            p.sells_by(way, 65).await;
            assert_eq!(p.sold(OPT), 65, "{way}, in after {pause} s");
        }
    }
}

/// Finding 1, nothing held and no order book from the start: in, out, and in
/// again two minutes later. The trade book shows that the first two are over
/// by then, and the stop of the new position sells it at once.
#[tokio::test]
async fn in_and_out_in_the_dark_does_not_hold_the_next_position_up() {
    for way in WAYS {
        let p = Page::open().await;
        quote(&p.h, 100.0);
        p.lists(&[OPT], "live");
        p.holds(&[]);
        p.order("BUY", 65).await;
        p.holds(&[(OPT, 65)]);
        p.dark_for(5).await;
        p.sells_by("Close", 65).await;
        p.holds(&[(OPT, 0)]);
        p.trades(&[("MOCK-1", "T1", "BUY", 65), ("MOCK-2", "T2", "SELL", 65)]);
        p.dark_for(120).await;
        assert_eq!(p.stop(), None, "{way}: flat");
        p.order("BUY", 65).await;
        p.holds(&[(OPT, 65)]);
        p.dark_for(5).await;
        p.sells_by(way, 65).await;
        assert_eq!(p.sold(OPT), 0, "{way}: 130 bought, 130 sold");
    }
}

/// Finding 1: nothing says whether the Close has filled, and the stop on the
/// row sends nothing beside it. The trader is told so within half a minute, on
/// the row and as a message, also when the position was opened in the dark;
/// and a second Close names the Close, not the Buy that opened the position.
#[tokio::test]
async fn a_stop_that_is_held_back_in_the_dark_says_so() {
    let p = Page::open().await;
    quote(&p.h, 100.0);
    p.holds(&[]);
    p.order("BUY", 65).await;
    p.holds(&[(OPT, 65)]);
    p.dark_for(5).await;
    p.stop_becomes(long(95.0), "accepted").await;
    p.sells_by("Close", 65).await;
    p.dark_for(35).await;
    let told = p
        .hears(&[OPT, "MOCK-2", "No Close, no stop and no target"])
        .await;
    assert!(told, "{:?}", p.alerts());
    let row = p.listed().await;
    let waits_for = row["waits_for"].as_str().unwrap_or_default();
    assert!(waits_for.contains("MOCK-2"), "{row}");
    let (s, b) = p.close(OPT, 65).await;
    assert_eq!(s, StatusCode::CONFLICT, "{b}");
    assert!(why(&b).contains("MOCK-2 (your Close)"), "{b}");
    assert_eq!(p.sold(OPT), 0, "65 bought, 65 sold");
}

/// Finding 1: the stop that is there cannot act while the earlier Close may
/// still fill, so the message about the new order does not lean on it.
#[tokio::test]
async fn a_late_stop_is_not_said_to_be_covered_by_one_that_cannot_act() {
    let p = long_65().await;
    p.sells_by("Close", 65).await;
    p.holds(&[(OPT, 0)]);
    p.dark_for(5).await;
    p.order("BUY", 65).await;
    p.holds(&[(OPT, 65)]);
    p.dark_for(15).await;
    let told = p
        .hears(&["predefined stop-loss is not set", "MOCK-1"])
        .await;
    assert!(told, "{:?}", p.alerts());
    let all = p.alerts().join("\n");
    assert!(!all.contains("stays as it is"), "{all}");
}

/// Finding 2: the answer to the Sell key's order is lost and the order book
/// cannot be read. The stop sends nothing beside it, so the trader is told:
/// after ten seconds, and at once when the price is beyond the stop. The order
/// is on the Health page, and once the order book is back without it, it can
/// be marked as not placed and the stop sells the position.
#[tokio::test]
async fn a_lost_sell_that_holds_the_stop_back_in_the_dark_is_told() {
    for beyond in [false, true] {
        let p = long_65().await;
        p.sells_without_an_answer(65).await;
        let before = p.sold(OPT);
        p.dark_for(if beyond { 5 } else { 15 }).await;
        if beyond {
            p.price(94.0).await;
            let told = p.hears(&[OPT, "stop was reached", "SELL of 65"]).await;
            assert!(told, "beyond the stop: {:?}", p.alerts());
        } else {
            let told = p.hears(&[OPT, "no answer", "no stop"]).await;
            assert!(told, "{:?}", p.alerts());
            let row = p.listed().await;
            let waits_for = row["waits_for"].as_str().unwrap_or_default();
            assert!(waits_for.contains("SELL of 65"), "{row}");
        }
        p.dark_for(30).await;
        let held = p.h.ctx.reconciler.held_orders();
        assert_eq!(held.len(), 1, "on the Health page");
        assert!(
            held[0].message.contains("cannot be read"),
            "{}",
            held[0].message
        );
        for _ in 0..6 {
            p.pass(5, &[]).await;
        }
        let held = p.h.ctx.reconciler.held_orders();
        assert!(
            held[0].message.contains("did not find it"),
            "{}",
            held[0].message
        );
        assert_eq!(p.sold(OPT), before, "nothing is sent beside it");
        let marked =
            p.h.ctx
                .reconciler
                .confirm_not_placed(&held[0].owner, &held[0].id);
        assert_eq!(marked.await, Ok(()));
        p.price_after(1, 94.0).await;
        assert_eq!(p.sold(OPT) - before, 65, "beyond the stop: {beyond}");
    }
}

/// Finding 4: a Sell that fills on nothing held opens a short. While the order
/// book cannot be read, a position book at zero only says that it has not
/// filled yet: the short has its stop when it does.
#[tokio::test]
async fn an_order_that_opens_a_short_in_the_dark_gets_its_stop() {
    let p = long_65().await;
    p.order("SELL", 65).await;
    p.pass(1, &[("MOCK-1", "SELL", 65, DONE)]).await;
    p.blind_pass(2).await;
    p.order("SELL", 65).await;
    p.holds(&[(OPT, 0)]);
    p.dark_for(40).await;
    p.holds(&[(OPT, -65)]);
    p.dark_for(40).await;
    p.stop_becomes(short(105.0), "65 short").await;
}
