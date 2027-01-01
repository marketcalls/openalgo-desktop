//! Web test/test_shoonya_history_aggregation.py
//! `test_scaled_currency_prices_are_read_in_rupees` (openalgo#3001). Which
//! bars are read so is pinned end to end in `tests/it/brokers_noren.rs`
//! (`shoonya_currency_candles_are_read_in_rupees`).

use super::unscaled;
use crate::brokers::families::noren::data::parse_candle;
use serde_json::json;

/// The four prices of a bar sent as `prices`.
fn read(prices: [&str; 4]) -> [f64; 4] {
    let row = json!({"ssboe": "1790826300", "into": prices[0], "inth": prices[1],
        "intl": prices[2], "intc": prices[3], "intv": "40"});
    let bar = unscaled(&row, parse_candle(&row).expect("a bar"));
    assert_eq!((bar.timestamp, bar.volume), (1_790_826_300, 40));
    [bar.open, bar.high, bar.low, bar.close]
}

#[test]
fn two_decimals_mark_a_scaled_price() {
    assert_eq!(
        read(["9390000.00", "9390250.00", "106500.00", "9385000.00"]),
        [93.9, 93.9025, 1.065, 93.85]
    );
    // 1m bars are already right, and so is a price without decimals.
    assert_eq!(
        read(["93.9000", "94", "93.8525", "93.9"]),
        [93.9, 94.0, 93.8525, 93.9]
    );
}
