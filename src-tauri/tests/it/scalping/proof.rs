//! What proves that an order was placed, or that it has filled, when the order
//! book does not say: its own number in the trade book. The findings of the
//! security review of 28 December, against the real app with the mock broker.

use super::behind_books::WAYS;
use super::closes::Page;
use super::server_stop::{holding, long, long_65};
use super::*;
use openalgo_desktop_lib::brokers::mock::AfterSend;
use openalgo_desktop_lib::brokers::types::{Trade, Traded};
use openalgo_desktop_lib::services::order_reconciler::OrderOwner;
use std::collections::HashSet;

const DONE: &str = "complete";
const OPEN: &str = "open";
/// Longer than an order must be missing before OpenAlgo releases it alone.
const LONG_MISSING: i64 = 660;

/// A row of the trade book: the order's number, the trade's, side, quantity.
type Fill = (&'static str, &'static str, &'static str, i64);

impl Page {
    /// What the broker's trade book shows from here on, traded just now.
    pub(super) fn trades(&self, fills: &[Fill]) {
        let ist = self.h.clock.now() + chrono::Duration::minutes(330);
        let row = |(order, trade, side, quantity): &Fill| Trade {
            order_id: order.to_string(),
            trade_id: trade.to_string(),
            symbol: OPT.into(),
            exchange: "NFO".into(),
            product: "MIS".into(),
            side: side.to_string(),
            quantity: i32::try_from(*quantity).unwrap(),
            traded: Traded::Fill(*quantity),
            average_price: 100.0,
            trade_value: 0.0,
            timestamp: ist.format("%Y-%m-%d %H:%M:%S").to_string(),
            order_tag: None,
        };
        *self.h.mock.trade_book.lock() = Some(Ok(fills.iter().map(row).collect()));
    }

    fn trades_unreadable(&self) {
        *self.h.mock.trade_book.lock() = Some(Err("Too many requests".into()));
    }

    fn trade_reads(&self) -> usize {
        let calls = self.h.mock.calls();
        let of_trades = calls.iter().filter(|c| matches!(c, MockCall::TradeBook));
        of_trades.count()
    }

    /// `secs` of passes on this order book, one every five seconds.
    pub(super) async fn passes_for(&self, secs: i64, rows: &[(&str, &str, i64, &str)]) {
        for _ in 0..secs / 5 {
            self.pass(5, rows).await;
        }
    }

    pub(super) async fn blind_for(&self, secs: i64) {
        for _ in 0..secs / 5 {
            self.blind_pass(5).await;
        }
    }

    /// The row's Close of the 65, whose answer is lost on the way back. The
    /// broker has it as MOCK-1, still open.
    async fn closes_without_an_answer(&self) {
        let lost = (AfterSend::Dropped, OPEN);
        self.h.mock.after_send.lock().push_back(lost);
        let (s, b) = self.close(OPT, 65).await;
        assert!(!s.is_success() || b["status"] != "success", "{b}");
        assert_eq!(self.sold(OPT), 65);
    }

    /// The one order on the Health page is marked as not placed.
    pub(super) async fn marks_the_held_one(&self) -> Result<(), String> {
        let reconciler = &self.h.ctx.reconciler;
        let held = reconciler.held_orders();
        assert_eq!(held.len(), 1, "on the Health page: {held:?}");
        let marked = reconciler.confirm_not_placed(&held[0].owner, &held[0].id);
        marked.await
    }

    /// What became of each order of the leg.
    pub(super) fn states(&self) -> Vec<ChildState> {
        let monitor = &self.h.ctx.scalping.monitor;
        let record = monitor.exit_attempt("live", OPT, "NFO", "MIS");
        let orders = record.into_iter().flat_map(|a| a.children);
        orders.map(|c| c.state).collect()
    }

    /// Out of 65 with a Close, MOCK-1, and in again with MOCK-2, both
    /// accepted. The position book shows 65 all the time, as it does when both
    /// have filled between two reads and when neither has.
    async fn out_and_in_at_once() -> Self {
        let p = long_65().await;
        p.lists(&[OPT], "live");
        p.sells_by("Close", 65).await;
        p.order("BUY", 65).await;
        p
    }

    /// Whatever `way` sells of the 65 now, at the broker: 65 were sold and 65
    /// bought before.
    pub(super) async fn sells_now(&self, way: &str) -> i64 {
        self.h.clock.advance(chrono::Duration::seconds(1));
        let before = self.sold(OPT);
        match way {
            "Close" => drop(self.close(OPT, 65).await),
            "F6" => drop(self.close_all().await),
            _ => self.price(94.0).await,
        }
        self.sold(OPT) - before
    }
}

// -------------------------------------------------- 1: the order's own trade

/// A Close was accepted and the order book does not show it, for longer than
/// ten minutes. The position book is not up to date either. The trade book
/// shows its fill, under its own number: it was placed, and nothing is sold
/// again.
#[tokio::test]
async fn an_order_the_trade_book_shows_is_not_released() {
    let p = long_65().await;
    p.sells_by("Close", 65).await;
    p.trades(&[("MOCK-1", "T1", "SELL", 65)]);
    p.passes_for(30, &[]).await;
    p.pass(LONG_MISSING, &[]).await;
    p.passes_for(10, &[]).await;
    p.price_after(1, 94.0).await;
    assert_eq!(p.sold(OPT), 65, "MOCK-1 has sold them");
    assert_eq!(p.h.ctx.reconciler.held_orders().len(), 1);
}

/// The same, and the trader marks it as not placed: the trade book shows a
/// trade with its very number, so OpenAlgo does not agree.
#[tokio::test]
async fn an_order_the_trade_book_shows_is_not_marked_as_not_placed() {
    let p = long_65().await;
    p.sells_by("Close", 65).await;
    p.passes_for(30, &[]).await;
    p.trades(&[("MOCK-1", "T1", "SELL", 65)]);
    let marked = p.marks_the_held_one().await;
    assert!(
        marked.as_ref().is_err_and(|why| why.contains("trade book")),
        "{marked:?}"
    );
    p.price_after(1, 94.0).await;
    assert_eq!(p.sold(OPT), 65, "MOCK-1 has sold them");
}

/// The order is back in the order book, under its own number, when the trader
/// marks it: it is there.
#[tokio::test]
async fn an_order_that_is_back_in_the_order_book_is_not_marked_as_not_placed() {
    for status in [OPEN, DONE] {
        let p = long_65().await;
        p.sells_by("Close", 65).await;
        p.passes_for(30, &[]).await;
        p.order_book(&[("MOCK-1", "SELL", 65, status)]);
        let marked = p.marks_the_held_one().await;
        assert!(
            marked.as_ref().is_err_and(|why| why.contains("order book")),
            "{status}: {marked:?}"
        );
        p.price_after(1, 94.0).await;
        assert_eq!(p.sold(OPT), 65, "{status}: MOCK-1 sells them");
    }
}

/// The trade of an earlier order of the same side and size is no proof of this
/// one, by whoever it is judged.
#[tokio::test]
async fn another_orders_trade_does_not_hold_an_accepted_one() {
    for by_the_trader in [true, false] {
        let p = holding(130).await;
        p.sells_by("Close", 65).await;
        let first = [("MOCK-1", "SELL", 65, DONE)];
        p.pass(1, &first).await;
        p.holds(&[(OPT, 65)]);
        p.passes_for(40, &first).await;
        // Traded within the same minute, as far as the times tell.
        p.trades(&[("MOCK-1", "T1", "SELL", 65)]);
        p.sells_by("Close", 65).await;
        p.passes_for(30, &first).await;
        assert_eq!(p.sold(OPT), 130);
        if by_the_trader {
            assert_eq!(p.marks_the_held_one().await, Ok(()));
        } else {
            p.pass(LONG_MISSING, &first).await;
            p.passes_for(10, &first).await;
        }
        p.price_after(1, 94.0).await;
        assert_eq!(p.sold(OPT), 195, "by the trader: {by_the_trader}");
    }
}

/// A Close of 130 filled in part and then left the order book. Its trade says
/// what is known already, so the trader can still say that it is over; one that
/// says more is proof that it went on.
#[tokio::test]
async fn a_part_that_is_known_does_not_keep_the_trader_from_marking_it() {
    for went_on in [false, true] {
        let p = holding(130).await;
        p.sells_by("Close", 130).await;
        p.order_book(&[("MOCK-1", "SELL", 130, OPEN)]);
        if let Some(Ok(rows)) = p.h.mock.order_book.lock().as_mut() {
            (rows[0].filled_quantity, rows[0].pending_quantity) = (65, 65);
        }
        p.h.clock.advance(chrono::Duration::seconds(1));
        p.h.ctx.reconciler.pass().await;
        let part = ("MOCK-1", "T1", "SELL", 65);
        let more = ("MOCK-1", "T2", "SELL", 65);
        let fills = if went_on {
            vec![part, more]
        } else {
            vec![part]
        };
        p.trades(&fills);
        p.holds(&[(OPT, if went_on { 0 } else { 65 })]);
        p.passes_for(30, &[]).await;
        let marked = p.marks_the_held_one().await;
        assert_eq!(marked.is_err(), went_on, "{marked:?}");
    }
}

// -------------------------------------------- 2: the owners cannot be asked

/// An owner of orders that cannot say which of them are its own.
struct Unasked;

#[async_trait]
impl OrderOwner for Unasked {
    fn name(&self) -> &'static str {
        "unasked"
    }
    fn has_open_orders(&self, _: RunMode) -> bool {
        false
    }
    fn owned_among(&self, _: &[String]) -> openalgo_desktop_lib::error::Result<HashSet<String>> {
        panic!("this owner cannot be asked")
    }
    async fn reconcile(
        &self,
        _: RunMode,
        _: &BookSnapshot,
    ) -> openalgo_desktop_lib::error::Result<usize> {
        Ok(0)
    }
}

impl Page {
    /// From here on nobody can say whose the orders in a book are: an owner
    /// panics when it is asked, or its saved orders cannot be read.
    fn owners_cannot_be_asked(&self, panics: bool) {
        if panics {
            self.h.ctx.reconciler.register(Arc::new(Unasked));
            return;
        }
        let away = "ALTER TABLE openscript_orders RENAME TO openscript_orders_unreadable";
        let conn = self.h.ctx.sqlite.conn().unwrap();
        conn.execute_batch(away).unwrap();
    }
}

/// The answer to a Close was lost, and the order is in the order book. Whose
/// the orders there are cannot be told, so it is not taken for the lost one,
/// and it does not vanish either: nothing is sold again.
#[tokio::test]
async fn an_order_nobody_can_be_asked_about_is_not_released() {
    for panics in [true, false] {
        let p = long_65().await;
        p.owners_cannot_be_asked(panics);
        p.closes_without_an_answer().await;
        let there = [("MOCK-1", "SELL", 65, OPEN)];
        p.passes_for(30, &there).await;
        p.pass(LONG_MISSING, &there).await;
        p.passes_for(10, &there).await;
        p.price_after(1, 94.0).await;
        assert_eq!(p.sold(OPT), 65, "MOCK-1 may sell them, panics: {panics}");
        assert_eq!(p.h.ctx.reconciler.held_orders().len(), 1);
    }
}

/// The same order as filled in the order book, or in the trade book alone, and
/// the trader marks it as not placed: that cannot be checked just now, and
/// they are told so.
#[tokio::test]
async fn an_order_nobody_can_be_asked_about_is_not_marked_as_not_placed() {
    for panics in [true, false] {
        for in_the_order_book in [true, false] {
            let p = long_65().await;
            p.closes_without_an_answer().await;
            p.passes_for(30, &[]).await;
            p.owners_cannot_be_asked(panics);
            if in_the_order_book {
                p.order_book(&[("MOCK-1", "SELL", 65, DONE)]);
            } else {
                p.trades(&[("MOCK-1", "T1", "SELL", 65)]);
            }
            let marked = p.marks_the_held_one().await;
            let case = format!("panics: {panics}, in the order book: {in_the_order_book}");
            assert!(
                marked
                    .as_ref()
                    .is_err_and(|why| why.contains("Nothing was changed. Try again")),
                "{case}: {marked:?}"
            );
            p.price_after(1, 94.0).await;
            assert_eq!(p.sold(OPT), 65, "{case}: MOCK-1 has sold them");
        }
    }
}

/// The owners can be asked again: the lost order is found, and nothing is left
/// to decide.
#[tokio::test]
async fn an_order_is_found_once_the_owners_can_be_asked_again() {
    let p = long_65().await;
    p.owners_cannot_be_asked(false);
    p.closes_without_an_answer().await;
    let there = [("MOCK-1", "SELL", 65, OPEN)];
    p.passes_for(30, &there).await;
    assert_eq!(p.h.ctx.reconciler.held_orders().len(), 1);
    let back = "ALTER TABLE openscript_orders_unreadable RENAME TO openscript_orders";
    p.h.ctx.sqlite.conn().unwrap().execute_batch(back).unwrap();
    p.pass(5, &there).await;
    assert!(p.h.ctx.reconciler.held_orders().is_empty());
    assert_eq!(p.states(), [ChildState::Working]);
}

// --------------------------------- 3: orders on both sides, no order book

/// Both have filled, by the trade book: what is held can be sold, once.
#[tokio::test]
async fn out_and_in_that_the_trade_book_shows_is_over() {
    for way in WAYS {
        let p = Page::out_and_in_at_once().await;
        p.trades(&[("MOCK-1", "T1", "SELL", 65), ("MOCK-2", "T2", "BUY", 65)]);
        p.blind_for(90).await;
        assert_eq!(p.stop(), long(95.0), "{way}");
        assert_eq!(p.sells_now(way).await, 65, "{way}");
        assert_eq!(p.sells_now(way).await, 0, "{way}: once");
    }
}

/// Nothing proves that they have filled: the Close may still rest at the
/// broker and the Buy may have been rejected. Neither book says so, whether
/// the trade book is empty, cannot be read, names other numbers, or shows a
/// part. Nothing is sent, and the trader is told which order it is and where
/// to look. Once the order book is back it goes on.
#[tokio::test]
async fn out_and_in_that_nothing_proves_sells_nothing_more() {
    let none: &[Fill] = &[];
    let part: &[Fill] = &[("MOCK-1", "T1", "SELL", 30), ("MOCK-2", "T2", "BUY", 30)];
    let bought = [("MOCK-2", "T4", "BUY", 25), ("MOCK-2", "T5", "BUY", 20)];
    let sold = [("MOCK-1", "T1", "SELL", 25), ("MOCK-1", "T2", "SELL", 20)];
    let twice: &[Fill] = &[sold[0], sold[1], sold[1], bought[0], bought[1], bought[1]];
    let other: &[Fill] = &[("9001", "T1", "SELL", 65), ("9002", "T2", "BUY", 65)];
    let no_number: &[Fill] = &[("", "T1", "SELL", 65), ("", "T2", "BUY", 65)];
    let books = [
        ("empty", Some(none)),
        ("unreadable", None),
        ("a part", Some(part)),
        ("rows twice", Some(twice)),
        ("the exchange's numbers", Some(other)),
        ("no numbers", Some(no_number)),
    ];
    for (book, fills) in books {
        // The books that say nothing are one case for how it is sold.
        let ways = if book == "empty" {
            &WAYS[..]
        } else {
            &WAYS[2..]
        };
        for way in ways {
            let p = Page::out_and_in_at_once().await;
            match fills {
                Some(fills) => p.trades(fills),
                None => p.trades_unreadable(),
            }
            p.blind_for(90).await;
            assert_eq!(p.sells_now(way).await, 0, "{book}, {way}: 65 long");
            let told = p.hears(&[OPT, "MOCK-1", "in your broker's app"]).await;
            assert!(told, "{book}, {way}: {:?}", p.alerts());
            // The Close has filled after all, and the Buy was rejected.
            p.holds(&[(OPT, 0)]);
            let ended = [
                ("MOCK-1", "SELL", 65, DONE),
                ("MOCK-2", "BUY", 65, "rejected"),
            ];
            p.passes_for(60, &ended).await;
            assert_eq!(p.stop(), None, "{book}, {way}");
            assert_eq!(p.sold(OPT), 0, "{book}, {way}: 65 out, 65 asked for");
        }
    }
}

/// The trade book is behind too: they are over once it shows them.
#[tokio::test]
async fn out_and_in_waits_for_a_trade_book_that_is_late() {
    let p = Page::out_and_in_at_once().await;
    p.blind_for(60).await;
    assert_eq!(p.sells_now("the stop").await, 0, "not shown yet");
    p.trades(&[("MOCK-1", "T1", "SELL", 65), ("MOCK-2", "T2", "BUY", 65)]);
    p.blind_for(90).await;
    assert!(p.states().is_empty(), "both are over: {:?}", p.states());
    assert_eq!(p.sells_now("the stop").await, 65);
}

/// Only one of them has filled, by the trade book: that one is settled, and
/// the other stays open.
#[tokio::test]
async fn of_two_orders_only_the_one_with_its_trade_is_over() {
    use ChildState::{Filled, Working};
    for (fill, held, want) in [
        (("MOCK-1", "T1", "SELL", 65), 0, [Filled, Working]),
        (("MOCK-2", "T1", "BUY", 65), 130, [Working, Filled]),
    ] {
        let p = Page::out_and_in_at_once().await;
        p.trades(&[fill]);
        p.blind_for(15).await;
        assert_eq!(p.states(), want, "{fill:?}");
        p.holds(&[(OPT, held)]);
        p.blind_for(60).await;
        assert_eq!(p.states(), want, "{fill:?}: the other may still fill");
        // The resting Close covers 65 of the 130; a flat leg has none.
        let left = held - if want[0] == Working { 65 } else { 0 };
        assert_eq!(p.sells_now("the stop").await, left.max(0), "{fill:?}");
    }
}

/// Two orders of one side and one of the other: each is settled by its own
/// trades, however many it filled in, and the one without stays open.
#[tokio::test]
async fn two_sales_and_a_buy_are_each_settled_by_their_own_trades() {
    use ChildState::{Filled, Working};
    let p = holding(130).await;
    p.order("SELL", 65).await;
    p.order("SELL", 65).await;
    p.order("BUY", 130).await;
    let sold = ("MOCK-1", "T1", "SELL", 65);
    p.trades(&[
        ("MOCK-3", "T2", "BUY", 65),
        sold,
        ("MOCK-3", "T3", "BUY", 65),
    ]);
    p.blind_for(15).await;
    assert_eq!(p.states(), [Filled, Working, Filled]);
    p.holds(&[(OPT, 195)]);
    p.blind_for(60).await;
    assert_eq!(p.states(), [Filled, Working, Filled]);
    assert_eq!(p.sells_now("the stop").await, 130, "MOCK-2 sells the rest");
}

/// The trade book is read for this alone, and once a pass however many
/// contracts wait for it: not while the order book can be read, and not for
/// orders of one side.
#[tokio::test]
async fn the_trade_book_is_read_once_a_pass_and_only_when_it_is_needed() {
    const PUT: &str = "NIFTY06OCT2622000PE";
    let p = long_65().await;
    p.sells_by("Close", 65).await;
    p.pass(5, &[("MOCK-1", "SELL", 65, OPEN)]).await;
    p.blind_for(30).await;
    assert_eq!(p.trade_reads(), 0, "one side: the position book tells");
    p.order("BUY", 65).await;
    p.holds(&[(OPT, 65), (PUT, 65)]);
    for action in ["SELL", "BUY"] {
        let body = json!({"symbol": PUT, "exchange": "NFO", "product": "MIS",
            "action": action, "quantity": 65, "predefined": null});
        let (s, b) = p.post(super::old_stops::ORDER, body).await;
        assert_eq!(s, StatusCode::OK, "{b}");
    }
    let before = p.trade_reads();
    p.blind_for(20).await;
    assert_eq!(p.trade_reads() - before, 4, "four passes, two contracts");
}

/// The trade book does not say, and the position book does: it has shown for
/// half a minute what only the Close leaves, so the Close has filled. The Buy
/// fills after that and is settled in its turn.
#[tokio::test]
async fn a_position_only_one_of_them_explains_settles_that_one() {
    use ChildState::{Filled, Working};
    let p = Page::out_and_in_at_once().await;
    p.trades_unreadable();
    p.holds(&[(OPT, 0)]);
    p.blind_for(45).await;
    assert_eq!(p.states(), [Filled, Working]);
    p.holds(&[(OPT, 65)]);
    p.blind_for(90).await;
    assert_eq!(p.stop(), long(95.0));
    assert_eq!(p.sells_now("the stop").await, 65);
}
