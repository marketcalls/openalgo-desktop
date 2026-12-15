//! The synthetic future (web `synthetic_future_service.py`): the ATM
//! strike plus call minus put.

use super::{resolve_option, OptionPick};
use crate::analytics::black76 as bs;
use crate::brokers::types::QuoteKey;
use crate::services::core::{broker_handle, float, num, BrokerHandle, Reply};
use crate::state::AppState;
use serde_json::json;

/// Synthetic future: ATM strike + call - put.
pub async fn synthetic_future_price(
    ctx: &AppState,
    h: &BrokerHandle,
    underlying: &str,
    exchange: &str,
    expiry: &str,
) -> Result<(f64, f64, f64), Reply> {
    let ce = OptionPick::atm(underlying, exchange, Some(expiry), "CE");
    let ce = resolve_option(ctx, h, &ce).await?;
    let pe = OptionPick {
        known_ltp: Some(ce.underlying_ltp),
        ..OptionPick::atm(underlying, exchange, Some(expiry), "PE")
    };
    let pe = resolve_option(ctx, h, &pe).await?;
    let keys = [
        QuoteKey::new(ce.exchange.clone(), ce.symbol.clone()),
        QuoteKey::new(pe.exchange.clone(), pe.symbol.clone()),
    ];
    let rows = h
        .broker
        .get_multiquotes(&h.auth, &keys)
        .await
        .map_err(|e| Reply::broker_failure(&e, 500))?;
    let ltp_of = |sym: &str| {
        rows.iter()
            .find(|r| r.symbol == sym)
            .and_then(|r| r.data.as_ref())
            .map(|q| q.ltp)
            .filter(|l| *l != 0.0)
    };
    let Some(c) = ltp_of(&ce.symbol) else {
        return Err(Reply::error(
            500,
            format!("Could not fetch LTP for Call option: {}", ce.symbol),
        ));
    };
    let Some(p) = ltp_of(&pe.symbol) else {
        return Err(Reply::error(
            500,
            format!("Could not fetch LTP for Put option: {}", pe.symbol),
        ));
    };
    Ok((ce.strike, ce.strike + c - p, ce.underlying_ltp))
}

/// `syntheticfuture`.
pub async fn synthetic_future(
    ctx: &AppState,
    underlying: &str,
    exchange: &str,
    expiry: &str,
) -> Reply {
    let h = match broker_handle(ctx) {
        Ok(h) => h,
        Err(r) => return r,
    };
    match synthetic_future_price(ctx, &h, underlying, exchange, expiry).await {
        Ok((atm, price, ltp)) => Reply::ok(json!({
            "atm_strike": float(atm),
            "expiry": expiry,
            "status": "success",
            "synthetic_future_price": bs::py_round(price, 2),
            "underlying": underlying,
            "underlying_ltp": num(ltp),
        })),
        Err(r) => r,
    }
}
