//! Market timings are IST wall-clock times whatever zone the computer's own
//! clock is in (web `test/test_market_timings_ist.py`, openalgo#2792 and
//! #2824). The web counted the sessions from the server's own midnight, so a
//! native install on a UTC server was 5 hours 30 minutes off; the desktop
//! anchors every day at IST midnight (`cal::ist_midnight_ms`) and reads the
//! date from the app clock in IST (`today_ist`). These cases hold that.

use super::*;
use crate::brokers::BrokerRegistry;
use crate::state::testing::{build, TestCtx};

/// 20:00 UTC on 31 December 2026: already 01:30 on 1 January 2027 in India.
fn new_years_eve_in_utc() -> DateTime<Utc> {
    Utc.with_ymd_and_hms(2026, 12, 31, 20, 0, 0)
        .single()
        .unwrap_or_default()
}

fn harness(now: DateTime<Utc>) -> TestCtx {
    build(BrokerRegistry::with(vec![]), now)
}

fn day(y: i32, m: u32, d: u32) -> NaiveDate {
    NaiveDate::from_ymd_opt(y, m, d).unwrap_or_default()
}

fn india_ms(date: NaiveDate, h: u32, m: u32) -> i64 {
    Kolkata
        .from_local_datetime(&date.and_hms_opt(h, m, 0).unwrap_or_default())
        .single()
        .map(|t| t.timestamp_millis())
        .unwrap_or_default()
}

fn by_exchange(list: &[OpenWindow]) -> Vec<(String, (i64, i64))> {
    list.iter()
        .map(|w| (w.exchange.clone(), (w.start_time, w.end_time)))
        .collect()
}

fn window_of(list: &[OpenWindow], exchange: &str) -> Option<(i64, i64)> {
    list.iter()
        .find(|w| w.exchange == exchange)
        .map(|w| (w.start_time, w.end_time))
}

/// Web test_a_regular_day_opens_and_closes_on_india_s_clock.
#[tokio::test]
async fn a_regular_day_opens_and_closes_on_india_s_clock() {
    let t = harness(new_years_eve_in_utc());
    let tuesday = day(2026, 12, 15);
    let timings = timings_for(&t.ctx, tuesday).unwrap();
    assert_eq!(
        window_of(&timings, "NSE"),
        Some((india_ms(tuesday, 9, 15), india_ms(tuesday, 15, 30)))
    );
    assert_eq!(
        window_of(&timings, "MCX"),
        Some((india_ms(tuesday, 9, 0), india_ms(tuesday, 23, 55)))
    );
}

/// Web test_a_weekend_s_crypto_day_starts_at_india_s_midnight.
#[tokio::test]
async fn a_weekend_s_crypto_day_starts_at_india_s_midnight() {
    let t = harness(new_years_eve_in_utc());
    let saturday = day(2026, 12, 19);
    let timings = by_exchange(&timings_for(&t.ctx, saturday).unwrap());
    assert_eq!(
        timings.iter().map(|(e, _)| e.as_str()).collect::<Vec<_>>(),
        ["CRYPTO"]
    );
    assert_eq!(timings[0].1 .0, india_ms(saturday, 0, 0));
}

/// Web test_the_timings_and_the_session_window_agree.
#[tokio::test]
async fn the_timings_and_the_session_window_agree() {
    let t = harness(new_years_eve_in_utc());
    let tuesday = day(2026, 12, 15);
    let timings = timings_for(&t.ctx, tuesday).unwrap();
    for exchange in ["NSE", "NFO", "CDS", "MCX"] {
        let w = session_window(&t.ctx, tuesday, exchange).unwrap();
        assert_eq!(
            window_of(&timings, exchange),
            Some((w.start_ms, w.end_ms)),
            "{exchange}"
        );
    }
}

/// Web test_the_holidays_of_the_year_it_is_in_india: with no year asked
/// for, the holidays are the year it already is in India.
#[tokio::test]
async fn the_holidays_of_the_year_it_is_in_india() {
    let t = harness(new_years_eve_in_utc());
    let v = holidays_api(&t.ctx, None).unwrap();
    assert_eq!(v["year"], json!(2027));
    let v = admin_holidays(&t.ctx, None).unwrap();
    assert_eq!(v["current_year"], json!(2027));
}

/// Web test_the_admin_page_shows_today_s_timings_on_india_s_clock and
/// test_the_admin_date_check_shows_timings_on_india_s_clock: the admin
/// Market Timings page reads today's sessions for the day it is in India
/// and shows them as IST `HH:MM`, and so does a checked date.
#[tokio::test]
async fn the_admin_page_shows_timings_on_india_s_clock() {
    let t = harness(new_years_eve_in_utc());
    let v = admin_timings(&t.ctx).unwrap();
    assert_eq!(v["today"], json!("2027-01-01"));
    let nse = v["today_timings"]
        .as_array()
        .and_then(|rows| rows.iter().find(|r| r["exchange"] == "NSE"))
        .cloned();
    assert_eq!(
        nse,
        Some(json!({"exchange": "NSE", "start_time": "09:15", "end_time": "15:30"}))
    );
    let checked = windows_hhmm(&timings_for(&t.ctx, day(2027, 1, 1)).unwrap());
    assert!(
        checked.contains(&json!({"exchange": "NSE", "start_time": "09:15", "end_time": "15:30"})),
        "{checked:?}"
    );
}
