//! An order whose answer was lost, beside other orders of the same contract,
//! side and size that were placed within the same minute, at a broker whose
//! order book does not show OpenAlgo's tag. The third finding of the review of
//! 28 December, against the real app with the mock broker. The rows of the
//! order book have their own times here.

use super::closes::Page;
use super::server_stop::{long, long_65, stop_5};
use super::*;
use openalgo_desktop_lib::clock::Clock;

const DONE: &str = "complete";
const OPEN: &str = "open";
/// An order the trader placed in the broker's own app.
const ELSEWHERE: &str = "APP-1";

/// A row of the order book, with when its order was placed.
type Row = (
    &'static str,
    &'static str,
    i64,
    &'static str,
    chrono::DateTime<chrono::Utc>,
);

impl Page {
    /// A pass of the order reconciler, `secs` later, on this order book.
    async fn pass_at(&self, secs: i64, rows: &[Row]) {
        self.h.clock.advance(chrono::Duration::seconds(secs));
        let plain: Vec<_> = rows.iter().map(|r| (r.0, r.1, r.2, r.3)).collect();
        self.order_book(&plain);
        if let Some(Ok(book)) = self.h.mock.order_book.lock().as_mut() {
            for (order, row) in book.iter_mut().zip(rows) {
                let ist = row.4 + chrono::Duration::minutes(330);
                order.order_timestamp = ist.format("%Y-%m-%d %H:%M:%S").to_string();
            }
        }
        self.h.ctx.reconciler.pass().await;
        self.h.ctx.scalping.monitor.sync().await;
    }

    fn now(&self) -> chrono::DateTime<chrono::Utc> {
        self.h.clock.now()
    }

    /// The number OpenAlgo has for the last order of the leg.
    fn last_known(&self) -> Option<String> {
        let monitor = &self.h.ctx.scalping.monitor;
        let record = monitor.exit_attempt("live", OPT, "NFO", "MIS");
        record.and_then(|a| a.children.last()?.order_id.clone())
    }
}

/// Out with the Sell key and in again with the Buy key, 65 each time. Both
/// are over when this returns: the rows of the order book.
async fn out_and_in_again() -> (Page, Vec<Row>) {
    let p = long_65().await;
    let sold = ("MOCK-1", "SELL", 65, DONE, p.now());
    p.order("SELL", 65).await;
    p.holds(&[(OPT, 0)]);
    p.pass_at(2, &[sold]).await;
    p.pass_at(2, &[sold]).await;
    let bought = ("MOCK-2", "BUY", 65, DONE, p.now());
    p.order("BUY", 65).await;
    p.holds(&[(OPT, 65)]);
    p.pass_at(5, &[sold, bought]).await;
    p.pass_at(5, &[sold, bought]).await;
    assert_eq!(p.stop(), long(95.0), "in again");
    (p, vec![sold, bought])
}

/// The lost Sell never reached the broker. It is not the Sell of a few seconds
/// before: the trader is asked about it, and with their word the stop sells.
#[tokio::test]
async fn a_lost_sell_is_not_an_earlier_one_of_the_same_size() {
    for restart in [false, true] {
        let (p, rows) = out_and_in_again().await;
        if restart {
            p.h.ctx.scalping.monitor.stop().await;
            p.h.ctx.scalping.monitor.sync().await;
        }
        p.sells_without_an_answer(65).await;
        let before = p.sold(OPT);
        for _ in 0..8 {
            p.pass_at(5, &rows).await;
            p.price(94.0).await;
        }
        assert_eq!(p.last_known(), None, "restart: {restart}");
        assert_eq!(p.sold(OPT), before, "nothing beside it");
        let held = p.h.ctx.reconciler.held_orders();
        assert_eq!(held.len(), 1, "restart: {restart}");
        let marked =
            p.h.ctx
                .reconciler
                .confirm_not_placed(&held[0].owner, &held[0].id);
        assert_eq!(marked.await, Ok(()), "restart: {restart}");
        p.price_after(1, 94.0).await;
        assert_eq!(p.sold(OPT) - before, 65, "restart: {restart}");
    }
}

/// The same, and the trade book lists the fill of the earlier Sell: no proof
/// that this one was placed.
#[tokio::test]
async fn the_trade_of_an_earlier_order_does_not_refuse_not_placed() {
    use openalgo_desktop_lib::brokers::types::{Trade, Traded};
    let (p, rows) = out_and_in_again().await;
    let ist = rows[0].4 + chrono::Duration::minutes(330);
    let trade = Trade {
        order_id: "MOCK-1".into(),
        symbol: OPT.into(),
        exchange: "NFO".into(),
        product: "MIS".into(),
        side: "SELL".into(),
        quantity: 65,
        traded: Traded::Fill(65),
        average_price: 100.0,
        trade_id: "T1".into(),
        trade_value: 6500.0,
        timestamp: ist.format("%Y-%m-%d %H:%M:%S").to_string(),
        order_tag: None,
    };
    *p.h.mock.trade_book.lock() = Some(Ok(vec![trade]));
    p.sells_without_an_answer(65).await;
    for _ in 0..8 {
        p.pass_at(5, &rows).await;
    }
    let held = p.h.ctx.reconciler.held_orders();
    assert_eq!(held.len(), 1);
    let marked =
        p.h.ctx
            .reconciler
            .confirm_not_placed(&held[0].owner, &held[0].id);
    assert_eq!(marked.await, Ok(()));
}

/// The lost Sell is in the order book one read later, and still open: it is
/// that order, and the stop sells nothing beside it.
#[tokio::test]
async fn a_lost_sell_that_shows_a_read_later_is_not_sold_beside() {
    let (p, mut rows) = out_and_in_again().await;
    let at = p.now();
    p.sells_without_an_answer(65).await;
    let before = p.sold(OPT);
    p.pass_at(1, &rows).await;
    rows.push(("MOCK-3", "SELL", 65, OPEN, at));
    for _ in 0..9 {
        p.pass_at(5, &rows).await;
        p.price(94.0).await;
    }
    assert_eq!(p.last_known().as_deref(), Some("MOCK-3"));
    assert_eq!(p.sold(OPT), before, "65 held, MOCK-3 sells them");
}

/// The lost Sell was rejected or cancelled. It is over, and the stop, a Close
/// and the keys go on.
#[tokio::test]
async fn a_lost_sell_that_was_rejected_blocks_nothing() {
    for ended in ["rejected", "cancelled"] {
        let (p, mut rows) = out_and_in_again().await;
        let at = p.now();
        p.sells_without_an_answer(65).await;
        let before = p.sold(OPT);
        rows.push(("MOCK-3", "SELL", 65, ended, at));
        p.pass_at(5, &rows).await;
        p.price_after(1, 94.0).await;
        assert_eq!(p.sold(OPT) - before, 65, "{ended}");
        assert!(p.h.ctx.reconciler.held_orders().is_empty(), "{ended}");
    }
}

/// The stop's Sell and the trader's of the same size are both without an
/// answer, and two rows fit both: one filled, one rejected. Which is which
/// makes no difference, so neither is held for the day: nothing is held, the
/// stop goes, and the next Buy goes out. Found by the generated sequences.
#[tokio::test]
async fn two_lost_orders_and_two_rows_block_nothing() {
    for ends in [[DONE, "rejected"], ["rejected", DONE]] {
        let p = long_65().await;
        let first = ("MOCK-1", "SELL", 65, ends[0], p.now());
        p.loses_an_answer();
        p.price(94.0).await;
        assert_eq!(p.sold(OPT), 65, "the stop's");
        p.h.clock.advance(chrono::Duration::seconds(3));
        let second = ("MOCK-2", "SELL", 65, ends[1], p.now());
        p.sells_without_an_answer(65).await;
        assert_eq!(p.sold(OPT), 130, "and the trader's");
        p.holds(&[(OPT, 0)]);
        for _ in 0..3 {
            p.pass_at(5, &[second, first]).await;
        }
        let held = p.h.ctx.reconciler.held_orders();
        assert!(held.is_empty(), "{ends:?}: {held:?}");
        assert_eq!(p.stop(), None, "{ends:?}");
        let (s, b) = p.sends("BUY", 65, stop_5()).await;
        assert_eq!(s, StatusCode::OK, "{ends:?}: {b}");
    }
}

/// The first Sell was rejected, the trader pressed again, and that answer was
/// lost although the order filled. Nothing is held then: the stop goes, and
/// the next Buy goes out.
#[tokio::test]
async fn a_sell_pressed_again_after_a_rejected_one_is_told_from_it() {
    let p = long_65().await;
    let first = ("MOCK-1", "SELL", 65, "rejected", p.now());
    p.order("SELL", 65).await;
    p.pass_at(2, &[first]).await;
    p.pass_at(3, &[first]).await;
    let second = ("MOCK-2", "SELL", 65, DONE, p.now());
    p.sells_without_an_answer(65).await;
    p.holds(&[(OPT, 0)]);
    for _ in 0..12 {
        p.pass_at(5, &[first, second]).await;
    }
    assert_eq!(p.stop(), None);
    let (s, b) = p.sends("BUY", 65, stop_5()).await;
    assert_eq!(s, StatusCode::OK, "{b}");
}

/// A Sell the trader placed in the broker's own app was in the order book
/// before the Sell key was pressed: it is not that order either.
#[tokio::test]
async fn an_order_seen_before_the_key_was_pressed_is_not_the_lost_one() {
    let p = long_65().await;
    let elsewhere = (ELSEWHERE, "SELL", 65, DONE, p.now());
    p.order("BUY", 65).await;
    let bought = ("MOCK-1", "BUY", 65, DONE, p.now());
    p.holds(&[(OPT, 130)]);
    p.pass_at(2, &[elsewhere, bought]).await;
    p.pass_at(2, &[elsewhere, bought]).await;
    p.h.clock.advance(chrono::Duration::seconds(1));
    p.sells_without_an_answer(65).await;
    p.pass_at(1, &[elsewhere, bought]).await;
    let monitor = &p.h.ctx.scalping.monitor;
    assert!(monitor.exit_attempt("live", OPT, "NFO", "MIS").is_some());
    assert_eq!(p.last_known(), None);
}
