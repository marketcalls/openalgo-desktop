//! Every sentence that says what a stop or a Close does is what it does. The
//! message about an order that two in the order book could be said that a stop
//! on the contract sends nothing, and that the trader is on their own: beside a
//! Buy, or a Sell of a part, the stop went on, and sold what the trader had
//! just sold at the broker. The review of 28 December, fifth round.

use super::*;

pub(super) const PROTECTS_ALL: &str = "The stop still protects the position.";
pub(super) const NOTHING_MORE: &str = "othing more is sent for this position";
const REMOVE_IT_FIRST: &str = "remove the stop here first";
/// What the trader is asked to do only when nothing protects the position.
const ON_THEIR_OWN: &str = "manage this position yourself";

pub(super) fn protects_the_other(quantity: i64) -> String {
    format!("The stop still protects the other {quantity}.")
}

/// Two orders in the order book that one without an answer could be.
pub(super) fn two_alike(action: &str, quantity: i64) -> Vec<Value> {
    let row = |id| order_row(id, action, quantity, "open");
    ["B1", "B2"].map(row).to_vec()
}

impl M {
    /// `held` with its stop.
    pub(super) async fn with_a_stop_on(held: i64) -> Self {
        let m = monitor();
        *m.gw.net.lock() = held;
        m.save_stop().await;
        m
    }

    /// `secs` of passes with this order book, one every five seconds, while the
    /// page reads its list.
    pub(super) async fn passes_with(&self, secs: i64, rows: &[Value]) {
        for _ in 0..secs / 5 {
            self.clock.advance(chrono::Duration::seconds(5));
            drop(self.mon.positions("live").await);
            self.order_book(rows.to_vec()).await;
        }
    }

    /// What the Health page lists.
    pub(super) fn listed_there(&self) -> String {
        let held = self.mon.held_orders();
        let each: Vec<&str> = held.iter().map(|h| h.message.as_str()).collect();
        each.join("\n")
    }

    /// Told once with each of `words`, which the Health page shows as well.
    pub(super) fn is_told_and_listed(&self, words: &[&str], case: &str) {
        let told = self.alerts.lock().clone();
        assert_eq!(self.heard(0, words), 1, "{case}: {words:?}: {told:?}");
        let listed = self.listed_there();
        for w in words {
            assert!(listed.contains(w), "{case}: {w}: Health page: {listed}");
        }
    }
}

/// What is said of the stop beside an order that two in the order book could be
/// is what the stop sends when it is hit: all of the position beside a Buy, the
/// rest of it beside a Sell of a part, and nothing beside a Sell of all of it.
/// Only then is the trader asked to manage the position themselves.
#[tokio::test]
async fn an_order_that_two_in_the_book_fit_says_what_the_stop_sends() {
    let nothing = NOTHING_MORE.to_string();
    for (held, action, quantity, says, sends) in [
        (130, "BUY", 130, PROTECTS_ALL.to_string(), vec![-130]),
        (130, "BUY", 65, PROTECTS_ALL.to_string(), vec![-130]),
        (260, "SELL", 65, protects_the_other(195), vec![-195]),
        (260, "SELL", 130, protects_the_other(130), vec![-130]),
        (130, "SELL", 130, nothing, vec![]),
    ] {
        let case = format!("{held} held, {action} {quantity}");
        let m = M::with_a_stop_on(held).await;
        m.presses(action, quantity, None).await;
        m.passes_with(5, &two_alike(action, quantity)).await;
        let words: [&str; 4] = [OPT, "nothing tells them apart", "not sent again", &says];
        m.is_told_and_listed(&words, &case);
        let alone = usize::from(sends.is_empty());
        let told = m.alerts.lock().clone();
        assert_eq!(m.heard(0, &[ON_THEIR_OWN]), alone, "{case}: {told:?}");
        m.price_after(0, 94.0).await;
        assert_eq!(m.sent(), sends, "{case}");
    }
}

/// Told that the stop still protects the position beside such a Buy, the trader
/// closes it, and the Close rests: from then on nothing more is sent, which the
/// message said and the Health page kept saying otherwise.
#[tokio::test]
async fn what_was_said_beside_an_unclear_buy_changes_with_a_close() {
    let m = M::with_a_stop_on(130).await;
    m.presses("BUY", 130, None).await;
    let mut rows = two_alike("BUY", 130);
    m.passes_with(5, &rows).await;
    m.is_told_and_listed(&["nothing tells them apart", PROTECTS_ALL], "before");
    let told = m.alerts.lock().len();
    let said = m.close_row(130).await;
    assert_eq!(m.sent(), [-130], "{said}");
    rows.push(order_row("X1", "SELL", 130, "open"));
    m.passes_with(20, &rows).await;
    let said = m.heard(told, &[OPT, "X1", NOTHING_MORE]);
    assert_eq!(said, 1, "{:?}", m.alerts.lock());
    let listed = m.listed_there();
    assert!(listed.contains(NOTHING_MORE), "{listed}");
    assert!(!listed.contains(PROTECTS_ALL), "{listed}");
}

/// The same for an order the broker accepted and its order book does not show
/// any more, and for one without an answer that is not in it. When the position
/// book then shows what is left without that order, nobody can say whether it
/// may still take that too, and the trader is told.
#[tokio::test]
async fn an_order_that_is_not_in_the_book_says_what_the_stop_sends() {
    for (id, what, named) in [
        (Some("E1"), "no longer shows it", "rder E1"),
        (None, "did not find it", "SELL of 130"),
    ] {
        let m = M::with_a_stop_on(260).await;
        m.presses("SELL", 130, id).await;
        m.passes_with(60, &[]).await;
        let the_other = protects_the_other(130);
        let words: [&str; 4] = [OPT, what, "not sent again", &the_other];
        m.is_told_and_listed(&words, what);
        assert_eq!(m.heard(0, &["resume protection"]), 0, "it is not paused");
        let told = m.alerts.lock().len();
        *m.gw.net.lock() = 130;
        m.passes_with(20, &[]).await;
        let said = m.heard(told, &[OPT, named, NOTHING_MORE]);
        assert_eq!(said, 1, "{what}: {:?}", m.alerts.lock());
        let listed = m.listed_there();
        assert!(listed.contains(NOTHING_MORE), "{what}: {listed}");
        m.price_after(0, 94.0).await;
        assert!(m.sent().is_empty(), "{what}: {:?}", m.sent());
    }
}

/// A Close in two orders: the second is refused, and the broker refuses to
/// cancel the first. The stop sends the second part, so "no other exit is sent
/// beside it" was not so.
#[tokio::test]
async fn an_exit_whose_cancel_was_refused_says_what_the_stop_sends() {
    let f = freeze_chunk();
    let m = M::with_a_stop_on(2 * f).await;
    m.gw.script.lock().extend([None, Some("No margin")]);
    m.close_row(2 * f).await;
    let mut x1 = BookOrder::from_row(&order_row("X1", "SELL", f, "open")).unwrap();
    x1.change_refused = true;
    let read = BookSnapshot::new(vec![x1], m.clock.now());
    m.mon.reconcile_book(RunMode::Live, &read).await;
    let the_other = protects_the_other(f);
    let words: [&str; 3] = ["X1", "refused a cancel or a change", &the_other];
    m.is_told_and_listed(&words, "a part of it");
    m.price_after(0, 94.0).await;
    assert_eq!(m.sent(), [-f, -f, -f], "the second part once more");
}

/// Whoever closes the position in the broker's app while the order book cannot
/// be read leaves a stop here that may sell it again.
#[tokio::test]
async fn who_closes_the_position_at_the_broker_is_told_to_remove_the_stop_first() {
    for (held, id) in [(130, Some("E1")), (130, None), (260, None)] {
        let m = M::with_a_stop_on(held).await;
        m.presses("SELL", 130, id).await;
        m.dark_for(40).await;
        let said = m.heard(0, &[OPT, "close the position there", REMOVE_IT_FIRST]);
        assert_eq!(said, 1, "{held}, {id:?}: {:?}", m.alerts.lock());
    }
}

/// What is left has to be another for ten seconds before it is told: the books
/// can be behind each other for a moment.
#[tokio::test]
async fn a_rest_that_was_another_for_five_seconds_is_not_told() {
    let m = M::with_a_stop_on(260).await;
    m.presses("SELL", 130, None).await;
    m.passes_with(15, &[]).await;
    let the_other = protects_the_other(130);
    assert_eq!(m.heard(0, &[&the_other]), 1, "{:?}", m.alerts.lock());
    *m.gw.net.lock() = 130;
    m.passes_with(5, &[]).await;
    *m.gw.net.lock() = 260;
    m.passes_with(30, &[]).await;
    assert_eq!(m.heard(0, &[NOTHING_MORE]), 0, "{:?}", m.alerts.lock());
}

/// Nothing is said of the rest of a position while the position book shows none.
#[tokio::test]
async fn nothing_is_said_of_the_rest_of_a_position_that_is_gone() {
    let m = M::with_a_stop_on(260).await;
    m.presses("SELL", 130, None).await;
    m.dark_for(15).await;
    let the_other = protects_the_other(130);
    assert_eq!(m.heard(0, &[&the_other]), 1, "{:?}", m.alerts.lock());
    let told = m.alerts.lock().clone();
    *m.gw.net.lock() = 0;
    m.dark_for(60).await;
    assert_eq!(*m.alerts.lock(), told);
}

/// A Buy without an answer while the order book cannot be read adds to a
/// position that has its stop: "no stop-loss is set for that" was not so.
#[tokio::test]
async fn a_buy_without_an_answer_leaves_the_position_its_stop() {
    let m = M::with_a_stop_on(130).await;
    m.presses("BUY", 130, None).await;
    m.dark_for(15).await;
    let said = m.heard(0, &[OPT, "BUY of 130", PROTECTS_ALL]);
    assert_eq!(said, 1, "{:?}", m.alerts.lock());
    let said = m.heard(0, &["no stop-loss"]);
    assert_eq!(said, 0, "{:?}", m.alerts.lock());
    m.price_after(0, 94.0).await;
    assert_eq!(m.sent(), [-130]);
}

/// A refused exit is not tried again beside a Close that rests, whatever the
/// price: the row does not promise it.
#[tokio::test]
async fn the_row_promises_no_exit_beside_a_close_that_rests() {
    let m = M::with_a_stop_on(130).await;
    m.gw.script.lock().push_back(Some("No margin"));
    m.price_after(0, 94.0).await;
    m.close_row(130).await;
    let key = m.mon.exit_leg("live", OPT, "NFO", "MIS").key();
    let row = m.mon.unfinished(&key).unwrap().message;
    assert!(row.contains("No margin"), "{row}");
    let promise = "beyond the stop, for what no other order may still close";
    assert!(row.contains(promise), "{row}");
    m.price_after(20, 93.0).await;
    assert_eq!(m.sent(), [-130, -130], "nothing beside the Close");
    let said = m.heard(0, &["No margin", promise]);
    assert_eq!(said, 1, "{:?}", m.alerts.lock());
}

/// The exit without an answer was not placed, but a Sell of all of it may still
/// fill: the stop does not protect "that part again".
#[tokio::test]
async fn an_exit_that_was_not_placed_says_what_the_stop_sends() {
    for id in [Some("E1"), None] {
        let m = M::with_a_stop_on(130).await;
        m.gw.script.lock().push_back(Some(UNCERTAIN));
        m.price_after(0, 94.0).await;
        m.presses("SELL", 130, id).await;
        let row = |id| order_row(id, "SELL", 130, "open");
        let rows: Vec<Value> = id.map(row).into_iter().collect();
        m.passes_with(60, &rows).await;
        let held = m.mon.held_orders();
        let exit = held.iter().find(|h| h.id.ends_with("#0")).unwrap();
        let marked = m.mon.confirm_not_placed(&exit.id).await;
        assert_eq!(marked, Ok(true), "{id:?}");
        let over = m.over.lock().last().cloned().unwrap_or_default();
        for w in [OPT, "not placed", NOTHING_MORE] {
            assert!(over.contains(w), "{id:?}: {w}: {over}");
        }
        m.price_after(20, 93.0).await;
        assert_eq!(m.sent(), [-130], "{id:?}: nothing beside the Sell");
    }
}

/// Without a stop, none is said to act again.
#[tokio::test]
async fn the_end_of_a_wait_does_not_speak_of_a_stop_that_is_not_there() {
    for has_stop in [true, false] {
        let m = monitor();
        *m.gw.net.lock() = 260;
        if has_stop {
            m.save_stop().await;
        }
        m.presses("SELL", 130, Some("E1")).await;
        m.dark_for(40).await;
        *m.gw.net.lock() = 130;
        m.dark_for(40).await;
        let over = m.over.lock().last().cloned().unwrap_or_default();
        assert!(over.contains("waited for are over"), "{has_stop}: {over}");
        assert_eq!(over.contains("the stop"), has_stop, "{over}");
    }
}

/// Two orders hold the stop back: to cancel one of them is not enough.
#[tokio::test]
async fn a_stop_behind_two_orders_that_rest_names_both() {
    let m = M::with_a_stop_on(260).await;
    for id in ["E1", "E2"] {
        m.presses("SELL", 130, Some(id)).await;
    }
    let rows = ["E1", "E2"].map(|id| order_row(id, "SELL", 130, "open"));
    m.passes_with(15, &rows).await;
    m.price_after(0, 94.0).await;
    let words = [OPT, "orders E1, E2", "cancel them there"];
    assert_eq!(m.heard(0, &words), 1, "{:?}", m.alerts.lock());
}
