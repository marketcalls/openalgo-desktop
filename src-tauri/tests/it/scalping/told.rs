//! What the trader is told when a stop's exit does not get through, and how
//! often it is tried again (monitor level): once per cause, with one word
//! when it is over, and never a second order for the same quantity.

use super::closes::Page;
use super::*;
use openalgo_desktop_lib::events::{Event, Lane, Subscriber, Topic};
use openalgo_desktop_lib::state::AppState;
use openalgo_desktop_lib::strategy::dispatch::AppGateway;

const PUT: &str = "NIFTY06OCT2622000PE";

impl M {
    /// A price beyond the stop every second for `secs` seconds: after how
    /// many of them an order went out.
    async fn tries(&self, secs: i64) -> Vec<i64> {
        let mut at = Vec::new();
        for s in 1..=secs {
            let before = self.sent().len();
            self.price_after(1, 93.0).await;
            if self.sent().len() > before {
                at.push(s);
            }
        }
        at
    }

    fn told(&self) -> Vec<String> {
        self.alerts.lock().clone()
    }

    fn ended(&self) -> Vec<String> {
        self.over.lock().clone()
    }

    /// Told exactly once, naming the contract and each of `words`.
    fn told_once(&self, words: &[&str]) {
        let told = self.told();
        assert_eq!(told.len(), 1, "{told:?}");
        for w in [&[OPT], words].concat() {
            assert!(told[0].contains(w), "{w}: {told:?}");
        }
    }
}

/// A:A2. A refused exit is told once, with the broker's reason, and tried
/// again after 3, 6, 12 and then every 15 seconds.
#[tokio::test]
async fn a_refused_exit_is_told_once_and_tried_again_ever_later() {
    let m = monitor();
    *m.gw.refuse.lock() = true;
    m.save_stop().await;
    m.price_after(0, 94.0).await;
    m.told_once(&["Broker rejected the order", "still open", "remove the stop"]);
    assert_eq!(m.tries(66).await, [3, 9, 21, 36, 51, 66]);
    m.told_once(&[]);
    assert_eq!(m.mon.leg_count(), 1, "still protected");
}

/// A:A2 for an order the broker accepts and then rejects: it is not taken
/// for a working exit, is told like a refusal and slows down the same way.
#[tokio::test]
async fn an_exit_rejected_in_the_order_book_is_told_once_and_tried_ever_later() {
    let m = monitor();
    m.save_stop().await;
    m.price_after(0, 94.0).await;
    let mut tries = Vec::new();
    let mut seen = 0;
    for s in 1..=51 {
        let n = m.sent().len();
        if n > seen {
            let mut row = order_row(&format!("X{n}"), "SELL", 65, "rejected");
            row["rejection_reason"] = json!("Margin shortfall");
            m.order_book(vec![row]).await;
            seen = n;
        }
        m.price_after(1, 93.0).await;
        if m.sent().len() > seen {
            tries.push(s);
        }
    }
    assert_eq!(tries, [3, 9, 21, 36, 51]);
    m.told_once(&["rejected", "Margin shortfall", "still open"]);
}

/// A:A2. A stop saved again, and a fill, start the pauses from 3 seconds
/// again.
#[tokio::test]
async fn a_changed_stop_or_a_fill_starts_the_pauses_again() {
    for changed_stop in [true, false] {
        let m = monitor();
        *m.gw.refuse.lock() = true;
        *m.gw.net.lock() = 130;
        m.save_stop().await;
        m.price_after(0, 94.0).await;
        assert_eq!(m.tries(21).await, [3, 9, 21], "15 s are next");
        if changed_stop {
            m.save_stop().await;
        } else {
            m.clock.advance(chrono::Duration::seconds(14));
            *m.gw.refuse.lock() = false;
            m.price_after(1, 93.0).await;
            let mut part = order_row("X5", "SELL", 130, "cancelled");
            part["filled_quantity"] = json!(65);
            *m.gw.net.lock() = 65;
            *m.gw.refuse.lock() = true;
            m.order_book(vec![part]).await;
        }
        assert_eq!(m.tries(9).await, [3, 6], "{changed_stop}");
    }
}

/// A:A2. The same refusal at the next stop hit, long after the first, is a
/// new event for the trader.
#[tokio::test]
async fn a_refusal_long_after_the_last_one_is_told_again() {
    let m = monitor();
    *m.gw.refuse.lock() = true;
    m.save_stop().await;
    m.price_after(0, 94.0).await;
    m.price_after(3600, 94.0).await;
    assert_eq!(m.sent().len(), 2);
    assert_eq!(m.told().len(), 2, "{:?}", m.told());
}

/// What stops an exit from being sent, and two words the message carries.
type Case<'a> = (&'a dyn Fn(&M), &'a str, &'a str);

/// A:A2. The other ways an exit does not go out were a log line only: the
/// position book cannot be read, no broker session, not whole lots.
#[tokio::test]
async fn an_exit_that_cannot_be_sent_is_told_once() {
    let unread = |m: &M| *m.gw.unread.lock() = Some("The broker is not answering");
    let signed_out = |m: &M| *m.gw.signed_out.lock() = Some("No broker session");
    let odd = |m: &M| *m.gw.net.lock() = 70;
    let cases: [Case; 3] = [
        (&unread, "The broker is not answering", "may still be open"),
        (&signed_out, "No broker session", "is still open"),
        (&odd, "whole number of lots", "is still open"),
    ];
    for (setup, why, open) in cases {
        let m = monitor();
        setup(&m);
        m.save_stop().await;
        m.price_after(0, 94.0).await;
        assert_eq!(m.tries(12).await, [0i64; 0]);
        m.told_once(&[why, open]);
        assert_eq!(m.mon.leg_count(), 1);
        // It is tried every 3 seconds: nothing was sent that could be refused.
        *m.gw.unread.lock() = None;
        *m.gw.signed_out.lock() = None;
        *m.gw.net.lock() = 65;
        assert_eq!(m.tries(3).await.len(), 1, "{why}");
    }
}

/// A:A2 for a Close: accepted, then rejected in the order book. Whoever
/// pressed it is told, and told again when the next press ends the same way.
#[tokio::test]
async fn a_close_rejected_in_the_order_book_is_told_for_each_press() {
    let m = monitor();
    m.save_stop().await;
    let leg = m.mon.exit_leg("live", OPT, "NFO", "MIS");
    for press in 1..=2 {
        assert!(m.mon.close(&leg, None, None).await.is_ok());
        let mut row = order_row(&format!("X{press}"), "SELL", 65, "rejected");
        row["rejection_reason"] = json!("Blocked");
        m.order_book(vec![row]).await;
        let told = m.told();
        assert_eq!(told.len(), press, "{told:?}");
        for w in [OPT, "Close", "Blocked", "Press Close again"] {
            assert!(told[press - 1].contains(w), "{told:?}");
        }
    }
}

/// A:A2 with A:A10. The answer comes late and is a refusal told before: it
/// is told again, as the trader was asked to wait for it.
#[tokio::test]
async fn a_late_refusal_is_told_even_when_it_was_told_before() {
    let m = monitor();
    m.gw.script.lock().extend([Some("No margin"); 2]);
    m.save_stop().await;
    m.price_after(0, 94.0).await;
    m.gw.placing.notified().await;
    m.gw.hold_answers();
    m.clock.advance(chrono::Duration::seconds(4));
    m.mon.process_tick(OPT, "NFO", 93.0).await;
    m.gw.placing.notified().await;
    m.clock.advance(chrono::Duration::seconds(11));
    m.order_book(vec![]).await;
    m.gw.answer_now();
    m.mon.wait_idle().await;
    let told = m.told();
    assert_eq!(told.len(), 3, "{told:?}");
    assert!(told[1].contains("no answer") && told[2].contains("No margin"));
    assert_eq!(m.ended(), [""; 0], "it is not over");
}

/// A:A2, the end of it: the refused exit went out after all and the
/// position is closed. The trader hears that once.
#[tokio::test]
async fn a_refused_exit_that_closed_in_the_end_says_so_once() {
    let m = monitor();
    m.gw.script.lock().push_back(Some("No margin"));
    m.save_stop().await;
    m.price_after(0, 94.0).await;
    m.price_after(3, 93.0).await;
    *m.gw.net.lock() = 0;
    m.order_book(vec![order_row("X2", "SELL", 65, "complete")])
        .await;
    assert_eq!(m.mon.leg_count(), 0);
    let ended = m.ended();
    assert_eq!(ended.len(), 1, "{ended:?}");
    assert!(ended[0].contains(OPT) && ended[0].contains("closed"));
    m.told_once(&["No margin"]);
}

/// An exit that went through at once says nothing.
#[tokio::test]
async fn an_exit_without_trouble_says_nothing() {
    let m = monitor();
    m.save_stop().await;
    m.price_after(0, 94.0).await;
    *m.gw.net.lock() = 0;
    m.order_book(vec![order_row("X1", "SELL", 65, "complete")])
        .await;
    assert_eq!(m.mon.leg_count(), 0);
    assert_eq!((m.told().len(), m.ended().len()), (0, 0));
}

/// A:A8. The database is only busy, not full: the exit waits for it, is not
/// sent, and the trader is not sent looking at the disk alone.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_exit_held_back_by_a_busy_database_says_what_to_do() {
    let m = monitor();
    m.save_stop().await;
    let writer = m.db.conn().unwrap();
    writer.execute_batch("BEGIN IMMEDIATE").unwrap();
    m.mon.process_tick(OPT, "NFO", 94.0).await;
    assert!(within(Duration::from_secs(20), || !m.told().is_empty()).await);
    m.mon.wait_idle().await;
    assert_eq!(m.sent(), [0i64; 0]);
    m.told_once(&["busy", "still open", "broker"]);
    writer.execute_batch("ROLLBACK").unwrap();
    m.price_after(4, 93.0).await;
    assert_eq!(m.sent(), [-65], "sent once it could be saved");
}

/// A:A9. After the exit filled, the position book shows more than the exit
/// was for: that part waits up to half a minute, and the trader is told.
#[tokio::test]
async fn a_part_added_to_the_position_is_told_that_it_waits() {
    let m = monitor();
    m.save_stop().await;
    m.price_after(0, 94.0).await;
    // 65 bought in the broker's app; the book is behind the exit's fill.
    *m.gw.net.lock() = 130;
    m.order_book(vec![order_row("X1", "SELL", 65, "complete")])
        .await;
    m.price_after(4, 93.0).await;
    m.price_after(4, 93.0).await;
    assert_eq!(m.sent(), [-65]);
    m.told_once(&["65", "130"]);
    *m.gw.net.lock() = 65;
    m.price_after(30, 93.0).await;
    assert_eq!(m.sent(), [-65, -65], "sold once the book can be trusted");
}

/// A:A9 with a book that shows the exit's fill and the added part: it could
/// be late, so nothing is said until it has had 10 seconds.
#[tokio::test]
async fn a_position_still_shown_long_after_its_exit_filled_is_told() {
    let m = monitor();
    m.save_stop().await;
    m.price_after(0, 94.0).await;
    m.order_book(vec![order_row("X1", "SELL", 65, "complete")])
        .await;
    m.price_after(4, 93.0).await;
    assert_eq!(m.told(), [""; 0], "the book may just be late");
    m.price_after(8, 93.0).await;
    m.price_after(4, 93.0).await;
    m.told_once(&["65"]);
    assert_eq!(m.sent(), [-65]);
}

/// A:A10. An exit without an answer: told after 10 seconds, once, and once
/// more when it is settled.
#[tokio::test]
async fn an_exit_without_an_answer_is_told_once_and_again_when_settled() {
    let m = monitor();
    m.send_an_exit("live").await;
    m.clock.advance(chrono::Duration::seconds(8));
    m.order_book(vec![]).await;
    assert_eq!(m.told(), [""; 0], "the answer may just be on its way");
    m.clock.advance(chrono::Duration::seconds(3));
    m.order_book(vec![]).await;
    m.clock.advance(chrono::Duration::seconds(3));
    m.order_book(vec![]).await;
    m.told_once(&["answer", "order book"]);
    m.gw.answer_now();
    m.mon.wait_idle().await;
    assert_eq!(m.ended().len(), 1, "{:?}", m.ended());
    assert!(m.ended()[0].contains("X1"), "{:?}", m.ended());
    *m.gw.net.lock() = 0;
    m.order_book(vec![order_row("X1", "SELL", 65, "complete")])
        .await;
    assert_eq!(m.mon.leg_count(), 0);
    assert_eq!((m.told().len(), m.ended().len()), (1, 1));
}

/// A:A10 when the order book cannot be read either, so no pass looks.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_exit_without_an_answer_is_told_without_an_order_book() {
    let m = monitor();
    m.save_stop().await;
    m.mon.start();
    m.gw.hold_answers();
    m.mon.process_tick(OPT, "NFO", 94.0).await;
    m.gw.placing.notified().await;
    m.clock.advance(chrono::Duration::seconds(11));
    assert!(within(Duration::from_secs(10), || !m.told().is_empty()).await);
    m.told_once(&["answer"]);
    m.gw.answer_now();
    m.mon.wait_idle().await;
    m.mon.stop().await;
}

/// A:X3, B:X1, the same stop: one zero row long ago and one now are not 30
/// seconds of zero.
#[tokio::test]
async fn two_zero_rows_far_apart_do_not_take_the_stop() {
    let m = monitor();
    m.save_stop().await;
    *m.gw.net.lock() = 0;
    m.price_after(0, 94.0).await;
    // The trader is in again, and the book still shows the old row.
    m.price_after(1800, 94.0).await;
    assert_eq!(m.mon.leg_count(), 1, "one late zero row took the stop");
    *m.gw.net.lock() = 65;
    m.price_after(4, 93.0).await;
    assert_eq!(m.sent(), [-65]);
}

const NO_EXIT: &str = "no exit is sent for this position until an earlier order is settled";

/// A:X4. Two orders could be the unanswered exit, one of them still open: a
/// stop saved for the next position says at once that it will not fire, and
/// the order is listed for the trader.
#[tokio::test]
async fn a_stop_behind_an_unclear_exit_says_that_it_does_not_fire() {
    let m = monitor();
    m.gw.script.lock().push_back(Some(UNCERTAIN));
    m.save_stop().await;
    m.price_after(0, 94.0).await;
    let rows = vec![
        order_row("B1", "SELL", 65, "complete"),
        order_row("B2", "SELL", 65, "open"),
    ];
    m.order_book(rows).await;
    m.told_once(&["2 orders"]);
    assert_eq!(m.mon.held_orders().len(), 1, "listed on the Health page");
    m.save_stop().await;
    let told = m.told();
    assert_eq!(told.len(), 2, "{told:?}");
    assert!(
        told[1].contains(OPT) && told[1].contains(NO_EXIT),
        "{told:?}"
    );
    m.price_after(3600, 93.0).await;
    m.price_after(4, 93.0).await;
    assert_eq!(m.sent(), [-65], "never a second one");
    assert_eq!(m.told().len(), 2, "{:?}", m.told());
}

/// A:X4 in the sandbox: the same word, without a list of held orders.
#[tokio::test]
async fn a_sandbox_stop_behind_an_unclear_exit_says_so_too() {
    let m = monitor();
    m.gw.script.lock().push_back(Some(UNCERTAIN));
    let save = async || {
        m.store.upsert_sl(&leg("analyze")).unwrap();
        m.mon.sync().await;
    };
    save().await;
    m.price_after(0, 94.0).await;
    let rows = ["B1", "B2"].map(|id| order_row(id, "SELL", 65, "open"));
    let read = book(rows.to_vec(), m.clock.now());
    m.mon.reconcile_book(RunMode::Sandbox, &read).await;
    m.told_once(&["2 orders", "the sandbox"]);
    save().await;
    let told = m.told();
    assert_eq!(told.len(), 2, "{told:?}");
    assert!(told[1].contains(NO_EXIT), "{told:?}");
}

/// A:X4. Every order that could be the unanswered exit has filled: which of
/// them it is does not matter any more, and the next position is protected.
#[tokio::test]
async fn an_unclear_exit_ends_once_every_order_it_could_be_has_filled() {
    let m = monitor();
    m.gw.script.lock().push_back(Some(UNCERTAIN));
    m.save_stop().await;
    m.price_after(0, 94.0).await;
    *m.gw.net.lock() = 0;
    let rows = ["B1", "B2"].map(|id| order_row(id, "SELL", 65, "complete"));
    m.order_book(rows.to_vec()).await;
    *m.gw.net.lock() = 65;
    m.save_stop().await;
    m.price_after(3600, 93.0).await;
    assert_eq!(m.sent(), [-65, -65], "the new position's stop fired");
}

/// A:N3. An accepted exit rests while the price stays beyond the stop: told
/// once, with the order, and no second order.
#[tokio::test]
async fn an_exit_that_rests_unfilled_is_told_once() {
    let m = monitor();
    m.save_stop().await;
    m.price_after(0, 94.0).await;
    for _ in 0..2 {
        m.order_book(vec![order_row("X1", "SELL", 65, "open")])
            .await;
        m.price_after(4, 93.0).await;
    }
    assert_eq!(m.told(), [""; 0], "8 seconds");
    m.price_after(4, 93.0).await;
    m.price_after(4, 93.0).await;
    m.told_once(&["X1", "65"]);
    assert_eq!(m.sent(), [-65]);
}

/// A:N4. A book read before the first order's answer was recorded shows that
/// order only: the second one, on its way with the same quantity, is not it.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_second_order_of_an_exit_is_not_taken_for_the_first() {
    let f = freeze_chunk();
    let m = monitor();
    *m.gw.net.lock() = 2 * f;
    let gate = Arc::new(tokio::sync::Notify::new());
    *m.gw.second.lock() = Some(gate.clone());
    m.save_stop().await;
    m.mon.process_tick(OPT, "NFO", 94.0).await;
    let orders = || {
        let a = m.mon.exit_attempt("live", OPT, "NFO", "MIS");
        a.map_or(0, |a| a.children.len())
    };
    assert!(within(Duration::from_secs(5), || orders() == 2).await);
    m.order_book(vec![order_row("X1", "SELL", f, "open")]).await;
    let a = m.mon.exit_attempt("live", OPT, "NFO", "MIS").unwrap();
    assert_eq!(a.children[0].order_id.as_deref(), Some("X1"));
    assert_eq!(a.children[1].order_id, None);
    gate.notify_one();
    m.mon.wait_idle().await;
    let a = m.mon.exit_attempt("live", OPT, "NFO", "MIS").unwrap();
    assert_eq!(a.children[1].order_id.as_deref(), Some("X2"));
}

/// B:N3. Two exits were rejected in the order book. The position read that
/// follows for one of them hangs: neither stop's next try waits for it.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_hanging_position_read_holds_no_other_stop_back() {
    let m = monitor();
    m.gw.also.lock().push((PUT, 65));
    let put = SlUpsert {
        symbol: PUT.into(),
        ..leg("live")
    };
    m.store.upsert_sl(&put).unwrap();
    m.save_stop().await;
    for s in [OPT, PUT] {
        m.mon.process_tick(s, "NFO", 94.0).await;
        m.mon.wait_idle().await;
    }
    let mut rejected = order_row("X2", "SELL", 65, "rejected");
    rejected["symbol"] = json!(PUT);
    let rows = vec![order_row("X1", "SELL", 65, "rejected"), rejected];
    let read = book(rows, m.clock.now());
    m.gw.gate();
    let mon = m.mon.clone();
    let pass = tokio::spawn(async move { mon.reconcile_book(RunMode::Live, &read).await });
    m.gw.entered.notified().await;
    m.gw.release();
    m.clock.advance(chrono::Duration::seconds(4));
    let retried = || {
        let sent = m.gw.placed.lock();
        [OPT, PUT].map(|s| sent.iter().filter(|(_, o)| o.symbol == s).count())
    };
    for s in [OPT, PUT] {
        m.mon.process_tick(s, "NFO", 93.0).await;
        m.mon.wait_idle().await;
    }
    assert_eq!(retried(), [2, 2], "both retried while the read hangs");
    let ended = tokio::time::timeout(Duration::from_secs(20), pass).await;
    assert!(ended.is_ok(), "the pass gives a hanging read up");
}

// ------------------------------------------------------------------ in the app

/// Every stop notice on the app's bus.
#[derive(Default)]
pub(super) struct Notices(Mutex<Vec<StopNotice>>);

impl Notices {
    pub(super) fn of(ctx: &AppState) -> Arc<Self> {
        let notices = Arc::new(Self::default());
        ctx.bus.subscribe(notices.clone(), Lane::Critical);
        notices
    }

    /// Those that need the trader, in the order they were told.
    pub(super) fn needing_the_trader(&self) -> Vec<String> {
        let told = self.0.lock();
        let needing = told.iter().filter(|n| n.needs_trader);
        needing.map(|n| n.text.clone()).collect()
    }

    /// How many of them say `words` and need the trader.
    pub(super) fn say(&self, words: &str) -> usize {
        let said = |n: &&StopNotice| n.needs_trader && n.text.contains(words);
        self.0.lock().iter().filter(said).count()
    }
}

#[async_trait]
impl Subscriber for Notices {
    fn name(&self) -> &'static str {
        "test-stop-notices"
    }
    fn topics(&self) -> Vec<Topic> {
        vec![Topic::ScalpingStopExit]
    }
    async fn handle(&self, event: Arc<Event>) {
        if let Event::ScalpingStop(n) = &*event {
            self.0.lock().push(n.clone());
        }
    }
}

/// A:A8. Neither database can be written: the exit is held back, and the
/// trader hears of it on the way to the browser and the alert channels,
/// which does not wait for the Health page's own record.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_held_back_exit_is_told_when_no_database_can_be_written() {
    let p = Page::open().await;
    let notices = Notices::of(&p.h.ctx);
    p.holds(&[(OPT, 65)]);
    p.save_stop("live").await;
    let refuse = "CREATE TRIGGER no_attempt BEFORE UPDATE OF exit_attempt ON scalping_sl_state
         BEGIN SELECT RAISE(ABORT, 'disk I/O error'); END;";
    p.h.ctx
        .sqlite
        .conn()
        .unwrap()
        .execute_batch(refuse)
        .unwrap();
    let logs = p.h.ctx.logs.conn().unwrap();
    logs.execute_batch("BEGIN IMMEDIATE").unwrap();
    let begun = std::time::Instant::now();
    p.price(94.0).await;
    let heard = || !notices.0.lock().is_empty();
    assert!(within(Duration::from_secs(3), heard).await, "nothing told");
    assert!(begun.elapsed() < Duration::from_secs(3));
    let n = notices.0.lock()[0].clone();
    assert!(n.needs_trader && n.text.contains("not sent"), "{n:?}");
    assert_eq!((n.symbol.as_str(), n.mode.as_str()), (OPT, "live"));
    logs.execute_batch("ROLLBACK").unwrap();
    drop(logs);
    // The Health page has it too, under the leg's own alert.
    let on_the_page = || {
        let conn = p.h.ctx.logs.conn().unwrap();
        let sql = "SELECT COUNT(*) FROM health_alerts WHERE alert_type LIKE 'scalping_protection%' AND alert_type LIKE ?1";
        let like = format!("%{OPT}%");
        conn.query_row(sql, [like], |r| r.get::<_, i64>(0)).unwrap() == 1
    };
    assert!(within(Duration::from_secs(15), on_the_page).await);
}

/// A:X7. A sandbox order book that cannot be read is not an empty one: its
/// resting exits would read as never placed.
#[tokio::test]
async fn a_sandbox_order_book_that_cannot_be_read_is_an_error() {
    let h = H::new().await;
    let gateway = AppGateway::new(Arc::downgrade(&h.ctx));
    assert_eq!(gateway.order_book_rows(RunMode::Sandbox).await, Ok(vec![]));
    let file = h.ctx.data_dir.join("sandbox.db");
    let conn = rusqlite::Connection::open(file).unwrap();
    conn.execute_batch("ALTER TABLE sandbox_orders RENAME TO sandbox_orders_gone")
        .unwrap();
    let read = gateway.order_book_rows(RunMode::Sandbox).await;
    assert!(read.is_err(), "{read:?}");
}

/// Two stops that need the trader are two alerts on the Health page, and one
/// that is over leaves the other standing.
#[tokio::test]
async fn the_health_page_lists_each_stop_until_it_is_over() {
    let p = Page::open().await;
    let say = |symbol: &str, needs_trader: bool| {
        p.h.ctx.bus.publish(Event::ScalpingStop(StopNotice {
            mode: "live".into(),
            symbol: symbol.into(),
            exchange: "NFO".into(),
            product: "MIS".into(),
            text: format!("{symbol} needs you"),
            needs_trader,
        }));
    };
    let open = || {
        let conn = p.h.ctx.logs.conn().unwrap();
        let sql = "SELECT message FROM health_alerts WHERE alert_type LIKE 'scalping_protection%' AND resolved = 0 ORDER BY id";
        let mut st = conn.prepare(sql).unwrap();
        let rows = st.query_map([], |r| r.get::<_, String>(0)).unwrap();
        rows.map(Result::unwrap).collect::<Vec<_>>()
    };
    say(OPT, true);
    say(PUT, true);
    let both = [OPT, PUT].map(|s| format!("{s} needs you"));
    assert!(within(Duration::from_secs(10), || open() == both).await);
    say(OPT, false);
    assert!(within(Duration::from_secs(10), || open() == both[1..]).await);
}
