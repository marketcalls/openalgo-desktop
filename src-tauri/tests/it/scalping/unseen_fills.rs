//! An order of the page has filled and the position book shows it, but
//! OpenAlgo has not seen that fill in the order book yet. Close, Close All and
//! the Close of the Positions page count the order as one that may still fill,
//! so they send less than is held, and none of them says that the position is
//! closed. The same when the book has the Sell and not yet the Buy after it,
//! and the row that is closed still shows both. Against the real app with the
//! mock broker.

use super::closes::Page;
use super::leftover::quote;
use super::old_stops::why;
use super::server_stop::holding;
use super::*;

const DONE: &str = "complete";
const OPEN: &str = "open";

/// The ways to close a position.
const CLOSES: [&str; 3] = ["F6", "the row", "the Positions page"];

/// What is said of a part an order has added and the position book lacks.
const NOT_SHOWN: &str = "65 more from your last order is not in the position book yet";

impl Page {
    /// The trader closes the position in one of `CLOSES`; its row shows `row`.
    async fn closes_by(&self, way: &str, row: i64) -> Value {
        let contract = json!({"symbol": OPT, "exchange": "NFO", "product": "MIS"});
        match way {
            "F6" => self.close_all().await.1,
            "the row" => self.close(OPT, row).await.1,
            _ => self.post("/close_position", contract).await.1,
        }
    }

    /// 195 held; 65 are sold by key, which is seen to fill, and bought again,
    /// which is `bought`. The position book has the Sell and not the Buy.
    async fn sold_and_bought_again(bought: &str) -> Self {
        let p = listed(195).await;
        let sold = ("MOCK-1", "SELL", 65, DONE);
        p.order("SELL", 65).await;
        p.pass(1, &[sold]).await;
        p.holds(&[(OPT, 130)]);
        p.order("BUY", 65).await;
        p.pass(1, &[sold, ("MOCK-2", "BUY", 65, bought)]).await;
        p
    }

    /// Close on the row that still shows the 195 there were before: 130 go out,
    /// and it says that 65 more were not closed. They are once the book has
    /// them.
    async fn is_told_what_the_row_still_shows(&self) {
        let b = self.closes_by("the row", 195).await;
        assert_eq!(self.sold(OPT), 130, "195 sold, 65 bought: {b}");
        says("the row", &b, &["130 was sent", NOT_SHOWN]);
        assert_eq!(b["unannounced"], true, "{b}");
        self.holds(&[(OPT, 65)]);
        let filled = [
            ("MOCK-1", "SELL", 65, DONE),
            ("MOCK-2", "BUY", 65, DONE),
            ("MOCK-3", "SELL", 130, DONE),
        ];
        self.pass(2, &filled).await;
        let b = self.closes_by("the row", 65).await;
        assert_eq!(b["status"], "success", "{b}");
        assert_eq!(self.sold(OPT), 195);
    }
}

/// `qty` long with a stop, on the scalping list.
async fn listed(qty: i64) -> Page {
    let p = holding(qty).await;
    p.lists(&[OPT], "live");
    p
}

/// The answer `b` is no success and has all of `words` in it.
fn says(way: &str, b: &Value, words: &[&str]) {
    assert_eq!(b["status"], "error", "{way}: {b}");
    for w in words {
        assert!(why(b).contains(w), "{way}, {w}: {b}");
    }
}

/// 195 held and 65 sold by key: that has filled, and the position book shows
/// the 130 that are left. A Close sends 65 of them, as the order may still be
/// open as far as OpenAlgo knows, and says that 65 more may stay open. Pressed
/// again once the fill was seen, it sends those.
#[tokio::test]
async fn a_close_says_what_a_fill_it_has_not_seen_leaves_open() {
    for way in CLOSES {
        let p = listed(195).await;
        p.order("SELL", 65).await;
        p.pass(1, &[("MOCK-1", "SELL", 65, OPEN)]).await;
        p.holds(&[(OPT, 130)]);
        let b = p.closes_by(way, 130).await;
        assert_eq!(p.sold(OPT), 130, "{way}: {b}");
        let told = ["65 was sent", "65 more may still be open", "MOCK-1"];
        says(way, &b, &told);
        says(way, &b, &["Press Close again in a few seconds"]);
        p.holds(&[(OPT, 65)]);
        let filled = ["MOCK-1", "MOCK-2"].map(|id| (id, "SELL", 65, DONE));
        p.pass(1, &filled).await;
        let b = p.closes_by(way, 65).await;
        assert_eq!(b["status"], "success", "{way}: {b}");
        assert_eq!(p.sold(OPT), 195, "{way}");
    }
}

/// The same orders with a position book that is from before the Sell: what the
/// Close does not send is what the Sell sells, so nothing stays open.
#[tokio::test]
async fn a_close_is_whole_when_the_open_order_takes_the_rest() {
    for way in CLOSES {
        let p = listed(195).await;
        p.order("SELL", 65).await;
        p.pass(1, &[("MOCK-1", "SELL", 65, OPEN)]).await;
        let b = p.closes_by(way, 195).await;
        assert_eq!(b["status"], "success", "{way}: {b}");
        assert_eq!(p.sold(OPT), 195, "{way}");
    }
}

/// 130 held, 65 sold and bought again by key, and the fill of the Buy was not
/// seen. The position book shows 130, as it did before both. Whether it has
/// them already or not, 65 stay open beside the 65 that are sent.
#[tokio::test]
async fn a_close_says_what_a_buy_it_has_not_seen_leaves_open() {
    for sale in [OPEN, DONE] {
        for way in CLOSES {
            let p = listed(130).await;
            p.order("SELL", 65).await;
            let sold = ("MOCK-1", "SELL", 65, sale);
            p.pass(1, &[sold]).await;
            p.order("BUY", 65).await;
            p.pass(1, &[sold, ("MOCK-2", "BUY", 65, OPEN)]).await;
            let b = p.closes_by(way, 130).await;
            assert_eq!(p.sold(OPT), 65, "{way}, {sale}: 130 sold, 65 bought, {b}");
            let told = ["65 was sent", "65 more may still be open", "MOCK-2"];
            says(way, &b, &told);
        }
    }
}

/// 130 held and half of it sold by key: the position book shows the other
/// half, and the Close sends nothing beside the order that may still fill. It
/// does not say that this order closes the position.
#[tokio::test]
async fn a_close_that_sends_nothing_says_that_a_part_may_stay_open() {
    for way in CLOSES {
        let p = listed(130).await;
        p.order("SELL", 65).await;
        p.pass(1, &[("MOCK-1", "SELL", 65, OPEN)]).await;
        p.holds(&[(OPT, 65)]);
        let b = p.closes_by(way, 65).await;
        assert_eq!(p.sold(OPT), 65, "{way}: {b}");
        says(way, &b, &["Nothing was sent", "MOCK-1"]);
        says(way, &b, &["then 65 stays open", "again in a few seconds"]);
        assert!(!why(&b).contains("not filled yet"), "{way}: {b}");
        p.pass(1, &[("MOCK-1", "SELL", 65, DONE)]).await;
        let b = p.closes_by(way, 65).await;
        assert_eq!(b["status"], "success", "{way}: {b}");
        assert_eq!(p.sold(OPT), 130, "{way}");
    }
}

/// The position book has the Sell and not yet the Buy after it: 130 of the 195
/// stay open beside the 65 that F6 sends, and it says both parts.
#[tokio::test]
async fn close_all_says_both_what_it_held_back_and_what_is_not_shown() {
    let p = listed(195).await;
    p.order("SELL", 65).await;
    p.order("BUY", 65).await;
    let open = [("MOCK-1", "SELL", 65, OPEN), ("MOCK-2", "BUY", 65, OPEN)];
    p.pass(1, &open).await;
    p.holds(&[(OPT, 130)]);
    let b = p.closes_by("F6", 130).await;
    assert_eq!(p.sold(OPT), 65, "130 sold, 65 bought: {b}");
    says("F6", &b, &[NOT_SHOWN, "65 more may still be open"]);
}

/// The position book did not answer in time before the Sell, so nobody knows
/// whether it shows that order: the part that is held back for it may be open.
#[tokio::test]
async fn a_close_says_what_it_holds_back_when_the_position_before_is_not_known() {
    for way in CLOSES {
        let p = listed(195).await;
        let slow = p.hold_positions();
        p.order("SELL", 65).await;
        slow.release.notify_one();
        p.holds(&[(OPT, 130)]);
        p.pass(1, &[("MOCK-1", "SELL", 65, OPEN)]).await;
        let b = p.closes_by(way, 130).await;
        assert_eq!(p.sold(OPT), 130, "{way}: {b}");
        let told = ["65 was sent", "65 more may still be open"];
        says(way, &b, &told);
        says(way, &b, &["Press Close again in half a minute"]);
    }
}

/// The order book cannot be read, so no fill is seen for half a minute: the
/// answer names that cause and how long it takes. The rest goes then.
#[tokio::test]
async fn a_close_without_an_order_book_says_what_may_stay_open() {
    let p = listed(195).await;
    p.order("SELL", 65).await;
    p.blind_pass(1).await;
    p.holds(&[(OPT, 130)]);
    let b = p.closes_by("F6", 130).await;
    assert_eq!(p.sold(OPT), 130, "{b}");
    let told = ["65 was sent", "65 more may still be open"];
    says("F6", &b, &told);
    let cause = ["order book cannot be read", "again in half a minute"];
    says("F6", &b, &cause);
    p.holds(&[(OPT, 65)]);
    for _ in 0..8 {
        p.blind_pass(5).await;
    }
    let b = p.closes_by("F6", 65).await;
    assert_eq!(b["status"], "success", "{b}");
    assert_eq!(p.sold(OPT), 195);
}

/// 195 held, 65 sold and bought again within seconds. The page read its list
/// before the position book had the Sell, so its row is right again; the book
/// has the Sell by now, but not the Buy, whose fill was not seen yet. Close on
/// the row sold 130 and answered with a success, and 65 stayed open.
#[tokio::test]
async fn a_row_that_shows_more_than_the_book_says_what_was_not_closed() {
    let p = Page::sold_and_bought_again(OPEN).await;
    p.is_told_what_the_row_still_shows().await;
}

/// The same when OpenAlgo has seen the Buy fill.
#[tokio::test]
async fn a_row_says_what_was_not_closed_of_a_buy_that_was_seen_to_fill() {
    let p = Page::sold_and_bought_again(DONE).await;
    p.is_told_what_the_row_still_shows().await;
}

/// The same for a short: 65 are bought back and sold again.
#[tokio::test]
async fn a_row_of_a_short_says_what_was_not_closed() {
    let p = Page::open().await;
    quote(&p.h, 100.0);
    p.holds(&[(OPT, -195)]);
    p.lists(&[OPT], "live");
    let bought = ("MOCK-1", "BUY", 65, DONE);
    p.order("BUY", 65).await;
    p.pass(1, &[bought]).await;
    p.holds(&[(OPT, -130)]);
    p.order("SELL", 65).await;
    p.pass(1, &[bought, ("MOCK-2", "SELL", 65, OPEN)]).await;
    let row = json!({"symbol": OPT, "exchange": "NFO", "product": "MIS",
        "action": "BUY", "quantity": 195});
    let (_, b) = p.post("/scalping/api/close_leg", row).await;
    assert_eq!(p.sold(OPT), -130, "195 bought, 65 sold: {b}");
    says("a short", &b, &["130 was sent", NOT_SHOWN]);
}

/// The Sell has not been seen to fill either: 65 are held back for it, and the
/// row shows 65 more that the book does not. Both are said.
#[tokio::test]
async fn a_row_says_both_what_was_held_back_and_what_is_not_shown() {
    let p = listed(195).await;
    p.order("SELL", 65).await;
    p.order("BUY", 65).await;
    let open = [("MOCK-1", "SELL", 65, OPEN), ("MOCK-2", "BUY", 65, OPEN)];
    p.pass(1, &open).await;
    p.holds(&[(OPT, 130)]);
    let b = p.closes_by("the row", 195).await;
    assert_eq!(p.sold(OPT), 65, "130 sold, 65 bought: {b}");
    let told = ["65 was sent", "65 more may still be open", NOT_SHOWN];
    says("the row", &b, &told);
}

/// The row was read again and shows what the book does: all that it asked for
/// is sent, and that is a success. A Close of a row is for what the row shows.
#[tokio::test]
async fn a_row_that_shows_what_the_book_does_is_closed() {
    for bought in [OPEN, DONE] {
        let p = Page::sold_and_bought_again(bought).await;
        let b = p.closes_by("the row", 130).await;
        assert_eq!(b["status"], "success", "{bought}: {b}");
        assert_eq!(p.sold(OPT), 130, "{bought}: 195 sold, 65 bought");
    }
}

/// The row shows more than the book because a part was sold, and nothing was
/// bought since: what the book shows is all there is.
#[tokio::test]
async fn a_row_from_before_a_sell_is_closed() {
    let p = listed(195).await;
    p.order("SELL", 65).await;
    p.pass(1, &[("MOCK-1", "SELL", 65, DONE)]).await;
    p.holds(&[(OPT, 130)]);
    let b = p.closes_by("the row", 195).await;
    assert_eq!(b["status"], "success", "{b}");
    assert_eq!(p.sold(OPT), 195);
}

/// 130 held, a Close of 65 rests, and 65 were bought: the position book went
/// to 195 and is back at 130, as the Close has filled, which OpenAlgo has not
/// seen. The 65 that stay open are in the book, so no Close says that they are
/// not: it names the order that may have filled.
#[tokio::test]
async fn a_part_the_book_may_have_already_is_not_said_to_be_missing_from_it() {
    for way in CLOSES {
        let p = listed(130).await;
        p.sells_by("Close", 65).await;
        p.order("BUY", 65).await;
        let rows = [("MOCK-1", "SELL", 65, OPEN), ("MOCK-2", "BUY", 65, DONE)];
        p.pass(1, &rows).await;
        let b = p.closes_by(way, 195).await;
        assert_eq!(p.sold(OPT), 65, "{way}: 130 sold, 65 bought, {b}");
        let told = ["65 was sent", "65 more may still be open", "MOCK-1"];
        says(way, &b, &told);
        assert!(!why(&b).contains(NOT_SHOWN), "{way}: {b}");
    }
}

/// The same with a Sell whose answer was lost, for the row that shows it: 260
/// were held and the book is at 195. The 65 that are held back for the Sell are
/// said once.
#[tokio::test]
async fn a_row_from_before_a_sell_without_an_answer_says_its_part_once() {
    use openalgo_desktop_lib::brokers::mock::AfterSend;
    let p = listed(195).await;
    p.order("BUY", 65).await;
    p.pass(1, &[("MOCK-1", "BUY", 65, DONE)]).await;
    let lost = (AfterSend::Dropped, OPEN);
    p.h.mock.after_send.lock().push_back(lost);
    let (s, b) = p.sends("SELL", 65, Value::Null).await;
    assert_eq!(s, StatusCode::INTERNAL_SERVER_ERROR, "{b}");
    let b = p.closes_by("the row", 260).await;
    assert_eq!(p.sold(OPT), 130, "195 sold, 65 bought: {b}");
    says("the row", &b, &["130 was sent", "65 more may be closed by"]);
    assert!(!why(&b).contains(NOT_SHOWN), "{b}");
}

/// 130 bought and 65 sold by key, both filled, and the position book shows
/// nothing yet: F6 says that 65 may be open, and does not call that the size of
/// the Buy.
#[tokio::test]
async fn what_two_orders_leave_is_not_the_size_of_the_buy() {
    let p = Page::open().await;
    p.lists(&[OPT], "live");
    p.holds(&[]);
    p.order("BUY", 130).await;
    let bought = ("MOCK-1", "BUY", 130, DONE);
    p.pass(1, &[bought]).await;
    p.order("SELL", 65).await;
    p.pass(1, &[bought, ("MOCK-2", "SELL", 65, DONE)]).await;
    let b = p.closes_by("F6", 0).await;
    says("F6", &b, &["65 from your last orders", "has just filled"]);
    assert!(!why(&b).contains("Your Buy of 65"), "{b}");
    assert_eq!(p.sold(OPT), 65 - 130, "nothing more: {b}");
}
