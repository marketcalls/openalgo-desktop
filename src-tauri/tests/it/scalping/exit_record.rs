//! One record of exit orders per position (monitor level): what a stop
//! sends when its exit, or a part of it, is already on its way, whatever
//! happened to the stop meanwhile.

use super::*;

/// TEMPORARY (`three_orders::zz_figures`).
pub(super) static SPIN: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

impl M {
    /// The quantity of every order sent so far, sells negative.
    pub(super) fn sent(&self) -> Vec<i64> {
        let signed = |o: &OrderPayload| match o.action.as_str() {
            "BUY" => o.quantity,
            _ => -o.quantity,
        };
        self.gw
            .placed
            .lock()
            .iter()
            .map(|(_, o)| signed(o))
            .collect()
    }

    /// A price `secs` later, judged to the end.
    pub(super) async fn price_after(&self, secs: i64, ltp: f64) {
        self.clock.advance(chrono::Duration::seconds(secs));
        self.mon.process_tick(OPT, "NFO", ltp).await;
        while SPIN.load(std::sync::atomic::Ordering::SeqCst) && self.mon.task_count() > 0 {
            tokio::task::yield_now().await;
        }
        self.mon.wait_idle().await;
    }

    /// The stop saved (again), as the page does it.
    pub(super) async fn save_stop(&self) {
        self.store.upsert_sl(&leg("live")).unwrap();
        self.mon.sync().await;
    }

    pub(super) async fn remove_stop(&self) {
        self.store
            .delete_sl(OPT, "NFO", "MIS", Some("live"))
            .unwrap();
        self.mon.sync().await;
    }

    /// One order-book read with these rows.
    pub(super) async fn order_book(&self, rows: Vec<Value>) {
        self.mon
            .reconcile_book(RunMode::Live, &book(rows, self.clock.now()))
            .await;
    }

    async fn restart(&self) {
        self.mon.stop().await;
        self.mon.sync().await;
    }
}

/// After a sign-in the order reconciler may read a book before the records are
/// read back. The orders in them are the monitor's then too: a strategy's lost
/// order that looks the same is not matched to one of them.
#[tokio::test]
async fn an_order_is_the_monitors_before_the_records_are_read_back() {
    use openalgo_desktop_lib::services::order_reconciler::OrderOwner;
    let m = monitor();
    m.save_stop().await;
    m.price_after(0, 94.0).await;
    m.mon.stop().await;
    let owner = ScalpingOrders(Arc::downgrade(&m.mon));
    let book = ["X1", "E9"].map(String::from);
    let own = owner.owned_among(&book).unwrap();
    assert_eq!(own.into_iter().collect::<Vec<_>>(), ["X1"]);
    // Nobody can say it while the saved records cannot be read.
    let away = "ALTER TABLE scalping_sl_state RENAME TO scalping_sl_state_unreadable";
    m.db.conn().unwrap().execute_batch(away).unwrap();
    assert!(owner.owned_among(&book).is_err());
}

/// A:A3. The first of two exit orders rests, the second was refused, and
/// the trader closes that second part by hand: the rest of the position is
/// what the first order still sells, so nothing more is sent.
#[tokio::test]
async fn a_part_closed_by_hand_is_not_sold_again_while_the_first_order_rests() {
    let f = freeze_chunk();
    let m = monitor();
    *m.gw.net.lock() = 2 * f;
    m.gw.script.lock().push_back(None);
    m.gw.script.lock().push_back(Some("No margin"));
    m.save_stop().await;
    m.price_after(0, 94.0).await;
    assert_eq!(m.sent(), [-f, -f], "the second one was refused");
    *m.gw.net.lock() = f;
    m.order_book(vec![order_row("X1", "SELL", f, "open")]).await;
    m.price_after(4, 93.0).await;
    assert_eq!(m.sent().len(), 2, "X1 sells what is left: {:?}", m.sent());
}

/// A:A7. The stop is removed and saved again while its accepted exit
/// works; the position book still shows the position.
#[tokio::test]
async fn a_stop_saved_again_during_its_exit_sends_no_second_exit() {
    let m = monitor();
    m.save_stop().await;
    m.price_after(0, 94.0).await;
    m.remove_stop().await;
    m.save_stop().await;
    m.price_after(4, 93.0).await;
    assert_eq!(m.sent(), [-65]);
    assert_eq!(m.mon.leg_count(), 1, "the new stop stays");
}

/// A:A7, with the broker's answer still on its way when the stop goes.
#[tokio::test]
async fn a_stop_saved_again_before_its_exit_is_answered_sends_no_second_exit() {
    let m = monitor();
    m.send_an_exit("live").await;
    m.remove_stop().await;
    m.save_stop().await;
    m.gw.answer_now();
    m.mon.wait_idle().await;
    m.price_after(4, 93.0).await;
    assert_eq!(m.sent(), [-65]);
}

/// A:A6. The same over a restart: the exit's orders are read back whether
/// the stop was removed only, or removed and saved again.
#[tokio::test]
async fn a_restart_after_a_removed_stop_still_knows_its_exit() {
    for saved_before_the_restart in [true, false] {
        let m = monitor();
        m.save_stop().await;
        m.price_after(0, 94.0).await;
        m.remove_stop().await;
        if saved_before_the_restart {
            m.save_stop().await;
        }
        m.restart().await;
        m.save_stop().await;
        m.price_after(4, 93.0).await;
        assert_eq!(m.sent(), [-65], "{saved_before_the_restart}");
    }
}

/// A:X2. The trader enters again and saves a new stop while the old exit
/// works. The old exit fills and the book does not show the new entry yet:
/// the new stop stays. It goes when the book has shown zero for its 30 s.
#[tokio::test]
async fn the_end_of_an_old_exit_does_not_take_the_new_stop() {
    let m = monitor();
    m.save_stop().await;
    m.price_after(0, 94.0).await;
    m.save_stop().await;
    *m.gw.net.lock() = 0;
    m.order_book(vec![order_row("X1", "SELL", 65, "complete")])
        .await;
    assert_eq!(m.mon.leg_count(), 1, "the new stop was taken");
    assert_eq!(m.store.active_sl(None).unwrap().len(), 1);
    m.price_after(4, 93.0).await;
    assert_eq!(m.mon.leg_count(), 1, "one zero row proves nothing yet");
    m.price_after(BOOK_LAG_GRACE_MS / 1000, 93.0).await;
    assert_eq!(m.mon.leg_count(), 0, "flat for 30 s");
    assert_eq!(m.sent(), [-65]);
}

/// A:N2, B:X3. A refused exit leaves nothing behind: once the trader has
/// added to the position and saved the stop, all of it is sold.
#[tokio::test]
async fn a_refused_exit_does_not_limit_the_next_one() {
    let m = monitor();
    m.gw.script.lock().push_back(Some("No margin"));
    m.save_stop().await;
    m.price_after(0, 94.0).await;
    assert_eq!(m.sent(), [-65], "refused");
    *m.gw.net.lock() = 130;
    m.save_stop().await;
    m.price_after(4, 93.0).await;
    assert_eq!(m.sent(), [-65, -130]);
}

/// B:X2. A long's stop left behind meets a short in the same contract: it
/// buys nothing, and the trader is told once.
#[tokio::test]
async fn a_longs_stop_never_buys_back_a_short() {
    let m = monitor();
    m.save_stop().await;
    *m.gw.net.lock() = -65;
    m.price_after(0, 94.0).await;
    m.price_after(4, 93.0).await;
    assert_eq!(m.sent(), [0i64; 0]);
    let alerts = m.alerts.lock().clone();
    assert_eq!(alerts.len(), 1, "{alerts:?}");
    assert!(
        alerts[0].contains("65") && alerts[0].contains("short"),
        "{alerts:?}"
    );
}

/// A:N1, B:N1. A refused exit leaves nothing behind that would let one
/// stale zero row take the stop of a position entered again.
#[tokio::test]
async fn one_zero_row_after_a_refused_exit_keeps_the_stop() {
    let m = monitor();
    m.gw.script.lock().push_back(Some("No margin"));
    m.save_stop().await;
    m.price_after(0, 94.0).await;
    *m.gw.net.lock() = 0;
    m.save_stop().await;
    m.price_after(4, 93.0).await;
    assert_eq!(m.mon.leg_count(), 1);
    assert_eq!(m.sent(), [-65], "the refused one");
}

/// A:X3, B:X1. The old position read as zero once, long ago. A stop saved
/// since is for a new position: its 30 s of zero rows start again.
#[tokio::test]
async fn an_old_zero_row_does_not_count_against_a_stop_saved_since() {
    let m = monitor();
    m.save_stop().await;
    *m.gw.net.lock() = 0;
    m.price_after(0, 94.0).await;
    m.clock.advance(chrono::Duration::minutes(3));
    m.save_stop().await;
    m.price_after(1, 94.0).await;
    assert_eq!(m.mon.leg_count(), 1, "one late zero row took the new stop");
    *m.gw.net.lock() = 65;
    m.price_after(4, 93.0).await;
    assert_eq!(m.sent(), [-65]);
}

/// A:X6. The stop is removed between the two orders of its exit: the second
/// is not sent, and the trader is told that, not that a save failed.
#[tokio::test]
async fn a_stop_removed_between_its_exits_orders_says_so() {
    let f = freeze_chunk();
    let m = monitor();
    *m.gw.net.lock() = 2 * f;
    m.send_an_exit("live").await;
    m.remove_stop().await;
    m.gw.answer_now();
    m.mon.wait_idle().await;
    assert_eq!(m.sent(), [-f]);
    let alerts = m.alerts.lock().clone();
    assert_eq!(alerts.len(), 1, "{alerts:?}");
    assert!(alerts[0].contains("removed"), "{alerts:?}");
    assert!(!alerts[0].contains("could not be saved"), "{alerts:?}");
}
