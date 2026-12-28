//! A cancel or change of an entry that the broker refused, and shows as the
//! order's own status, while the leg holds more than that entry: the old side
//! of a flip, or the part a restart found filled. Both are watched, so the
//! message must not say that no stop goes out, nor tell the trader to close
//! them at the broker, where the stop would sell them a second time.

use super::late_fills::Side;
use super::*;
use openalgo_desktop_lib::strategy::dispatch::BookOrder;

impl Flip {
    /// The order book shows the entry as rejected behind a refused cancel;
    /// `filled` of it have traded.
    async fn change_refused(&self, filled: i64) -> String {
        let entry = self.last("entry");
        let row = json!({
            "orderid": entry.broker_order_id, "symbol": "RELIANCE", "exchange": "NSE",
            "action": entry.action, "quantity": entry.qty, "product": "MIS",
            "order_status": "open", "filled_quantity": filled,
            "average_price": if filled > 0 { 1000.0 } else { 0.0 },
        });
        let order = BookOrder {
            change_refused: true,
            ..BookOrder::from_row(&row).unwrap()
        };
        let book = BookSnapshot::new(vec![order], self.t.clock.now());
        for _ in 0..2 {
            self.t
                .m
                .reconcile_book(RunMode::Sandbox, &book)
                .await
                .unwrap();
        }
        let mut said = self.messages("order_change_refused");
        assert_eq!(said.len(), 1, "told once: {said:?}");
        said.remove(0)
    }
}

/// The position is watched, and closing it elsewhere would sell it twice.
/// `what_fills` is said of what the entry still fills, `way_out` of how to
/// close what is held.
fn check_words(said: &str, held: &str, what_fills: &str, way_out: &str) {
    for part in [
        held,
        "OpenAlgo watches it with its stop-loss at 980.",
        "Do not close that position at the broker: OpenAlgo still manages it and would close it a second time.",
        what_fills,
        way_out,
    ] {
        assert!(said.contains(part), "{part}: {said}");
    }
    for wrong in ["this leg sends no exit", "close the position yourself"] {
        assert!(!said.contains(wrong), "{wrong}: {said}");
    }
}

#[tokio::test]
async fn the_old_side_of_a_flip_is_told_as_watched() {
    let f = Flip::start(json!([signal_leg(1, "RELIANCE", "both")]), json!({})).await;
    f.flip(After::ExitRefusedEntryResting, 1000.0).await;
    let said = f.change_refused(0).await;
    check_words(
        &said,
        "10 RELIANCE long is still open.",
        "Until it ends, what it fills is not closed",
        "A long_exit alert closes it alone",
    );
    // It is true: its stop goes out while the entry works on.
    let n = f.count();
    f.price(979.0).await;
    assert_eq!(f.sent(n), ["SELL 10 exit_sl"]);
}

#[tokio::test]
async fn what_had_filled_before_a_restart_is_told_as_watched() {
    let f = Flip::part_filled(Side::Long).await;
    f.restart().await;
    let said = f.change_refused(4).await;
    check_words(
        &said,
        "4 RELIANCE long is still open.",
        "What more it fills is added to the leg and watched with it.",
        "Use Close leg to close it now.",
    );
    let n = f.count();
    f.price(979.0).await;
    assert_eq!(f.sent(n), ["SELL 4 exit_sl"]);
}

/// Without a restart the leg waits for its entry, and nothing goes out.
#[tokio::test]
async fn an_entry_alone_still_says_that_no_exit_goes_out() {
    let f = Flip::part_filled(Side::Long).await;
    let said = f.change_refused(4).await;
    for part in ["this leg sends no exit", "close the position yourself"] {
        assert!(said.contains(part), "{part}: {said}");
    }
    let n = f.count();
    f.price(979.0).await;
    assert!(f.sent(n).is_empty());
}

/// The old side is on its way out: there is nothing to do about it.
#[tokio::test]
async fn an_old_side_that_is_being_closed_is_told_so() {
    let f = Flip::start(json!([signal_leg(1, "RELIANCE", "both")]), json!({})).await;
    assert!(f.alert("short_entry").await.flipped);
    let said = f.change_refused(0).await;
    assert!(said.contains("10 RELIANCE long is being closed."), "{said}");
    for wrong in ["is still open", "Close leg", "this leg sends no exit"] {
        assert!(!said.contains(wrong), "{wrong}: {said}");
    }
}
