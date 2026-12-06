//! Bars at or after the session close folded into the session (web
//! tradesmart `_fit_to_session`), on cases worked by hand. The end-to-end
//! cases, through TradeSmart's adapter and the real market calendar, are in
//! `brokers/tradesmart/tests.rs`.

use super::fold_after_close;
use crate::brokers::types::Candle;
use chrono::{NaiveDate, NaiveDateTime, TimeZone};
use chrono_tz::Asia::Kolkata;
use std::collections::HashMap;

fn ist(time: &str) -> i64 {
    let naive = NaiveDateTime::parse_from_str(time, "%d-%m-%Y %H:%M").unwrap();
    Kolkata.from_local_datetime(&naive).unwrap().timestamp()
}

fn bar(time: &str, o: f64, h: f64, l: f64, c: f64, v: i64) -> Candle {
    Candle {
        timestamp: ist(time),
        open: o,
        high: h,
        low: l,
        close: c,
        volume: v,
        oi: 0,
    }
}

fn day(d: u32) -> NaiveDate {
    NaiveDate::from_ymd_opt(2026, 11, d).unwrap()
}

/// CDS on 9 Nov 2026 closes at 15:30.
fn cds() -> HashMap<NaiveDate, i64> {
    HashMap::from([(day(9), ist("09-11-2026 15:30"))])
}

#[test]
fn a_bar_at_the_close_folds_into_the_last_session_bar() {
    let bars = vec![
        bar("09-11-2026 15:00", 90.10, 90.12, 90.08, 90.11, 100),
        bar("09-11-2026 15:15", 90.11, 90.15, 90.10, 90.14, 200),
        bar("09-11-2026 15:30", 90.14, 90.20, 90.05, 90.18, 50),
    ];
    let out = fold_after_close(bars, &cds());
    assert_eq!(out.len(), 2);
    let last = &out[1];
    assert_eq!(last.timestamp, ist("09-11-2026 15:15"));
    assert_eq!(
        (last.open, last.high, last.low, last.close, last.volume),
        (90.11, 90.20, 90.05, 90.18, 250)
    );
}

#[test]
fn bars_after_the_close_on_a_day_without_session_bars_are_left_out() {
    let bars = vec![
        bar("09-11-2026 15:30", 90.0, 90.2, 89.9, 90.1, 5),
        bar("09-11-2026 15:45", 90.1, 90.3, 90.0, 90.2, 7),
    ];
    assert!(fold_after_close(bars, &cds()).is_empty());
}

#[test]
fn a_day_the_calendar_does_not_cover_keeps_every_bar() {
    let bars = vec![
        bar("14-11-2026 15:15", 90.0, 90.1, 89.9, 90.0, 1),
        bar("14-11-2026 15:30", 90.0, 90.1, 89.9, 90.0, 1),
    ];
    let out = fold_after_close(bars.clone(), &cds());
    let times: Vec<i64> = out.iter().map(|c| c.timestamp).collect();
    assert_eq!(times, bars.iter().map(|c| c.timestamp).collect::<Vec<_>>());
}
