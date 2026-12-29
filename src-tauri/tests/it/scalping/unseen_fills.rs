//! An order of the page has filled and the position book shows it, but
//! OpenAlgo has not seen that fill in the order book yet. Close, Close All and
//! the Close of the Positions page count the order as one that may still fill,
//! so they send less than is held, and none of them says that the position is
//! closed. Against the real app with the mock broker.

use super::closes::Page;
use super::old_stops::why;
use super::server_stop::holding;
use super::*;

const DONE: &str = "complete";
const OPEN: &str = "open";

/// The ways to close a position.
const CLOSES: [&str; 3] = ["F6", "the row", "the Positions page"];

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
    let not_shown = "65 more from your last order is not in the position book yet";
    says("F6", &b, &[not_shown, "65 more may still be open"]);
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
