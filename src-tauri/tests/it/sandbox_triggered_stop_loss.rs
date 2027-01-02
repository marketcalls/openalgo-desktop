//! A stop-limit order whose trigger was touched is a limit order from then
//! on (web test/test_sandbox_triggered_stop_loss.py and
//! test/test_migrate_sandbox_stop_triggers.py, openalgo#2891 and #2908).
//! The fills themselves, both sides, are cases of `sandbox_fills`.
//!
//! Left out: the web's cases for a second program or thread that holds its
//! database, for a start that could not create the table, and for the build
//! between the two pull requests, whose one-time reset the desktop never had.

use crate::sandbox_support;

use openalgo_desktop_lib::sandbox::{ModifyRequest, Quote, SandboxOptions, Tick};
use rust_decimal::Decimal;
use sandbox_support::*;

const T: &str = "2026-10-12 14:00:00";

async fn sl(env: &Env, ltp: &str, (trigger_at, price): (&str, &str)) -> String {
    env.ltp("RELIANCE", "NSE", ltp);
    let r = req("RELIANCE", "NSE", "BUY", 10, "SL", "MIS");
    place(env, limit(trigger(r, trigger_at), price)).await
}

async fn tick(env: &Env, ltp: &str) {
    env.sb
        .on_tick(Tick::new("RELIANCE", "NSE", d(ltp)))
        .await
        .unwrap();
}

/// A BUY stop-limit (trigger 100, limit 101) the price jumped past.
async fn resting_past_trigger(env: &Env) -> String {
    let stop = sl(env, "95", ("100", "101")).await;
    tick(env, "102").await;
    assert_eq!(env.status(&stop).await, "open");
    stop
}

async fn fill_price(env: &Env, orderid: &str) -> Option<Decimal> {
    env.sb
        .order_row(orderid)
        .await
        .unwrap()
        .unwrap()
        .average_price
}

/// The trigger each recorded stop was touched at.
fn touched(env: &Env) -> Vec<(String, String)> {
    env.sb
        .db()
        .with_conn(|c| {
            c.prepare("SELECT orderid, trigger_price FROM sandbox_stop_triggers ORDER BY rowid")?
                .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
                .collect::<rusqlite::Result<_>>()
        })
        .unwrap()
}

/// Write a row as an earlier version would have left it.
fn edit(env: &Env, sql: &str) {
    env.sb.db().with_conn(|c| c.execute_batch(sql)).unwrap();
}

fn hundred(orderid: &str) -> Vec<(String, String)> {
    vec![(orderid.to_string(), "100".to_string())]
}

/// Web test_an_untouched_stop_does_not_fill_at_its_limit
#[tokio::test]
async fn an_untouched_stop_does_not_fill_at_its_limit() {
    let env = Env::at(T);
    let stop = sl(&env, "95", ("100", "101")).await;
    tick(&env, "96").await;
    assert_eq!(env.status(&stop).await, "trigger pending");
    assert_eq!(fill_price(&env, &stop).await, None);
    env.shutdown().await;
}

fn terms(trigger_at: &str, price: &str) -> ModifyRequest {
    ModifyRequest {
        price: Some(d(price)),
        trigger_price: Some(d(trigger_at)),
        ..ModifyRequest::default()
    }
}

/// Web test_a_triggered_stop_takes_a_new_price_and_fills_there: a client
/// sends the trigger back as the books showed it, to two decimals.
#[tokio::test]
async fn a_triggered_stop_takes_a_new_price_and_fills_there() {
    let env = Env::at(T);
    let stop = resting_past_trigger(&env).await;
    let m = ModifyRequest {
        quantity: Some(20.into()),
        ..terms("100.0012", "98")
    };
    env.sb.modify_order(&stop, m).await.unwrap();
    let row = env.sb.order_row(&stop).await.unwrap().unwrap();
    assert_eq!(
        (row.quantity, row.trigger_price),
        (20.into(), Some(d("100")))
    );

    tick(&env, "99").await;
    assert_eq!(fill_price(&env, &stop).await, None);
    tick(&env, "97").await;
    assert_eq!(fill_price(&env, &stop).await, Some(d("98")));
    env.shutdown().await;
}

/// Web test_a_triggered_stop_refuses_a_new_trigger
#[tokio::test]
async fn a_triggered_stop_refuses_a_new_trigger() {
    let env = Env::at(T);
    let stop = resting_past_trigger(&env).await;
    let before = env.sb.order_row(&stop).await.unwrap();
    let refused = env.sb.modify_order(&stop, terms("105", "106")).await;
    let refused = refused.unwrap_err();
    assert_eq!(refused.http_status, 400);
    assert_eq!(
        refused.message,
        "This stop loss has already triggered and is now a limit order, so its trigger price cannot be changed. Change the price or quantity, or cancel it and place a new stop loss order."
    );
    assert_eq!(env.sb.order_row(&stop).await.unwrap(), before);
    env.shutdown().await;
}

/// Web test_a_stale_quote_does_not_trigger_a_stop_at_placement: a price
/// outside its own day range fills nothing, so it touches no trigger either.
#[tokio::test]
async fn a_stale_quote_does_not_trigger_a_stop_at_placement() {
    let env = Env::at(T);
    let stale = Quote {
        ltp: d("102"),
        high: d("97"),
        low: d("94"),
        ..Quote::default()
    };
    env.quote("RELIANCE", "NSE", stale);
    let r = req("RELIANCE", "NSE", "BUY", 10, "SL", "MIS");
    let stop = place(&env, limit(trigger(r, "100"), "101")).await;
    let r = req("RELIANCE", "NSE", "BUY", 10, "SL-M", "MIS");
    let market_stop = place(&env, trigger(r, "100")).await;
    assert_eq!(env.status(&stop).await, "trigger pending");
    assert_eq!(env.status(&market_stop).await, "trigger pending");

    tick(&env, "96").await;
    assert_eq!(fill_price(&env, &stop).await, None);
    assert_eq!(fill_price(&env, &market_stop).await, None);
    env.shutdown().await;
}

/// Web test_an_open_stop_market_order_from_an_earlier_release_keeps_its_trigger
#[tokio::test]
async fn an_open_stop_market_order_from_an_earlier_version_keeps_its_trigger() {
    for (action, before, untouched, touching) in
        [("SELL", "105", "101", "99"), ("BUY", "95", "99", "101")]
    {
        let env = Env::at(T);
        env.ltp("RELIANCE", "NSE", before);
        let r = req("RELIANCE", "NSE", action, 10, "SL-M", "MIS");
        let stop = place(&env, trigger(r, "100")).await;
        edit(&env, "UPDATE sandbox_orders SET order_status = 'open'");
        tick(&env, untouched).await;
        assert_eq!(fill_price(&env, &stop).await, None, "{action}");
        tick(&env, touching).await;
        assert_eq!(fill_price(&env, &stop).await, Some(d(touching)), "{action}");
        env.shutdown().await;
    }
}

/// Web test_a_touch_is_recorded_with_the_status_it_opens: both are written
/// or neither is.
#[tokio::test]
async fn a_touch_is_recorded_with_the_status_it_opens() {
    let env = Env::at(T);
    let before = sl(&env, "95", ("100", "101")).await;
    assert!(touched(&env).is_empty());
    edit(
        &env,
        "CREATE TRIGGER refuse_touches BEFORE INSERT ON sandbox_stop_triggers
         BEGIN SELECT RAISE(ABORT, 'the program died here'); END;",
    );
    env.sb
        .on_tick(Tick::new("RELIANCE", "NSE", d("102")))
        .await
        .unwrap_err();
    assert_eq!(env.status(&before).await, "trigger pending");
    assert!(touched(&env).is_empty());

    edit(&env, "DROP TRIGGER refuse_touches");
    tick(&env, "102").await;
    assert_eq!(env.status(&before).await, "open");
    assert_eq!(touched(&env), hundred(&before));

    let env = Env::at(T);
    let past_it = sl(&env, "102", ("100", "101")).await;
    assert_eq!(touched(&env), hundred(&past_it));
    env.shutdown().await;
}

/// Web test_an_order_that_ends_takes_its_record_with_it
#[tokio::test]
async fn an_order_that_ends_takes_its_record_with_it() {
    for end in ["complete", "cancelled", "rejected"] {
        let env = Env::at(T);
        let stop = resting_past_trigger(&env).await;
        let other = sl(&env, "105", ("100", "98")).await;
        match end {
            "cancelled" => {
                env.sb.cancel_order(&stop).await.unwrap();
            }
            "rejected" => {
                edit(
                    &env,
                    "CREATE TRIGGER refuse_trades BEFORE INSERT ON sandbox_trades
                     BEGIN SELECT RAISE(ABORT, 'trade refused'); END;",
                );
                tick(&env, "99").await;
            }
            _ => tick(&env, "99").await,
        }
        assert_eq!(env.status(&stop).await, end);
        assert_eq!(touched(&env), hundred(&other), "{end}");
        env.shutdown().await;
    }
}

/// Web test_a_reset_clears_the_records_of_that_account_only (one account
/// here), for the reset button and the weekly one.
#[tokio::test]
async fn a_reset_clears_the_records() {
    let env = Env::at(T);
    resting_past_trigger(&env).await;
    env.sb.reset().await.unwrap();
    assert!(touched(&env).is_empty());

    // Monday 12 October: a reset the account has not had yet this week.
    let stop = resting_past_trigger(&env).await;
    env.sb.update_config("reset_day", "Monday").await.unwrap();
    env.sb.update_config("reset_time", "15:00").await.unwrap();
    env.set_time("2026-10-12 15:00:01");
    env.sb.funds().await.unwrap();
    assert_eq!(env.status(&stop).await, "cancelled");
    assert!(touched(&env).is_empty());
    env.shutdown().await;
}

/// A `sandbox.db` as version 1.0.16 left it: no table for touched stops.
fn as_the_earlier_version_left_it(env: &Env) {
    edit(
        env,
        "DROP TABLE sandbox_stop_triggers;
         DELETE FROM sandbox_schema_migrations WHERE version = 3;",
    );
}

fn orders(env: &Env) -> Vec<Vec<rusqlite::types::Value>> {
    env.sb
        .db()
        .with_conn(|c| {
            let mut stmt = c.prepare("SELECT * FROM sandbox_orders ORDER BY id")?;
            let n = stmt.column_count();
            let rows = stmt.query_map([], |r| (0..n).map(|i| r.get(i)).collect())?;
            rows.collect::<rusqlite::Result<_>>()
        })
        .unwrap()
}

/// Web test_a_stop_open_in_2_0_4_4_waits_for_its_trigger_after_the_upgrade
/// and test_the_upgrade_changes_no_order
#[tokio::test]
async fn a_stop_open_before_the_update_waits_for_its_trigger_once_more() {
    let env = Env::on_disk(T, SandboxOptions::default());
    let stop = resting_past_trigger(&env).await;
    as_the_earlier_version_left_it(&env);
    let before = orders(&env);

    let env = env.restart(SandboxOptions::default()).await;
    assert_eq!(orders(&env), before, "the update changes no order");
    assert!(touched(&env).is_empty());
    tick(&env, "90").await;
    assert_eq!(fill_price(&env, &stop).await, None);
    tick(&env, "102").await;
    tick(&env, "99").await;
    assert_eq!(fill_price(&env, &stop).await, Some(d("101")));
    env.shutdown().await;
}

/// Web test_a_trigger_moved_under_an_earlier_release_is_waited_for_after_the_upgrade
/// and test_going_back_moving_the_trigger_and_upgrading_again_does_not_fill_early
#[tokio::test]
async fn a_trigger_moved_by_an_earlier_version_is_waited_for() {
    let env = Env::on_disk(T, SandboxOptions::default());
    let stop = resting_past_trigger(&env).await;
    // An earlier version moves the trigger and knows of no record.
    edit(
        &env,
        "UPDATE sandbox_orders SET trigger_price = '110', price = '111'",
    );
    let env = env.restart(SandboxOptions::default()).await;
    tick(&env, "105").await;
    assert_eq!(fill_price(&env, &stop).await, None);

    env.sb
        .modify_order(&stop, terms("100", "101"))
        .await
        .unwrap();
    tick(&env, "99").await;
    assert_eq!(
        fill_price(&env, &stop).await,
        None,
        "the touch from before does not count"
    );
    tick(&env, "102").await;
    tick(&env, "99").await;
    assert_eq!(fill_price(&env, &stop).await, Some(d("101")));
    env.shutdown().await;
}

/// Web test_the_trigger_of_a_stop_that_never_fired_can_be_changed_after_the_upgrade
#[tokio::test]
async fn an_open_stop_that_never_fired_takes_a_new_trigger() {
    let env = Env::at(T);
    let stop = sl(&env, "95", ("100", "101")).await;
    edit(&env, "UPDATE sandbox_orders SET order_status = 'open'");
    env.sb
        .modify_order(&stop, terms("110", "111"))
        .await
        .unwrap();
    tick(&env, "105").await;
    assert_eq!(fill_price(&env, &stop).await, None);
    tick(&env, "112").await;
    tick(&env, "108").await;
    assert_eq!(fill_price(&env, &stop).await, Some(d("111")));
    env.shutdown().await;
}

/// Web test_a_stop_opened_by_this_release_stays_open_across_restarts and
/// test_a_record_left_by_an_order_that_ended_in_an_earlier_release_is_dropped
#[tokio::test]
async fn a_touched_stop_stays_open_across_restarts() {
    let env = Env::on_disk(T, SandboxOptions::default());
    let ended = resting_past_trigger(&env).await;
    let stop = sl(&env, "105", ("100", "101")).await;
    edit(
        &env,
        &format!("UPDATE sandbox_orders SET order_status = 'cancelled' WHERE orderid = '{ended}'"),
    );
    let env = env.restart(SandboxOptions::default()).await;
    let env = env.restart(SandboxOptions::default()).await;
    assert_eq!(env.status(&stop).await, "open");
    assert_eq!(touched(&env), hundred(&stop));
    tick(&env, "99").await;
    assert_eq!(fill_price(&env, &stop).await, Some(d("101")));
    env.shutdown().await;
}
