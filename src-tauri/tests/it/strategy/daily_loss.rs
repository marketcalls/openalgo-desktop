//! The daily loss limit over several runs of one trading day (FR-RMS-21): it
//! counts what the strategy's earlier runs of the day lost and earned, and
//! nothing else. A straddle leg is one lot of 65, sold at 100, so each point
//! up is a loss of 65.

use super::*;

fn limited(t: &T, limit: i64) -> i64 {
    t.make(config(
        "Daily loss",
        json!([{
            "id": 1, "segment": "options", "expiry": "weekly", "lots": 1,
            "position": "S", "option_type": "CE", "strike_mode": "atm",
            "atm_offset": "ATM", "trail": {"x": 0, "y": 0},
        }]),
        json!({"daily_loss_limit_inr": limit}),
    ))
}

/// One whole run: sold at 100, stopped by the trader, bought back at `exit`.
async fn finished_run(t: &T, sid: i64, exit: f64) -> i64 {
    let run = t.start_filled(sid, 100.0).await;
    close(t, run, exit).await;
    run
}

async fn close(t: &T, run: i64, exit: f64) {
    if t.run(run).stop_requested_reason.is_none() {
        t.m.stop_run(run, USER, "manual").await;
    }
    t.fill_last_exit(run, exit).await;
    assert!(t.run(run).stopped_at.is_some());
}

fn stopped_by(t: &T, run: i64) -> Option<String> {
    t.run(run).stop_requested_reason
}

#[tokio::test]
async fn the_limit_counts_what_the_earlier_runs_of_the_day_lost() {
    let t = t();
    let sid = limited(&t, 1000);
    let first = finished_run(&t, sid, 112.0).await;
    assert_eq!(t.run(first).pnl_realized, -780.0);

    let run = t.start_filled(sid, 100.0).await;
    t.m.process_tick(ATM_CE, "NFO", 103.0).await; // 780 + 195 = 975
    assert_eq!(stopped_by(&t, run), None, "25 inside the limit");
    t.m.process_tick(ATM_CE, "NFO", 104.0).await; // 780 + 260 = 1,040
    assert_eq!(stopped_by(&t, run).as_deref(), Some("daily_loss_limit"));
    // One exit, however many prices follow.
    t.m.process_tick(ATM_CE, "NFO", 105.0).await;
    let exits: Vec<_> = t
        .orders(run)
        .into_iter()
        .filter(|o| o.kind != "entry")
        .collect();
    assert_eq!(exits.len(), 1);
    assert_eq!(
        (exits[0].action.as_str(), exits[0].kind.as_str()),
        ("BUY", "exit_daily_loss_limit")
    );
    assert!(t.events(sid).iter().any(|e| e["message"]
        == "Daily loss limit reached: the session is down 1040.00 against a limit of 1000.00"));
    close(&t, run, 104.0).await;
    assert_eq!(t.run(run).stop_reason.as_deref(), Some("daily_loss_limit"));
}

#[tokio::test]
async fn an_earlier_profit_of_the_day_is_counted_too() {
    let t = t();
    let sid = limited(&t, 1000);
    finished_run(&t, sid, 110.0).await; // -650
    finished_run(&t, sid, 94.0).await; // +390
    let run = t.start_filled(sid, 100.0).await;
    t.m.process_tick(ATM_CE, "NFO", 111.0).await; // -260 - 715 = -975
    assert_eq!(stopped_by(&t, run), None);
    t.m.process_tick(ATM_CE, "NFO", 112.0).await; // -260 - 780 = -1,040
    assert_eq!(stopped_by(&t, run).as_deref(), Some("daily_loss_limit"));
}

/// With the limit already used up, the next run is closed on its first
/// price.
#[tokio::test]
async fn a_run_started_past_the_limit_is_closed_on_its_first_price() {
    let t = t();
    let sid = limited(&t, 1000);
    finished_run(&t, sid, 120.0).await; // -1,300
    let run = t.start_filled(sid, 100.0).await;
    t.m.process_tick(ATM_CE, "NFO", 100.0).await;
    assert_eq!(stopped_by(&t, run).as_deref(), Some("daily_loss_limit"));
}

/// The trading day starts at 03:00 IST, not at midnight.
#[tokio::test]
async fn the_limit_starts_afresh_at_three_in_the_morning() {
    let t = t_at(ist(2026, 10, 8, 1, 0));
    let sid = limited(&t, 1000);
    finished_run(&t, sid, 112.0).await; // -780 on Wednesday's day
    t.clock.set(ist(2026, 10, 8, 2, 30));
    let same_day = t.start_filled(sid, 100.0).await;
    t.m.process_tick(ATM_CE, "NFO", 104.0).await;
    assert_eq!(
        stopped_by(&t, same_day).as_deref(),
        Some("daily_loss_limit"),
        "still the same trading day"
    );
    close(&t, same_day, 104.0).await;
    t.clock.set(ist(2026, 10, 8, 9, 20));
    let next_day = t.start_filled(sid, 100.0).await;
    t.m.process_tick(ATM_CE, "NFO", 115.0).await; // -975
    assert_eq!(stopped_by(&t, next_day), None);
    t.m.process_tick(ATM_CE, "NFO", 116.0).await; // -1,040
    assert_eq!(
        stopped_by(&t, next_day).as_deref(),
        Some("daily_loss_limit")
    );
}

/// Only this strategy's runs count.
#[tokio::test]
async fn another_strategys_loss_is_not_counted() {
    let t = t();
    let other = t.make(config("Other", json!([short_call_leg()]), json!({})));
    finished_run(&t, other, 118.0).await; // -1,170
    let sid = limited(&t, 1000);
    let run = t.start_filled(sid, 100.0).await;
    t.m.process_tick(ATM_CE, "NFO", 115.0).await; // -975
    assert_eq!(stopped_by(&t, run), None);
}

/// Live money and sandbox money are counted apart (SM-03): what a sandbox
/// run made in the morning buys a live run no extra loss, and what it lost
/// closes none.
#[tokio::test]
async fn a_sandbox_run_does_not_move_the_limit_of_a_live_run() {
    for sandbox_exit in [40.0, 120.0] {
        let t = t();
        let sid = limited(&t, 1000);
        finished_run(&t, sid, sandbox_exit).await; // +3,900, then -1,300
        t.m.store.set_live_enabled(sid, USER, true).unwrap();
        let r = t.m.start_run(sid, USER, "live", "manual", None).await;
        let run = r.run_id.unwrap();
        t.m.apply_fill(run, 1, Some(100.0), true, FillOpts::default())
            .await;
        t.m.process_tick(ATM_CE, "NFO", 115.0).await; // -975
        assert_eq!(stopped_by(&t, run), None, "after {}", sandbox_exit);
        t.m.process_tick(ATM_CE, "NFO", 116.0).await; // -1,040
        assert_eq!(
            stopped_by(&t, run).as_deref(),
            Some("daily_loss_limit"),
            "after {}",
            sandbox_exit
        );
    }
}

/// A signal strategy goes round several times in one run; each round trip of
/// the day counts.
#[tokio::test]
async fn the_round_trips_of_a_signal_run_add_up() {
    let t = t();
    let mut leg = signal_leg(1, "RELIANCE", "both");
    leg["qty"] = json!(100);
    leg["sl_pts"] = Value::Null;
    let sid = t.make(signal_config(
        json!([leg]),
        json!({"daily_loss_limit_inr": 1000}),
    ));
    let s = t.row(sid);
    let one = json!(1);
    let enter = || t.m.handle_signal(&s, "long_entry", Some(&one), None, None);
    let last_id = |run: i64| {
        let o = t.orders(run).pop().unwrap();
        (o.broker_order_id.unwrap(), o.qty)
    };
    assert!(enter().await.acted());
    let run = t.row(sid).current_run_id.unwrap();
    let (id, qty) = last_id(run);
    t.frame(&id, "complete", qty, 1000.0).await;
    t.m.handle_signal(&s, "long_exit", Some(&one), None, None)
        .await;
    t.fill_last_exit(run, 992.0).await; // -800
    assert!(enter().await.acted());
    let (id, qty) = last_id(run);
    t.frame(&id, "complete", qty, 1000.0).await;
    t.m.process_tick("RELIANCE", "NSE", 999.0).await; // -900
    assert_eq!(stopped_by(&t, run), None);
    t.m.process_tick("RELIANCE", "NSE", 998.0).await; // -1,000
    assert_eq!(stopped_by(&t, run).as_deref(), Some("daily_loss_limit"));
}
