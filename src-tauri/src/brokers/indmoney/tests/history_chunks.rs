//! INDmoney history: the date range is split into chunks inclusive of the
//! end date (web openalgo#2529, c4d0642e3: `_split_date_range` looped
//! `while current < end`, so a one-day request returned no candles). The
//! desktop's `common::history::chunks` was already inclusive; these pin it
//! at IndMoney's chunk size (7 days for minute intervals).

use super::super::data::chunk_days;
use super::d;
use crate::brokers::common::history::chunks;

fn split(
    start: (i32, u32, u32),
    end: (i32, u32, u32),
) -> Vec<(chrono::NaiveDate, chrono::NaiveDate)> {
    chunks(
        d(start.0, start.1, start.2),
        d(end.0, end.1, end.2),
        chunk_days("1minute"),
    )
}

/// Web test/test_indmoney_history_chunks.py::test_single_day_request_yields_one_chunk
#[test]
fn single_day_request_yields_one_chunk() {
    assert_eq!(chunk_days("1minute"), 7);
    assert_eq!(
        split((2026, 11, 30), (2026, 11, 30)),
        [(d(2026, 11, 30), d(2026, 11, 30))]
    );
}

/// Web test/test_indmoney_history_chunks.py::test_trailing_single_day_is_kept
#[test]
fn trailing_single_day_is_kept() {
    assert_eq!(
        split((2026, 11, 1), (2026, 11, 15)),
        [
            (d(2026, 11, 1), d(2026, 11, 7)),
            (d(2026, 11, 8), d(2026, 11, 14)),
            (d(2026, 11, 15), d(2026, 11, 15)),
        ]
    );
}

/// Web test/test_indmoney_history_chunks.py::test_range_that_fills_chunks_exactly_is_unchanged
#[test]
fn range_that_fills_chunks_exactly_is_unchanged() {
    assert_eq!(
        split((2026, 11, 1), (2026, 11, 14)),
        [
            (d(2026, 11, 1), d(2026, 11, 7)),
            (d(2026, 11, 8), d(2026, 11, 14)),
        ]
    );
}
