//! RMoney's checked history (web test/test_rmoney_history_slices.py,
//! openalgo#2849): bars on the session's grid that never share a label,
//! and undrawable candles dropped. The window sizes and the fold after the
//! close are driven against the fake XTS in `tests/it/brokers_xts.rs`.

use super::history::{bar_start, bar_starts, drop_undrawable};
use crate::brokers::types::Candle;
use crate::clock::IST_OFFSET_SECS;
use chrono::{NaiveDate, NaiveDateTime};

/// True UTC epoch of an IST wall time on 2026-12-17.
fn ist(hms: &str) -> i64 {
    let t =
        NaiveDateTime::parse_from_str(&format!("2026-12-17 {}", hms), "%Y-%m-%d %H:%M:%S").unwrap();
    t.and_utc().timestamp() - IST_OFFSET_SECS
}

fn hhmm(epoch: i64) -> String {
    chrono::DateTime::from_timestamp(epoch + IST_OFFSET_SECS, 0)
        .unwrap()
        .format("%H:%M")
        .to_string()
}

fn candle(timestamp: i64, open: f64, high: f64, low: f64, close: f64) -> Candle {
    Candle {
        timestamp,
        open,
        high,
        low,
        close,
        volume: 0,
        oi: 0,
    }
}

#[test]
fn a_finished_bar_and_the_forming_one_never_share_a_label() {
    // A finished 2m bar stamped 11:14:59 and the forming one at 11:15:35.
    let two: Vec<String> = [ist("11:14:59"), ist("11:15:35")]
        .iter()
        .map(|e| hhmm(bar_start(*e, 120, "NSE")))
        .collect();
    assert_eq!(two, ["11:13", "11:15"]);
}

/// A tick at second :59 does not finish a bar: the five-minute bar forming
/// at 10:17:59 is the 10:15 bar, and the finished 10:10 bar stays.
#[test]
fn a_bar_forming_at_second_59_keeps_its_own_label() {
    let sent = |e: i64| e + IST_OFFSET_SECS;
    let out = bar_starts(
        vec![
            candle(sent(ist("10:14:59")), 10.0, 11.0, 9.0, 10.0),
            candle(sent(ist("10:17:59")), 10.0, 12.0, 10.0, 11.5),
        ],
        300,
        "NSE",
    );
    let bars: Vec<(String, f64)> = out.iter().map(|c| (hhmm(c.timestamp), c.close)).collect();
    assert_eq!(bars, [("10:10".into(), 10.0), ("10:15".into(), 11.5)]);
    // The session's last 30m bar is cut short by the close.
    assert_eq!(hhmm(bar_start(ist("15:29:59"), 1800, "NSE")), "15:15");
}

#[test]
fn bars_sit_on_the_grid_the_session_opens_on() {
    // 30m bars start 09:15 and 09:45, not on the clock's :00 and :30.
    let thirty: Vec<String> = [ist("09:44:59"), ist("09:45:20")]
        .iter()
        .map(|e| hhmm(bar_start(*e, 1800, "NSE")))
        .collect();
    assert_eq!(thirty, ["09:15", "09:45"]);
    // MCX and currency open at 09:00.
    assert_eq!(hhmm(bar_start(ist("09:59:59"), 1800, "MCX")), "09:30");
    // Before the open the clock's grid is used.
    assert_eq!(hhmm(bar_start(ist("09:07:10"), 300, "NSE")), "09:05");
}

#[test]
fn one_bar_per_start_the_newest_wins() {
    // As sent: epochs carry XTS's 5:30 h shift.
    let sent = |e: i64| e + IST_OFFSET_SECS;
    let out = bar_starts(
        vec![
            candle(sent(ist("11:14:59")), 10.0, 11.0, 9.0, 10.0),
            candle(sent(ist("11:15:35")), 10.0, 11.0, 9.0, 10.5),
            candle(sent(ist("11:16:20")), 10.5, 11.0, 9.0, 10.7),
        ],
        120,
        "NSE",
    );
    let labels: Vec<String> = out.iter().map(|c| hhmm(c.timestamp)).collect();
    assert_eq!(labels, ["11:13", "11:15"]);
    assert_eq!(out[1].close, 10.7);
}

#[test]
fn a_candle_that_cannot_be_drawn_is_dropped() {
    let day = |d: u32| {
        NaiveDate::from_ymd_opt(2025, 8, d)
            .unwrap()
            .and_hms_opt(0, 0, 0)
            .unwrap()
            .and_utc()
            .timestamp()
    };
    let out = drop_undrawable(
        vec![
            candle(day(18), 24938.2, 25022.0, 24852.85, 24884.05),
            // The close below the low (the previous day's close).
            candle(day(19), 24938.2, 25022.0, 24852.85, 24631.30),
            candle(day(20), 0.0, 0.0, 0.0, 155.2),
            candle(day(21), 10.0, 9.0, 8.0, 8.5),
            candle(day(22), f64::NAN, 10.0, 9.0, 9.5),
        ],
        "NSE_INDEX:NIFTY D",
    );
    let closes: Vec<f64> = out.iter().map(|c| c.close).collect();
    assert_eq!(closes, [24884.05]);
}
