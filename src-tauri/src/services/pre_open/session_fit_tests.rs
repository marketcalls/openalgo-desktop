//! Web `test/test_tradesmart_history_candles.py`'s `_fit_to_session` cases
//! (openalgo#2570, `acc859d1e`), on the web test's own calendar windows.
//!
//! The web fits a TradeSmart day in one pass; the history service does it
//! in the same order in two (`market_data_service::broker_candles`): the
//! pre-open fit (`open_at_discovered_price`, bars before the open leave
//! their last close as the first open, a bar straddling the open moves to
//! it), then the close fold (`history::fold_bars_after_close`, a bar at or
//! after the close joins the day's last session bar). `fit` composes the
//! two as the service does, with the calendar's windows given here. The
//! two cases with a bar sent without a price run end to end in
//! `brokers/tradesmart/tests/session_fit.rs`, where the adapter leaves such
//! a bar out before any fit.

use super::open_at_discovered_price;
use crate::brokers::common::history::{fold_bars_after_close, DiscoveredPrice, PreOpenBars};
use crate::brokers::types::Candle;
use chrono::{NaiveDate, NaiveDateTime, TimeZone};
use chrono_tz::Asia::Kolkata;
use std::collections::HashMap;

/// `YYYY-MM-DD HH:MM` IST as epoch seconds (web `_at`).
fn at(text: &str) -> i64 {
    let naive = NaiveDateTime::parse_from_str(text, "%Y-%m-%d %H:%M").unwrap();
    Kolkata.from_local_datetime(&naive).unwrap().timestamp()
}

fn bar(time: &str, (o, h, l, c): (f64, f64, f64, f64), volume: i64, oi: i64) -> Candle {
    Candle {
        timestamp: at(time),
        open: o,
        high: h,
        low: l,
        close: c,
        volume,
        oi,
    }
}

/// One session per day, `(date, open, close)` (web `_calendar`).
type Sessions<'a> = &'a [(&'a str, &'a str, &'a str)];

/// Muhurat 2026 as the web test's calendar gives BSE and CDS.
const MUHURAT: Sessions = &[("2026-11-08", "14:20", "15:30")];

/// `bars` (`bar_minutes` long, oldest first) fitted into `sessions` as the
/// history service fits them.
fn fit(bars: Vec<Candle>, bar_minutes: i64, sessions: Sessions) -> Vec<Candle> {
    let day = |d: &str| NaiveDate::parse_from_str(d, "%Y-%m-%d").unwrap();
    let opens: HashMap<NaiveDate, i64> = sessions
        .iter()
        .map(|(d, o, _)| (day(d), at(&format!("{d} {o}"))))
        .collect();
    let closes: HashMap<NaiveDate, i64> = sessions
        .iter()
        .map(|(d, _, c)| (day(d), at(&format!("{d} {c}")) * 1000))
        .collect();
    let pre_open = PreOpenBars {
        minutes: bar_minutes,
        price: DiscoveredPrice::LastBar,
    };
    let opened = open_at_discovered_price(bars, pre_open, &opens);
    fold_bars_after_close(opened, |d| closes.get(&d).copied())
}

fn times(bars: &[Candle]) -> Vec<i64> {
    bars.iter().map(|c| c.timestamp).collect()
}

/// Web `test_muhurat_bar_starting_before_the_open_is_moved_to_the_open`
/// (BSE_INDEX 15m, which follows BSE's session).
#[test]
fn muhurat_bar_starting_before_the_open_is_moved_to_the_open() {
    let out = fit(
        vec![
            bar("2026-11-08 14:15", (1300.0, 1305.0, 1299.0, 1304.0), 500, 0),
            bar("2026-11-08 14:30", (1304.0, 1306.0, 1303.0, 1305.0), 400, 0),
        ],
        15,
        MUHURAT,
    );
    assert_eq!(
        times(&out),
        [at("2026-11-08 14:20"), at("2026-11-08 14:30")]
    );
    assert_eq!((out[0].open, out[0].volume), (1300.0, 500));
}

/// Web `test_bar_at_the_close_is_folded_into_the_last_session_bar` (CDS 15m).
#[test]
fn bar_at_the_close_is_folded_into_the_last_session_bar() {
    let out = fit(
        vec![
            bar("2026-11-08 15:15", (88.10, 88.20, 88.05, 88.15), 100, 7),
            bar("2026-11-08 15:30", (88.15, 88.30, 88.00, 88.25), 40, 8),
        ],
        15,
        MUHURAT,
    );
    assert_eq!(times(&out), [at("2026-11-08 15:15")]);
    let c = &out[0];
    assert_eq!(
        (c.open, c.high, c.low, c.close),
        (88.10, 88.30, 88.00, 88.25)
    );
    assert_eq!((c.volume, c.oi), (140, 8));
}

/// Web `test_pre_open_bars_leave_their_price_as_the_first_open` (BFO 1m on
/// an ordinary day of the web test's calendar, 09:15 to 15:40).
#[test]
fn pre_open_bars_leave_their_price_as_the_first_open() {
    let out = fit(
        vec![
            bar(
                "2026-12-01 09:09",
                (85000.0, 85010.0, 84990.0, 85005.0),
                20,
                0,
            ),
            bar(
                "2026-12-01 09:15",
                (85020.0, 85050.0, 85015.0, 85040.0),
                300,
                0,
            ),
            bar(
                "2026-12-01 15:39",
                (85100.0, 85110.0, 85090.0, 85100.0),
                60,
                0,
            ),
            bar(
                "2026-12-01 15:41",
                (85100.0, 85120.0, 85100.0, 85115.0),
                5,
                0,
            ),
        ],
        1,
        &[("2026-12-01", "09:15", "15:40")],
    );
    assert_eq!(
        times(&out),
        [at("2026-12-01 09:15"), at("2026-12-01 15:39")]
    );
    let (first, last) = (&out[0], &out[1]);
    assert_eq!((first.open, first.low), (85005.0, 85005.0));
    assert_eq!((last.close, last.high, last.volume), (85115.0, 85120.0, 65));
}

/// Web `test_a_day_the_calendar_does_not_cover_keeps_every_bar`.
#[test]
fn a_day_the_calendar_does_not_cover_keeps_every_bar() {
    let sent = vec![bar(
        "2026-11-08 14:15",
        (1300.0, 1305.0, 1299.0, 1304.0),
        500,
        0,
    )];
    assert_eq!(fit(sent.clone(), 15, &[]), sent);
}

/// Web `test_bars_after_the_close_on_a_day_without_session_bars_are_left_out`.
#[test]
fn bars_after_the_close_on_a_day_without_session_bars_are_left_out() {
    let out = fit(
        vec![
            bar("2026-11-08 15:30", (88.15, 88.30, 88.00, 88.25), 40, 8),
            bar("2026-11-08 15:45", (88.25, 88.35, 88.20, 88.30), 10, 8),
        ],
        15,
        MUHURAT,
    );
    assert!(out.is_empty(), "{out:?}");
}
