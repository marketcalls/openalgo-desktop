//! The Greeks answers of a leg with no volatility to report (web
//! `_past_cutoff_response`, `_iv_not_reported_response` and
//! `_expired_option_greeks_response`; openalgo#2766, #2773, #2774).

use super::expiry_cutoff::{delta_after_cutoff, exercise_delivers_underlying};
use super::greeks::{expiry_display, rate_json, GreeksInput};
use crate::analytics::black76::{self as bs, Flag};
use chrono::{DateTime, Utc};
use chrono_tz::Asia::Kolkata;
use serde_json::{json, Value};

/// Web `STALE_PRICE_NOTE`.
pub const STALE_PRICE_NOTE: &str = "Implied volatility not reported: with under a day to expiry this price needs more than 500 percent volatility, a move the time left cannot carry, so it is most likely a last trade from earlier. The Greeks are those of a leg worth its intrinsic value.";

/// Web `ABOVE_BOUND_NOTE`.
pub const ABOVE_BOUND_NOTE: &str = "Implied volatility not reported: no volatility gives this price, which is at or above the forward (call) or the strike (put). The Greeks are those of a leg worth its intrinsic value.";

const DELIVERY_DELTA_NOTE: &str = "Delta is 1 (call) or -1 (put) when the leg is in the money, because it is exercised into its underlying, and 0 when it is out of the money.";
const CASH_DELTA_NOTE: &str =
    "Delta is 0 because this contract settles in cash and no longer moves with its underlying.";

fn intrinsic_of(g: &GreeksInput<'_>) -> f64 {
    let c = g.contract;
    if c.option_type == "CE" {
        (g.forward - c.strike).max(0.0)
    } else {
        (c.strike - g.forward).max(0.0)
    }
}

/// The web's `round(interest_rate or 0, 2)`: no rate, or a zero one, is the
/// integer 0.
fn settled_rate_json(rate: Option<f64>) -> Value {
    rate_json(rate.filter(|r| *r != 0.0))
}

/// A leg in a batch once its expiry session has closed: a success, so one
/// expired leg does not fail the basket, with no time value, no implied
/// volatility and every Greek 0 (web `_expired_option_greeks_response`).
pub fn expired_entry(g: &GreeksInput<'_>) -> Value {
    let c = g.contract;
    json!({
        "status": "success", "symbol": g.symbol, "exchange": g.exchange, "underlying": c.base,
        "strike": bs::py_round(c.strike, 2), "option_type": c.option_type,
        "expiry_date": expiry_display(c), "days_to_expiry": 0,
        "spot_price": bs::py_round(g.forward, 2), "option_price": bs::py_round(g.option_price, 2),
        "intrinsic_value": bs::py_round(intrinsic_of(g), 2),
        "time_value": 0,
        "interest_rate": settled_rate_json(g.rate),
        "implied_volatility": null,
        "greeks": {"delta": 0, "gamma": 0, "theta": 0, "vega": 0, "rho": 0},
        "note": "Option has expired - Greeks are no longer applicable",
    })
}

/// A leg from its cut-off to the close of that session (web
/// `_past_cutoff_response`): its settlement price is fixed, so it is worth
/// its intrinsic value and no volatility is left to solve for. Delta is
/// what it has become, judged against the price this answer used.
pub fn past_cutoff(g: &GreeksInput<'_>, cutoff: DateTime<Utc>) -> Value {
    let c = g.contract;
    let delivers = exercise_delivers_underlying(&c.base, g.exchange);
    let delta = delta_after_cutoff(c.option_type == "CE", g.forward, c.strike, delivers);
    let delta_note = if delivers {
        DELIVERY_DELTA_NOTE
    } else {
        CASH_DELTA_NOTE
    };
    let at = cutoff
        .with_timezone(&Kolkata)
        .format("%H:%M IST on %d-%b-%Y");
    let mut v = expired_entry(g);
    if let Some(m) = v.as_object_mut() {
        m.insert(
            "greeks".into(),
            json!({"delta": delta, "gamma": 0, "theta": 0, "vega": 0, "rho": 0}),
        );
        m.insert(
            "note".into(),
            json!(format!(
                "Settlement price fixed at {}: no time value is left, so implied volatility is not available. {} In or out of the money is judged against spot_price, the underlying price this answer used, not the exchange's settlement price: for a strike close to it, check the settlement price.",
                at, delta_note
            )),
        );
    }
    v
}

/// A leg whose price gives no volatility worth reporting (web
/// `_iv_not_reported_response`): IV null, the Greeks of a leg worth its
/// intrinsic value, and why.
pub fn iv_not_reported(g: &GreeksInput<'_>, days: f64, intrinsic: f64, note: &str) -> Value {
    let c = g.contract;
    let flag = if c.option_type == "CE" {
        Flag::Call
    } else {
        Flag::Put
    };
    json!({
        "status": "success", "symbol": g.symbol, "exchange": g.exchange, "underlying": c.base,
        "strike": bs::py_round(c.strike, 2), "option_type": c.option_type,
        "expiry_date": expiry_display(c), "days_to_expiry": bs::py_round(days, 4),
        "spot_price": bs::py_round(g.forward, 2), "option_price": bs::py_round(g.option_price, 2),
        "intrinsic_value": bs::py_round(intrinsic, 2),
        "time_value": bs::py_round((g.option_price - intrinsic).max(0.0), 2),
        "interest_rate": rate_json(g.rate),
        "implied_volatility": null,
        "greeks": {
            "delta": bs::theoretical_delta(flag, g.forward, c.strike),
            "gamma": 0, "theta": 0, "vega": 0, "rho": 0,
        },
        "note": note,
    })
}
