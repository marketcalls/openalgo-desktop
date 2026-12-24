//! Dhan history candles a chart can draw (web `test_dhan_history_candles.py`,
//! openalgo#2805).

use super::super::data::drawable;
use crate::brokers::types::{Candle, HistoryRequest, QuoteKey};
use chrono::NaiveDate;

fn candle(timestamp: i64, open: f64, high: f64, low: f64, close: f64) -> Candle {
    Candle {
        timestamp,
        open,
        high,
        low,
        close,
        volume: 7,
        oi: 3,
    }
}

fn drawn(candles: Vec<Candle>) -> Vec<(f64, f64, f64, f64)> {
    let day = NaiveDate::from_ymd_opt(2024, 7, 19).unwrap();
    let req = HistoryRequest {
        key: QuoteKey::new("MCX", "CRUDEOIL19AUG24FUT"),
        interval: "D".into(),
        start: day,
        end: day,
    };
    drawable(candles, &req)
        .iter()
        .map(|c| (c.open, c.high, c.low, c.close))
        .collect()
}

#[test]
fn a_close_outside_the_candle_widens_it() {
    assert_eq!(
        drawn(vec![
            candle(1, 25570.0, 25580.0, 25286.1, 25635.8),
            candle(2, 6899.0, 6928.0, 6712.0, 6702.0),
        ]),
        [
            (25570.0, 25635.8, 25286.1, 25635.8),
            (6899.0, 6928.0, 6702.0, 6702.0),
        ]
    );
}

#[test]
fn a_good_candle_is_unchanged() {
    assert_eq!(
        drawn(vec![
            candle(1, 10.0, 12.0, 9.0, 11.0),
            candle(2, 11.0, 11.0, 11.0, 11.0),
        ]),
        [(10.0, 12.0, 9.0, 11.0), (11.0, 11.0, 11.0, 11.0)]
    );
}

/// Today's candle of a contract that has not traded: its quote has a last
/// price and no open, high or low.
#[test]
fn a_candle_without_a_price_is_left_out_and_not_drawn_to_zero() {
    assert_eq!(
        drawn(vec![
            candle(1, 0.0, 12.0, 9.0, 11.0),
            candle(2, 11.0, 12.0, 10.0, 11.5),
            candle(3, 0.0, 0.0, 0.0, 94.3),
        ]),
        [(11.0, 12.0, 10.0, 11.5)]
    );
}

#[test]
fn a_price_below_zero_is_a_price() {
    assert_eq!(
        drawn(vec![candle(1, 5.0, 6.0, -1.0, -3.0)]),
        [(5.0, 6.0, -3.0, -3.0)]
    );
}
