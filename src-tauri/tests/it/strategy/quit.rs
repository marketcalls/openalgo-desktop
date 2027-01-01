//! Quitting while a strategy is sending its orders
//! (`services::lifecycle::drain`). The work is begun where it is in the app:
//! the scheduler's task, a pass of the order reconciler, a fill on the bus.
//! The quit takes nothing new and lets that work end by itself.

use super::kill_switch::{live_orders, live_straddle_with};
use super::request_end::{all_answered, at_the_broker, hold_orders, let_go};
use super::*;
use openalgo_desktop_lib::brokers::common::streaming::MarketEvent;
use openalgo_desktop_lib::brokers::mock::AfterSend;
use openalgo_desktop_lib::events::{Event, OrderUpdate};
use openalgo_desktop_lib::strategy::store::OrderRow;
use openalgo_desktop_lib::strategy::tick_feed::{Key, PriceSource};
use openalgo_desktop_lib::strategy::{scheduler, tick_feed};
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::broadcast;
use tokio::task::JoinHandle;

fn quit(a: &App) -> JoinHandle<()> {
    let ctx = a.ctx.clone();
    tokio::spawn(async move { ctx.shutdown().await })
}

async fn ended(quit: JoinHandle<()>) {
    tokio::time::timeout(Duration::from_secs(30), quit)
        .await
        .expect("the quit never ended")
        .unwrap();
}

fn exits(a: &App, run: i64) -> Vec<OrderRow> {
    let orders = a.ctx.strategy.store.list_orders(run).unwrap();
    orders.into_iter().filter(|o| o.kind != "entry").collect()
}

/// The 15:15 square-off of two legs: OpenAlgo is closed while the first
/// exit is at the broker. Both exits are sent and answered.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_square_off_under_way_at_a_quit_sends_every_exit() {
    let a = app();
    let daily = json!({"scheduler": {
        "enabled": true, "days": ["MON", "TUE", "WED", "THU", "FRI"],
        "start_time": "09:20", "auto_stop_time": "15:15", "default_mode": "live",
    }});
    let (_, _, run) = live_straddle_with(&a, daily).await;
    let gate = hold_orders(&a);
    a.clock.set(ist(2026, 10, 7, 15, 15));
    scheduler::start(&a.ctx.strategy);
    at_the_broker(&gate).await;
    let quit = quit(&a);
    tokio::time::sleep(Duration::from_secs(1)).await;
    assert!(!quit.is_finished(), "the quit left a square-off on its way");
    let_go(&a, &gate);
    ended(quit).await;
    assert!(
        exits(&a, run).len() == 2 && all_answered(&exits(&a, run)),
        "a position is left without its exit: {:?}",
        exits(&a, run)
    );
    assert_eq!(live_orders(&a).len(), 4, "two entries, one exit each");
}

/// A Live run of one leg that was asked to stop before its entry is known
/// to have filled: the stop waits for the entry and then exits it.
async fn waiting_to_stop(a: &App) -> i64 {
    let m = &a.ctx.strategy;
    let cfg = config("Live", json!([short_call_leg()]), json!({}));
    let sid = m.store.create_strategy(USER, &cfg).unwrap().0.id;
    m.store.set_live_enabled(sid, USER, true).unwrap();
    a.ctx.sqlite.set_analyze_mode(false).unwrap();
    let r = m.start_run(sid, USER, "live", "manual", None).await;
    let run = r.run_id.unwrap();
    let r = m.stop_run(run, USER, "manual").await;
    assert!(r.stop_pending, "{:?}", r);
    assert!(exits(a, run).is_empty());
    run
}

/// The exit a pending stop sends once the order reconciler has found its
/// entry in the order book.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_exit_sent_by_a_pass_over_the_order_book_is_recorded_at_a_quit() {
    let a = app();
    // The entry's answer is lost. The book shows it with a time before it was
    // sent, so no pass of the app takes it for this order yet.
    *a.mock.after_send_time.lock() = "2026-10-07 09:00:00".into();
    *a.mock.after_send_price.lock() = 100.0;
    let lost = (AfterSend::Dropped, "complete");
    a.mock.after_send.lock().push_back(lost);
    let run = waiting_to_stop(&a).await;
    let gate = hold_orders(&a);
    match a.mock.order_book.lock().as_mut() {
        Some(Ok(rows)) => rows[0].order_timestamp = "2026-10-07 10:00:05".into(),
        _ => panic!("the book does not show the entry"),
    }
    a.ctx.reconciler.request_pass();
    at_the_broker(&gate).await;
    let quit = quit(&a);
    tokio::time::sleep(Duration::from_secs(1)).await;
    assert!(!quit.is_finished(), "the quit left an exit on its way");
    let_go(&a, &gate);
    ended(quit).await;
    let x = exits(&a, run);
    assert!(x.len() == 1 && all_answered(&x), "{:?}", x);
}

/// The same exit, sent as the entry's fill comes in on the bus, which has
/// two seconds of its own at a quit.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_exit_sent_by_a_fill_is_recorded_at_a_quit() {
    let a = app();
    let run = waiting_to_stop(&a).await;
    let entry = a.ctx.strategy.store.list_orders(run).unwrap().remove(0);
    let gate = hold_orders(&a);
    a.ctx.bus.publish(Event::OrderUpdate(OrderUpdate {
        orderid: entry.broker_order_id.unwrap(),
        order_status: "complete".into(),
        filled_quantity: entry.qty.into(),
        average_price: 100.0,
        ..Default::default()
    }));
    at_the_broker(&gate).await;
    let quit = quit(&a);
    tokio::time::sleep(Duration::from_secs(4)).await;
    let_go(&a, &gate);
    ended(quit).await;
    let x = exits(&a, run);
    assert!(x.len() == 1 && all_answered(&x), "{:?}", x);
}

/// A strategy due to start in the same minute as another's square-off: once
/// OpenAlgo is closing the square-off is sent and the start is not made.
#[tokio::test]
async fn once_closing_a_due_square_off_is_sent_and_a_due_start_is_not_made() {
    let t = t();
    let at_ten = |name: &str, start: &str, stop: &str| {
        let scheduler = json!({
            "enabled": true, "days": ["WED"], "start_time": start,
            "auto_stop_time": stop, "default_mode": "sandbox",
        });
        t.make(config(
            name,
            json!([short_call_leg()]),
            json!({"scheduler": scheduler}),
        ))
    };
    let stops = at_ten("Stops", "09:20", "10:00");
    let starts = at_ten("Starts", "10:00", "15:15");
    let run = t.start_filled(stops, 100.0).await;
    t.m.sync_all_jobs();
    t.m.shutdown_token().cancel();
    let fired = t.m.run_due_jobs().await;
    assert_eq!(fired, vec![scheduler::stop_job_id(stops)]);
    assert_eq!(t.gw.actions(), vec!["SELL", "BUY"], "one entry, its exit");
    assert!(t.run(run).stop_requested_reason.is_some());
    assert!(t.row(starts).current_run_id.is_none());
}

/// A price source whose broker never answers.
struct Silent(broadcast::Sender<MarketEvent>);

#[async_trait::async_trait]
impl PriceSource for Silent {
    async fn subscribe(&self, keys: &[Key]) -> Vec<Key> {
        keys.to_vec()
    }
    async fn unsubscribe(&self, _keys: &[Key]) {}
    fn ticks(&self) -> broadcast::Receiver<MarketEvent> {
        self.0.subscribe()
    }
    async fn poll(&self, _keys: &[Key]) -> Vec<(Key, f64)> {
        std::future::pending().await
    }
    async fn renew(&self) {
        std::future::pending().await
    }
}

/// Orders are waited for, prices are not: a quit cuts short a price request
/// or a subscription the broker does not answer.
#[tokio::test]
async fn a_quit_does_not_wait_for_prices() {
    let silent = Arc::new(Silent(broadcast::channel(4).0));
    let t = t_with(ist(2026, 10, 7, 10, 0), Some(silent));
    let sid = t.default_strategy();
    t.start_filled(sid, 100.0).await;
    tick_feed::start(&t.m);
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(t.m.task_count(), 3, "reader, evaluator and renewer");
    t.m.shutdown_token().cancel();
    for _ in 0..500 {
        if t.m.task_count() == 0 {
            return;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("{} task(s) wait for a price", t.m.task_count());
}
