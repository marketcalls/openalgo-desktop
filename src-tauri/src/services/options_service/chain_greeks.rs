//! The Greeks on an option chain's legs (web `calculate_chain_greeks`,
//! `_attach_chain_greeks` and `_attach_settled_greeks`).

use super::greeks_answers::{ABOVE_BOUND_NOTE, STALE_PRICE_NOTE};
use crate::analytics::black76::{self as bs, Flag};
use serde_json::{json, Map, Value};

/// How long a chain's legs have left, which decides what Greeks they carry.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ChainTime {
    /// Years to the cut-off: IV and Greeks solved from each leg's price.
    Left(f64),
    /// Past the cut-off, before the session closes: the settled Greeks, and
    /// whether an in-the-money leg is exercised into its underlying.
    Settled { delivers: bool },
    /// Expired, or no expiry to price to: no Greeks.
    None,
}

/// Greeks on one leg priced against the chain's forward `f`.
pub fn add_leg_greeks(
    leg: &mut Map<String, Value>,
    call: bool,
    f: f64,
    k: f64,
    time: ChainTime,
    r: f64,
) {
    match time {
        ChainTime::Left(t) => add_solved_greeks(leg, call, f, k, t, r),
        ChainTime::Settled { delivers } if f > 0.0 => {
            let delta = super::expiry_cutoff::delta_after_cutoff(call, f, k, delivers);
            leg.insert("delta".into(), json!(delta));
            leg.insert("gamma".into(), json!(0));
            leg.insert("theta".into(), json!(0));
            leg.insert("vega".into(), json!(0));
        }
        ChainTime::Settled { .. } | ChainTime::None => {}
    }
}

/// The leg's IV and Greeks (web `calculate_chain_greeks`): a leg with no
/// time value, or whose IV does not converge, gets theoretical Greeks (IV
/// 0); one priced at or above what any volatility gives, or needing more
/// than 500 percent inside the last day, gets IV null with those Greeks
/// and a `greeks_note` saying why (openalgo#2773).
fn add_solved_greeks(leg: &mut Map<String, Value>, call: bool, f: f64, k: f64, t: f64, r: f64) {
    let price = leg.get("ltp").and_then(Value::as_f64).unwrap_or(0.0);
    if price <= 0.0 || k <= 0.0 {
        return;
    }
    let intrinsic = if call {
        (f - k).max(0.0)
    } else {
        (k - f).max(0.0)
    };
    let tv = price - intrinsic;
    let flag = if call { Flag::Call } else { Flag::Put };
    let no_tv = tv <= 0.0 || (intrinsic > 0.0 && tv < 0.01);
    let fallback_delta = match (intrinsic > 0.0, call) {
        (false, _) => 0.0,
        (true, true) => 1.0,
        (true, false) => -1.0,
    };
    let solved = if no_tv {
        Err(None)
    } else if bs::at_or_above_no_arbitrage_bound(price, f, k, r, t, flag) {
        Err(Some(ABOVE_BOUND_NOTE))
    } else {
        match bs::implied_volatility(price, f, k, r, t, flag) {
            Ok(iv) if iv.is_finite() && iv > 0.0 && bs::iv_too_high_for_time_left(iv, t) => {
                Err(Some(STALE_PRICE_NOTE))
            }
            Ok(iv) if iv.is_finite() && iv > 0.0 => Ok(iv),
            _ => Err(None),
        }
    };
    let (iv, delta, gamma, theta, vega) = match solved {
        Ok(iv) => {
            let g = bs::greeks(flag, f, k, t, r, iv);
            (
                json!(bs::py_round(iv * 100.0, 2)),
                json!(bs::py_round(g.delta, 4)),
                json!(bs::py_round(g.gamma, 6)),
                json!(bs::py_round(g.theta, 4)),
                json!(bs::py_round(g.vega, 4)),
            )
        }
        Err(note) => {
            if let Some(note) = note {
                leg.insert("greeks_note".into(), json!(note));
            }
            let iv = if note.is_some() {
                Value::Null
            } else {
                json!(0)
            };
            (iv, json!(fallback_delta), json!(0), json!(0), json!(0))
        }
    };
    leg.insert("implied_volatility".into(), iv);
    leg.insert("delta".into(), delta);
    leg.insert("gamma".into(), gamma);
    leg.insert("theta".into(), theta);
    leg.insert("vega".into(), vega);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn leg(ltp: f64) -> Map<String, Value> {
        json!({"symbol": "X", "ltp": ltp})
            .as_object()
            .cloned()
            .unwrap_or_default()
    }

    /// Web `_attach_settled_greeks`: past the cut-off a stock leg in the
    /// money is delta 1 or -1 against the chain's forward, an index leg 0,
    /// and no implied volatility is attached; after the close, nothing.
    #[test]
    fn settled_legs_carry_delta_and_no_iv() {
        let mut c = leg(12.0);
        add_leg_greeks(
            &mut c,
            true,
            1410.0,
            1400.0,
            ChainTime::Settled { delivers: true },
            0.0,
        );
        assert_eq!(c["delta"], json!(1.0));
        assert_eq!(c["gamma"], json!(0));
        assert!(!c.contains_key("implied_volatility"));
        let mut p = leg(1.0);
        add_leg_greeks(
            &mut p,
            false,
            1410.0,
            1400.0,
            ChainTime::Settled { delivers: false },
            0.0,
        );
        assert_eq!(p["delta"], json!(0.0));
        let mut gone = leg(12.0);
        add_leg_greeks(&mut gone, true, 1410.0, 1400.0, ChainTime::None, 0.0);
        assert!(!gone.contains_key("delta"));
    }

    /// Web `calculate_chain_greeks` (openalgo#2773): a stale price inside
    /// the last day and a price at the bound read IV null with a note; a
    /// leg above 500 percent two days out is reported.
    #[test]
    fn unreported_ivs_carry_a_note() {
        let t = 30.0 / 1440.0 / 365.0;
        let px = bs::price(Flag::Call, 24_000.0, 24_000.0, t, 0.0, 6.0);
        let mut c = leg(px);
        add_leg_greeks(&mut c, true, 24_000.0, 24_000.0, ChainTime::Left(t), 0.0);
        assert_eq!(c["implied_volatility"], Value::Null);
        assert_eq!(c["greeks_note"], json!(STALE_PRICE_NOTE));
        let mut p = leg(24_000.0);
        add_leg_greeks(
            &mut p,
            false,
            23_900.0,
            24_000.0,
            ChainTime::Left(0.01),
            0.0,
        );
        assert_eq!(p["greeks_note"], json!(ABOVE_BOUND_NOTE));
        assert_eq!(p["delta"], json!(-1.0));
        let t2 = 2.0 / 365.0;
        let px = bs::price(Flag::Call, 24_000.0, 26_400.0, t2, 0.0, 6.0);
        let mut far = leg(px);
        add_leg_greeks(&mut far, true, 24_000.0, 26_400.0, ChainTime::Left(t2), 0.0);
        assert_eq!(far["implied_volatility"], json!(600.0));
        assert!(!far.contains_key("greeks_note"));
    }
}
