//! What OpenAlgo finds out about an order by asking (the order reconciler's
//! read of the book, the status read of a Stop) reaches the strategy book
//! too, not only the run: its name first, then what filled. No order update
//! announces it, so the Positions page and a workflow's Strategy P&L said
//! that the strategy held nothing.

use super::*;
use openalgo_desktop_lib::clock::Clock;
use openalgo_desktop_lib::events::OrderUpdate;
use openalgo_desktop_lib::services::order_reconciler::BookSnapshot;
use openalgo_desktop_lib::strategy::book::BookFill;
use openalgo_desktop_lib::strategy::dispatch::{BookOrder, RunMode};

const MODES: [RunMode; 2] = [RunMode::Live, RunMode::Sandbox];

/// A row of the order book for the strategy's one entry: SELL 65.
fn row(id: &str, status: &str, filled: i64) -> Value {
    json!({
        "orderid": id, "symbol": ATM_CE, "exchange": "NFO", "action": "SELL",
        "quantity": 65, "product": "NRML", "order_status": status,
        "filled_quantity": filled, "average_price": if filled > 0 { 101.0 } else { 0.0 },
        "timestamp": "2026-10-07 10:00:05",
    })
}

/// A strategy started in `mode`; its entry is at the broker, or its answer
/// was `lost`.
async fn started(mode: RunMode, lost: bool) -> (T, i64, i64) {
    let t = t();
    let sid = t.default_strategy();
    t.m.store.set_live_enabled(sid, USER, true).unwrap();
    if lost {
        t.gw.uncertain_next(None);
    }
    t.m.start_run(sid, USER, mode.as_str(), "manual", None)
        .await;
    let run = t.row(sid).current_run_id.unwrap();
    (t, sid, run)
}

impl T {
    /// The reconciler reads this row.
    async fn read(&self, mode: RunMode, row: Value) {
        let rows = vec![BookOrder::from_row(&row).unwrap()];
        let book = BookSnapshot::new(rows, self.clock.now());
        self.m.reconcile_book(mode, &book).await.unwrap();
    }

    /// What the strategy book says the strategy holds: quantity and price.
    fn share(&self, sid: i64, mode: RunMode) -> Vec<(f64, f64)> {
        let name = self.row(sid).name;
        let (legs, _) = self.m.book.counted_legs(mode, Some(&name)).unwrap();
        for leg in &legs {
            let contract = (&*leg.symbol, &*leg.exchange, &*leg.product);
            assert_eq!(contract, (ATM_CE, "NFO", "NRML"));
        }
        legs.iter().map(|l| (l.quantity, l.average_price)).collect()
    }

    /// The order update arrives after all.
    fn late_update(&self, mode: RunMode, id: &str, filled: f64) {
        let fill = BookFill {
            orderid: id,
            mode,
            filled_quantity: filled,
            average_price: 101.0,
            action: "SELL",
            completes_order: filled == 65.0,
        };
        self.m.book.apply_fill(&fill).unwrap();
    }
}

fn other(mode: RunMode) -> RunMode {
    match mode {
        RunMode::Live => RunMode::Sandbox,
        RunMode::Sandbox => RunMode::Live,
    }
}

#[tokio::test]
async fn a_fill_the_order_book_shows_reaches_the_strategys_share_once() {
    for mode in MODES {
        for (status, filled) in [("complete", 65), ("cancelled", 25), ("open", 25)] {
            let (t, sid, run) = started(mode, false).await;
            let id = t.orders(run)[0].broker_order_id.clone().unwrap();
            t.read(mode, row(&id, "open", 0)).await;
            assert!(t.share(sid, mode).is_empty(), "{mode:?} {status}");
            for _ in 0..2 {
                t.read(mode, row(&id, status, filled)).await;
            }
            let short = [(-(filled as f64), 101.0)];
            let what = format!("{mode:?} {status}");
            assert_eq!(t.share(sid, mode), short, "{what}");
            t.late_update(mode, &id, filled as f64);
            assert_eq!(t.share(sid, mode), short, "{what}: told by an update too");
            assert!(t.share(sid, other(mode)).is_empty(), "{what}");
        }
    }
}

/// The answer to the entry was lost, so the book never heard whose it was.
#[tokio::test]
async fn an_order_found_without_its_answer_is_the_strategys_in_the_book() {
    for mode in MODES {
        // It has filled by the time it is found.
        let (t, sid, run) = started(mode, true).await;
        assert_eq!(t.orders(run)[0].status, "unconfirmed");
        t.read(mode, row("BRK-9", "complete", 65)).await;
        assert_eq!(t.share(sid, mode), [(-65.0, 101.0)], "{mode:?}");
        t.late_update(mode, "BRK-9", 65.0);
        assert_eq!(t.share(sid, mode), [(-65.0, 101.0)], "{mode:?}");

        // It still works: what fills later is the strategy's.
        let (t, sid, run) = started(mode, true).await;
        t.read(mode, row("BRK-9", "open", 0)).await;
        assert_eq!(t.orders(run)[0].broker_order_id.as_deref(), Some("BRK-9"));
        assert!(t.share(sid, mode).is_empty(), "{mode:?}");
        t.late_update(mode, "BRK-9", 65.0);
        assert_eq!(t.share(sid, mode), [(-65.0, 101.0)], "{mode:?}");
    }
}

/// A Stop cancels the entry and reads what became of it.
#[tokio::test]
async fn what_a_stop_reads_of_a_cancelled_entry_reaches_the_share() {
    let (t, sid, run) = started(RunMode::Sandbox, false).await;
    let id = t.orders(run)[0].broker_order_id.clone().unwrap();
    let cancelled = row(&id, "cancelled", 25);
    t.gw.statuses.lock().insert(id, cancelled);
    t.m.stop_run(run, USER, "manual").await;
    assert_eq!(t.share(sid, RunMode::Sandbox), [(-25.0, 101.0)]);
}

/// Without a price the P&L of the share would be the whole value of the
/// order, so nothing is booked until one is known.
#[tokio::test]
async fn a_fill_read_without_a_price_is_not_booked_at_zero() {
    let (t, sid, run) = started(RunMode::Sandbox, false).await;
    let id = t.orders(run)[0].broker_order_id.clone().unwrap();
    let mut unpriced = row(&id, "complete", 65);
    unpriced["average_price"] = json!(0.0);
    t.read(RunMode::Sandbox, unpriced).await;
    assert!(t.share(sid, RunMode::Sandbox).is_empty());
    t.late_update(RunMode::Sandbox, &id, 65.0);
    assert_eq!(t.share(sid, RunMode::Sandbox), [(-65.0, 101.0)]);
}

/// The reconciler tells the book of an entry it finds, and an exit is
/// announced by `order.placed` like any other order. Both are one leg of the
/// strategy: two would leave a flat strategy with its entry open for good.
#[tokio::test]
async fn an_entry_that_was_found_and_its_exit_are_one_leg() {
    use openalgo_desktop_lib::brokers::mock::AfterSend;
    use openalgo_desktop_lib::events::Event;
    let a = app();
    a.ctx.reconciler.stop();
    let m = &a.ctx.strategy;
    let cfg = config("ORB", json!([short_call_leg()]), json!({}));
    let sid = m.store.create_strategy(USER, &cfg).unwrap().0.id;
    m.store.set_live_enabled(sid, USER, true).unwrap();
    a.ctx.sqlite.set_analyze_mode(false).unwrap();
    let lost = (AfterSend::Dropped, "complete");
    a.mock.after_send.lock().push_back(lost);
    *a.mock.after_send_price.lock() = 101.0;
    *a.mock.after_send_time.lock() = "2026-10-07 10:00:05".into();
    m.start_run(sid, USER, "live", "manual", None).await;
    let run = m.store.list_open_runs().unwrap()[0].id;
    assert_eq!(m.store.list_orders(run).unwrap()[0].status, "unconfirmed");
    a.ctx.reconciler.pass().await;
    let share = || -> Vec<(f64, f64)> {
        let (legs, _) = m.book.counted_legs(RunMode::Live, Some("ORB")).unwrap();
        legs.iter()
            .map(|l| (l.quantity, l.today_realized_pnl))
            .collect()
    };
    assert_eq!(share(), [(-65.0, 0.0)], "found");

    assert!(m.close_leg(run, 1, USER).await.ok);
    let exit = m.store.list_orders(run).unwrap().remove(1);
    a.ctx.bus.publish(Event::OrderUpdate(OrderUpdate {
        mode: "live".into(),
        orderid: exit.broker_order_id.unwrap(),
        symbol: ATM_CE.into(),
        exchange: "NFO".into(),
        product: "NRML".into(),
        action: "BUY".into(),
        quantity: 65.into(),
        order_status: "complete".into(),
        filled_quantity: 65.into(),
        average_price: 90.0,
        ..Default::default()
    }));
    let bought = 65.0 * (101.0 - 90.0);
    let flat = a.until(|| share() == [(0.0, bought)]).await;
    assert!(flat, "{:?}", share());
    a.ctx.shutdown().await;
}
