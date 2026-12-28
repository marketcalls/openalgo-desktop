//! What a message says of a position is what the position book shows. The
//! answer to a Sell of more than is held is lost, and the Sell fills: a trader
//! away from the page was told that the position book shows no open position,
//! while they held a short that nothing protects. The review of 28 December,
//! sixth round.

use super::true_words::{two_alike, NOTHING_MORE, PROTECTS_ALL};
use super::*;

const NONE_OPEN: &str = "no open position";
const SHORT: &str = "The position book shows 65 short.";
const NO_STOP: &str = "No stop here protects it.";
const OTHER_STOP: &str = "was set for a long position and does not protect it.";
const CLOSES_ALL: &str = "A Close still closes all that is open.";
const NOT_KNOWN: &str = "OpenAlgo does not know what you hold in this contract.";

impl M {
    /// `secs` of passes, one every five seconds: with these orders in the order
    /// book while the page reads its list, or, in the `dark`, without one.
    pub(super) async fn passes(&self, dark: bool, secs: i64, rows: &[Value]) {
        if dark {
            self.dark_for(secs).await;
        } else {
            self.passes_with(secs, rows).await;
        }
    }

    /// Closes what the position book shows, whichever side it is on.
    async fn closes_all(&self) {
        let leg = self.mon.exit_leg("live", OPT, "NFO", "MIS");
        assert!(self.mon.close(&leg, None, None).await.is_ok());
    }
}

/// 65 held, and Sell 130 pressed, or Sell 65 twice: the answer to the last one
/// is lost, and all of them fill. Neither the message, nor the Health page, nor
/// the reminder says that nothing is open: each says that 65 are short, that no
/// stop protects them, and what a Close does. And a Close does it.
#[tokio::test]
async fn a_position_that_a_lost_sell_turned_is_not_said_to_be_gone() {
    for dark in [true, false] {
        for (has_stop, twice) in [(false, false), (true, false), (false, true), (true, true)] {
            let case = format!("dark {dark}, a stop {has_stop}, two Sells {twice}");
            let m = monitor();
            if has_stop {
                m.save_stop().await;
            }
            let mut rows = Vec::new();
            if twice {
                m.presses("SELL", 65, Some("E1")).await;
                rows.push(order_row("E1", "SELL", 65, "complete"));
            }
            let last = if twice { 65 } else { 130 };
            m.presses("SELL", last, None).await;
            rows.extend(two_alike("SELL", last));
            *m.gw.net.lock() = -65;
            m.passes(dark, 60, &rows).await;
            let stop = if has_stop { OTHER_STOP } else { NO_STOP };
            let words = [OPT, SHORT, stop, CLOSES_ALL];
            let told = m.alerts.lock().clone();
            assert!(m.heard(0, &words) >= 1, "{case}: {told:?}");
            let listed = m.listed_there();
            for w in &words[1..] {
                assert!(listed.contains(w), "{case}: Health page: {listed}");
            }
            m.passes(dark, 260, &rows).await;
            let told = m.alerts.lock().clone();
            let again = ["sent 5 minutes ago", SHORT, stop, CLOSES_ALL];
            assert_eq!(m.heard(0, &again), 1, "{case}: {told:?}");
            assert_eq!(m.heard(0, &[NONE_OPEN]), 0, "{case}: {told:?}");
            assert!(!m.listed_there().contains(NONE_OPEN), "{case}");
            m.closes_all().await;
            assert_eq!(m.sent(), [65], "{case}");
        }
    }
}

/// The same when the position book shows it only after the trader was told that
/// nothing more is sent for the position they held: they are told again.
#[tokio::test]
async fn a_position_that_turns_after_it_was_told_of_is_told_again() {
    for dark in [true, false] {
        let m = monitor();
        m.save_stop().await;
        m.presses("SELL", 130, None).await;
        let rows = two_alike("SELL", 130);
        m.passes(dark, 15, &rows).await;
        let told = m.alerts.lock().len();
        assert_eq!(m.heard(0, &[SHORT]), 0, "{:?}", m.alerts.lock());
        *m.gw.net.lock() = 0;
        m.passes(dark, 20, &rows).await;
        assert_eq!(m.alerts.lock().len(), told, "{:?}", m.alerts.lock());
        *m.gw.net.lock() = -65;
        m.passes(dark, 20, &rows).await;
        let words = [OPT, "SELL of 130", SHORT, OTHER_STOP, CLOSES_ALL];
        let said = m.heard(told, &words);
        assert_eq!(said, 1, "dark {dark}: {:?}", m.alerts.lock());
    }
}

/// A Buy without an answer opened the position after the trader was told that
/// none is open: they are told that they hold one now.
#[tokio::test]
async fn a_position_that_opens_after_none_was_told_of_is_told() {
    let m = monitor();
    *m.gw.net.lock() = 0;
    m.presses("BUY", 65, None).await;
    m.dark_for(15).await;
    let said = m.heard(0, &[OPT, "BUY of 65", NONE_OPEN]);
    assert_eq!(said, 1, "{:?}", m.alerts.lock());
    *m.gw.net.lock() = 65;
    m.dark_for(20).await;
    let words = [OPT, "BUY of 65", "The position book shows 65 long."];
    let said = m.heard(0, &[words[0], words[1], words[2], NO_STOP, CLOSES_ALL]);
    assert_eq!(said, 1, "{:?}", m.alerts.lock());
}

/// The position beside a Buy without an answer is closed in the broker's app.
/// The Health page does not go on saying that the stop protects it.
#[tokio::test]
async fn a_stop_is_not_said_to_protect_a_position_that_is_gone() {
    let m = M::with_a_stop_on(130).await;
    m.presses("BUY", 130, None).await;
    let rows = two_alike("BUY", 130);
    m.passes_with(5, &rows).await;
    m.is_told_and_listed(&[OPT, PROTECTS_ALL], "still open");
    *m.gw.net.lock() = 0;
    m.passes_with(20, &rows).await;
    let listed = m.listed_there();
    assert!(listed.contains(NONE_OPEN), "{listed}");
    assert!(!listed.contains(PROTECTS_ALL), "{listed}");
    // Only an order that may close a position holds a new one's stop back.
    assert!(!listed.contains("may send nothing"), "{listed}");
}

/// Sell 65 without a stop while the position book cannot be read: nobody knows
/// what is held, so nothing is promised of a Close. Once the book is back, the
/// Close sends nothing beside the Sell, and the trader is told that.
#[tokio::test]
async fn a_close_is_not_promised_while_nobody_knows_what_is_held() {
    for dark in [true, false] {
        let m = monitor();
        *m.gw.unread.lock() = Some("The broker is not answering");
        m.presses("SELL", 65, None).await;
        let record = m.mon.exit_attempt("live", OPT, "NFO", "MIS");
        assert!(record.is_some_and(|a| a.net0_unknown), "not known before");
        m.passes(dark, 60, &[]).await;
        let told = m.alerts.lock().len();
        let said = m.heard(0, &[OPT, "SELL of 65", NOT_KNOWN]);
        assert!(said >= 1, "dark {dark}: {:?}", m.alerts.lock());
        assert!(m.listed_there().contains(NOT_KNOWN), "dark {dark}");
        *m.gw.unread.lock() = None;
        m.passes(dark, 20, &[]).await;
        let words = [OPT, "The position book shows 65 long.", NOTHING_MORE];
        let said = m.heard(told, &words);
        assert_eq!(said, 1, "dark {dark}: {:?}", m.alerts.lock());
        let listed = m.listed_there();
        assert!(listed.contains(NOTHING_MORE), "dark {dark}: {listed}");
        assert!(!listed.contains(CLOSES_ALL), "dark {dark}: {listed}");
        assert_eq!(m.heard(0, &[CLOSES_ALL]), 0, "{:?}", m.alerts.lock());
        m.close_row(65).await;
        assert!(m.sent().is_empty(), "dark {dark}: {:?}", m.sent());
    }
}

/// In the sandbox the first exit was cancelled without a fill, and the answer
/// to the next one is lost. Asked to wait for the next message, the trader gets
/// one when that order turns out not to be there: it was none before, as the
/// first one had a number.
#[tokio::test]
async fn an_exit_that_was_not_placed_is_told_after_one_that_was_cancelled() {
    let m = monitor();
    m.gw.script.lock().extend([None, Some(UNCERTAIN)]);
    m.store.upsert_sl(&leg("analyze")).unwrap();
    m.mon.sync().await;
    let read = async || {
        let rows = vec![order_row("X1", "SELL", 65, "cancelled")];
        let read = book(rows, m.clock.now());
        m.mon.reconcile_book(RunMode::Sandbox, &read).await;
    };
    m.price_after(0, 94.0).await;
    m.clock.advance(chrono::Duration::seconds(5));
    read().await;
    m.price_after(5, 94.0).await;
    assert_eq!(m.sent(), [-65, -65]);
    for _ in 0..8 {
        m.clock.advance(chrono::Duration::seconds(5));
        read().await;
    }
    let waits = m.heard(0, &[OPT, "no answer from the sandbox", "Wait for the next"]);
    assert_eq!(waits, 1, "{:?}", m.alerts.lock());
    let over = m.over.lock().clone();
    let told = over.iter().filter(|t| t.contains("was not placed")).count();
    assert_eq!(told, 1, "{over:?}");
}

/// The same of a Close: the price reached the stop before the ten seconds were
/// over, so the trader was told of the Close by the stop.
#[tokio::test]
async fn a_close_that_was_not_placed_is_told_after_an_exit_that_was_cancelled() {
    let m = monitor();
    m.gw.script.lock().extend([None, Some(UNCERTAIN)]);
    m.store.upsert_sl(&leg("analyze")).unwrap();
    m.mon.sync().await;
    let read = async || {
        let rows = vec![order_row("X1", "SELL", 65, "cancelled")];
        let read = book(rows, m.clock.now());
        m.mon.reconcile_book(RunMode::Sandbox, &read).await;
    };
    m.price_after(0, 94.0).await;
    m.clock.advance(chrono::Duration::seconds(5));
    read().await;
    let row = m.mon.exit_leg("analyze", OPT, "NFO", "MIS");
    let _ = m.mon.close(&row, None, None).await;
    assert_eq!(m.sent(), [-65, -65]);
    m.price_after(5, 94.0).await;
    let waits = m.heard(0, &[OPT, "the stop was reached", "your Close of 65"]);
    assert_eq!(waits, 1, "{:?}", m.alerts.lock());
    for _ in 0..8 {
        m.clock.advance(chrono::Duration::seconds(5));
        read().await;
    }
    let over = m.over.lock().clone();
    let told = over.iter().filter(|t| t.contains("was not placed")).count();
    assert_eq!(told, 1, "{over:?}");
}
