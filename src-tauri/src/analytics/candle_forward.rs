//! The forward each IV chart candle is priced off (web
//! `iv_chart_service._forwards_by_candle`, openalgo#2770).
//!
//! A chart reads one strike's call and put candle by candle. Where both
//! legs traded in a candle and the underlying vouches for their pair's
//! parity forward, that forward prices the candle. Any other candle takes
//! the underlying's close at a forward-to-underlying ratio carried from
//! other candles, so a stock's dividend or a future's premium does not
//! show up as a swing in IV whenever one leg goes quiet.

use super::parity_forward::{checked_forward, median, ForwardSource, StrikePair};
use super::series::{ist_date, years_to_expiry_at, Bar};
use chrono::NaiveDate;
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet};

/// A carried ratio is the median of this many pairs, so one pair that the
/// underlying vouches for but that is still off cannot set it.
const PAIRS_IN_A_CARRIED_RATIO: usize = 5;
/// A session carries its own ratio once this many of its candles gave one:
/// with fewer, one pair that is off would set the ratio of every other
/// candle in it.
const PAIRS_FOR_A_SESSION_RATIO: usize = 3;

/// Where a candle's forward came from, as the web spells it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum CandleForwardSource {
    /// The candle's own call and put, which the underlying vouches for.
    AtmPair,
    /// The underlying's close at a ratio taken from other candles' pairs.
    CarriedRatio,
    /// No pair in the chart to take a ratio from: the underlying's close.
    Underlying,
}

/// One candle's forward and where it came from.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CandleForward {
    pub price: f64,
    pub source: CandleForwardSource,
}

/// Whether an option's candle holds a trade. A broker that sends a candle
/// for an interval without one repeats the last price with no volume.
fn traded(bar: &Bar) -> bool {
    bar.close > 0.0 && bar.volume > 0.0
}

/// Forward-to-underlying ratio of every candle that gives its own forward:
/// both legs traded, and the underlying's close vouches for their pair's
/// forward by the option chain's allowance.
fn pair_ratios(
    (ce, pe): (&[Bar], &[Bar]),
    closes: &BTreeMap<i64, f64>,
    strike: f64,
    expiry: i64,
) -> BTreeMap<i64, f64> {
    let by_time =
        |bars: &[Bar]| -> BTreeMap<i64, Bar> { bars.iter().map(|b| (b.time, *b)).collect() };
    let (ce, pe) = (by_time(ce), by_time(pe));
    let mut ratios = BTreeMap::new();
    for (t, call) in &ce {
        let (Some(put), Some(&close)) = (pe.get(t), closes.get(t)) else {
            continue;
        };
        if !(traded(call) && traded(put)) {
            continue;
        }
        let pair = StrikePair::new(strike, Some(call.close), Some(put.close));
        let years = years_to_expiry_at(*t, expiry);
        if let Some(f) = checked_forward(&[pair], strike, close, years) {
            if f.source == ForwardSource::AtmPair {
                ratios.insert(*t, f.price / close);
            }
        }
    }
    ratios
}

/// Median of the [`PAIRS_IN_A_CARRIED_RATIO`] ratios nearest a position in
/// a session's time-ordered ratios: the last ones before it, topped up with
/// the first ones after it when fewer came before.
fn median_near(ratios: &[f64], position: usize) -> f64 {
    let start = position.saturating_sub(PAIRS_IN_A_CARRIED_RATIO);
    let end = (start + PAIRS_IN_A_CARRIED_RATIO).min(ratios.len());
    median(&ratios[start..end])
}

/// Each session's pair candles and their ratios, in time order.
struct Sessions {
    times: BTreeMap<NaiveDate, Vec<i64>>,
    ratios: BTreeMap<NaiveDate, Vec<f64>>,
}

impl Sessions {
    fn new(closes: &BTreeMap<i64, f64>, pair_ratios: &BTreeMap<i64, f64>) -> Self {
        let mut times: BTreeMap<NaiveDate, Vec<i64>> = closes
            .keys()
            .filter_map(|t| ist_date(*t))
            .map(|d| (d, Vec::new()))
            .collect();
        for t in pair_ratios.keys() {
            if let Some(day) = ist_date(*t).and_then(|d| times.get_mut(&d)) {
                day.push(*t);
            }
        }
        let ratios = times
            .iter()
            .map(|(d, ts)| (*d, ts.iter().map(|t| pair_ratios[t]).collect()))
            .collect();
        Self { times, ratios }
    }

    fn own_ratio_days(&self) -> BTreeSet<NaiveDate> {
        self.times
            .iter()
            .filter(|(_, ts)| ts.len() >= PAIRS_FOR_A_SESSION_RATIO)
            .map(|(d, _)| *d)
            .collect()
    }

    /// The ratio a session without enough pairs of its own borrows: the
    /// last ones of the nearest earlier session that has enough, else the
    /// first ones of the nearest later one.
    fn borrowed_ratio(&self, day: NaiveDate, own: &BTreeSet<NaiveDate>) -> Option<f64> {
        if let Some(earlier) = own.range(..day).next_back() {
            let last = &self.ratios[earlier];
            return Some(median_near(last, last.len()));
        }
        own.range(day..)
            .find(|d| **d > day)
            .map(|later| median_near(&self.ratios[later], 0))
    }
}

/// The Black-76 forward of every underlying candle, and where it came from.
///
/// A candle that gives its own forward is priced off it
/// ([`CandleForwardSource::AtmPair`]). Any other candle takes the
/// underlying's close at the median ratio of the nearest candles of its own
/// session that gave one, the ones before it first
/// ([`CandleForwardSource::CarriedRatio`]). A session in which fewer than
/// three candles gave one takes the ratio of the last ones of the nearest
/// earlier session that has that many, or of the first ones of the nearest
/// later one. With no such session the forward is the underlying's close
/// ([`CandleForwardSource::Underlying`]). Sessions are IST dates.
pub fn forwards_by_candle(
    legs: (&[Bar], &[Bar]),
    closes: &BTreeMap<i64, f64>,
    strike: f64,
    expiry: i64,
) -> BTreeMap<i64, CandleForward> {
    let ratios = pair_ratios(legs, closes, strike, expiry);
    let sessions = Sessions::new(closes, &ratios);
    let own = sessions.own_ratio_days();
    let borrowed: BTreeMap<NaiveDate, Option<f64>> = sessions
        .times
        .keys()
        .filter(|d| !own.contains(*d))
        .map(|d| (*d, sessions.borrowed_ratio(*d, &own)))
        .collect();
    closes
        .iter()
        .map(|(t, close)| {
            let day = ist_date(*t);
            let (ratio, source) = if let Some(r) = ratios.get(t) {
                (*r, CandleForwardSource::AtmPair)
            } else if let Some(d) = day.filter(|d| own.contains(d)) {
                let position = sessions.times[&d].partition_point(|p| p < t);
                let r = median_near(&sessions.ratios[&d], position);
                (r, CandleForwardSource::CarriedRatio)
            } else if let Some(r) = day.and_then(|d| borrowed.get(&d).copied().flatten()) {
                (r, CandleForwardSource::CarriedRatio)
            } else {
                (1.0, CandleForwardSource::Underlying)
            };
            let forward = CandleForward {
                price: close * ratio,
                source,
            };
            (*t, forward)
        })
        .collect()
}

#[cfg(test)]
mod tests;
