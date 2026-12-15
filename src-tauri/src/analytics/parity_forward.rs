//! The forward an expiry's own calls and puts imply, checked before
//! anything is priced off it (web `services/parity_forward.py`,
//! openalgo#2765).
//!
//! Put-call parity at rate 0 gives one forward per strike: strike + call -
//! put. Every Greek of an expiry is priced off the ATM strike's forward, so
//! one stale or wrong price in that pair moves all of them. The ATM pair is
//! replaced only on evidence that it is wrong, never because there is too
//! little to judge it by. The browser applies the same rule
//! (`src/lib/optionGreeks.ts`, `forwardFromParity`), and
//! `tests/fixtures/parity_forward/vectors.json` holds the cases both must
//! answer alike.
//!
//! Pure: no logging, clock or I/O. A caller that wants the web's log line
//! logs from the [`ForwardSource`] it gets back.

use super::py_round;
use serde::Serialize;

/// Past two strikes from the money one leg of a pair is deep in the money,
/// and its last traded price is often hours old.
pub const STRIKES_EACH_SIDE: usize = 2;
/// Honest forwards of one expiry differ only by how old each last price is,
/// and the underlying sits a dividend away at most: NSE adjusts the strikes
/// for a dividend of 2% or more. Inside 2% a wrong pair cannot be told from
/// an honest one.
const AGREEMENT: f64 = 0.02;
/// On top of that the forward carries interest for the time left. 10% a
/// year is an upper bound on rupee carry, not an estimate of it, so a far
/// expiry's honest premium over the underlying is not read as an error.
/// Interest only lifts a forward, so no carry is allowed below the
/// underlying.
const CARRY_PER_YEAR: f64 = 0.10;

/// Where a forward came from, as the web's responses spell it
/// (`forward_source`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ForwardSource {
    /// The ATM call and put, which agree with the underlying or with most
    /// of the strikes around them.
    AtmPair,
    /// The ATM call and put, away from the underlying with too few priced
    /// strikes around them to confirm or outvote them.
    AtmPairUnconfirmed,
    /// Most of the strikes around the ATM pair agree with one another and
    /// not with it, or it has no price, and their median is used.
    StrikesAroundAtm,
    /// No forward from the chain: the underlying's price stands in.
    Underlying,
}

impl ForwardSource {
    /// The web's spelling.
    pub fn as_str(self) -> &'static str {
        match self {
            ForwardSource::AtmPair => "atm_pair",
            ForwardSource::AtmPairUnconfirmed => "atm_pair_unconfirmed",
            ForwardSource::StrikesAroundAtm => "strikes_around_atm",
            ForwardSource::Underlying => "underlying",
        }
    }
}

/// One strike's call and put prices. A leg priced at zero, below it or not
/// at all (NaN) is unpriced, as the web reads `ltp or 0`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct StrikePair {
    pub strike: f64,
    pub call: f64,
    pub put: f64,
}

impl StrikePair {
    /// A pair from two optional prices; a missing price is unpriced.
    pub fn new(strike: f64, call: Option<f64>, put: Option<f64>) -> Self {
        Self {
            strike,
            call: call.unwrap_or(0.0),
            put: put.unwrap_or(0.0),
        }
    }

    /// The forward this strike's call and put imply, or `None` when either
    /// is unpriced (web `parity_forward`).
    pub fn forward(&self) -> Option<f64> {
        (self.call > 0.0 && self.put > 0.0).then_some(self.strike + self.call - self.put)
    }
}

/// A forward and where it came from.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CheckedForward {
    pub price: f64,
    pub source: ForwardSource,
}

fn agrees(forward: f64, reference: f64) -> bool {
    (forward - reference).abs() <= AGREEMENT * reference
}

/// Within [`AGREEMENT`] below the underlying, or that plus the carry of the
/// time left above it.
fn underlying_vouches(forward: f64, underlying_ltp: f64, years_to_expiry: f64) -> bool {
    let carry = CARRY_PER_YEAR * years_to_expiry.max(0.0);
    let premium = forward - underlying_ltp;
    -AGREEMENT * underlying_ltp <= premium && premium <= (AGREEMENT + carry) * underlying_ltp
}

/// Parity forwards of the priced pairs among the two strikes either side
/// of the ATM strike, by position in the strike order (a chain edge gives
/// fewer, never ones further out).
fn forwards_around(pairs: &[StrikePair], atm_strike: f64) -> Vec<f64> {
    let mut by_strike = pairs.to_vec();
    by_strike.sort_by(|a, b| a.strike.total_cmp(&b.strike));
    let below: Vec<&StrikePair> = by_strike.iter().filter(|p| p.strike < atm_strike).collect();
    let below = &below[below.len().saturating_sub(STRIKES_EACH_SIDE)..];
    let above = by_strike
        .iter()
        .filter(|p| p.strike > atm_strike)
        .take(STRIKES_EACH_SIDE);
    below
        .iter()
        .copied()
        .chain(above)
        .filter_map(StrikePair::forward)
        .collect()
}

/// The most forwards that sit within [`AGREEMENT`] of the lowest of them;
/// on a tie the group starting lowest, as Python's `max` keeps the first.
fn largest_agreeing_group(forwards: &[f64]) -> Vec<f64> {
    let mut ordered = forwards.to_vec();
    ordered.sort_by(f64::total_cmp);
    let mut largest: Vec<f64> = Vec::new();
    for (start, lowest) in ordered.iter().enumerate() {
        let group: Vec<f64> = ordered[start..]
            .iter()
            .copied()
            .filter(|f| agrees(*f, *lowest))
            .collect();
        if group.len() > largest.len() {
            largest = group;
        }
    }
    largest
}

/// Python's `statistics.median`: the middle value, or the mean of the two
/// middle values. `values` is not empty.
pub(crate) fn median(values: &[f64]) -> f64 {
    let mut ordered = values.to_vec();
    ordered.sort_by(f64::total_cmp);
    let middle = ordered.len() / 2;
    if ordered.len() % 2 == 1 {
        ordered[middle]
    } else {
        (ordered[middle - 1] + ordered[middle]) / 2.0
    }
}

/// The forward to price an expiry off, and where it came from (web
/// `checked_forward`).
///
/// The ATM pair's parity forward is used as it is when it sits no more
/// than 2% below the underlying LTP, or 2% plus the carry of the time left
/// above it. One further away is put to the priced pairs of the two
/// strikes either side:
///
/// - most of the priced pairs, the ATM pair counted, agree with one
///   another and not with it: their median is the forward
///   ([`ForwardSource::StrikesAroundAtm`]);
/// - most of them agree with the ATM pair: it is the forward
///   ([`ForwardSource::AtmPair`]);
/// - anything else, a lone pair or a tie included: the ATM pair is still
///   the forward, since nothing says it is wrong
///   ([`ForwardSource::AtmPairUnconfirmed`]).
///
/// An ATM pair with no price has no forward to check. Two or more of the
/// pairs around it that agree with one another, and are most of those
/// priced, give their median instead, but only when the underlying vouches
/// for it in the same way: an untraded ATM leg marks a thin chain, where
/// the strikes around it may all hold an old price.
///
/// `None` when the ATM strike is not among the pairs, or its call or put
/// has no price and the pairs around it give no forward the underlying
/// vouches for. `years_to_expiry` of 0 (or less) allows no carry.
pub fn checked_forward(
    pairs: &[StrikePair],
    atm_strike: f64,
    underlying_ltp: f64,
    years_to_expiry: f64,
) -> Option<CheckedForward> {
    let atm_pair = pairs.iter().find(|p| p.strike == atm_strike)?;
    let around = forwards_around(pairs, atm_strike);
    let Some(atm_forward) = atm_pair.forward() else {
        let agreeing = largest_agreeing_group(&around);
        if agreeing.len() < 2 || 2 * agreeing.len() <= around.len() {
            return None;
        }
        let agreed = median(&agreeing);
        return underlying_vouches(agreed, underlying_ltp, years_to_expiry).then_some(
            CheckedForward {
                price: agreed,
                source: ForwardSource::StrikesAroundAtm,
            },
        );
    };
    if underlying_vouches(atm_forward, underlying_ltp, years_to_expiry) {
        return Some(CheckedForward {
            price: atm_forward,
            source: ForwardSource::AtmPair,
        });
    }
    let priced = around.len() + 1;
    let with_atm = around.iter().filter(|f| agrees(**f, atm_forward)).count();
    let dissenting: Vec<f64> = around
        .iter()
        .copied()
        .filter(|f| !agrees(*f, atm_forward))
        .collect();
    let against = largest_agreeing_group(&dissenting);
    if 2 * against.len() > priced {
        return Some(CheckedForward {
            price: median(&against),
            source: ForwardSource::StrikesAroundAtm,
        });
    }
    let source = if with_atm > 0 && 2 * (with_atm + 1) > priced {
        ForwardSource::AtmPair
    } else {
        ForwardSource::AtmPairUnconfirmed
    };
    Some(CheckedForward {
        price: atm_forward,
        source,
    })
}

/// The forward a chain is priced off (web `_checked_forward_from_chain`):
/// the checked forward rounded to four places, else the underlying's LTP
/// as it is ([`ForwardSource::Underlying`]). The option chain, GEX, the IV
/// smile and the vol surface all read their forward through this.
pub fn chain_forward(
    pairs: &[StrikePair],
    atm_strike: f64,
    underlying_ltp: f64,
    years_to_expiry: f64,
) -> CheckedForward {
    match checked_forward(pairs, atm_strike, underlying_ltp, years_to_expiry) {
        Some(c) => CheckedForward {
            price: py_round(c.price, 4),
            source: c.source,
        },
        None => CheckedForward {
            price: underlying_ltp,
            source: ForwardSource::Underlying,
        },
    }
}

#[cfg(test)]
mod tests;
