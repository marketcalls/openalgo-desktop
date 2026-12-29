//! Sequences of orders the page's own count of a position got wrong
//! (review-page-2 and review-page-3b), now decided by the server from the
//! leg's record: the stop is on the side held at the end, and nothing false
//! is told.

use super::closes::Page;
use super::leftover::quote;
use super::server_stop::{holding, long, long_65, short, stop_5, Stop};
use super::*;

/// What is held at first, with a stop at 95 when it is; the page's orders,
/// each with the price it was sent at; and what the order book then shows of
/// them, four seconds apart.
struct Sequence {
    name: &'static str,
    held: i64,
    orders: &'static [(&'static str, i64, i64)],
    book: &'static [&'static [&'static str]],
    left: i64,
    stop: Option<Stop>,
}

const DONE: &str = "complete";
const OPEN: &str = "open";

fn sequences() -> Vec<Sequence> {
    let row = |name, held, orders, book, left, stop| Sequence {
        name,
        held,
        orders,
        book,
        left,
        stop,
    };
    let out_and_in: &[_] = &[("SELL", 65, 100), ("BUY", 130, 110)];
    let buy_sell: &[_] = &[("BUY", 65, 100), ("SELL", 65, 100)];
    let sell_buy: &[_] = &[("SELL", 65, 100), ("BUY", 65, 100)];
    let two_buys: &[_] = &[("BUY", 65, 100), ("BUY", 65, 110)];
    vec![
        row(
            "out and in, filled together",
            65,
            out_and_in,
            &[&[DONE, DONE]],
            130,
            long(105.0),
        ),
        row(
            "out and in, the entry first",
            65,
            out_and_in,
            &[&[OPEN, DONE], &[DONE, DONE]],
            130,
            long(105.0),
        ),
        row(
            "out and in, the exit rejected",
            65,
            out_and_in,
            &[&["rejected", DONE]],
            195,
            long(105.0),
        ),
        row(
            "out and in, the entry rejected",
            65,
            out_and_in,
            &[&[DONE, "rejected"]],
            0,
            None,
        ),
        row(
            "two Sells turn a long",
            65,
            &[("SELL", 65, 100), ("SELL", 65, 90)],
            &[&[DONE, OPEN], &[DONE, DONE]],
            -65,
            short(95.0),
        ),
        row(
            "two Buys, the later one first",
            0,
            two_buys,
            &[&[OPEN, DONE], &[DONE, DONE]],
            130,
            long(105.0),
        ),
        row(
            "two Buys, the second rejected",
            0,
            two_buys,
            &[&[DONE, "rejected"]],
            65,
            long(95.0),
        ),
        // review-page-3b, 2: both stay open longer than the page waited.
        row(
            "Buy and Sell, only the Sell",
            0,
            buy_sell,
            &[&[OPEN, OPEN], &[OPEN, OPEN], &[OPEN, OPEN], &[OPEN, DONE]],
            -65,
            short(105.0),
        ),
        row(
            "Buy and Sell, only the Buy",
            0,
            buy_sell,
            &[&[OPEN, OPEN], &[OPEN, OPEN], &[OPEN, OPEN], &[DONE, OPEN]],
            65,
            long(95.0),
        ),
        row(
            "Sell and Buy, only the Buy",
            0,
            sell_buy,
            &[&[OPEN, OPEN], &[OPEN, OPEN], &[OPEN, OPEN], &[OPEN, DONE]],
            65,
            long(95.0),
        ),
        row(
            "Sell and Buy, only the Sell",
            0,
            sell_buy,
            &[&[OPEN, OPEN], &[OPEN, OPEN], &[OPEN, OPEN], &[DONE, OPEN]],
            -65,
            short(105.0),
        ),
    ]
}

/// The position book is one pass behind the order book, as it is at a broker.
async fn runs(q: &Sequence) -> Page {
    let p = if q.held == 0 {
        let p = Page::open().await;
        quote(&p.h, 100.0);
        p.holds(&[]);
        p
    } else {
        holding(q.held).await
    };
    for &(action, qty, price) in q.orders {
        let levels = json!({"sl": {"value": 5, "unit": "PTS"}, "price": price});
        let (s, b) = p.sends(action, qty, levels).await;
        assert_eq!(s, StatusCode::OK, "{}: {b}", q.name);
    }
    for (i, states) in q.book.iter().enumerate() {
        let rows = q.orders.iter().zip(*states).zip(["MOCK-1", "MOCK-2"]);
        let rows: Vec<_> = rows.map(|((o, s), id)| (id, o.0, o.1, *s)).collect();
        p.pass(4, &rows).await;
        if i + 1 == q.book.len() {
            p.holds(&[(OPT, q.left)]);
            p.pass(4, &rows).await;
            p.pass(60, &rows).await;
        }
    }
    p
}

#[tokio::test]
async fn the_stop_ends_on_the_side_that_is_held() {
    let mut wrong = Vec::new();
    for q in sequences() {
        let p = runs(&q).await;
        let (stop, told) = (p.stop(), p.alerts());
        if stop != q.stop || (q.book.len() < 3 && !told.is_empty()) {
            wrong.push(format!("{}: {stop:?}, told {told:?}", q.name));
        }
        p.h.shutdown().await;
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// review-page-2, 3: the broker answers the order after twelve seconds.
#[tokio::test]
async fn an_order_answered_late_still_gets_its_stop() {
    let p = long_65().await;
    let gate = p.hold_orders();
    let late = async {
        p.first_order_waits(&gate).await;
        p.h.clock.advance(chrono::Duration::seconds(12));
        gate.release.notify_one();
    };
    let ((s, b), ()) = tokio::join!(p.sends("SELL", 130, stop_5()), late);
    assert_eq!(s, StatusCode::OK, "{b}");
    p.pass(1, &[("MOCK-1", "SELL", 130, DONE)]).await;
    assert_eq!(p.stop(), short(105.0));
}

/// review-page-2, 8: the mode is switched right after an exit by key. The
/// Live position is followed to its end, and nothing false is said.
#[tokio::test]
async fn a_mode_switch_after_an_exit_changes_nothing_for_it() {
    let p = long_65().await;
    p.order("SELL", 65).await;
    p.h.analyze(true);
    let filled = [("MOCK-1", "SELL", 65, DONE)];
    p.pass(5, &filled).await;
    assert_eq!(p.stop(), long(95.0));
    p.holds(&[(OPT, 0)]);
    for _ in 0..3 {
        p.pass(5, &filled).await;
    }
    assert_eq!(p.stop(), None);
    assert!(p.alerts().is_empty(), "{:?}", p.alerts());
}

/// review-page-3b, 1: a Buy that its own stop has sold leaves nothing behind.
/// The next order from flat has its stop at once, and nothing is said.
#[tokio::test]
async fn an_entry_its_stop_has_sold_leaves_nothing_behind() {
    let p = Page::open().await;
    quote(&p.h, 100.0);
    p.holds(&[]);
    p.order("BUY", 65).await;
    p.holds(&[(OPT, 65)]);
    p.pass(1, &[("MOCK-1", "BUY", 65, DONE)]).await;
    p.price_after(1, 94.0).await;
    assert_eq!(p.sold(OPT), 0, "bought and sold");
    let rows = [
        ("MOCK-1", "BUY", 65, DONE),
        ("MOCK-2", "SELL", 65, DONE),
        ("MOCK-3", "SELL", 65, OPEN),
    ];
    p.pass(1, &rows[..2]).await;
    p.holds(&[(OPT, 0)]);
    p.pass(1, &rows[..2]).await;
    assert_eq!(p.stop(), None);
    p.order("SELL", 65).await;
    p.stop_becomes(short(105.0), "from flat").await;
    p.pass(1, &rows).await;
    assert_eq!(p.stop(), short(105.0));
    assert!(p.alerts().is_empty(), "{:?}", p.alerts());
}

/// review-page-3b, 3: told that the order's stop is not set, the trader sets
/// one for the long. When the order then turns the position, the short gets
/// its own: theirs protects nothing any more.
#[tokio::test]
async fn a_stop_set_by_hand_gives_way_when_the_order_turns_the_position() {
    let p = long_65().await;
    p.order("SELL", 130).await;
    p.pass(11, &[("MOCK-1", "SELL", 130, OPEN)]).await;
    assert!(
        p.hears(&[OPT, "not set", "order book"]).await,
        "{:?}",
        p.alerts()
    );
    let own = json!({"symbol": OPT, "exchange": "NFO", "product": "MIS", "side": "BUY",
        "quantity": 65, "entry_price": 100, "initial_sl": 78, "current_sl": 78});
    let (s, b) = p.post("/scalping/api/sl", own).await;
    assert_eq!(s, StatusCode::OK, "{b}");
    p.pass(1, &[("MOCK-1", "SELL", 130, DONE)]).await;
    assert_eq!(p.stop(), short(105.0));
}

/// review-page-3b, 4: the stop fires, and the trader presses Sell at the same
/// moment. Both fill, so the position is short, and has a short's stop.
#[tokio::test]
async fn a_sell_beside_the_stops_own_exit_ends_with_a_shorts_stop() {
    let p = long_65().await;
    p.price_after(1, 94.0).await;
    p.order("SELL", 65).await;
    assert_eq!(p.sold(OPT), 130);
    let rows = [("MOCK-1", "SELL", 65, DONE), ("MOCK-2", "SELL", 65, DONE)];
    p.pass(1, &rows).await;
    p.holds(&[(OPT, -65)]);
    p.pass(5, &rows).await;
    assert_eq!(p.stop(), short(105.0));
    p.price_after(1, 100.0).await;
    assert_eq!(p.sold(OPT), 130, "nothing more");
}
