//! Orders of a leg while a book is behind them or cannot be read: a sale is
//! counted once, whoever sent it, and what is left can be sold at once. The
//! findings of the review of 27 December, against the real app with the mock
//! broker.

use super::closes::Page;
use super::leftover::quote;
use super::old_stops::why;
use super::server_stop::{holding, long, long_65, short, stop_5};
use super::*;

const DONE: &str = "complete";
const OPEN: &str = "open";

/// The ways a position is sold without the Sell key.
pub(super) const WAYS: [&str; 3] = ["Close", "F6", "the stop"];

impl Page {
    /// The position book cannot be read from here on.
    pub(super) fn positions_unreadable(&self) {
        *self.h.mock.positions.lock() = Some(Err("Too many requests".into()));
    }

    /// One pass of the order reconciler, `secs` later, while the broker does
    /// not give its order book.
    pub(super) async fn blind_pass(&self, secs: i64) {
        self.h.clock.advance(chrono::Duration::seconds(secs));
        *self.h.mock.order_book.lock() = Some(Err("Too many requests".into()));
        self.h.ctx.reconciler.pass().await;
        self.h.ctx.scalping.monitor.sync().await;
    }

    /// The position is sold in one of `WAYS`, a second later.
    pub(super) async fn sells_by(&self, way: &str, quantity: i64) {
        self.h.clock.advance(chrono::Duration::seconds(1));
        let (s, b) = match way {
            "Close" => self.close(OPT, quantity).await,
            "F6" => self.close_all().await,
            _ => return self.price(94.0).await,
        };
        assert_eq!(
            (s, &b["status"]),
            (StatusCode::OK, &json!("success")),
            "{b}"
        );
    }

    /// The next read of the position book waits for `release`.
    pub(super) fn hold_positions(&self) -> Arc<PlaceGate> {
        let gate = Arc::new(PlaceGate::default());
        *self.h.mock.positions_gate.lock() = Some(gate.clone());
        gate
    }
}

/// Finding 1, D: sold with the Sell key, and then the position book cannot be
/// read. The row is from before the sale, so a Close on it sends nothing:
/// neither while the sale is on record nor just after its record has ended.
#[tokio::test]
async fn a_close_on_a_row_the_sell_key_has_sold_sends_nothing() {
    for proven_flat in [false, true] {
        let p = Page::open().await;
        quote(&p.h, 100.0);
        p.holds(&[(OPT, 65)]);
        let (s, b) = p.sends("SELL", 65, Value::Null).await;
        assert_eq!(s, StatusCode::OK, "{b}");
        let filled = [("MOCK-1", "SELL", 65, DONE)];
        p.pass(1, &filled).await;
        if proven_flat {
            p.holds(&[(OPT, 0)]);
            p.pass(1, &filled).await;
        }
        p.positions_unreadable();
        let (s, b) = p.close(OPT, 65).await;
        assert!(!s.is_success(), "proven flat: {proven_flat}, {b}");
        assert_eq!(p.sold(OPT), 65, "proven flat: {proven_flat}");
    }
}

/// Finding 1, E: the Sell key's order is accepted while a stop or a Close is
/// still reading the position book. Each decides again with it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_sell_accepted_during_the_position_read_is_counted() {
    for by_the_stop in [true, false] {
        let p = holding(65).await;
        let gate = p.hold_positions();
        let meanwhile = async {
            gate.entered.notified().await;
            let (s, b) = p.sends("SELL", 65, Value::Null).await;
            assert_eq!(s, StatusCode::OK, "{b}");
            gate.release.notify_one();
        };
        let sells = async {
            if by_the_stop {
                p.price(94.0).await;
            } else {
                p.close(OPT, 65).await;
            }
        };
        tokio::join!(sells, meanwhile);
        assert_eq!(p.sold(OPT), 65, "by the stop: {by_the_stop}");
    }
}

/// Finding 3: 65 added by key, then a Close of the 65 the old row shows. Both
/// fill, 65 are left, and Close, F6 and the stop sell them at once.
#[tokio::test]
async fn what_is_left_after_an_entry_and_a_close_is_sold_at_once() {
    for way in WAYS {
        let p = long_65().await;
        p.lists(&[OPT], "live");
        let (s, b) = p.sends("BUY", 65, Value::Null).await;
        assert_eq!(s, StatusCode::OK, "{b}");
        p.sells_by("Close", 65).await;
        let rows = [("MOCK-1", "BUY", 65, DONE), ("MOCK-2", "SELL", 65, DONE)];
        p.pass(1, &rows).await;
        p.sells_by(way, 65).await;
        assert_eq!(p.sold(OPT), 65, "{way}: 130 sold, 65 bought");
    }
}

/// Finding 4: a Close is accepted and fills, and the order book cannot be read
/// from then on. The position book shows zero for half a minute, which settles
/// it; a new position can be closed, and its stop sells it.
#[tokio::test]
async fn an_unreadable_order_book_does_not_hold_up_the_next_position() {
    for way in WAYS {
        let p = Page::open().await;
        quote(&p.h, 100.0);
        p.lists(&[OPT], "live");
        p.holds(&[(OPT, 65)]);
        p.sells_by("Close", 65).await;
        p.holds(&[(OPT, 0)]);
        for _ in 0..8 {
            p.blind_pass(5).await;
        }
        let (s, b) = p.sends("BUY", 65, Value::Null).await;
        assert_eq!(s, StatusCode::OK, "{b}");
        p.holds(&[(OPT, 65)]);
        p.save_stop("live").await;
        p.blind_pass(5).await;
        p.sells_by(way, 65).await;
        assert_eq!(p.sold(OPT), 65, "{way}: 130 sold, 65 bought");
    }
}

/// Finding 4: the position book still shows the position, so nothing says what
/// became of the Close. The trader is told the cause, not that the exit has
/// not filled, which nobody knows.
#[tokio::test]
async fn a_close_held_up_by_an_unreadable_order_book_says_so() {
    let p = Page::open().await;
    quote(&p.h, 100.0);
    p.holds(&[(OPT, 65)]);
    p.sells_by("Close", 65).await;
    for _ in 0..8 {
        p.blind_pass(5).await;
    }
    assert!(
        p.hears(&[OPT, "MOCK-1", "order book"]).await,
        "{:?}",
        p.alerts()
    );
    assert_eq!(p.alerts().len(), 1, "{:?}", p.alerts());
    let (s, b) = p.close(OPT, 65).await;
    assert_eq!(s, StatusCode::CONFLICT, "{b}");
    assert!(why(&b).contains("order book cannot be read"), "{b}");
    assert!(!why(&b).contains("not filled yet"), "{b}");
    assert_eq!(p.sold(OPT), 65, "nothing twice");
}

/// Finding 5: a Close rests, the trader buys 65 more, and the Buy fills first.
/// The position book is still from before both when they have filled, so it
/// shows by chance what is left; then it shows the state between the two. The
/// stop sells the 65 that are held, not 130.
#[tokio::test]
async fn a_position_book_that_agrees_by_chance_proves_nothing() {
    let p = long_65().await;
    p.sells_by("Close", 65).await;
    let (s, b) = p.sends("BUY", 65, Value::Null).await;
    assert_eq!(s, StatusCode::OK, "{b}");
    let rows = |sell| [("MOCK-1", "SELL", 65, sell), ("MOCK-2", "BUY", 65, DONE)];
    p.pass(1, &rows(OPEN)).await;
    p.pass(1, &rows(DONE)).await;
    p.holds(&[(OPT, 130)]);
    p.sells_by("the stop", 65).await;
    assert_eq!(p.sold(OPT), 65, "130 sold, 65 bought");
}

/// Found by the generated sequences (`three_orders`): bought and sold again
/// before the position book shows either. Its zero is the one from before
/// both, so the stop goes, but not the record: the book shows the Buy alone a
/// moment later, and a Close of that row sells nothing.
#[tokio::test]
async fn a_late_book_does_not_sell_again_what_was_bought_and_sold() {
    let p = Page::open().await;
    p.holds(&[]);
    p.order("BUY", 65).await;
    p.order("SELL", 65).await;
    let both = [("MOCK-1", "BUY", 65, DONE), ("MOCK-2", "SELL", 65, DONE)];
    p.pass(1, &both).await;
    assert_eq!(p.stop(), None, "nothing is held");
    p.holds(&[(OPT, 65)]);
    let (s, b) = p.close(OPT, 65).await;
    assert_eq!(p.sold(OPT), 0, "sold as much as bought: {b}");
    assert!(!s.is_success(), "{b}");
    p.pass(1, &both).await;
    // Once the book had its time, it is taken at its word again.
    p.pass(50, &both).await;
    let (s, b) = p.close(OPT, 65).await;
    assert!(s.is_success(), "{b}");
}

/// Found by the generated sequences: a Buy that turns the position back is
/// still open when a later Sell has made it short. Each has its stop for as
/// long as its side is held, whichever of them fills first.
#[tokio::test]
async fn an_order_that_fills_after_a_later_one_still_gets_its_stop() {
    let p = long_65().await;
    p.order("BUY", 130).await;
    p.order("SELL", 130).await;
    let rows = |buy| [("MOCK-1", "BUY", 130, buy), ("MOCK-2", "SELL", 130, DONE)];
    p.pass(1, &rows(OPEN)).await;
    p.holds(&[(OPT, -65)]);
    p.pass(1, &rows(OPEN)).await;
    assert_eq!(p.stop(), short(105.0), "65 short");
    p.pass(12, &rows(DONE)).await;
    assert_eq!(p.stop(), long(95.0), "65 long");
    assert!(p.alerts().is_empty(), "{:?}", p.alerts());
}

/// Found by the generated sequences: the long is turned round, and a Buy is
/// under way. The position book still shows the long from before, which says
/// nothing of the Buy: it is rejected, and the short keeps its stop.
#[tokio::test]
async fn an_old_book_sets_no_stop_for_an_order_that_is_then_rejected() {
    let p = long_65().await;
    p.order("SELL", 130).await;
    p.order("BUY", 65).await;
    let sold = ("MOCK-1", "SELL", 130, DONE);
    p.pass(1, &[sold, ("MOCK-2", "BUY", 65, OPEN)]).await;
    assert_eq!(p.stop(), short(105.0));
    p.holds(&[(OPT, -65)]);
    p.pass(1, &[sold, ("MOCK-2", "BUY", 65, "rejected")]).await;
    assert_eq!(p.stop(), short(105.0));
}

/// Finding 5 of 28 December: the position before a Buy is not known, and Close
/// is pressed before its predefined stop is decided. What is still held after
/// the Close has that stop: all of it when the broker refuses the Close, and
/// the rest when the position book showed only a part.
#[tokio::test]
async fn a_close_does_not_take_the_undecided_stop_with_it() {
    for refused in [true, false] {
        let p = Page::open().await;
        quote(&p.h, 100.0);
        p.positions_unreadable();
        p.order("BUY", 130).await;
        let bought = ("MOCK-1", "BUY", 130, DONE);
        p.pass(1, &[bought]).await;
        let shown = if refused { 130 } else { 65 };
        p.holds(&[(OPT, shown)]);
        if refused {
            p.answers(&[Err("Price band")]);
        }
        let (s, b) = p.close(OPT, shown).await;
        assert_eq!(s.is_success(), !refused, "{b}");
        for _ in 0..3 {
            let sold = ("MOCK-2", "SELL", 65, DONE);
            let rows = if refused {
                vec![bought]
            } else {
                vec![bought, sold]
            };
            p.pass(5, &rows).await;
        }
        p.stop_becomes(long(95.0), &format!("refused: {refused}"))
            .await;
    }
}

/// Finding 6 of 28 December: a Buy is on its way when the stop is hit or Close
/// is pressed. The broker refuses it during the read of the position book, and
/// a Sell goes out in the same moment. One order went and one came, and the 65
/// that are held are sold once.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_refused_order_does_not_hide_the_one_after_it() {
    for by_the_stop in [true, false] {
        let p = Page::open().await;
        quote(&p.h, 100.0);
        p.holds(&[]);
        p.order("BUY", 65).await;
        p.pass(1, &[("MOCK-1", "BUY", 65, DONE)]).await;
        p.holds(&[(OPT, 65)]);
        p.answers(&[Err("No margin"), Ok("SELL-1"), Ok("EXIT-1")]);
        let at_broker = p.hold_orders();
        let refused = async {
            let (s, b) = p.sends("BUY", 65, Value::Null).await;
            assert!(!s.is_success(), "{b}");
        };
        let sells = async {
            p.first_order_waits(&at_broker).await;
            let reading = p.hold_positions();
            let exit = async {
                if by_the_stop {
                    p.price(94.0).await;
                } else {
                    p.close(OPT, 65).await;
                }
            };
            let meanwhile = async {
                reading.entered.notified().await;
                at_broker.release.notify_one();
                tokio::time::sleep(Duration::from_millis(300)).await;
                *p.h.mock.positions_gate.lock() = None;
                let (s, b) = p.sends("SELL", 65, Value::Null).await;
                assert_eq!(s, StatusCode::OK, "{b}");
                reading.release.notify_one();
            };
            tokio::join!(exit, meanwhile);
        };
        tokio::join!(refused, sells);
        let sells = placed(&p.h).iter().filter(|o| o.0 == "SELL").count();
        assert_eq!(sells, 1, "by the stop: {by_the_stop}, {:?}", placed(&p.h));
    }
}

/// Finding 6, the other way round: the broker refuses the Sell key's order
/// while a Close reads the position book. That order is over, so the Close is
/// not refused because of it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_order_refused_during_the_read_does_not_refuse_the_close() {
    let p = long_65().await;
    drop(p.h.ctx.scalping.monitor.positions("live").await);
    p.answers(&[Err("No margin")]);
    let at_broker = p.hold_orders();
    let refused = async {
        let (s, b) = p.sends("SELL", 65, Value::Null).await;
        assert!(!s.is_success(), "{b}");
    };
    let closes = async {
        p.first_order_waits(&at_broker).await;
        let reading = p.hold_positions();
        let meanwhile = async {
            reading.entered.notified().await;
            at_broker.release.notify_one();
            tokio::time::sleep(Duration::from_millis(300)).await;
            reading.release.notify_one();
        };
        let ((s, b), ()) = tokio::join!(p.close(OPT, 65), meanwhile);
        assert_eq!(s, StatusCode::OK, "{b}");
    };
    tokio::join!(refused, closes);
}

/// Finding 7 of 28 December: a Buy has filled and the position book still
/// shows nothing. F6, Close and the Positions page's Close do not say that
/// nothing is open: they say what is, and to press again.
#[tokio::test]
async fn a_close_before_the_book_shows_the_entry_says_so() {
    for rows in [vec![(OPT, 0)], vec![]] {
        let p = Page::open().await;
        quote(&p.h, 100.0);
        p.holds(&rows);
        p.order("BUY", 65).await;
        p.pass(1, &[("MOCK-1", "BUY", 65, DONE)]).await;
        let contract = json!({"symbol": OPT, "exchange": "NFO", "product": "MIS"});
        let answers = [
            ("F6", p.close_all().await),
            ("Close", p.close(OPT, 65).await),
            ("Positions", p.post("/close_position", contract).await),
        ];
        for (from, (_, b)) in answers {
            assert_eq!(b["status"], "error", "{from}, {rows:?}: {b}");
            assert!(why(&b).contains("Buy of 65"), "{from}, {rows:?}: {b}");
        }
    }
}

/// The same when the position book did not answer in time before the Buy: what
/// was held before it is not known, and a row of 0 may be from before it,
/// whether or not the fill of the Buy was seen yet. Once the book had its time
/// the row is believed.
#[tokio::test]
async fn a_row_of_zero_right_after_a_buy_is_not_taken_for_closed() {
    for seen in [OPEN, DONE] {
        let p = Page::open().await;
        quote(&p.h, 100.0);
        p.holds(&[(OPT, 0)]);
        let slow = p.hold_positions();
        p.order("BUY", 65).await;
        slow.release.notify_one();
        p.pass(1, &[("MOCK-1", "BUY", 65, seen)]).await;
        let contract = json!({"symbol": OPT, "exchange": "NFO", "product": "MIS"});
        let answers = [
            ("F6", p.close_all().await),
            ("Close", p.close(OPT, 65).await),
            ("Positions", p.post("/close_position", contract).await),
        ];
        for (from, (_, b)) in answers {
            assert_eq!(b["status"], "error", "{from}, {seen}: {b}");
            let may = "may not show your last order yet";
            assert!(why(&b).contains(may), "{from}, {seen}: {b}");
        }
        p.pass(1, &[("MOCK-1", "BUY", 65, DONE)]).await;
        p.h.clock.advance(chrono::Duration::seconds(31));
        let (_, b) = p.close_all().await;
        assert_eq!(b["status"], "success", "{seen}: {b}");
        assert_eq!(p.sold(OPT), -65, "{seen}: nothing was sold");
    }
}

/// Finding 7, with a part shown: 65 of the 130 held are in the book, F6 sells
/// those and says that 65 more stay open.
#[tokio::test]
async fn close_all_says_what_the_book_does_not_show_yet() {
    let p = long_65().await;
    p.lists(&[OPT], "live");
    p.order("BUY", 65).await;
    p.pass(1, &[("MOCK-1", "BUY", 65, DONE)]).await;
    let (_, b) = p.close_all().await;
    assert_eq!(p.sold(OPT), 0, "65 bought, 65 sold");
    assert_eq!(b["status"], "error", "{b}");
    assert!(why(&b).contains("65 more"), "{b}");
}

/// Finding 3 of 29 December: the position book did not answer in time before the
/// Sell key's order, so what was held before it is not known, and for half a
/// minute an exit counts that sale off what the book shows once more. 130 are
/// held and 65 are sent: no way to close says that the position is closed. Half
/// a minute later the rest goes.
#[tokio::test]
async fn a_close_says_what_it_held_back_for_an_order_the_book_may_not_show() {
    for way in ["F6", "Close", "Positions"] {
        let p = holding(195).await;
        p.lists(&[OPT], "live");
        let slow = p.hold_positions();
        p.order("SELL", 65).await;
        slow.release.notify_one();
        let record =
            p.h.ctx
                .scalping
                .monitor
                .exit_attempt("live", OPT, "NFO", "MIS");
        assert!(record.is_some_and(|a| a.net0_unknown), "not known before");
        let sold = ("MOCK-1", "SELL", 65, DONE);
        p.holds(&[(OPT, 130)]);
        p.pass(4, &[sold]).await;
        let presses = |quantity| {
            let contract = json!({"symbol": OPT, "exchange": "NFO", "product": "MIS"});
            let p = &p;
            async move {
                match way {
                    "F6" => p.close_all().await.1,
                    "Close" => p.close(OPT, quantity).await.1,
                    _ => p.post("/close_position", contract).await.1,
                }
            }
        };
        let b = presses(130).await;
        assert_eq!(p.sold(OPT), 130, "{way}: {b}");
        assert_eq!(b["status"], "error", "{way}: {b}");
        for part in ["65 was sent", "65 more may still be open"] {
            assert!(why(&b).contains(part), "{way}: {b}");
        }
        p.holds(&[(OPT, 65)]);
        p.pass(1, &[sold, ("MOCK-2", "SELL", 65, DONE)]).await;
        p.h.clock.advance(chrono::Duration::seconds(31));
        let b = presses(65).await;
        assert_eq!(b["status"], "success", "{way}: {b}");
        assert_eq!(p.sold(OPT), 195, "{way}");
    }
}

/// A note of 28 December: the position has turned, and the row the trader sets
/// a stop on is from before. That stop is for a side that is not held any
/// more, so it does not take the place of the right one.
#[tokio::test]
async fn a_stop_saved_on_an_old_row_does_not_replace_the_right_one() {
    let p = long_65().await;
    p.order("SELL", 130).await;
    p.pass(1, &[("MOCK-1", "SELL", 130, DONE)]).await;
    p.stop_becomes(short(105.0), "65 short").await;
    let mut stop = json!({"symbol": OPT, "exchange": "NFO", "product": "MIS",
        "side": "BUY", "quantity": 65, "initial_sl": 96.0, "current_sl": 96.0});
    let (s, b) = p.post("/scalping/api/sl", stop.clone()).await;
    assert_eq!(s, StatusCode::CONFLICT, "{b}");
    assert!(why(&b).contains("65 short"), "{b}");
    assert_eq!(p.stop(), short(105.0));
    // One for the side that is held is the trader's to set.
    stop["side"] = json!("SELL");
    let (s, b) = p.post("/scalping/api/sl", stop).await;
    assert_eq!(s, StatusCode::OK, "{b}");
}

/// The same, found by the generated sequences: out, and the Sell that opens a
/// short is still open. The row shows the long, and its stop would take the
/// place of the one the short came with.
#[tokio::test]
async fn a_stop_saved_on_the_row_of_a_closed_position_is_refused() {
    let p = long_65().await;
    p.order("SELL", 65).await;
    p.order("SELL", 65).await;
    let rows = |second| [("MOCK-1", "SELL", 65, DONE), ("MOCK-2", "SELL", 65, second)];
    p.pass(1, &rows(OPEN)).await;
    p.stop_becomes(short(105.0), "short as soon as it fills")
        .await;
    let stop = json!({"symbol": OPT, "exchange": "NFO", "product": "MIS",
        "side": "BUY", "quantity": 65, "initial_sl": 96.0, "current_sl": 96.0});
    let (s, b) = p.post("/scalping/api/sl", stop).await;
    assert_eq!(s, StatusCode::CONFLICT, "{b}");
    assert!(why(&b).contains("has closed the position"), "{b}");
    p.holds(&[(OPT, -65)]);
    p.pass(1, &rows(DONE)).await;
    assert_eq!(p.stop(), short(105.0));
}

/// Found by the generated sequences: a Sell from flat is rejected, and before
/// the position book can be read the broker refuses a Buy as well. The stop
/// that came with the Sell goes, though another order was tried since.
#[tokio::test]
async fn the_stop_of_a_rejected_order_goes_although_another_was_refused() {
    let p = Page::open().await;
    quote(&p.h, 100.0);
    p.holds(&[]);
    p.order("SELL", 65).await;
    assert_eq!(p.stop(), short(105.0));
    let rejected = ("MOCK-1", "SELL", 65, "rejected");
    p.positions_unreadable();
    p.pass(1, &[rejected]).await;
    p.answers(&[Err("No margin")]);
    let (s, b) = p.sends("BUY", 65, stop_5()).await;
    assert!(!s.is_success(), "{b}");
    p.holds(&[]);
    p.pass(5, &[rejected]).await;
    p.pass(5, &[rejected]).await;
    assert_eq!(p.stop(), None);
}

impl M {
    /// OpenAlgo is closed and opened again: the same data folder and broker,
    /// and nothing of what the monitor remembered.
    async fn opened_again(mut self) -> Self {
        self.mon.stop().await;
        let symbols = SymbolResolver::new();
        symbols.load(crate::api_v1_support::master());
        self.mon = RiskMonitor::new(MonitorDeps {
            store: self.store.clone(),
            gateway: self.gw.clone(),
            prices: Some(self.prices.clone()),
            ui: self.ui.clone(),
            clock: self.clock.clone(),
            symbols,
            freeze: Default::default(),
        });
        self
    }
}

/// A note of the review: a Close has filled and OpenAlgo is started again
/// within the minute. A page that stayed open still shows the row, and the
/// position book cannot be read: the row says nothing. A minute later no
/// page shows it any more, and a row is gone by again.
#[tokio::test]
async fn a_close_right_after_a_start_does_not_go_by_an_old_row() {
    let m = monitor();
    m.clock.advance(chrono::Duration::seconds(90));
    assert_eq!(m.close_row(65).await, "sent 65");
    *m.gw.net.lock() = 0;
    m.order_book(vec![order_row("X1", "SELL", 65, DONE)]).await;
    let m = m.opened_again().await;
    *m.gw.unread.lock() = Some("Too many requests");
    let why = m.close_row(65).await;
    assert_eq!(m.sent(), [-65], "{why}");
    assert!(why.contains("Nothing was sent"), "{why}");
    m.clock.advance(chrono::Duration::seconds(61));
    assert_eq!(m.close_row(65).await, "sent 65");
}

/// Taking part of a position off by key leaves its stop where it is: the rest
/// is held on the same side.
#[tokio::test]
async fn taking_part_off_by_key_keeps_the_stop() {
    let p = holding(130).await;
    p.order("SELL", 65).await;
    let filled = [("MOCK-1", "SELL", 65, DONE)];
    p.pass(1, &filled).await;
    p.holds(&[(OPT, 65)]);
    p.pass(5, &filled).await;
    p.pass(60, &filled).await;
    assert_eq!(p.stop(), long(95.0));
    assert!(p.alerts().is_empty(), "{:?}", p.alerts());
}

/// A note of the review: out of a long by key at a broker that drops closed
/// rows. Nothing is left of its stop, so a later short is not refused for it.
#[tokio::test]
async fn an_exit_by_key_leaves_no_stop_that_refuses_the_next_entry() {
    let p = long_65().await;
    p.order("SELL", 65).await;
    p.holds(&[]);
    let filled = [("MOCK-1", "SELL", 65, DONE)];
    p.pass(1, &filled).await;
    p.pass(40, &filled).await;
    assert_eq!(p.stop(), None);
    p.price_after(1, 106.0).await;
    p.order("SELL", 65).await;
    p.stop_becomes(short(105.0), "from flat").await;
}
