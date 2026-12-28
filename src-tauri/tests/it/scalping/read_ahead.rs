//! What the page's Buy and Sell keys take for the position before them: the
//! last read of the position book, whoever read it, so that an order does not
//! wait for the broker first. Never a read that may be behind an order that
//! ended, or that was still under way when the order went out.

use super::closes::Page;
use super::leftover::quote;
use super::server_stop::{long, short};
use super::*;

const DONE: &str = "complete";

impl Page {
    /// The page reads its list of positions.
    async fn reads_its_list(&self) {
        let body = self.h.with_key(json!({}));
        let (s, b) = self.h.post("/api/v1/positionbook", body).await;
        assert_eq!(s, StatusCode::OK, "{b}");
    }

    /// Sends an order of 65 with a stop of 5 points. What the broker was asked
    /// for before it, and the position the record says was held (`None`: not
    /// known).
    async fn asks_before(&self, action: &str) -> (Vec<MockCall>, Option<i64>) {
        let from = self.h.mock.calls().len();
        self.order(action, 65).await;
        let calls = self.h.mock.calls().split_off(from);
        let sent = |c: &MockCall| matches!(c, MockCall::PlaceOrder(_));
        let first = calls.iter().position(sent).unwrap();
        let monitor = &self.h.ctx.scalping.monitor;
        let record = monitor.exit_attempt("live", OPT, "NFO", "MIS").unwrap();
        let held = (!record.net0_unknown).then_some(record.net0);
        (calls[..first].to_vec(), held)
    }
}

/// The usual case: the page has read its list, and the order goes out without
/// asking the broker for anything first. What the list showed is what was held
/// before it, on either side.
#[tokio::test]
async fn an_order_goes_out_at_once_after_the_page_has_read_its_list() {
    for (held, stop) in [(0, long(95.0)), (65, None), (-65, None)] {
        let p = Page::open().await;
        quote(&p.h, 100.0);
        p.holds(&[(OPT, held)]);
        p.reads_its_list().await;
        let (asked, before) = p.asks_before("BUY").await;
        assert!(asked.is_empty(), "held {held}: {asked:?}");
        assert_eq!(before, Some(held));
        // From flat at once; else once the fill is seen.
        assert_eq!(p.stop(), stop, "held {held}");
    }
}

/// Nobody has read it, or not for half a minute: the book is asked once, first.
#[tokio::test]
async fn an_order_asks_for_the_position_book_when_nobody_has_read_it_lately() {
    for read_before in [false, true] {
        let p = Page::open().await;
        quote(&p.h, 100.0);
        p.holds(&[]);
        if read_before {
            p.reads_its_list().await;
            p.h.clock.advance(chrono::Duration::seconds(30));
        }
        p.holds(&[(OPT, 65)]);
        let (asked, before) = p.asks_before("BUY").await;
        assert_eq!(asked, [MockCall::Positions], "read before: {read_before}");
        assert_eq!(before, Some(65));
    }
}

/// The page began to read its list before the Buy, and that read ends after
/// the Buy has filled, with the position from before it. Out again by the Sell
/// key: 65 were held, not none, so no stop for a short is set.
#[tokio::test]
async fn a_read_from_before_an_order_says_nothing_after_it() {
    let p = Page::open().await;
    quote(&p.h, 100.0);
    p.holds(&[]);
    let gate = Arc::new(PlaceGate::default());
    *p.h.mock.positions_gate.lock() = Some(gate.clone());
    let trades = async {
        gate.entered.notified().await;
        p.order("BUY", 65).await;
        p.holds(&[(OPT, 65)]);
        p.pass(1, &[("MOCK-1", "BUY", 65, DONE)]).await;
        p.holds(&[]);
        gate.release.notify_one();
    };
    tokio::join!(p.reads_its_list(), trades);
    p.holds(&[(OPT, 65)]);
    let (_, before) = p.asks_before("SELL").await;
    assert_eq!(before, Some(65));
    assert_eq!(p.stop(), long(95.0), "never a short's");
}

/// The order waits for a list the page is still reading as little as for any
/// other: it asks itself, and what that list shows in the end, its own fill
/// included, does not change what was held before it.
#[tokio::test]
async fn a_read_that_ends_after_the_order_does_not_count_its_fill_twice() {
    let p = Page::open().await;
    quote(&p.h, 100.0);
    p.holds(&[]);
    let gate = Arc::new(PlaceGate::default());
    *p.h.mock.positions_gate.lock() = Some(gate.clone());
    let trades = async {
        gate.entered.notified().await;
        let (_, before) = p.asks_before("SELL").await;
        assert_eq!(before, Some(0));
        p.holds(&[(OPT, -65)]);
        gate.release.notify_one();
    };
    tokio::join!(p.reads_its_list(), trades);
    let (_, before) = p.asks_before("SELL").await;
    assert_eq!(before, Some(0), "the record goes on");
    assert_eq!(p.stop(), short(105.0));
}

/// A strategy or an API program trades the contract the page has just read:
/// the order asks for the position book again.
#[tokio::test]
async fn an_order_from_elsewhere_makes_the_last_read_old() {
    let p = Page::open().await;
    quote(&p.h, 100.0);
    p.holds(&[]);
    p.reads_its_list().await;
    let body = json!({"strategy": "t", "symbol": OPT, "exchange": "NFO", "action": "BUY",
        "pricetype": "MARKET", "product": "MIS", "quantity": 65});
    let (s, b) = p.h.post("/api/v1/placeorder", p.h.with_key(body)).await;
    assert_eq!(s, StatusCode::OK, "{b}");
    // The event reaches the monitor beside the answer.
    tokio::time::sleep(Duration::from_millis(200)).await;
    p.holds(&[(OPT, 65)]);
    let (asked, before) = p.asks_before("SELL").await;
    assert_eq!(asked, [MockCall::Positions]);
    assert_eq!(before, Some(65));
}

/// In and out by key: the read that settled the first order is good for the
/// next one, and no page is needed for it. Half a minute later it is not.
#[tokio::test]
async fn the_read_that_settled_an_order_is_good_for_the_next_one() {
    for (secs, reads) in [(0, 0), (30, 1)] {
        let m = monitor();
        *m.gw.net.lock() = 0;
        m.page_order("E1", "BUY", 65).await;
        *m.gw.net.lock() = 65;
        m.order_book(vec![order_row("E1", "BUY", 65, DONE)]).await;
        let record = || m.mon.exit_attempt("live", OPT, "NFO", "MIS");
        assert!(record().is_none(), "the book shows what it left");
        m.clock.advance(chrono::Duration::seconds(secs));
        let before = m.gw.books.lock().len();
        m.page_order("E2", "SELL", 65).await;
        assert_eq!(m.gw.books.lock().len() - before, reads, "{secs} s later");
        let next = record().unwrap();
        assert_eq!((next.net0, next.net0_unknown), (65, false));
    }
}
