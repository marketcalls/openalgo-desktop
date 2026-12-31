//! Currency candle prices (web shoonya `_chart_price`,
//! marketcalls/openalgo#3001, 65e564522).
//!
//! On CDS, Shoonya's TPSeries sends 1m prices with four decimals (USDINR
//! "93.9000") and those of every longer interval multiplied by 100,000, with
//! two decimals ("9390000.00"); EURINR, GBPINR and EURUSD do the same. The
//! two decimals identify the scaled form, so a price sent as it is, is never
//! divided. Daily bars (EODChartData) carry real prices with two decimals:
//! the caller leaves them out.

use crate::brokers::families::noren::mapping::text;
use crate::brokers::types::Candle;
use serde_json::Value;

/// `bar`, read from the TPSeries row `row`, without the factor of 100,000.
pub(super) fn unscaled(row: &Value, bar: Candle) -> Candle {
    let price = |key: &str, read: f64| {
        if has_two_decimals(&text(row, key)) {
            // A whole number over ten million is the price exactly as it is
            // written; dividing by 100,000 can leave a remainder.
            (read * 100.0).round() / 1e7
        } else {
            read
        }
    };
    Candle {
        open: price("into", bar.open),
        high: price("inth", bar.high),
        low: price("intl", bar.low),
        close: price("intc", bar.close),
        ..bar
    }
}

fn has_two_decimals(sent: &str) -> bool {
    sent.trim()
        .split_once('.')
        .is_some_and(|(_, decimals)| decimals.len() == 2)
}

#[cfg(test)]
mod tests;
