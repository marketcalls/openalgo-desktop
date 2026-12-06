//! Web `test/test_tradesmart_history_candles.py` (openalgo#2568,
//! `e3488c2a2`): TradeSmart intraday history never carries a candle the
//! chart refuses. TPSeries reports NSE closing-session bars with a
//! negative volume (BHEL 1m 30-11-2026 15:20 `intv=-6,740,114`), and
//! `/trading` refused the whole series with "History contains an invalid
//! candle".
//!
//! The web repairs a frame (`_repair_candles`) after parsing prices to NaN;
//! here both happen in the adapter (`strict_candles`, `history_repair`), so
//! every case, the web's frame cases included, runs TPSeries rows through
//! `Broker::get_history` against the local fake.

use super::*;
use crate::brokers::types::Candle;

/// A TPSeries row on 30-11-2026 at `time` IST with `fields` (web `_bar`;
/// the fake answers by `ssboe`).
fn bar(time: &str, fields: Value) -> Value {
    let mut row = json!({"stat": "Ok", "ssboe": ist(&format!("2026-11-30 {time}")).to_string()});
    for (k, v) in fields.as_object().unwrap() {
        row[k] = v.clone();
    }
    row
}

/// A priced bar: `(open, high, low, close, volume)` as TPSeries' strings.
fn priced(time: &str, (o, h, l, c, v): (f64, f64, f64, f64, i64)) -> Value {
    bar(
        time,
        json!({"into": o.to_string(), "inth": h.to_string(), "intl": l.to_string(),
               "intc": c.to_string(), "intv": v.to_string(), "oi": "0"}),
    )
}

/// BHEL 1m history of 30-11-2026 over `rows` (web `_history_from`).
async fn history_from(rows: Vec<Value>) -> Vec<Candle> {
    let fake = Arc::new(Fake::default());
    let b = adapter(config(), &fake).await;
    *fake.tpseries.lock() = rows;
    let req = HistoryRequest {
        key: QuoteKey::new("NSE", "RELIANCE"),
        interval: "1m".into(),
        start: NaiveDate::from_ymd_opt(2026, 11, 30).unwrap(),
        end: NaiveDate::from_ymd_opt(2026, 11, 30).unwrap(),
    };
    b.get_history(&auth(), &req).await.unwrap()
}

fn volumes(c: &[Candle]) -> Vec<i64> {
    c.iter().map(|c| c.volume).collect()
}

fn finite(c: &Candle) -> bool {
    [c.open, c.high, c.low, c.close]
        .iter()
        .all(|p| p.is_finite())
}

/// Web `test_negative_volume_is_zeroed_and_prices_kept`.
#[tokio::test]
async fn negative_volume_is_zeroed_and_prices_kept() {
    let out = history_from(vec![
        priced("15:19", (431.5, 432.0, 431.4, 431.8, 1200)),
        priced("15:20", (431.8, 431.8, 431.8, 431.8, -6_740_114)),
        priced("15:22", (431.8, 431.8, 431.8, 431.8, -707)),
    ])
    .await;
    assert_eq!(volumes(&out), [1200, 0, 0]);
    assert_eq!(out.iter().map(|c| c.close).collect::<Vec<_>>(), [431.8; 3]);
}

/// Web `test_wick_widened_on_both_sides_to_cover_open_and_close`.
#[tokio::test]
async fn wick_widened_on_both_sides_to_cover_open_and_close() {
    let out = history_from(vec![priced("09:15", (97.0, 99.0, 98.0, 101.0, 10))]).await;
    assert_eq!((out[0].high, out[0].low), (101.0, 97.0));
}

/// Web `test_row_missing_a_price_is_dropped`.
#[tokio::test]
async fn row_missing_a_price_is_dropped() {
    let out = history_from(vec![
        bar(
            "09:15",
            json!({"into": "100", "inth": "101", "intl": "99", "intv": "10"}),
        ),
        priced("09:16", (100.0, 101.0, 99.0, 100.5, 10)),
    ])
    .await;
    let times: Vec<i64> = out.iter().map(|c| c.timestamp).collect();
    assert_eq!(times, [ist("2026-11-30 09:16")]);
}

/// Web `test_infinite_price_drops_the_row_and_infinite_volume_reads_zero`.
#[tokio::test]
async fn infinite_price_drops_the_row_and_infinite_volume_reads_zero() {
    let out = history_from(vec![
        bar(
            "09:15",
            json!({"into": "inf", "inth": "101", "intl": "99", "intc": "100.5", "intv": "10"}),
        ),
        bar(
            "09:16",
            json!({"into": "100", "inth": "101", "intl": "99", "intc": "100.5", "intv": "inf"}),
        ),
        bar(
            "09:17",
            json!({"into": "100", "inth": "101", "intl": "99", "intc": "100.5", "intv": "nan"}),
        ),
    ])
    .await;
    let times: Vec<i64> = out.iter().map(|c| c.timestamp).collect();
    assert_eq!(times, [ist("2026-11-30 09:16"), ist("2026-11-30 09:17")]);
    assert_eq!(volumes(&out), [0, 0]);
}

/// Web `test_clean_frame_is_unchanged`: the repair leaves a valid bar as
/// it came (it holds without the repair too; it guards against one).
#[tokio::test]
async fn clean_frame_is_unchanged() {
    let out = history_from(vec![priced("09:15", (100.0, 101.0, 99.0, 100.5, 10))]).await;
    let c = &out[0];
    assert_eq!(
        (c.open, c.high, c.low, c.close, c.volume, c.oi),
        (100.0, 101.0, 99.0, 100.5, 10, 0)
    );
}

/// Web `test_history_drops_a_bar_tpseries_sent_without_a_price`.
#[tokio::test]
async fn history_drops_a_bar_tpseries_sent_without_a_price() {
    let out = history_from(vec![
        bar(
            "09:15",
            json!({"into": "100", "inth": "101", "intl": "99", "intc": "100.5", "intv": "10"}),
        ),
        bar(
            "09:16",
            json!({"inth": "101", "intl": "99", "intc": "100.5", "intv": "10"}),
        ),
    ])
    .await;
    assert_eq!(out.len(), 1);
    assert_eq!(out[0].open, 100.0);
    assert!(out
        .iter()
        .all(|c| [c.open, c.high, c.low, c.close].iter().all(|p| *p > 0.0)));
}

/// Web `test_history_survives_non_finite_fields_from_tpseries`.
#[tokio::test]
async fn history_survives_non_finite_fields_from_tpseries() {
    let out = history_from(vec![
        bar(
            "09:15",
            json!({"into": "100", "inth": "101", "intl": "99", "intc": "100.5", "intv": "10"}),
        ),
        bar(
            "09:16",
            json!({"into": "inf", "inth": "101", "intl": "99", "intc": "100.5", "intv": "10"}),
        ),
        bar(
            "09:17",
            json!({"into": "100", "inth": "101", "intl": "99", "intc": "100.5", "intv": "inf"}),
        ),
        bar(
            "15:20",
            json!({"into": "431.8", "inth": "431.8", "intl": "431.8", "intc": "431.8",
                   "intv": "-6740114"}),
        ),
    ])
    .await;
    assert_eq!(out.len(), 3);
    assert_eq!(volumes(&out), [10, 0, 0]);
    assert!(out.iter().all(finite));
}

/// Web `test_history_drops_a_bar_with_a_null_price`.
#[tokio::test]
async fn history_drops_a_bar_with_a_null_price() {
    let out = history_from(vec![
        bar(
            "09:15",
            json!({"into": "100", "inth": "101", "intl": "99", "intc": "100.5", "intv": "10"}),
        ),
        bar(
            "09:16",
            json!({"into": null, "inth": "101", "intl": "99", "intc": "100.5", "intv": null}),
        ),
    ])
    .await;
    assert_eq!(out.len(), 1);
    assert_eq!(out[0].open, 100.0);
}
