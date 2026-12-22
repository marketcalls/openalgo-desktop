//! CoinDCX candles (web `api/data.py` `get_history`, `_fetch_native`,
//! `_fetch_option_candles`, `_resample`). All public:
//!
//! * spot: `GET api/market_data/candles`, 1m, 15m, 1h, 1d only, 1000
//!   candles a call, newest first. Every interval finer than 15m is built
//!   from 1m, so intraday spot history has a horizon: a 1m-based range is
//!   clamped to its newest 60 pages (about 41 days), as the web does;
//! * futures: `GET public/market_data/candlesticks?pcode=f`. One call
//!   returns at most 30,000 candles and, past that, the oldest, so a range
//!   is read in windows of 25,000 candles. `s: "no_data"` is an empty
//!   window, not a failure;
//! * options: `GET public/api/v1/options/candlesticks/mark-price`, mark
//!   prices with no volume, 1m, 5m, 60m, 1d. Read in windows of 500 newest
//!   first, at most 40; the first empty window after data is the listing
//!   and ends the read, as do two empty windows in a row.
//!
//! Dates are IST calendar days; the end is capped at now. Bars built from a
//! finer source are binned from the epoch, left-labelled (pandas
//! `origin="epoch"`), so a 4h bar starts at a UTC multiple of four hours.

use super::client::Reply;
use super::data::Instrument;
use super::data::Market;
use super::mapping::to_number;
use crate::brokers::common::history::{merge_bars, sort_dedupe};
use crate::brokers::common::sizes::{whole, Volumes};
use crate::brokers::common::symbols::SymToken;
use crate::brokers::types::{Candle, HistoryRequest};
use crate::error::{AppError, Result};
use chrono::NaiveDate;
use serde_json::Value;
use std::time::Duration;

/// web `BrokerData.TIMEFRAME_MAP`, in its order.
pub const TIMEFRAME_MAP: &[(&str, &str)] = &[
    ("1m", "1m"),
    ("2m", "2m"),
    ("3m", "3m"),
    ("5m", "5m"),
    ("10m", "10m"),
    ("15m", "15m"),
    ("20m", "20m"),
    ("30m", "30m"),
    ("1h", "1h"),
    ("2h", "2h"),
    ("3h", "3h"),
    ("4h", "4h"),
    ("D", "D"),
];

const SPOT_MAX_1M_PAGES: i64 = 60;
const SPOT_PAGE_CANDLES: usize = 1000;
const FUT_WINDOW_CANDLES: i64 = 25_000;
const OPT_WINDOW_CANDLES: i64 = 500;
const OPT_MAX_WINDOWS: i64 = 40;
const SPOT_TIMEOUT: Duration = Duration::from_secs(30);
const FUT_TIMEOUT: Duration = Duration::from_secs(60);

/// The native resolution of `interval` for `kind`, if it has one.
pub fn native(kind: Instrument, interval: &str) -> Option<&'static str> {
    match kind {
        Instrument::Spot => match interval {
            "1m" => Some("1m"),
            "15m" => Some("15m"),
            "1h" => Some("1h"),
            "D" => Some("1d"),
            _ => None,
        },
        Instrument::Perpetual => match interval {
            "1m" => Some("1"),
            "5m" => Some("5"),
            "15m" => Some("15"),
            "30m" => Some("30"),
            "1h" => Some("60"),
            "4h" => Some("240"),
            "D" => Some("1D"),
            _ => None,
        },
        Instrument::Option => match interval {
            "1m" => Some("1m"),
            "5m" => Some("5m"),
            "1h" => Some("60m"),
            "D" => Some("1d"),
            _ => None,
        },
    }
}

/// The source interval and bar length in minutes of an interval built by
/// resampling (web `_RESAMPLE`, `_OPT_RESAMPLE`).
pub fn resampled(kind: Instrument, interval: &str) -> Option<(&'static str, i64)> {
    let option = kind == Instrument::Option;
    Some(match interval {
        "2m" => ("1m", 2),
        "3m" => ("1m", 3),
        "5m" if !option => ("1m", 5),
        "10m" => (if option { "5m" } else { "1m" }, 10),
        "15m" if option => ("5m", 15),
        "20m" => (if option { "5m" } else { "1m" }, 20),
        "30m" => (if option { "5m" } else { "15m" }, 30),
        "2h" => ("1h", 120),
        "3h" => ("1h", 180),
        "4h" => ("1h", 240),
        _ => return None,
    })
}

/// Seconds in one candle of a native resolution.
fn seconds_of(resolution: &str) -> i64 {
    match resolution {
        "1" | "1m" => 60,
        "5" | "5m" => 300,
        "15" | "15m" => 900,
        "30" => 1800,
        "60" | "60m" | "1h" => 3600,
        "240" => 14_400,
        _ => 86_400,
    }
}

/// An IST calendar day as epoch seconds: its first second, or its last
/// (`23:59:59`).
pub fn ist_day(d: NaiveDate, end_of_day: bool) -> i64 {
    let base = d
        .and_hms_opt(0, 0, 0)
        .map(|t| t.and_utc().timestamp())
        .unwrap_or(0)
        - crate::clock::IST_OFFSET_SECS;
    if end_of_day {
        base + 86_399
    } else {
        base
    }
}

/// Candles whose `volume` is the whole part of the exact one beside them.
type Candles = (Vec<Candle>, Volumes);

/// One candle from a CoinDCX row (`time` in ms) and its volume in coins;
/// `None` without the prices or the time. A missing volume is 0.
pub fn parse_candle(c: &Value) -> Option<(Candle, f64)> {
    let n = |k: &str| to_number(c.get(k));
    let volume = n("volume").unwrap_or(0.0);
    let candle = Candle {
        timestamp: (n("time")? / 1000.0).floor() as i64,
        open: n("open")?,
        high: n("high")?,
        low: n("low")?,
        close: n("close")?,
        volume: whole(Some(volume)),
        oi: 0,
    };
    Some((candle, volume))
}

/// `minutes`-minute bars binned from the epoch, left-labelled, each with the
/// exact sum of its candles' volumes: a sum of whole parts loses up to a coin
/// for every candle.
fn resample_epoch((candles, volumes): Candles, minutes: i64) -> Candles {
    let span = minutes * 60;
    let bar_of = |t: i64| t - t.rem_euclid(span);
    let mut sums = Volumes::new();
    for c in &candles {
        let volume = volumes.get(&c.timestamp).copied().unwrap_or_default();
        *sums.entry(bar_of(c.timestamp)).or_default() += volume;
    }
    let mut bars = merge_bars(candles, |t| Some(bar_of(t)));
    for bar in &mut bars {
        bar.volume = whole(sums.get(&bar.timestamp).copied());
    }
    (bars, sums)
}

fn candles_failed(r: &Reply) -> AppError {
    AppError::Broker(format!("Candles failed: {}", r.message()))
}

impl Market {
    pub(crate) async fn history(&self, req: &HistoryRequest) -> Result<Candles> {
        if !TIMEFRAME_MAP.iter().any(|(k, _)| *k == req.interval) {
            let all: Vec<&str> = TIMEFRAME_MAP.iter().map(|(k, _)| *k).collect();
            return Err(AppError::Validation(format!(
                "Unsupported interval '{}'. Supported: {}",
                req.interval,
                all.join(", ")
            )));
        }
        let (row, kind) = self.instrument(&req.key)?;
        let mut start = ist_day(req.start, false);
        let end = ist_day(req.end, true).min(self.rest.now_ms() / 1000);
        if end < start {
            return Ok(Default::default());
        }
        let one_minute_based = req.interval == "1m"
            || resampled(kind, &req.interval).is_some_and(|(src, _)| src == "1m");
        if kind == Instrument::Spot && one_minute_based {
            let horizon = end - 60 * SPOT_PAGE_CANDLES as i64 * SPOT_MAX_1M_PAGES;
            if start < horizon {
                tracing::info!(
                    "CoinDCX spot {} {}: range clamped to the newest {} pages of 1m candles",
                    req.key.symbol,
                    req.interval,
                    SPOT_MAX_1M_PAGES
                );
                start = horizon;
            }
        }
        let (mut candles, volumes) = match native(kind, &req.interval) {
            Some(res) => self.fetch_native(&row, kind, res, start, end).await?,
            None => {
                let (source, minutes) = resampled(kind, &req.interval).ok_or_else(|| {
                    AppError::Validation(format!(
                        "Interval '{}' is not available for {}",
                        req.interval, req.key.symbol
                    ))
                })?;
                let res = native(kind, source).ok_or_else(|| {
                    AppError::Validation(format!(
                        "Interval '{}' is not available for {}",
                        req.interval, req.key.symbol
                    ))
                })?;
                resample_epoch(
                    self.fetch_native(&row, kind, res, start, end).await?,
                    minutes,
                )
            }
        };
        candles.retain(|c| c.timestamp >= start && c.timestamp <= end);
        Ok((candles, volumes))
    }

    /// Today's open and volume and the previous close from the two latest
    /// daily candles of the last four days (web `_day_candles`).
    pub(crate) async fn day_figures(
        &self,
        row: &SymToken,
        kind: Instrument,
    ) -> Result<super::data::DayFigures> {
        let end = self.rest.now_ms() / 1000;
        let res = native(kind, "D").unwrap_or("1d");
        let (days, volumes) = self
            .fetch_native(row, kind, res, end - 4 * 86_400, end)
            .await?;
        let Some(today) = days.last() else {
            return Ok((None, None, None));
        };
        let prev = days.len().checked_sub(2).map(|i| days[i].close);
        let volume = volumes.get(&today.timestamp).copied();
        Ok((Some(today.open), volume, prev))
    }

    /// Candles in the product's own resolution, ascending, de-duplicated.
    async fn fetch_native(
        &self,
        row: &SymToken,
        kind: Instrument,
        resolution: &str,
        start: i64,
        end: i64,
    ) -> Result<Candles> {
        let raw = match kind {
            Instrument::Spot => self.spot_candles(row, resolution, start, end).await?,
            Instrument::Perpetual => self.futures_candles(row, resolution, start, end).await?,
            Instrument::Option => self.option_candles(row, resolution, start, end).await?,
        };
        let mut candles = Vec::with_capacity(raw.len());
        let mut volumes = Volumes::with_capacity(raw.len());
        for (candle, volume) in raw.iter().filter_map(parse_candle) {
            // The first of two rows for one time stays, as in `sort_dedupe`.
            volumes.entry(candle.timestamp).or_insert(volume);
            candles.push(candle);
        }
        Ok((sort_dedupe(candles), volumes))
    }

    async fn spot_candles(
        &self,
        row: &SymToken,
        interval: &str,
        start: i64,
        end: i64,
    ) -> Result<Vec<Value>> {
        let (start_ms, mut end_ms) = (start * 1000, end * 1000);
        let mut rows = Vec::new();
        while end_ms >= start_ms {
            let r = self
                .rest
                .api_get(
                    "/market_data/candles",
                    &[
                        ("pair", super::data::spot_pair(row).into()),
                        ("interval", interval.into()),
                        ("startTime", start_ms.to_string()),
                        ("endTime", end_ms.to_string()),
                        ("limit", SPOT_PAGE_CANDLES.to_string()),
                    ],
                    Some(SPOT_TIMEOUT),
                )
                .await?;
            let page = match r.list() {
                Some(l) if r.ok() => l.clone(),
                _ => return Err(candles_failed(&r)),
            };
            let full = page.len() >= SPOT_PAGE_CANDLES;
            let oldest = page
                .iter()
                .filter_map(|c| to_number(c.get("time")))
                .fold(f64::INFINITY, f64::min);
            rows.extend(page);
            if !full || !oldest.is_finite() {
                break;
            }
            // Candles come newest first: the next page ends before this one.
            end_ms = oldest as i64 - 1;
        }
        Ok(rows)
    }

    async fn futures_candles(
        &self,
        row: &SymToken,
        resolution: &str,
        start: i64,
        end: i64,
    ) -> Result<Vec<Value>> {
        let window = seconds_of(resolution) * FUT_WINDOW_CANDLES;
        let mut cursor = start;
        let mut rows = Vec::new();
        while cursor <= end {
            let stop = (cursor + window).min(end);
            let r = self
                .rest
                .public_get(
                    "/market_data/candlesticks",
                    &[
                        ("pair", row.brsymbol.clone()),
                        ("from", cursor.to_string()),
                        ("to", stop.to_string()),
                        ("resolution", resolution.into()),
                        ("pcode", "f".into()),
                    ],
                    Some(FUT_TIMEOUT),
                )
                .await?;
            let answered = r
                .data
                .as_ref()
                .and_then(|d| d.get("s"))
                .and_then(Value::as_str)
                .is_some_and(|s| s == "ok" || s == "no_data");
            if !r.ok() || !answered {
                return Err(candles_failed(&r));
            }
            if let Some(d) = r
                .data
                .as_ref()
                .and_then(|d| d.get("data"))
                .and_then(Value::as_array)
            {
                rows.extend(d.iter().cloned());
            }
            cursor = stop + 1;
        }
        Ok(rows)
    }

    async fn option_candles(
        &self,
        row: &SymToken,
        resolution: &str,
        start: i64,
        end: i64,
    ) -> Result<Vec<Value>> {
        let window = seconds_of(resolution) * OPT_WINDOW_CANDLES;
        let floor = end - window * OPT_MAX_WINDOWS;
        let cursor = start.max(floor);
        let mut rows: Vec<Value> = Vec::new();
        let mut empty_in_a_row = 0;
        let mut stop = end;
        while stop >= cursor {
            let begin = (stop - window).max(cursor);
            let r = self
                .rest
                .public_get(
                    "/api/v1/options/candlesticks/mark-price",
                    &[
                        ("symbol", row.brsymbol.clone()),
                        ("resolution", resolution.into()),
                        ("from", (begin * 1000).to_string()),
                        ("to", (stop * 1000).to_string()),
                    ],
                    Some(SPOT_TIMEOUT),
                )
                .await?;
            let body = r
                .data
                .as_ref()
                .and_then(|d| d.get("data"))
                .filter(|b| b.is_object());
            let success = r
                .data
                .as_ref()
                .and_then(|d| d.get("status"))
                .and_then(Value::as_str)
                == Some("success");
            let Some(body) = body.filter(|_| r.ok() && success) else {
                return Err(AppError::Broker(format!(
                    "Option candles failed for {}: {}",
                    row.brsymbol,
                    super::data::option_error_text(&r)
                )));
            };
            let found: Vec<Value> = body
                .get("candles")
                .and_then(Value::as_array)
                .map(|a| a.iter().filter(|c| c.is_object()).cloned().collect())
                .unwrap_or_default();
            if found.is_empty() {
                empty_in_a_row += 1;
                if !rows.is_empty() || empty_in_a_row >= 2 {
                    break;
                }
            } else {
                empty_in_a_row = 0;
            }
            rows.extend(found);
            stop = begin - 1;
        }
        Ok(rows)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn c(t: i64, o: f64) -> Candle {
        Candle {
            timestamp: t,
            open: o,
            high: o + 1.0,
            low: o - 1.0,
            close: o + 0.5,
            volume: 0,
            oi: 0,
        }
    }

    #[test]
    fn bars_are_binned_from_the_epoch() {
        // 05:30, 05:35 ... UTC on the epoch day; 15m bars start at :30 and :45.
        let base = 5 * 3600 + 30 * 60;
        let five: Vec<Candle> = (0..4).map(|i| c(base + i * 300, 10.0 + i as f64)).collect();
        // Three candles of 0.5 BTC are a bar of 1.5, never of 0.
        let half = five.iter().map(|c| (c.timestamp, 0.5)).collect();
        let (bars, volumes) = resample_epoch((five, half), 15);
        assert_eq!(bars.len(), 2);
        assert_eq!(bars[0].timestamp, base);
        assert_eq!(bars[0].open, 10.0);
        assert_eq!(bars[0].close, 12.5);
        assert_eq!((bars[0].volume, volumes[&base]), (1, 1.5));
        assert_eq!(bars[1].timestamp, base + 900);
        assert_eq!((bars[1].volume, volumes[&(base + 900)]), (0, 0.5));
    }

    #[test]
    fn every_interval_has_a_source() {
        for kind in [Instrument::Spot, Instrument::Perpetual, Instrument::Option] {
            for (i, _) in TIMEFRAME_MAP {
                let ok = native(kind, i).is_some()
                    || resampled(kind, i).is_some_and(|(s, _)| native(kind, s).is_some());
                assert!(ok, "{:?} {}", kind, i);
            }
        }
        assert_eq!(native(Instrument::Option, "1h"), Some("60m"));
        assert_eq!(resampled(Instrument::Option, "15m"), Some(("5m", 15)));
        assert_eq!(resampled(Instrument::Spot, "30m"), Some(("15m", 30)));
    }

    #[test]
    fn ist_days_and_candle_rows() {
        let d = NaiveDate::from_ymd_opt(2026, 12, 18).unwrap();
        assert_eq!(
            ist_day(d, false) % 86_400,
            86_400 - crate::clock::IST_OFFSET_SECS
        );
        assert_eq!(ist_day(d, true) - ist_day(d, false), 86_399);
        let row = serde_json::json!({"time": 1_791_000_060_500_i64, "open": "1", "high": 2, "low": 0.5, "close": 1.5});
        let (k, volume) = parse_candle(&row).unwrap();
        assert_eq!(k.timestamp, 1_791_000_060);
        assert_eq!((k.volume, volume), (0, 0.0));
        let row = serde_json::json!({"time": 60_000, "open": 1, "high": 1, "low": 1, "close": 1, "volume": "0.62"});
        assert_eq!(parse_candle(&row).unwrap().1, 0.62);
        assert!(parse_candle(&serde_json::json!({"time": 1, "open": 1})).is_none());
    }
}
