//! The position book hangs, cannot be read or is behind, and an answer comes
//! late: a stop, a Close and the page's own orders still sell each lot once,
//! no stop goes without proof, and what the trader is told is true.

use super::*;
use openalgo_desktop_lib::scalping::monitor::{Ask, Entry, NotClosed, Sent};

const PUT: &str = "NIFTY06OCT2622000PE";
const MORE: [&str; 3] = [PUT, "NIFTY06OCT2622100CE", "NIFTY06OCT2622100PE"];

/// What a Close came to, in one line.
fn came_to(closed: Result<Sent, NotClosed>) -> String {
    match closed {
        Ok(sent) => format!("sent {}", sent.quantity()),
        Err(NotClosed::Flat(why) | NotClosed::Missing(why)) => why,
        Err(NotClosed::Refused(status, why)) => format!("{status}: {why}"),
    }
}

impl M {
    /// Close pressed on a row that shows `quantity` long.
    async fn close_row(&self, quantity: i64) -> String {
        let leg = self.mon.exit_leg("live", OPT, "NFO", "MIS");
        let ask = Ask {
            action: "SELL".into(),
            quantity,
        };
        came_to(self.mon.close(&leg, Some(&ask), None).await)
    }

    /// The page placed `action` `quantity`, and the broker accepted it.
    async fn page_order(&self, order_id: &str, action: &str, quantity: i64) {
        let leg = self.mon.exit_leg("live", OPT, "NFO", "MIS");
        let entry = Entry {
            order_id,
            action,
            quantity,
            sent_at: self.clock.now(),
        };
        self.mon.entered(&leg, entry).await;
    }

    /// The position the exit order `X1` sold is gone from the position book.
    async fn sold_out(&self) {
        *self.gw.net.lock() = 0;
        let sold = order_row("X1", "SELL", 65, "complete");
        self.order_book(vec![sold]).await;
    }
}

// ------------------------------------------------------------ the book hangs

/// The stop is hit and its position read hangs. The trader presses Close:
/// nothing was sent yet, so the Close goes out, and the stop sends nothing
/// beside it once its read is over. The Close was refused with "its exit is
/// being sent now" for as long as the read hung.
#[tokio::test(start_paused = true)]
async fn a_close_goes_out_while_the_stops_position_read_hangs() {
    let m = monitor();
    m.save_stop().await;
    let hung = m.gw.gate();
    m.mon.process_tick(OPT, "NFO", 94.0).await;
    m.gw.entered.notified().await;
    m.gw.release();
    assert_eq!(m.close_row(65).await, "sent 65");
    hung.notify_one();
    m.mon.wait_idle().await;
    m.mon.process_tick(OPT, "NFO", 93.0).await;
    m.mon.wait_idle().await;
    assert_eq!(m.sent(), [-65], "sold once");
    m.sold_out().await;
    assert_eq!(m.mon.leg_count(), 0);
    assert_eq!((m.alerts.lock().len(), m.over.lock().len()), (0, 0));
}

/// The same read, with nobody pressing Close: the stop gives it up after 5
/// seconds and the trader is told. It waited for the broker's HTTP limit of
/// 30 seconds, claimed the leg again at once and said nothing.
#[tokio::test(start_paused = true)]
async fn a_stop_whose_position_read_hangs_gives_up_and_says_so() {
    let m = monitor();
    m.save_stop().await;
    m.gw.gate();
    m.mon.process_tick(OPT, "NFO", 94.0).await;
    m.gw.entered.notified().await;
    m.gw.release();
    tokio::time::sleep(Duration::from_secs(6)).await;
    let told = m.alerts.lock().clone();
    assert_eq!(told.len(), 1, "{told:?}");
    assert!(told[0].contains("no exit was sent"), "{told:?}");
    assert_eq!(m.sent(), [0i64; 0]);
    m.price_after(3, 93.0).await;
    assert_eq!(m.sent(), [-65], "tried again");
}

// -------------------------------------------------- a row older than the exit

/// The stop closed the position a second ago; the page's row still shows it
/// and the position book cannot be read. Close sold it a second time.
#[tokio::test]
async fn a_close_from_an_old_row_just_after_the_stop_sends_nothing() {
    let m = monitor();
    m.save_stop().await;
    m.price_after(0, 94.0).await;
    m.sold_out().await;
    assert_eq!(m.mon.leg_count(), 0, "closed by its stop");
    m.clock.advance(chrono::Duration::seconds(1));
    *m.gw.unread.lock() = Some("Too many requests");
    let said = m.close_row(65).await;
    assert_eq!(m.sent(), [-65], "sold twice: {said}");
    for w in ["Nothing was sent", "less than a minute", OPT] {
        assert!(said.contains(w), "{said}");
    }
}

/// The same after the trader's own Close of a position without a stop.
#[tokio::test]
async fn a_second_close_from_an_old_row_on_an_unread_book_sends_nothing() {
    let m = monitor();
    assert_eq!(m.close_row(65).await, "sent 65");
    m.sold_out().await;
    m.clock.advance(chrono::Duration::seconds(1));
    *m.gw.unread.lock() = Some("Too many requests");
    let said = m.close_row(65).await;
    assert_eq!(m.sent(), [-65], "sold twice: {said}");
    // The page has read its rows again long since.
    m.clock.advance(chrono::Duration::seconds(60));
    assert_eq!(m.close_row(65).await, "sent 65", "never held back for good");
}

/// Nothing was closed: a refused Close pressed again goes by the row when
/// the position book cannot be read, as before.
#[tokio::test]
async fn a_refused_close_can_be_pressed_again_on_an_unread_book() {
    let m = monitor();
    *m.gw.unread.lock() = Some("Too many requests");
    m.gw.script.lock().push_back(Some("No margin"));
    assert_eq!(m.close_row(65).await, "sent 0");
    assert_eq!(m.close_row(65).await, "sent 65");
}

// ------------------------------------------------------------ late answers

/// A Close of a position without a stop has no answer: the trader is told to
/// wait for the next message. The refusal is that message; it never came.
#[tokio::test]
async fn a_late_refusal_of_a_close_without_a_stop_is_told() {
    let m = Arc::new(monitor());
    m.gw.script.lock().push_back(Some("No margin"));
    m.gw.hold_answers();
    let page = m.clone();
    let pressed = tokio::spawn(async move { page.close_row(65).await });
    m.gw.placing.notified().await;
    m.clock.advance(chrono::Duration::seconds(11));
    m.order_book(vec![]).await;
    assert_eq!(m.alerts.lock().len(), 1, "no answer yet");
    m.gw.answer_now();
    pressed.await.unwrap();
    let told = m.alerts.lock().clone();
    assert_eq!(told.len(), 2, "{told:?}");
    for w in ["No margin", "still open", "Press Close again"] {
        assert!(told[1].contains(w), "{told:?}");
    }
    // Pressed again and refused at once: the page's own answer says it.
    m.gw.script.lock().push_back(Some("No margin"));
    m.close_row(65).await;
    assert_eq!(m.alerts.lock().len(), 2, "{:?}", m.alerts.lock());
}

// ------------------------------------------------ what an exit leaves behind

/// Four positions closed at once: the pass that sees them filled reads the
/// position book once, not once for each.
#[tokio::test]
async fn one_pass_reads_the_position_book_once() {
    let m = monitor();
    m.gw.also.lock().extend(MORE.map(|s| (s, 65)));
    let mut rows = Vec::new();
    for (i, symbol) in [OPT].into_iter().chain(MORE).enumerate() {
        let leg = m.mon.exit_leg("live", symbol, "NFO", "MIS");
        assert_eq!(came_to(m.mon.close(&leg, None, None).await), "sent 65");
        let mut row = order_row(&format!("X{}", i + 1), "SELL", 65, "complete");
        row["symbol"] = json!(symbol);
        rows.push(row);
    }
    m.gw.books.lock().clear();
    m.order_book(rows).await;
    assert_eq!(m.gw.books.lock().len(), 1);
}

/// The exit filled and the position was bought back in the broker's app, so
/// the book never showed what the exit left. An hour later one zero or one
/// empty read is no proof: the stop stays until zero has lasted.
#[tokio::test]
async fn a_finished_exit_does_not_take_the_stop_an_hour_later() {
    for empty in [false, true] {
        let m = monitor();
        m.save_stop().await;
        m.price_after(0, 94.0).await;
        for _ in 0..12 {
            m.order_book(vec![order_row("X1", "SELL", 65, "complete")])
                .await;
            m.clock.advance(chrono::Duration::seconds(5));
        }
        assert_eq!(m.mon.leg_count(), 1);
        m.clock.advance(chrono::Duration::seconds(3600));
        *m.gw.empty.lock() = empty;
        *m.gw.net.lock() = 0;
        m.price_after(0, 94.0).await;
        assert_eq!(m.mon.leg_count(), 1, "one read took it (empty: {empty})");
        *m.gw.empty.lock() = false;
        *m.gw.net.lock() = 65;
        m.price_after(4, 93.0).await;
        assert_eq!(m.sent(), [-65, -65], "and it still protects");
    }
}
