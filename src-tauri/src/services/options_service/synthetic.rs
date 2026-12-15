//! The synthetic future (web `synthetic_future_service.py`): the ATM
//! strike plus call minus put.
//!
//! Every Greek of the expiry is priced off this number, so the ATM pair is
//! checked before it is returned and replaced only when the strikes around
//! it show it is wrong (openalgo#2765, [`crate::analytics::parity_forward`]).
//! The strikes around it are quoted only when the pair alone is not
//! confirmed by the underlying, so a pair that agrees with it costs no
//! extra broker call.

use super::{
    available_strikes, contract_cutoff, parse_option_symbol, resolve_option, years_left,
    OptionPick, ResolvedOption,
};
use crate::analytics::black76 as bs;
use crate::analytics::parity_forward::{
    checked_forward, CheckedForward, ForwardSource, StrikePair, STRIKES_EACH_SIDE,
};
use crate::brokers::common::master_contract::format_strike;
use crate::brokers::types::QuoteKey;
use crate::services::core::{broker_handle, float, num, BrokerHandle, Reply};
use crate::state::AppState;
use serde_json::json;
use std::collections::HashMap;

/// A synthetic future and what it was worked out from.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SyntheticFuture {
    pub atm_strike: f64,
    /// Unrounded; the reply rounds it to two places.
    pub price: f64,
    /// The price the ATM strike was found from: spot, or on a no-spot
    /// exchange the future the expiry's options are written on.
    pub underlying_ltp: f64,
    pub source: ForwardSource,
}

/// The synthetic future of `underlying`'s `expiry` (`DDMMMYY`), checked.
///
/// A call or put the broker returned no quote for is refused (500), as the
/// web does. An LTP of 0 is no traded price: the check reads it as
/// unpriced, and when neither the pair nor the strikes around it give a
/// forward the underlying vouches for, the refusal is a 404 whose body
/// carries `underlying_ltp`, which the Greeks then price off.
pub async fn synthetic_future_price(
    ctx: &AppState,
    h: &BrokerHandle,
    underlying: &str,
    exchange: &str,
    expiry: &str,
) -> Result<SyntheticFuture, Reply> {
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
    };
    let Some(call) = ltp_of(&ce.symbol) else {
        return Err(Reply::error(
            500,
            format!("Could not fetch LTP for Call option: {}", ce.symbol),
        ));
    };
    let Some(put) = ltp_of(&pe.symbol) else {
        return Err(Reply::error(
            500,
            format!("Could not fetch LTP for Put option: {}", pe.symbol),
        ));
    };
    let atm_pair = StrikePair {
        strike: ce.strike,
        call,
        put,
    };
    let years = years_left(
        parse_option_symbol(&ce.symbol)
            .ok()
            .and_then(|c| contract_cutoff(ctx, &c.expiry, &ce.exchange, "", None)),
        ctx.now(),
    );
    let mut checked = checked_forward(&[atm_pair], ce.strike, ce.underlying_ltp, years);
    if checked.is_none_or(|c| c.source != ForwardSource::AtmPair) {
        // Unpriced, or away from the underlying: a far expiry's carry,
        // another contract month's future or a bad quote. Only now are the
        // strikes around the ATM pair quoted.
        let mut pairs = vec![atm_pair];
        pairs.extend(pairs_around_atm(ctx, h, &ce).await);
        checked = checked_forward(&pairs, ce.strike, ce.underlying_ltp, years);
    }
    match checked {
        Some(CheckedForward { price, source }) => Ok(SyntheticFuture {
            atm_strike: ce.strike,
            price,
            underlying_ltp: ce.underlying_ltp,
            source,
        }),
        None => Err(Reply::new(
            404,
            json!({
                "status": "error",
                "message": format!(
                    "The ATM call or put of {underlying} {expiry} has no traded price and the strikes around it give no forward the underlying price supports, so its synthetic future cannot be worked out. Use the listed future's price for this expiry."
                ),
                "underlying_ltp": num(ce.underlying_ltp),
            }),
        )),
    }
}

/// The call and put of the two listed strikes either side of the ATM call
/// (web `_pairs_around_atm`), in one multiquote. No pairs when the ATM
/// strike is not listed or the quotes cannot be had: the ATM pair then
/// stands as it is, since a failed read is no evidence against it. A leg
/// the master does not list, or the broker did not quote, is unpriced.
async fn pairs_around_atm(
    ctx: &AppState,
    h: &BrokerHandle,
    atm_call: &ResolvedOption,
) -> Vec<StrikePair> {
    let Ok(contract) = parse_option_symbol(&atm_call.symbol) else {
        return Vec::new();
    };
    let snap = ctx.symbols.snapshot();
    let strikes = available_strikes(
        snap.rows(),
        &contract.base,
        &contract.expiry,
        "CE",
        &atm_call.exchange,
    );
    let Some(at) = strikes.iter().position(|k| *k == atm_call.strike) else {
        return Vec::new();
    };
    let around: Vec<f64> = strikes[at.saturating_sub(STRIKES_EACH_SIDE)..at]
        .iter()
        .chain(strikes[at + 1..].iter().take(STRIKES_EACH_SIDE))
        .copied()
        .collect();
    let leg = |k: f64, kind: &str| {
        let sym = format!(
            "{}{}{}{}",
            contract.base,
            contract.expiry,
            format_strike(k),
            kind
        );
        snap.by_symbol(&atm_call.exchange, &sym)
            .map(|r| r.symbol.clone())
    };
    let legs: Vec<(f64, Option<String>, Option<String>)> = around
        .iter()
        .map(|k| (*k, leg(*k, "CE"), leg(*k, "PE")))
        .collect();
    let keys: Vec<QuoteKey> = legs
        .iter()
        .flat_map(|(_, c, p)| [c, p])
        .flatten()
        .map(|s| QuoteKey::new(atm_call.exchange.clone(), s.clone()))
        .collect();
    if keys.is_empty() {
        return Vec::new();
    }
    let rows = match h.broker.get_multiquotes(&h.auth, &keys).await {
        Ok(rows) => rows,
        Err(e) => {
            tracing::warn!(
                "No quotes for the strikes around {}, so the ATM pair of {} stays unconfirmed: {}",
                atm_call.strike,
                atm_call.symbol,
                e.client_message()
            );
            return Vec::new();
        }
    };
    let ltps: HashMap<&str, f64> = rows
        .iter()
        .filter_map(|r| r.data.as_ref().map(|q| (r.symbol.as_str(), q.ltp)))
        .collect();
    let price = |s: &Option<String>| s.as_deref().and_then(|s| ltps.get(s).copied());
    legs.iter()
        .map(|(k, c, p)| StrikePair::new(*k, price(c), price(p)))
        .collect()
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
        Ok(s) => Reply::ok(json!({
            "atm_strike": float(s.atm_strike),
            "expiry": expiry,
            "forward_source": s.source,
            "status": "success",
            "synthetic_future_price": bs::py_round(s.price, 2),
            "underlying": underlying,
            "underlying_ltp": num(s.underlying_ltp),
        })),
        Err(r) => r,
    }
}
