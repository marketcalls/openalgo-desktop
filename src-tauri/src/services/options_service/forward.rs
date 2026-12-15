//! The checked forward of a chain (web `_checked_forward_from_chain`,
//! `_forward_from_chain`, openalgo#2765): the option chain, GEX, the IV
//! smile and the vol surface all price off the forward the expiry's own
//! calls and puts imply, checked by [`crate::analytics::parity_forward`].

use super::time_to_expiry;
use crate::analytics::parity_forward::{self as parity, CheckedForward, ForwardSource, StrikePair};
use crate::services::core::{float, num};
use chrono::{DateTime, Utc};
use serde_json::Value;

/// A forward as the web writes it: a checked forward is `round(f, 4)`, a
/// float; the underlying standing in is the LTP as quoted.
pub fn forward_json(f: CheckedForward) -> Value {
    match f.source {
        ForwardSource::Underlying => num(f.price),
        _ => float(f.price),
    }
}

/// Years left to `expiry` at `now`, for the carry a far expiry may hold;
/// 0 (no carry) with no expiry or once it has passed, as the web's
/// `expiry_dt=None`.
pub fn years_left(expiry: Option<DateTime<Utc>>, now: DateTime<Utc>) -> f64 {
    expiry
        .and_then(|e| time_to_expiry(e, now))
        .map(|(_, years)| years)
        .unwrap_or(0.0)
}

/// A chain row's last traded price of one leg; a leg with none is
/// unpriced (the web's `(row.get("ce") or {}).get("ltp") or 0`).
fn leg_ltp(leg: Option<&Value>) -> Option<f64> {
    leg.and_then(|l| l.get("ltp")).and_then(Value::as_f64)
}

/// The strikes of an option chain's `chain` array with their call and put
/// prices.
pub fn chain_pairs(chain: &[Value]) -> Vec<StrikePair> {
    chain
        .iter()
        .filter_map(|row| {
            let strike = row.get("strike").and_then(Value::as_f64)?;
            Some(StrikePair::new(
                strike,
                leg_ltp(row.get("ce")),
                leg_ltp(row.get("pe")),
            ))
        })
        .collect()
}

/// The forward an option chain answer (`/api/v1/optionchain`'s body) is
/// priced off: its `chain`, `atm_strike`, `underlying_ltp` and
/// `expiry_ts`. `None` when the body has no ATM strike or underlying
/// price, where the web keeps the spot.
pub fn chain_body_forward(body: &Value, now: DateTime<Utc>) -> Option<CheckedForward> {
    let atm = body.get("atm_strike").and_then(Value::as_f64)?;
    let ltp = body.get("underlying_ltp").and_then(Value::as_f64)?;
    let expiry = body
        .get("expiry_ts")
        .and_then(Value::as_i64)
        .and_then(|ts| DateTime::from_timestamp(ts, 0));
    let rows = body
        .get("chain")
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or_default();
    Some(parity::chain_forward(
        &chain_pairs(rows),
        atm,
        ltp,
        years_left(expiry, now),
    ))
}
