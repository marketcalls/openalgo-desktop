//! An exit that has not got through, as long as it lasts: its stop's row says
//! so, also to a page opened later, a Close still closes what no order has
//! taken, and the trader is told again. (Web #2909 to #2925.)

use super::closes::Page;
use super::server_stop::{holding, long_65};
use super::*;

/// What the row of the stop says of its exit: the state and the message.
async fn row(p: &Page) -> (String, String) {
    let row = p.listed().await;
    let text = |field: &str| row[field].as_str().unwrap_or_default().to_string();
    (text("exit_state"), text("exit_message"))
}

fn message(b: &Value) -> &str {
    b["message"].as_str().unwrap_or_default()
}

fn says(told: &str, words: &[&str]) {
    for w in words {
        assert!(told.contains(w), "{w}: {told}");
    }
}

// ------------------------------------------------------------- the row

/// The broker refuses the stop's exit again and again. The row says so and
/// why, to a page opened later too, until an order has filled.
#[tokio::test]
async fn an_exit_that_is_refused_is_on_the_row_until_one_fills() {
    let p = long_65().await;
    assert_eq!(row(&p).await, Default::default(), "nothing was tried");
    p.answers(&[Err("No margin"), Err("No margin"), Ok("A3")]);
    p.price(94.0).await;
    for secs in [0, 4] {
        p.price_after(secs, 93.0).await;
        let (state, said) = row(&p).await;
        assert_eq!(state, "retrying", "{said}");
        says(&said, &["No margin", "tried again", "beyond the stop"]);
    }
    p.price_after(7, 93.0).await;
    assert_eq!(p.sold(OPT), 3 * 65, "two of them refused");
    p.pass(1, &[("A3", "SELL", 65, "complete")]).await;
    assert_eq!(row(&p).await, Default::default(), "it has filled");
}

/// The broker refuses the first exit and takes the next one, which has not
/// filled yet: the row does not say that the last one did not get through.
#[tokio::test]
async fn an_exit_that_was_sent_again_says_that_it_waits_for_its_fill() {
    let p = long_65().await;
    p.answers(&[Err("No margin"), Ok("A2")]);
    p.price(94.0).await;
    says(&row(&p).await.1, &["last exit did not get through"]);
    p.price_after(4, 93.0).await;
    let (state, said) = row(&p).await;
    assert_eq!(state, "retrying", "{said}");
    says(&said, &["No margin", "sent again", "has not filled yet"]);
    assert!(!said.contains("last exit"), "{said}");
    p.pass(1, &[("A2", "SELL", 65, "rejected")]).await;
    let (_, said) = row(&p).await;
    says(
        &said,
        &["last exit did not get through", "A2", "tried again"],
    );
}

/// An order the broker takes and then rejects is a refusal too.
#[tokio::test]
async fn an_exit_rejected_after_it_was_accepted_is_on_the_row() {
    let p = long_65().await;
    p.price(94.0).await;
    p.pass(1, &[("MOCK-1", "SELL", 65, "rejected")]).await;
    let (state, said) = row(&p).await;
    assert_eq!(state, "retrying", "{said}");
    says(&said, &["MOCK-1", "rejected", "tried again"]);
}

/// The answer to an exit order is lost: the row needs the trader, and says
/// which part is not sent again and what to do. Beside a second order that is
/// refused it says both.
#[tokio::test]
async fn a_part_without_an_answer_is_on_the_row() {
    let f = freeze_chunk();
    for the_other in ["there is none", "refused"] {
        let alone = the_other == "there is none";
        let p = holding(if alone { f } else { 2 * f }).await;
        p.loses_an_answer();
        p.answers(&[Err("No margin"), Err("No margin"), Err("No margin")]);
        p.price(94.0).await;
        p.price_after(6, 93.0).await;
        p.price_after(6, 93.0).await;
        let (state, said) = row(&p).await;
        let part = f.to_string();
        says(&said, &["not confirmed", &part, "Health page"]);
        if alone {
            assert_eq!(state, "needs_you", "{said}");
        } else {
            assert_eq!(state, "needs_you_retrying", "{said}");
            says(&said, &["No margin", "still protects the other"]);
        }
    }
}

// ----------------------------------------------- a Close beside a lost one

/// A Close in two orders of which the answer to the first is lost. The other
/// half was never sent: pressed again, Close or F6 sends that half and no
/// more, and says what is held back. With nothing left it names the order and
/// the way out.
#[tokio::test]
async fn the_part_of_a_close_that_was_never_sent_can_be_closed() {
    let f = freeze_chunk();
    for by_f6 in [false, true] {
        let p = holding(2 * f).await;
        p.lists(&[OPT], "live");
        p.loses_an_answer();
        let (_, b) = p.close(OPT, 2 * f).await;
        says(message(&b), &[&f.to_string(), "not sent", "Close again"]);
        assert_eq!(p.sold(OPT), f, "{b}");
        let again = || async {
            if by_f6 {
                p.close_all().await.1
            } else {
                p.close(OPT, 2 * f).await.1
            }
        };
        p.h.clock.advance(chrono::Duration::seconds(5));
        let b = again().await;
        assert_eq!(p.sold(OPT), 2 * f, "the other half goes out: {b}");
        assert_ne!(b["status"], "success", "{b}");
        let half = format!("{f} was sent");
        says(message(&b), &[&half, "not confirmed", "Health page"]);
        p.h.clock.advance(chrono::Duration::seconds(5));
        let b = again().await;
        assert_eq!(p.sold(OPT), 2 * f, "nothing is left to send: {b}");
        let order = format!("Close of {f}");
        says(message(&b), &[&order, "not confirmed", "Health page"]);
        assert_eq!(b["unannounced"], true, "the page has to say it");
    }
}

/// The same beside an order of the Sell key: it may have closed 65 of 130.
#[tokio::test]
async fn a_close_sends_what_a_sell_without_an_answer_leaves() {
    let p = holding(130).await;
    p.sells_without_an_answer(65).await;
    p.h.clock.advance(chrono::Duration::seconds(5));
    let (s, b) = p.close(OPT, 130).await;
    assert_eq!(s, StatusCode::CONFLICT, "{b}");
    assert_eq!(p.sold(OPT), 130, "{b}");
    says(message(&b), &["65 was sent", "SELL of 65", "not confirmed"]);
    // A Close of what it leaves has nothing to say of it.
    let p = holding(130).await;
    p.sells_without_an_answer(65).await;
    let (s, b) = p.close(OPT, 65).await;
    assert_eq!(s, StatusCode::OK, "{b}");
}

// ---------------------------------------------------------- told again

impl M {
    /// The stop is hit, its exit's answer is lost, and `secs` go by: with an
    /// order book that does not show it, or, in the `dark`, without one.
    async fn loses_its_exit(&self, dark: bool, secs: i64) {
        self.gw.script.lock().push_back(Some(UNCERTAIN));
        self.save_stop().await;
        self.price_after(0, 94.0).await;
        self.waits(dark, secs).await;
    }

    async fn waits(&self, dark: bool, secs: i64) {
        for _ in 0..secs / 5 {
            self.clock.advance(chrono::Duration::seconds(5));
            if dark {
                self.mon.order_book_unread(RunMode::Live).await;
            } else {
                self.order_book(vec![]).await;
            }
        }
    }
}

/// An order without an answer is told of again after 5 and after 15 minutes
/// while the position still shows open.
#[tokio::test]
async fn an_order_without_an_answer_is_told_of_again() {
    for dark in [false, true] {
        let m = monitor();
        m.loses_its_exit(dark, 280).await;
        let before = m.alerts.lock().len();
        for (secs, minutes) in [(40, "5 minutes"), (600, "15 minutes")] {
            assert_eq!(m.heard(0, &[minutes]), 0, "{minutes}: dark {dark}");
            m.waits(dark, secs).await;
            let words = [OPT, minutes, "exit of 65", "still shows open"];
            let told = m.alerts.lock().clone();
            assert_eq!(m.heard(0, &words), 1, "{minutes}: dark {dark}, {told:?}");
        }
        m.waits(dark, 1200).await;
        assert_eq!(m.alerts.lock().len(), before + 2, "and no more");
        assert_eq!(m.sent(), [-65]);
    }
}

/// The position is found closed: that is said, once, and nobody is told that
/// it is still open.
#[tokio::test]
async fn an_order_without_an_answer_whose_position_is_gone_is_said_to_be() {
    for dark in [false, true] {
        let m = monitor();
        m.loses_its_exit(dark, 100).await;
        *m.gw.net.lock() = 0;
        m.waits(dark, 1500).await;
        let told = m.alerts.lock().clone();
        assert_eq!(m.heard(0, &["still shows open"]), 0, "{told:?}");
        let gone = m.heard(0, &[OPT, "no open position", "exit of 65"]);
        assert_eq!(gone, 1, "dark {dark}: {told:?}");
    }
}

// ------------------------------------------- a stop changed during its exit

/// The stop is removed, or saved with another level, while the only order of
/// its exit is at the broker: the trader is told that it had fired already.
#[tokio::test]
async fn a_stop_removed_or_changed_during_its_only_order_says_it_had_fired() {
    for removed in [true, false] {
        let m = monitor();
        m.send_an_exit("live").await;
        if removed {
            m.remove_stop().await;
        } else {
            m.save_stop().await;
        }
        m.gw.answer_now();
        m.mon.wait_idle().await;
        let told = m.alerts.lock().clone();
        assert_eq!(told.len(), 1, "{told:?}");
        let what = if removed { "removed it" } else { "changed it" };
        says(&told[0], &[OPT, "already fired", what, "65"]);
        assert_eq!(m.sent(), [-65]);
    }
}

/// One that was left alone, or goes after its exit was accepted, had fired in
/// plain sight: nothing more is said.
#[tokio::test]
async fn a_stop_that_was_left_alone_during_its_exit_says_nothing() {
    let m = monitor();
    m.send_an_exit("live").await;
    m.gw.answer_now();
    m.mon.wait_idle().await;
    m.remove_stop().await;
    assert_eq!(m.alerts.lock().clone(), Vec::<String>::new());
}
