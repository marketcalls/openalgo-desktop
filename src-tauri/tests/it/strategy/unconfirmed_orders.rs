//! LOG-08: a placement with no definite answer is neither accepted nor
//! refused. Its claim holds, nothing is placed again, and only the order
//! reconciler settles it from the broker's order book.

use super::*;
use openalgo_desktop_lib::brokers::mock::{AfterSend, MockCall};
use openalgo_desktop_lib::clock::Clock;
use openalgo_desktop_lib::services::live_owner::LiveOwner;
use openalgo_desktop_lib::services::order_reconciler::{
    BookSnapshot, Corroboration, ABSENT_READS, ABSENT_SPAN_SECS, LIVE_RELEASE_SECS,
};
use openalgo_desktop_lib::strategy::dispatch::{BookOrder, RunMode};
use openalgo_desktop_lib::strategy::recovery::recover_run;

fn book(rows: Vec<Value>, now: chrono::DateTime<chrono::Utc>) -> BookSnapshot {
    BookSnapshot::new(rows.iter().filter_map(BookOrder::from_row).collect(), now)
}

/// A broker order-book row, as the gateway reads it.
fn broker_row(id: &str, action: &str, qty: i64, status: &str, price: f64) -> Value {
    json!({
        "orderid": id, "symbol": ATM_CE, "exchange": "NFO", "action": action,
        "quantity": qty, "product": "NRML", "order_status": status,
        "filled_quantity": if status == "complete" { qty } else { 0 },
        "average_price": price, "timestamp": "2026-10-07 10:00:05",
    })
}

fn exits(t: &T, run: i64) -> Vec<openalgo_desktop_lib::strategy::store::OrderRow> {
    t.orders(run)
        .into_iter()
        .filter(|o| o.kind != "entry")
        .collect()
}

#[tokio::test]
async fn an_uncertain_exit_is_never_sent_again_while_the_stop_keeps_breaching() {
    let t = t();
    let sid = t.default_strategy();
    let run = t.start_filled(sid, 100.0).await;
    t.gw.uncertain_next(None);
    // The stop breaches; the exit's answer is lost.
    t.m.process_tick(ATM_CE, "NFO", 121.0).await;
    // Ten seconds of breaching ticks, the pending-stop retry included.
    for i in 0..20 {
        t.clock.advance(chrono::Duration::milliseconds(500));
        t.m.process_tick(ATM_CE, "NFO", 121.0 + i as f64).await;
    }
    t.m.reconcile_pending_stops().await;
    let r = t.m.close_leg(run, 1, USER).await;
    assert!(
        !r.ok,
        "a manual close while the exit is unconfirmed is refused"
    );
    assert_eq!(
        t.gw.actions(),
        vec!["SELL", "BUY"],
        "exactly one exit while its outcome is unknown"
    );
    let x = exits(&t, run);
    assert_eq!(x.len(), 1);
    assert_eq!(x[0].status, "unconfirmed", "never recorded as rejected");
    assert!(t.leg(run, 1).exit_order_id.is_some(), "the claim holds");
    assert!(t
        .event_kinds(sid)
        .contains(&"order_unconfirmed".to_string()));
}

#[tokio::test]
async fn the_book_settles_an_uncertain_exit_once_and_the_leg_closes() {
    let t = t();
    let sid = t.default_strategy();
    let run = t.start_filled(sid, 100.0).await;
    t.gw.uncertain_next(None);
    t.m.process_tick(ATM_CE, "NFO", 121.0).await;
    // The broker did take it, and it filled; an older identical order that
    // is somebody else's is ignored by its time.
    let now = t.clock.now();
    let mut old = broker_row("OLD-1", "BUY", 65, "complete", 90.0);
    old["timestamp"] = json!("2026-10-07 09:15:00");
    let snap = book(
        vec![old, broker_row("BRK-9", "BUY", 65, "complete", 121.0)],
        now,
    );
    assert_eq!(
        t.m.reconcile_book(RunMode::Sandbox, &snap).await.unwrap(),
        0
    );
    let x = exits(&t, run);
    assert_eq!(x[0].broker_order_id.as_deref(), Some("BRK-9"));
    assert_eq!(x[0].status, "complete");
    assert!(t.run(run).stopped_at.is_some(), "flat: the run is finished");
    // A second read of the same fact books nothing more.
    assert_eq!(
        t.m.reconcile_book(RunMode::Sandbox, &snap).await.unwrap(),
        0
    );
    assert_eq!(t.gw.actions(), vec!["SELL", "BUY"]);
    assert!(t
        .event_kinds(sid)
        .contains(&"order_unconfirmed_resolved".to_string()));
}

/// Sandbox keeps the absence rule: the sandbox book is complete, so an
/// absence confirmed over several reads frees the leg. (Live never frees on
/// absence alone; see the tests below.)
#[tokio::test]
async fn a_sandbox_uncertain_exit_absent_from_repeated_reads_frees_the_leg_to_exit_again() {
    let t = t();
    let sid = t.default_strategy();
    let run = t.start_filled(sid, 100.0).await;
    t.gw.uncertain_next(None);
    t.m.process_tick(ATM_CE, "NFO", 121.0).await;
    let start = t.clock.now();
    let step = ABSENT_SPAN_SECS / i64::from(ABSENT_READS);
    for i in 0..ABSENT_READS {
        let at = start + chrono::Duration::seconds(step * i64::from(i));
        t.m.reconcile_book(RunMode::Sandbox, &book(vec![], at))
            .await
            .unwrap();
        assert!(
            t.leg(run, 1).exit_order_id.is_some(),
            "one empty read is not proof"
        );
    }
    let at = start + chrono::Duration::seconds(ABSENT_SPAN_SECS + 1);
    assert_eq!(
        t.m.reconcile_book(RunMode::Sandbox, &book(vec![], at))
            .await
            .unwrap(),
        0
    );
    let leg = t.leg(run, 1);
    assert!(leg.exit_order_id.is_none() && leg.exit_claim_token.is_none());
    assert_eq!(exits(&t, run)[0].status, "rejected");
    // Managed again: the stop sends a new exit.
    t.m.process_tick(ATM_CE, "NFO", 122.0).await;
    assert_eq!(t.gw.actions(), vec!["SELL", "BUY", "BUY"]);
}

/// A Live run with its leg filled at 100, then an exit whose answer is
/// lost.
async fn live_run_with_unconfirmed_exit(t: &T) -> i64 {
    let sid = t.default_strategy();
    t.m.store.set_live_enabled(sid, USER, true).unwrap();
    let r = t.m.start_run(sid, USER, "live", "manual", None).await;
    assert!(r.ok, "{:?}", r);
    let run = r.run_id.unwrap();
    t.m.apply_fill(run, 1, Some(100.0), true, FillOpts::default())
        .await;
    t.gw.uncertain_next(None);
    t.m.process_tick(ATM_CE, "NFO", 121.0).await;
    assert_eq!(exits(t, run)[0].status, "unconfirmed");
    run
}

/// P0-3 (replaces the Live reading of the absence rule): a Live exit with
/// no definite answer that the broker's order book does not show is never
/// released on absence alone. The claim holds over many reads, a critical
/// event is raised once, nothing is sent again, and the leg is freed only
/// when the trader marks the order not placed.
#[tokio::test]
async fn a_live_uncertain_exit_absent_from_the_book_is_held_until_the_trader_marks_it_not_placed() {
    let t = t();
    let run = live_run_with_unconfirmed_exit(&t).await;
    let start = t.clock.now();
    for i in 0..(ABSENT_READS * 4) {
        let at = start + chrono::Duration::seconds(i64::from(i) * ABSENT_SPAN_SECS);
        assert_eq!(
            t.m.reconcile_book(RunMode::Live, &book(vec![], at))
                .await
                .unwrap(),
            1,
            "still unresolved"
        );
    }
    assert!(t.leg(run, 1).exit_order_id.is_some(), "the claim holds");
    assert_eq!(exits(&t, run)[0].status, "unconfirmed");
    let sid = t.run(run).strategy_id;
    let held_events = t
        .event_kinds(sid)
        .into_iter()
        .filter(|k| k == "order_unconfirmed_held")
        .count();
    assert_eq!(held_events, 1, "alerted once");
    let held = t.m.held_orders();
    assert_eq!(held.len(), 1);
    assert_eq!(held[0].id, exits(&t, run)[0].id.to_string());
    t.m.process_tick(ATM_CE, "NFO", 125.0).await;
    assert_eq!(t.gw.actions(), vec!["SELL", "BUY"], "never sent again");
    // The trader checked the broker's books: not placed.
    assert_eq!(t.m.confirm_not_placed(&held[0].id).await, Ok(true));
    assert!(t.m.held_orders().is_empty());
    let leg = t.leg(run, 1);
    assert!(leg.exit_order_id.is_none() && leg.exit_claim_token.is_none());
    assert_eq!(exits(&t, run)[0].status, "rejected");
    t.m.process_tick(ATM_CE, "NFO", 126.0).await;
    assert_eq!(t.gw.actions(), vec!["SELL", "BUY", "BUY"]);
}

/// P0-3: Live releases without the trader only with corroboration: absent
/// for LIVE_RELEASE_SECS, no matching trade in the trade book, and the net
/// position unchanged since the absence was confirmed.
#[tokio::test]
async fn a_live_absence_is_released_only_with_corroboration() {
    let t = t();
    let run = live_run_with_unconfirmed_exit(&t).await;
    let start = t.clock.now();
    let short = json!({"status": "success", "data": [
        {"symbol": ATM_CE, "exchange": "NFO", "product": "NRML", "quantity": -65}
    ]});
    let none = json!({"status": "success", "data": []});
    let fill = json!({"status": "success", "data": [
        {"symbol": ATM_CE, "exchange": "NFO", "action": "BUY", "quantity": 65, "timestamp": ""}
    ]});
    let read = |secs: i64, trades: &Value, positions: &Value| {
        book(vec![], start + chrono::Duration::seconds(secs))
            .with_corroboration(Corroboration::from_books(trades, positions))
    };
    // The absence is confirmed: held (the position is the baseline).
    for i in 0..=ABSENT_READS {
        let secs = i64::from(i) * ABSENT_SPAN_SECS;
        assert_eq!(
            t.m.reconcile_book(RunMode::Live, &read(secs, &none, &short))
                .await
                .unwrap(),
            1
        );
    }
    // Not long enough yet, though nothing contradicts it.
    let early = LIVE_RELEASE_SECS - 60;
    assert_eq!(
        t.m.reconcile_book(RunMode::Live, &read(early, &none, &short))
            .await
            .unwrap(),
        1
    );
    // Long enough, but a matching trade (its time unreadable) is there.
    let late = LIVE_RELEASE_SECS + 30;
    assert_eq!(
        t.m.reconcile_book(RunMode::Live, &read(late, &fill, &short))
            .await
            .unwrap(),
        1
    );
    // Long enough, no trade, but the position changed.
    assert_eq!(
        t.m.reconcile_book(RunMode::Live, &read(late, &none, &none))
            .await
            .unwrap(),
        1
    );
    assert_eq!(exits(&t, run)[0].status, "unconfirmed");
    // Long enough, no trade, position unchanged: released.
    assert_eq!(
        t.m.reconcile_book(RunMode::Live, &read(late + 30, &none, &short))
            .await
            .unwrap(),
        0
    );
    assert_eq!(exits(&t, run)[0].status, "rejected");
    assert!(t.leg(run, 1).exit_order_id.is_none());
}

/// A Live entry of shares for delivery whose answer was lost.
async fn live_delivery_with_lost_entry(t: &T) -> i64 {
    let legs = json!([signal_leg(1, "RELIANCE", "both")]);
    let sid = t.make(signal_config(legs, json!({"product": "CNC"})));
    t.m.store.set_live_enabled(sid, USER, true).unwrap();
    t.gw.uncertain_next(None);
    let s = t.row(sid);
    t.m.handle_signal(&s, "long_entry", Some(&json!(1)), None, None)
        .await;
    let run = t.row(sid).current_run_id.unwrap();
    assert_eq!(t.orders(run)[0].status, "unconfirmed");
    run
}

/// The order book, the trade book and the positions, all empty: nothing
/// was sent, or a new day has begun and the shares are in the holdings.
fn empty_books(at: chrono::DateTime<chrono::Utc>) -> BookSnapshot {
    let none = json!({"status": "success", "data": []});
    book(vec![], at).with_corroboration(Corroboration::from_books(&none, &none))
}

/// Empty books read from `from` on for more than the ten minutes a Live
/// absence takes; how many orders the last read left unresolved.
async fn read_empty_books(
    t: &T,
    from: chrono::DateTime<chrono::Utc>,
    session: Option<&LiveOwner>,
) -> usize {
    let mut left = 0;
    for i in 0..=(LIVE_RELEASE_SECS / ABSENT_SPAN_SECS + 1) {
        let at = from + chrono::Duration::seconds(i * ABSENT_SPAN_SECS);
        t.clock.set(at);
        let books = empty_books(at).with_session(session.cloned());
        left = t.m.reconcile_book(RunMode::Live, &books).await.unwrap();
    }
    left
}

/// An entry of an earlier day may have filled though nothing shows it: the
/// day's books are empty and its shares are in the holdings. It is held for
/// the trader, never taken for one that was not placed. The day it was
/// sent, the same reads say that it was not.
#[tokio::test]
async fn a_live_entry_of_an_earlier_day_is_never_released_by_itself() {
    let next_day = ist(2026, 10, 8, 9, 20);
    let t = t();
    let run = live_delivery_with_lost_entry(&t).await;
    assert_eq!(read_empty_books(&t, next_day, None).await, 1, "released");
    assert_eq!(t.orders(run)[0].status, "unconfirmed");
    let held = t.m.held_orders();
    assert_eq!(held.len(), 1, "the trader is not told");
    let says = &held[0].message;
    assert!(says.contains("positions and holdings"), "{says}");
    // The trader still can say that it was not placed.
    assert_eq!(t.m.confirm_not_placed(&held[0].id).await, Ok(true));
    assert_eq!(t.orders(run)[0].status, "rejected");

    // OpenAlgo stayed open: the first read that missed it was the evening
    // before.
    let t = self::t();
    let run = live_delivery_with_lost_entry(&t).await;
    let evening = ist(2026, 10, 7, 15, 25);
    for i in 0..=i64::from(ABSENT_READS) {
        let at = evening + chrono::Duration::seconds(i * ABSENT_SPAN_SECS);
        t.clock.set(at);
        let books = empty_books(at);
        t.m.reconcile_book(RunMode::Live, &books).await.unwrap();
    }
    let today = t.m.held_orders().remove(0).message;
    assert!(!today.contains("holdings"), "{today}");
    assert_eq!(read_empty_books(&t, next_day, None).await, 1, "released");
    assert_eq!(t.orders(run)[0].status, "unconfirmed");
    let says = t.m.held_orders().remove(0).message;
    assert!(says.contains("positions and holdings"), "{says}");

    // When it was sent cannot be read: it may be of an earlier day.
    let t = self::t();
    let run = live_delivery_with_lost_entry(&t).await;
    let id = t.orders(run)[0].id;
    let unread = format!("UPDATE sm_strategy_order SET placed_at = 'soon' WHERE id = {id}");
    t.m.store.execute_raw(&unread).unwrap();
    let today = t.clock.now();
    assert_eq!(read_empty_books(&t, today, None).await, 1, "released");

    let t = self::t();
    let run = live_delivery_with_lost_entry(&t).await;
    let today = t.clock.now();
    assert_eq!(read_empty_books(&t, today, None).await, 0, "still held");
    assert_eq!(t.orders(run)[0].status, "rejected");
}

/// OpenAlgo died with an order on its way at one account, and the keys of
/// another account at the same broker were saved while nobody was signed
/// in: that account's empty books say nothing about the order.
#[tokio::test]
async fn another_accounts_empty_books_release_nothing() {
    let t = t();
    t.gw.sign_in("zerodha", "AB1234", t.clock.now());
    let run = live_delivery_with_lost_entry(&t).await;
    let other = LiveOwner::new("zerodha", "ZZ0001");
    let now = t.clock.now();
    assert_eq!(read_empty_books(&t, now, Some(&other)).await, 1, "released");
    assert_eq!(t.orders(run)[0].status, "unconfirmed");

    // An order already held stays on the Health page meanwhile.
    let mine = LiveOwner::new("zerodha", "AB1234");
    for i in 1..=i64::from(ABSENT_READS) + 1 {
        let at = t.clock.now() + chrono::Duration::seconds(ABSENT_SPAN_SECS);
        t.clock.set(at);
        let unread = book(vec![], at).with_session(Some(mine.clone()));
        let left = t.m.reconcile_book(RunMode::Live, &unread).await;
        assert_eq!(left.unwrap(), 1, "read {i}");
    }
    assert_eq!(t.m.held_orders().len(), 1);
    let now = t.clock.now();
    assert_eq!(read_empty_books(&t, now, Some(&other)).await, 1, "released");
    assert_eq!(t.m.held_orders().len(), 1, "gone from the Health page");

    // Its own account's books settle it.
    let now = t.clock.now();
    assert_eq!(read_empty_books(&t, now, Some(&mine)).await, 0);
    assert_eq!(t.orders(run)[0].status, "rejected");
}

/// An order like it, or with the same number, in the other account's book
/// is not this run's.
#[tokio::test]
async fn another_accounts_look_alike_is_not_this_order() {
    let t = t();
    t.gw.sign_in("zerodha", "AB1234", t.clock.now());
    let run = live_run_with_unconfirmed_exit(&t).await;
    let entry = t.orders(run)[0].broker_order_id.clone().unwrap();
    let alike = broker_row("OTHER-1", "BUY", 65, "complete", 121.0);
    let numbered = broker_row(&entry, "SELL", 65, "rejected", 0.0);
    let status = t.orders(run)[0].status.clone();
    let of = |account: &str, rows: Vec<Value>| {
        let session = LiveOwner::new("zerodha", account);
        book(rows, t.clock.now()).with_session(Some(session))
    };
    let other = of("ZZ0001", vec![alike.clone(), numbered]);
    let left = t.m.reconcile_book(RunMode::Live, &other).await;
    assert_eq!(left.unwrap(), 1);
    let exit = &exits(&t, run)[0];
    assert_eq!(exit.broker_order_id, None, "bound to another's order");
    assert_eq!(exit.status, "unconfirmed");
    assert_eq!(t.orders(run)[0].status, status, "another's order's end");
    assert_eq!(t.leg(run, 1).status, "open");

    // The same row in its own account's book is its exit.
    let mine = of("AB1234", vec![alike]);
    t.m.reconcile_book(RunMode::Live, &mine).await.unwrap();
    let exit = &exits(&t, run)[0];
    assert_eq!(exit.broker_order_id.as_deref(), Some("OTHER-1"));
}

/// P2-6: an exit whose order row cannot be written is not sent: if its
/// answer were lost it could not be found again, and would be sent twice.
/// The claim is released, the leg stays managed, and the exit goes out once
/// the row can be written.
#[tokio::test]
async fn an_exit_that_cannot_be_recorded_is_not_sent() {
    let t = t();
    let sid = t.default_strategy();
    let run = t.start_filled(sid, 100.0).await;
    t.db.conn()
        .unwrap()
        .execute_batch(
            "CREATE TRIGGER no_exit_row BEFORE INSERT ON sm_strategy_order
             WHEN NEW.kind <> 'entry'
             BEGIN SELECT RAISE(ABORT, 'disk I/O error'); END;",
        )
        .unwrap();
    t.m.process_tick(ATM_CE, "NFO", 121.0).await;
    assert_eq!(t.gw.actions(), vec!["SELL"], "not sent without a row");
    let leg = t.leg(run, 1);
    assert!(
        leg.exit_order_id.is_none() && leg.exit_claim_token.is_none(),
        "the claim is released: {:?}",
        leg
    );
    t.db.conn()
        .unwrap()
        .execute_batch("DROP TRIGGER no_exit_row;")
        .unwrap();
    t.m.process_tick(ATM_CE, "NFO", 122.0).await;
    assert_eq!(t.gw.actions(), vec!["SELL", "BUY"]);
}

#[tokio::test]
async fn an_uncertain_exit_keeps_its_claim_across_a_restart() {
    let t = t();
    let sid = t.default_strategy();
    let run = t.start(sid).await.run_id.unwrap();
    // The entry's fill is durable (it came through the order-update path).
    let id = t.orders(run)[0].broker_order_id.clone().unwrap();
    t.frame(&id, "complete", 65, 100.0).await;
    t.gw.uncertain_next(None);
    t.m.process_tick(ATM_CE, "NFO", 121.0).await;
    // The process dies; the run is rebuilt from the database.
    t.m.state.clear(run);
    let r = recover_run(&t.m, run).await;
    assert!(r.ok, "{:?}", r);
    assert!(t.leg(run, 1).exit_order_id.is_some(), "the claim survives");
    t.m.process_tick(ATM_CE, "NFO", 125.0).await;
    assert_eq!(t.gw.actions(), vec!["SELL", "BUY"]);
}

/// OpenAlgo dies while `act` waits for the broker's answer: the task is
/// ended there, and the run is rebuilt from the database.
async fn dies_at_the_broker<F>(t: &T, act: F)
where
    F: std::future::Future<Output = ()> + Send + 'static,
{
    let gate = std::sync::Arc::new(Gate::default());
    *t.gw.place_gate.lock() = Some(gate.clone());
    let act = tokio::spawn(act);
    gate.entered().await;
    act.abort();
    let _ = act.await;
    *t.gw.place_gate.lock() = None;
    for run in t.m.store.list_open_runs().unwrap() {
        t.m.state.clear(run.id);
        let r = recover_run(&t.m, run.id).await;
        assert!(r.ok, "{:?}", r);
    }
}

/// An entry recorded and never answered may be a position: after a restart
/// it is looked for in the order book, never sent again, and its stop loss
/// works once it is found.
#[tokio::test]
async fn an_entry_on_its_way_when_openalgo_died_is_looked_for_after_the_restart() {
    let t = t();
    let sid = t.default_strategy();
    let m = t.m.clone();
    dies_at_the_broker(&t, async move {
        m.start_run(sid, USER, "sandbox", "manual", None).await;
    })
    .await;
    let run = t.row(sid).current_run_id.unwrap();
    assert_eq!(t.orders(run)[0].status, "unconfirmed");
    assert!(t
        .event_kinds(sid)
        .contains(&"order_unconfirmed".to_string()));
    assert_eq!(t.gw.actions(), vec!["SELL"], "sent again after a restart");

    let snap = book(
        vec![broker_row("BRK-1", "SELL", 65, "complete", 100.0)],
        t.clock.now(),
    );
    t.m.reconcile_book(RunMode::Sandbox, &snap).await.unwrap();
    assert_eq!(t.orders(run)[0].broker_order_id.as_deref(), Some("BRK-1"));
    assert_eq!(t.leg(run, 1).status, "open");
    t.m.process_tick(ATM_CE, "NFO", 121.0).await;
    assert_eq!(t.gw.actions(), vec!["SELL", "BUY"], "no stop loss");
}

/// A Live exit recorded and never answered: held after a restart, never
/// taken for "not placed" and never sent twice, and named to the trader.
#[tokio::test]
async fn a_live_exit_on_its_way_when_openalgo_died_is_held_for_the_trader() {
    let t = t();
    let sid = t.default_strategy();
    t.m.store.set_live_enabled(sid, USER, true).unwrap();
    let r = t.m.start_run(sid, USER, "live", "manual", None).await;
    let run = r.run_id.unwrap();
    let id = t.orders(run)[0].broker_order_id.clone().unwrap();
    t.frame(&id, "complete", 65, 100.0).await;
    let m = t.m.clone();
    dies_at_the_broker(&t, async move {
        m.process_tick(ATM_CE, "NFO", 121.0).await;
    })
    .await;
    assert_eq!(exits(&t, run)[0].status, "unconfirmed");
    let start = t.clock.now();
    for i in 0..(ABSENT_READS * 4) {
        let at = start + chrono::Duration::seconds(i64::from(i) * ABSENT_SPAN_SECS);
        let left = t.m.reconcile_book(RunMode::Live, &book(vec![], at)).await;
        assert_eq!(left.unwrap(), 1, "settled by itself");
    }
    assert_eq!(t.m.held_orders().len(), 1, "the trader is not told");
    t.m.process_tick(ATM_CE, "NFO", 125.0).await;
    assert_eq!(t.gw.actions(), vec!["SELL", "BUY"], "sent twice");
}

#[tokio::test]
async fn an_uncertain_entry_keeps_the_run_open_until_the_book_settles_it() {
    let t = t();
    let sid = t.default_strategy();
    t.gw.uncertain_next(None);
    let r = t.start(sid).await;
    assert!(r.ok, "an unconfirmed entry may be a position: {:?}", r);
    let run = r.run_id.unwrap();
    assert!(t.run(run).stopped_at.is_none(), "never finalised as flat");
    assert_eq!(t.orders(run)[0].status, "unconfirmed");
    // A stop cannot finish while the entry may exist.
    let s = t.m.stop_run(run, USER, "manual").await;
    assert!(s.stop_pending, "{:?}", s);
    // The book shows the entry filled: it becomes a managed position and
    // the pending stop exits it.
    let snap = book(
        vec![broker_row("BRK-1", "SELL", 65, "complete", 100.0)],
        t.clock.now(),
    );
    t.m.reconcile_book(RunMode::Sandbox, &snap).await.unwrap();
    assert_eq!(t.orders(run)[0].broker_order_id.as_deref(), Some("BRK-1"));
    assert_eq!(t.gw.actions(), vec!["SELL", "BUY"]);
}

// ------------------------------------------------------------ full app

fn live_places(a: &App) -> usize {
    a.mock
        .calls()
        .iter()
        .filter(|c| matches!(c, MockCall::PlaceOrder(_)))
        .count()
}

async fn live_run_with_lost_exit(kind: AfterSend) {
    let a = app();
    let cfg = config("Live", json!([short_call_leg()]), json!({}));
    let (row, _) = a.ctx.strategy.store.create_strategy(USER, &cfg).unwrap();
    a.ctx
        .strategy
        .store
        .set_live_enabled(row.id, USER, true)
        .unwrap();
    a.ctx.sqlite.set_analyze_mode(false).unwrap();
    let r = a
        .ctx
        .strategy
        .start_run(row.id, USER, "live", "manual", None)
        .await;
    assert!(r.ok, "{:?}", r);
    let run = r.run_id.unwrap();
    a.ctx
        .strategy
        .apply_fill(run, 1, Some(100.0), true, FillOpts::default())
        .await;
    // The broker takes the exit and fills it, but the HTTP exchange fails
    // after the request was sent.
    *a.mock.after_send_price.lock() = 121.0;
    *a.mock.after_send_time.lock() = "2026-10-07 10:00:05".into();
    a.mock.after_send.lock().push_back((kind, "complete"));
    a.ctx.strategy.process_tick(ATM_CE, "NFO", 121.0).await;
    for p in 122..130 {
        a.ctx.strategy.process_tick(ATM_CE, "NFO", p as f64).await;
    }
    a.ctx.strategy.reconcile_pending_stops().await;
    assert_eq!(
        live_places(&a),
        2,
        "entry and one exit, never a second exit"
    );
    // The reconciler reads the book and settles it (its own task may
    // already have).
    a.ctx.reconciler.pass().await;
    let orders = a.ctx.strategy.store.list_orders(run).unwrap();
    let exit = orders.iter().find(|o| o.kind != "entry").unwrap();
    assert_eq!(exit.status, "complete", "{:?}", exit);
    assert!(exit.broker_order_id.is_some());
    assert!(
        a.ctx
            .strategy
            .store
            .get_run(run)
            .unwrap()
            .unwrap()
            .stopped_at
            .is_some(),
        "the fill closed the leg and the run"
    );
    assert_eq!(live_places(&a), 2);
}

#[tokio::test]
async fn a_dropped_connection_after_an_exit_is_sent_is_reconciled_not_retried() {
    live_run_with_lost_exit(AfterSend::Dropped).await;
}

#[tokio::test]
async fn a_timeout_after_an_exit_is_sent_is_reconciled_not_retried() {
    live_run_with_lost_exit(AfterSend::TimedOut).await;
}

/// P0-3, end to end: a Live exit whose answer was lost and that the
/// broker's order book never shows is held, listed on the Health page with
/// a critical alert, and released only by the trader's "not placed" action
/// there. The alert resolves once nothing is held.
#[tokio::test]
async fn a_held_live_exit_is_listed_on_the_health_page_and_released_by_the_trader() {
    use axum::http::StatusCode;
    let a = app();
    // Passes run by hand here, against the hand-driven clock.
    a.ctx.reconciler.stop();
    let cfg = config("Live", json!([short_call_leg()]), json!({}));
    let (row, _) = a.ctx.strategy.store.create_strategy(USER, &cfg).unwrap();
    a.ctx
        .strategy
        .store
        .set_live_enabled(row.id, USER, true)
        .unwrap();
    a.ctx.sqlite.set_analyze_mode(false).unwrap();
    let r = a
        .ctx
        .strategy
        .start_run(row.id, USER, "live", "manual", None)
        .await;
    assert!(r.ok, "{:?}", r);
    let run = r.run_id.unwrap();
    a.ctx
        .strategy
        .apply_fill(run, 1, Some(100.0), true, FillOpts::default())
        .await;
    // The exit reaches the broker, its answer is lost, and the broker's
    // book never shows it.
    a.mock
        .after_send
        .lock()
        .push_back((AfterSend::Dropped, "open"));
    a.ctx.strategy.process_tick(ATM_CE, "NFO", 121.0).await;
    *a.mock.order_book.lock() = Some(Ok(Vec::new()));
    for _ in 0..=ABSENT_READS {
        a.clock.advance(chrono::Duration::seconds(ABSENT_SPAN_SECS));
        a.ctx.reconciler.pass().await;
    }
    for p in 122..126 {
        a.ctx.strategy.process_tick(ATM_CE, "NFO", p as f64).await;
    }
    assert_eq!(live_places(&a), 2, "entry and one exit, never a second");
    let (s, body) = a.get("/health/api/held-orders").await;
    assert_eq!(s, StatusCode::OK);
    let rows = body["data"].as_array().cloned().unwrap_or_default();
    assert_eq!(rows.len(), 1, "{}", body);
    assert_eq!(rows[0]["owner"], "strategy");
    assert_eq!(rows[0]["action"], "BUY");
    let (_, alerts) = a.get("/health/api/alerts").await;
    assert!(
        alerts.to_string().contains("order_unconfirmed_held"),
        "{}",
        alerts
    );
    // No stop goes out for the position meanwhile (the prices above), and
    // neither the alert nor the order's own line says that it is looked
    // after.
    for (said, part) in [
        (
            alerts.to_string(),
            "a stop-loss, target or square-off may not be sent for its position",
        ),
        (
            rows[0]["message"].to_string(),
            "no stop-loss, target or square-off is sent for this position",
        ),
    ] {
        assert!(said.contains(part), "{part}: {said}");
        assert!(!said.contains("stays managed"), "{said}");
    }
    // A pass whose book read fails settles nothing: the alert stays
    // (review P2-1).
    *a.mock.order_book.lock() = Some(Err("The broker is busy".into()));
    a.ctx.reconciler.pass().await;
    let (_, alerts) = a.get("/health/api/alerts").await;
    assert!(
        alerts.to_string().contains("order_unconfirmed_held"),
        "a failed read is not a resolution: {}",
        alerts
    );
    *a.mock.order_book.lock() = Some(Ok(Vec::new()));
    let confirm = json!({"owner": "strategy", "id": rows[0]["id"]});
    let (s, b) = a
        .post("/health/api/held-orders/not-placed", confirm.clone())
        .await;
    assert_eq!(s, StatusCode::OK, "{}", b);
    let (_, body) = a.get("/health/api/held-orders").await;
    assert!(body["data"].as_array().unwrap().is_empty());
    let exit = a
        .ctx
        .strategy
        .store
        .list_orders(run)
        .unwrap()
        .into_iter()
        .find(|o| o.kind != "entry")
        .unwrap();
    assert_eq!(exit.status, "rejected");
    a.ctx.reconciler.pass().await;
    let (_, alerts) = a.get("/health/api/alerts").await;
    assert!(
        !alerts.to_string().contains("order_unconfirmed_held"),
        "{}",
        alerts
    );
    // Nothing is held any more.
    let (s, _) = a.post("/health/api/held-orders/not-placed", confirm).await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
}

/// Review P1-3: the trader's "not placed" is checked against the broker's
/// books once more. An order that now shows in the order book, a matching
/// trade, or a book that cannot be read keeps it held.
#[tokio::test]
async fn not_placed_is_refused_while_the_books_show_the_order() {
    use axum::http::StatusCode;
    use openalgo_desktop_lib::brokers::types::{Order, Trade, Traded};
    let a = app();
    a.ctx.reconciler.stop();
    let cfg = config("Live", json!([short_call_leg()]), json!({}));
    let (row, _) = a.ctx.strategy.store.create_strategy(USER, &cfg).unwrap();
    a.ctx
        .strategy
        .store
        .set_live_enabled(row.id, USER, true)
        .unwrap();
    a.ctx.sqlite.set_analyze_mode(false).unwrap();
    let r = a
        .ctx
        .strategy
        .start_run(row.id, USER, "live", "manual", None)
        .await;
    assert!(r.ok, "{:?}", r);
    let run = r.run_id.unwrap();
    a.ctx
        .strategy
        .apply_fill(run, 1, Some(100.0), true, FillOpts::default())
        .await;
    a.mock
        .after_send
        .lock()
        .push_back((AfterSend::Dropped, "open"));
    a.ctx.strategy.process_tick(ATM_CE, "NFO", 121.0).await;
    *a.mock.order_book.lock() = Some(Ok(Vec::new()));
    for _ in 0..=ABSENT_READS {
        a.clock.advance(chrono::Duration::seconds(ABSENT_SPAN_SECS));
        a.ctx.reconciler.pass().await;
    }
    let (_, body) = a.get("/health/api/held-orders").await;
    let id = body["data"][0]["id"].clone();
    assert!(id.is_string(), "{}", body);
    // What to do is said for both cases: there, and not there.
    let told = body["data"][0]["message"].as_str().unwrap();
    assert!(told.contains("mark it as not placed"), "{}", told);
    assert!(told.contains("at the broker yourself"), "{}", told);
    let confirm = json!({"owner": "strategy", "id": id});
    let path = "/health/api/held-orders/not-placed";

    // The order now shows in the book, without the tag it was sent with (an
    // XTS broker may leave it out): OpenAlgo does not take it for this one,
    // so the trader is not told that it will.
    *a.mock.order_book.lock() = Some(Ok(vec![Order {
        order_id: "BRK-9".into(),
        exchange_order_id: None,
        symbol: ATM_CE.into(),
        exchange: "NFO".into(),
        side: "BUY".into(),
        quantity: 65,
        filled_quantity: 0,
        pending_quantity: 65,
        price: 0.0,
        trigger_price: 0.0,
        average_price: 0.0,
        order_type: "MARKET".into(),
        product: "NRML".into(),
        status: "open".into(),
        validity: "DAY".into(),
        order_timestamp: "2026-10-07 10:00:05".into(),
        exchange_timestamp: None,
        rejection_reason: None,
        order_tag: None,
        reported_filled_quantity: None,
    }]));
    let (s, v) = a.post(path, confirm.clone()).await;
    assert_eq!(s, StatusCode::BAD_REQUEST, "{}", v);
    assert!(
        v["message"].as_str().unwrap().contains("order book"),
        "{}",
        v
    );
    let told = v["message"].as_str().unwrap();
    assert!(told.contains("at the broker yourself"), "{}", told);
    assert!(told.contains("the next trading day"), "{}", told);

    // The book cannot be read.
    *a.mock.order_book.lock() = Some(Err("The broker is busy".into()));
    let (s, v) = a.post(path, confirm.clone()).await;
    assert_eq!(s, StatusCode::BAD_REQUEST, "{}", v);
    assert!(
        v["message"].as_str().unwrap().contains("could not read"),
        "{}",
        v
    );

    // No order, but a matching trade.
    *a.mock.order_book.lock() = Some(Ok(Vec::new()));
    *a.mock.trade_book.lock() = Some(Ok(vec![Trade {
        order_id: "BRK-9".into(),
        trade_id: "T1".into(),
        symbol: ATM_CE.into(),
        exchange: "NFO".into(),
        product: "NRML".into(),
        side: "BUY".into(),
        quantity: 65,
        traded: Traded::Fill(65),
        average_price: 121.0,
        trade_value: 7865.0,
        timestamp: String::new(),
        order_tag: None,
    }]));
    let (s, v) = a.post(path, confirm.clone()).await;
    assert_eq!(s, StatusCode::BAD_REQUEST, "{}", v);
    assert!(
        v["message"].as_str().unwrap().contains("trade book"),
        "{}",
        v
    );

    // Nothing at the broker: accepted.
    *a.mock.trade_book.lock() = Some(Ok(Vec::new()));
    let (s, v) = a.post(path, confirm.clone()).await;
    assert_eq!(s, StatusCode::OK, "{}", v);
    let exit = a
        .ctx
        .strategy
        .store
        .list_orders(run)
        .unwrap()
        .into_iter()
        .find(|o| o.kind != "entry")
        .unwrap();
    assert_eq!(exit.status, "rejected");
}
