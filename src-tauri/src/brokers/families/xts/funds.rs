//! Funds (web `api/funds.py`) and the rmoney margin calculator
//! (`api/margin_api.py`, `mapping/margin_data.py`).

use super::mapping;
use super::XtsBroker;
use crate::brokers::common::mapping::Exchange;
use crate::brokers::types::*;
use crate::error::{AppError, Result};
use reqwest::{Method, StatusCode};
use serde_json::{json, Value};
use std::time::Duration;

/// The least time between two margin calculator calls (web rmoney
/// `MARGIN_MIN_INTERVAL`, #2849): RMoney answers 429 to a call inside about
/// a second of the previous one (measured live: 0.6 s apart alternate 200
/// and 429, 1.2 s apart all pass), though its docs list 10 a second.
pub(crate) const MARGIN_MIN_INTERVAL: Duration = Duration::from_millis(1100);

pub(crate) async fn get_funds(b: &XtsBroker, auth: &AuthToken) -> Result<Funds> {
    let v = b
        .interactive(Method::GET, "/user/balance", auth, None)
        .await?;
    mapping::funds(v.get("result").unwrap_or(&Value::Null), &b.cfg.hooks).ok_or_else(|| {
        AppError::Broker(format!(
            "{} returned no fund details. Try again shortly.",
            b.cfg.name
        ))
    })
}

pub(crate) async fn calculate_margin(
    b: &XtsBroker,
    auth: &AuthToken,
    legs: &[MarginLeg],
) -> Result<MarginResult> {
    let mut portfolio = Vec::new();
    let mut skipped = Vec::new();
    for leg in legs {
        let entry = leg.key.exchange.parse::<Exchange>().ok().and_then(|ex| {
            let row = b.resolver().by_symbol(ex.as_str(), &leg.key.symbol)?;
            mapping::margin_leg(leg, ex, &row.token)
        });
        match entry {
            Some(e) => portfolio.push(e),
            None => skipped.push(format!("{} ({})", leg.key.symbol, leg.key.exchange)),
        }
    }
    if !skipped.is_empty() {
        tracing::warn!(broker = b.cfg.id, "Margin skipped {} leg(s)", skipped.len());
    }
    if portfolio.is_empty() {
        return Err(AppError::Validation(
            "No valid positions to calculate margin. Check if symbols are valid.".into(),
        ));
    }
    let v = margin_details(b, auth, &json!({"portfolio": portfolio})).await?;
    mapping::margin_result(v.get("result").unwrap_or(&Value::Null))
        .ok_or_else(|| AppError::Broker("No margin details in response".into()))
}

/// `POST /orders/margindetails`, no faster than the calculator accepts, and
/// a 429 sent once more (web rmoney `_post_margin`). A second 429 is told
/// as the rate limit it is, not as an unknown error. A turn further away
/// than the pacer's bound is refused before sending.
async fn margin_details(b: &XtsBroker, auth: &AuthToken, body: &Value) -> Result<Value> {
    const PATH: &str = "/orders/margindetails";
    let mut attempt = 1;
    loop {
        b.margin_pacer.acquire().await?;
        let (status, v) = b
            .interactive_answer(Method::POST, PATH, auth, Some(body))
            .await?;
        if status != StatusCode::TOO_MANY_REQUESTS {
            return b.check(status, v, PATH);
        }
        if attempt == 2 {
            tracing::warn!(broker = b.cfg.id, "Margin calculator still rate limited");
            return Err(crate::brokers::common::outcome::busy(format!(
                "{}'s margin calculator is rate limited to about one request per second; try again shortly",
                b.cfg.name
            )));
        }
        tracing::warn!(
            broker = b.cfg.id,
            "Margin calculator answered 429; retrying once"
        );
        attempt += 1;
    }
}
