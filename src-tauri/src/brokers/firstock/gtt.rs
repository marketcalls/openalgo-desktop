//! OCO orders behind OpenAlgo's GTT endpoints (web `api/gtt_api.py`,
//! `mapping/gtt_data.py`, openalgo#3009): `/placeOcoOrder` answers with an
//! `OCOid`, `/modifyOcoOrder` takes it with both legs again, `/cancelOcoOrder`
//! takes it alone. Leg 1 is the stop-loss and carries its limit as `price`,
//! leg 2 the target and carries it as `targetPrice`; both are limit orders.
//!
//! Firstock has no single trigger, and no endpoint that lists OCO orders: an
//! empty list would tell the trader that nothing is active, so the book says
//! that there is none ([`NO_BOOK`]).
//!
//! A request that was sent and not clearly answered may have reached Firstock.
//! It is [`AppError::Uncertain`] and never sent again.

use super::{error_message, is_success, session, FirstockBroker};
use crate::brokers::common::mapping::{Action, PriceType};
use crate::brokers::common::mpp::{instrument_type_from_symbol, protected_price};
use crate::brokers::common::outcome::{self, answer};
use crate::brokers::common::symbols::SymToken;
use crate::brokers::families::noren::mapping::{escape_tsym, num, product_code, text};
use crate::brokers::types::{AuthToken, GttRequest, GttResponse, GttTriggerType};
use crate::error::{AppError, Result, UncertainOrder};
use serde_json::{json, Value};

const SINGLE_NOT_SUPPORTED: &str =
    "Firstock supports only OCO triggers, a stop-loss and a target together. \
Choose OCO and set both, or place a stop-loss order.";

pub(super) const NO_BOOK: &str =
    "Firstock does not share its list of OCO orders. See them in the Firstock app. \
To change or cancel one from OpenAlgo, use the trigger ID returned when it was placed.";

/// Known not to be done: refused before anything was sent, or Firstock's own
/// "no".
fn refused(message: impl Into<String>) -> AppError {
    AppError::Refused(message.into())
}

/// Sent, with no clear answer. `done` says what may have happened.
fn unclear(done: &str, unanswered: bool) -> AppError {
    AppError::Uncertain(Box::new(UncertainOrder {
        message: format!(
            "Firstock did not give a clear answer, so the OCO order may or may not have been {done}. \
Check it in the Firstock app before trying again."
        ),
        client_tag: None,
        internal: false,
        unanswered,
        session: false,
        stated_error: false,
    }))
}

/// The limit prices of the stop-loss and of the target. For MARKET each is
/// moved past its own leg's trigger by the market price protection.
fn limit_prices(r: &GttRequest, row: &SymToken) -> Result<(f64, f64)> {
    if r.pricetype != PriceType::Market {
        return Ok((r.stoploss, r.target));
    }
    let symbol = &r.key.symbol;
    if row.tick_size <= 0.0 {
        // An off-tick limit is only rejected once the trigger fires, which
        // would leave the position without its stop.
        return Err(refused(format!(
            "The tick size of {symbol} is not known, so a market OCO cannot be priced. \
Download the master contract again, or use LIMIT prices."
        )));
    }
    let itype = instrument_type_from_symbol(symbol);
    let protected = |trigger| protected_price(trigger, r.action, itype, Some(row.tick_size));
    Ok((protected(r.triggerprice_sl)?, protected(r.triggerprice_tg)?))
}

/// The body a place and a modify share (web `build_oco_order`).
fn oco_body(b: &FirstockBroker, r: &GttRequest) -> Result<Value> {
    if r.trigger_type != GttTriggerType::Oco {
        return Err(refused(SINGLE_NOT_SUPPORTED));
    }
    let (symbol, exchange) = (r.key.symbol.as_str(), r.key.exchange.as_str());
    let row = b.resolver().by_symbol(exchange, symbol).ok_or_else(|| {
        refused(format!(
            "{symbol} was not found on {exchange}. Check the symbol, or download the \
master contract again."
        ))
    })?;
    let (stoploss, target) = limit_prices(r, &row)?;
    let leg = |trigger: f64, limit_key: &str, limit: f64| {
        json!({
            "transactionType": if r.action == Action::Buy { "B" } else { "S" },
            "priceType": "LMT",
            "product": product_code(r.product),
            "retention": "DAY",
            "quantity": r.quantity.to_string(),
            "triggerPrice": num(trigger),
            limit_key: num(limit),
        })
    };
    Ok(json!({
        "exchange": exchange,
        "tradingSymbol": escape_tsym(&row.brsymbol),
        "validity": "GTT",
        "OrderParamsLeg1": leg(r.triggerprice_sl, "price", stoploss),
        "OrderParamsLeg2": leg(r.triggerprice_tg, "targetPrice", target),
    }))
}

/// Send one OCO request, once; `done` is what it does ("placed"). Answers the
/// `OCOid` Firstock returned, which may be empty.
async fn send(
    b: &FirstockBroker,
    auth: &AuthToken,
    endpoint: &str,
    body: Value,
    done: &str,
) -> Result<String> {
    let s = session(auth).map_err(|e| refused(e.client_message()))?;
    let (status, bytes) = match b.post(endpoint, &body, &s).await {
        Ok(answered) => answered,
        Err(AppError::Http(e)) if !outcome::after_send(&e) => {
            return Err(refused(format!(
                "OpenAlgo could not reach Firstock, so the OCO order was not {done}. \
Check your connection and try again."
            )));
        }
        Err(e) => {
            tracing::warn!("Firstock {endpoint}: no answer: {}", e.code());
            return Err(unclear(done, true));
        }
    };
    let reply: Value = serde_json::from_slice(&bytes).unwrap_or_default();
    if !answer::is_no_answer(status.as_u16()) {
        if is_success(&reply) {
            let data = reply.get("data");
            return Ok(data.map(|d| text(d, "OCOid")).unwrap_or_default());
        }
        let reason = error_message(&reply);
        if (status.is_client_error() && reply.is_object()) || super::says_failed(&reply) {
            tracing::warn!("Firstock refused {endpoint} (HTTP {status}): {reason}");
            let reason = match reason.as_str() {
                "" => "no reason was given",
                stated => stated,
            };
            return Err(refused(format!("Firstock refused the OCO order: {reason}")));
        }
    }
    tracing::warn!("Firstock {endpoint}: no clear answer (HTTP {status})");
    Err(unclear(done, false))
}

pub(super) async fn place_gtt(
    b: &FirstockBroker,
    auth: &AuthToken,
    r: &GttRequest,
) -> Result<GttResponse> {
    let trigger_id = send(b, auth, "/placeOcoOrder", oco_body(b, r)?, "placed").await?;
    if trigger_id.is_empty() {
        tracing::error!("Firstock accepted an OCO order without returning its OCOid");
        return Err(unclear("placed", false));
    }
    Ok(GttResponse { trigger_id })
}

/// Replace both legs.
pub(super) async fn modify_gtt(
    b: &FirstockBroker,
    auth: &AuthToken,
    trigger_id: &str,
    r: &GttRequest,
) -> Result<GttResponse> {
    let mut body = oco_body(b, r)?;
    body["OCOid"] = json!(trigger_id);
    let returned = send(b, auth, "/modifyOcoOrder", body, "changed").await?;
    Ok(named(returned, trigger_id))
}

/// Cancel both legs. Firstock's field table also lists the exchange and the
/// symbol, but its samples send the `OCOid` alone.
pub(super) async fn cancel_gtt(
    b: &FirstockBroker,
    auth: &AuthToken,
    trigger_id: &str,
) -> Result<GttResponse> {
    let body = json!({"OCOid": trigger_id});
    let returned = send(b, auth, "/cancelOcoOrder", body, "cancelled").await?;
    Ok(named(returned, trigger_id))
}

/// The id Firstock returned, or the one it was asked about.
fn named(returned: String, asked: &str) -> GttResponse {
    let trigger_id = if returned.is_empty() {
        asked.to_string()
    } else {
        returned
    };
    GttResponse { trigger_id }
}

#[cfg(test)]
mod tests;
