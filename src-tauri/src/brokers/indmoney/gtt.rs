//! INDmoney GTT orders, built on smart orders (web `api/gtt_api.py`,
//! `mapping/gtt_data.py`, marketcalls/openalgo#2529).
//!
//! INDstocks has no GTT endpoint of its own:
//!
//! * SINGLE: a standalone `TRIGGER` smart order (`POST /smart/order`). It
//!   gets a `GTT-` id and stays active until it triggers, is cancelled or
//!   its contract expires. A MARKET GTT has no market-on-trigger there, so
//!   it goes out with the protective limit off its trigger that an SL-M
//!   order gets (`orders::protective_limit`).
//! * OCO: refused before sending. INDstocks creates a stop-loss and target
//!   pair only as the child legs of an entry order; legs that exist are
//!   listed, modified and cancelled like any GTT.
//! * Modify and cancel: `POST /smart/order/modify` and `/cancel`, the
//!   segment from the GTT's order-book row (`orders::write_route`).
//! * The book: the order book's `GTT-` rows.
//!
//! Smart orders run on NSE (equity and NFO) and MCX only.
//!
//! A create has the three outcomes of a placement (CLAUDE.md): an id is
//! accepted; a refusal before sending or INDstocks' own "no" (its error, or
//! an entry it answered `FAILED`) is refused; a request sent without a
//! definite answer (a lost or unreadable reply, a server error, a success
//! without an id) is [`AppError::Uncertain`]. A modify or cancel whose
//! reply was lost or unreadable is uncertain too. Writes take the order
//! pacer, the book read the data pacer, as the order code does.
//!
//! Desktop difference: a modify whose order-book read failed answers that
//! failure; the web reads it as "not found" (404).

use super::mapping::{self, num, text};
use super::orders::{self, protective_limit, raw_order_book};
use super::{session_expired, token, IndmoneyBroker, Reply};
use crate::brokers::common::mapping::PriceType;
use crate::brokers::common::outcome;
use crate::brokers::types::{AuthToken, GttLeg, GttOrder, GttRequest, GttResponse, GttTriggerType};
use crate::error::{AppError, Result};
use reqwest::Method;
use serde_json::{json, Map, Value};

/// Web `OCO_NOT_SUPPORTED`.
pub(crate) const OCO_NOT_SUPPORTED: &str = "IndMoney does not offer a stand-alone two-leg (OCO) GTT. Its stop-loss and target pair is created only together with an entry order. Place a single GTT, or place the order with a stop-loss and target instead.";

const PLACE_REFUSED: &str = "IndMoney did not accept the GTT.";
const MODIFY_REFUSED: &str = "IndMoney did not accept the change to the GTT.";
const CANCEL_REFUSED: &str = "IndMoney did not cancel the GTT.";
const MAYBE: &str = "IndMoney did not confirm the GTT, so it may have been placed. Check the GTT list before placing it again.";
const MAYBE_CHANGED: &str =
    "IndMoney did not answer, so the GTT may have changed. Check the GTT list before trying again.";

/// Order-book status -> OpenAlgo GTT status (web `_STATUS_MAP`).
const STATUS_MAP: &[(&str, &str)] = &[
    ("SL-PENDING", "active"),
    ("PENDING", "active"),
    ("O-PENDING", "active"),
    ("QUEUED", "active"),
    ("INITIATED", "active"),
    ("CREATED", "active"),
    ("MODIFIED", "active"),
    ("PROCESSING", "active"),
    ("SUCCESS", "triggered"),
    ("PARTIALLY FILLED", "triggered"),
    ("CANCELLED", "cancelled"),
    ("PARTIALLY FILLED - CANCELLED", "cancelled"),
    ("EXPIRED", "expired"),
    ("PARTIALLY FILLED - EXPIRED", "expired"),
    ("FAILED", "rejected"),
    ("REJECTED", "rejected"),
    ("ABORTED", "rejected"),
];

/// Order types the order book reports for a `GTT-` row (a standalone
/// TRIGGER comes back as GTT_LIMIT / GTT_MARKET, a stop-loss and target
/// leg as OCO).
const GTT_ORDER_TYPES: &[&str] = &[
    "TRIGGER",
    "GTT_LIMIT",
    "GTT_MARKET",
    "OCO",
    "STOP_LOSS",
    "TARGET",
];

/// The trigger of a SINGLE GTT: `trigger_price`, else whichever leg is set
/// (web `single_trigger_price`).
pub(crate) fn single_trigger_price(r: &GttRequest) -> f64 {
    [r.trigger_price, r.triggerprice_sl, r.triggerprice_tg]
        .into_iter()
        .find(|p| *p > 0.0)
        .unwrap_or(0.0)
}

/// `(api exchange, segment)` of a GTT on `exchange` (web `gtt_venue`).
fn venue(exchange: &str) -> Result<(&'static str, &'static str)> {
    match exchange {
        "NSE" | "NFO" | "MCX" => Ok((mapping::api_exchange(exchange), mapping::segment(exchange))),
        _ => Err(outcome::refusal(format!(
            "IndMoney offers GTT on NSE, NFO and MCX only, not on {}.",
            exchange
        ))),
    }
}

/// The limit a SINGLE GTT goes out at once triggered: the caller's price,
/// or for MARKET the protective limit off the trigger.
fn limit_for(r: &GttRequest, trigger: f64, tick: f64) -> Result<f64> {
    if r.pricetype == PriceType::Market {
        protective_limit(trigger, r.action, &r.key.symbol, tick)
    } else {
        Ok(r.price)
    }
}

/// The `/smart/order` body of a SINGLE GTT (web `transform_place_gtt`).
pub(crate) fn place_body(b: &IndmoneyBroker, r: &GttRequest) -> Result<Value> {
    if r.trigger_type == GttTriggerType::Oco {
        return Err(outcome::refusal(OCO_NOT_SUPPORTED));
    }
    let exchange = r.key.exchange.as_str();
    let (api_exchange, segment) = venue(exchange)?;
    let row = b
        .resolver()
        .by_symbol(exchange, &r.key.symbol)
        .ok_or_else(|| {
            outcome::refusal(format!(
                "Symbol {} was not found on {}.",
                r.key.symbol, exchange
            ))
        })?;
    let trigger = single_trigger_price(r);
    if trigger <= 0.0 {
        return Err(outcome::refusal(
            "A trigger price is required for a single GTT.",
        ));
    }
    let limit = limit_for(r, trigger, row.tick_size)?;
    let mut body = Map::new();
    body.insert("txn_type".into(), json!(r.action.as_str()));
    body.insert("exchange".into(), json!(api_exchange));
    body.insert("segment".into(), json!(segment));
    body.insert("product".into(), json!(mapping::product(r.product)));
    body.insert("order_type".into(), json!("TRIGGER"));
    // The only validity smart orders accept.
    body.insert("validity".into(), json!("DAY"));
    body.insert("security_id".into(), json!(row.token));
    body.insert("qty".into(), json!(r.quantity));
    body.insert("algo_id".into(), json!(mapping::algo_id(api_exchange)));
    body.insert("trigger_price".into(), json!(trigger));
    if limit > 0.0 {
        body.insert("trigger_limit_price".into(), json!(limit));
    }
    if let Some(strategy) = r.strategy.as_deref().filter(|s| !s.is_empty()) {
        // Carried onto the order the trigger creates (at most 100 chars).
        body.insert(
            "remarks".into(),
            json!(strategy.chars().take(100).collect::<String>()),
        );
    }
    Ok(Value::Object(body))
}

/// One write to `/smart/order*`. A request that never left is refused; one
/// whose reply was lost is uncertain, in the words of `maybe` (a create may
/// have been placed, a modify or cancel may have changed the GTT), and never
/// sent again.
async fn send_write(
    b: &IndmoneyBroker,
    auth: &AuthToken,
    path: &str,
    body: &Value,
    maybe: &str,
) -> Result<Reply> {
    let tok = token(auth).map_err(|e| outcome::refusal(e.client_message()))?;
    match b.send(Method::POST, path, &[], Some(body), tok).await {
        Err(AppError::Http(e)) if outcome::after_send(&e) => {
            tracing::warn!("INDmoney GTT write {} got no answer", path);
            Err(AppError::Uncertain(Box::new(crate::error::UncertainOrder {
                message: maybe.into(),
                client_tag: None,
                internal: false,
                unanswered: true,
                session: false,
                stated_error: false,
            })))
        }
        Err(AppError::Http(_)) => Err(outcome::refusal(
            "OpenAlgo could not reach IndMoney, so the GTT was not sent. Check your connection and try again.",
        )),
        other => other,
    }
}

/// The GTT id of a `/smart/order` answer: `data.order_data[n].order_id`,
/// else `data.order_id` (web `_created_id`).
fn created_id(v: &Value) -> Option<String> {
    let data = v.get("data")?;
    data.get("order_data")
        .and_then(Value::as_array)
        .and_then(|a| {
            a.iter()
                .map(|e| text(e, "order_id"))
                .find(|s| !s.is_empty())
        })
        .or_else(|| Some(text(data, "order_id")).filter(|s| !s.is_empty()))
}

/// A create's answer, by the three outcomes.
pub(crate) fn place_outcome(r: &Reply) -> Result<GttResponse> {
    if r.status == 401 || r.status == 403 {
        return Err(outcome::refusal(session_expired().client_message()));
    }
    let v = &r.json;
    if !v.is_object() || (500..600).contains(&r.status) {
        tracing::warn!(
            status = r.status,
            "INDmoney GTT create had no readable answer"
        );
        return Err(AppError::uncertain(MAYBE, None));
    }
    let success = v.get("status").and_then(Value::as_str) == Some("success");
    if (r.status == 200 || r.status == 201) && success {
        let entry = v
            .pointer("/data/order_data/0")
            .cloned()
            .unwrap_or(Value::Null);
        if text(&entry, "order_status").eq_ignore_ascii_case("FAILED") {
            let reason = Some(text(&entry, "reason")).filter(|s| !s.is_empty());
            return Err(outcome::refusal(
                reason.unwrap_or_else(|| PLACE_REFUSED.into()),
            ));
        }
        return match created_id(v) {
            Some(id) => Ok(GttResponse { trigger_id: id }),
            None => {
                tracing::error!("INDmoney GTT create succeeded without a GTT id");
                Err(AppError::uncertain(MAYBE, None))
            }
        };
    }
    let failed = v
        .get("status")
        .and_then(Value::as_str)
        .is_some_and(|s| s.eq_ignore_ascii_case("failure") || s.eq_ignore_ascii_case("error"))
        || v.get("error").is_some_and(|e| !e.is_null());
    if r.ok() && !failed {
        // Neither success nor INDstocks' failure marker (LOG-08).
        return Err(AppError::uncertain(MAYBE, None));
    }
    tracing::warn!(status = r.status, "INDmoney refused a GTT");
    Err(outcome::refusal(
        super::error_message(v).unwrap_or_else(|| PLACE_REFUSED.into()),
    ))
}

pub async fn place_gtt(
    b: &IndmoneyBroker,
    auth: &AuthToken,
    r: &GttRequest,
) -> Result<GttResponse> {
    let body = place_body(b, r)?;
    let reply = send_write(b, auth, "/smart/order", &body, MAYBE).await?;
    place_outcome(&reply)
}

/// A modify's or cancel's answer: a reply that could not be read is
/// uncertain, any other "not done" INDstocks' refusal.
fn settled(r: &Reply, trigger_id: &str, refused: &str) -> Result<GttResponse> {
    if r.status == 401 || r.status == 403 {
        return Err(outcome::refusal(session_expired().client_message()));
    }
    if r.status == 200 && r.json.get("status").and_then(Value::as_str) == Some("success") {
        return Ok(GttResponse {
            trigger_id: trigger_id.to_string(),
        });
    }
    if !r.json.is_object() {
        return Err(AppError::uncertain(
            "IndMoney's answer could not be read, so the GTT may have changed. Check the GTT list before trying again.",
            None,
        ));
    }
    tracing::warn!(status = r.status, "INDmoney refused a GTT change");
    Err(outcome::refusal(
        super::error_message(&r.json).unwrap_or_else(|| refused.into()),
    ))
}

/// Whether an order-book row is a GTT (web `is_gtt_row`).
pub(crate) fn is_gtt_row(o: &Value) -> bool {
    let kind = text(o, "order_type").to_ascii_uppercase();
    text(o, "id").starts_with("GTT-")
        && (GTT_ORDER_TYPES.contains(&kind.as_str()) || kind.starts_with("GTT_"))
}

/// Whether a GTT carries both a stop-loss and a target leg (web
/// `is_oco_row`).
pub(crate) fn is_oco_row(o: &Value) -> bool {
    text(o, "order_type").eq_ignore_ascii_case("OCO")
        || (num(o, "sl_trigger_price") > 0.0 && num(o, "tgt_trigger_price") > 0.0)
}

/// The `/smart/order/modify` body of the GTT in book row `row` (web
/// `transform_modify_gtt`). INDstocks works out the order type from the
/// prices sent and it must match the order's own: a TRIGGER takes
/// `trigger_price` (+ `trigger_limit_price`), an OCO all four `sl_`/`tgt_`
/// prices, a one-sided leg its own trigger and limit.
pub(crate) fn modify_body(b: &IndmoneyBroker, row: &Value, r: &GttRequest) -> Result<Value> {
    let exchange = mapping::resolve_exchange(
        b.resolver(),
        &text(row, "security_id"),
        &text(row, "exchange"),
        &text(row, "segment"),
    );
    let api_exchange = mapping::api_exchange(&exchange);
    let segment = Some(text(row, "segment"))
        .filter(|s| !s.is_empty())
        .map(|s| s.to_ascii_uppercase())
        .unwrap_or_else(|| mapping::segment(&exchange).to_string());
    let mut body = Map::new();
    body.insert("order_id".into(), json!(text(row, "id")));
    body.insert("segment".into(), json!(segment));
    body.insert("algo_id".into(), json!(mapping::algo_id(api_exchange)));
    body.insert("qty".into(), json!(r.quantity));
    if is_oco_row(row) {
        let prices = [r.triggerprice_sl, r.stoploss, r.triggerprice_tg, r.target];
        if prices.iter().any(|p| *p <= 0.0) {
            return Err(outcome::refusal("This GTT has a stop-loss and a target leg. Send both trigger prices and both limit prices (triggerprice_sl, stoploss, triggerprice_tg, target)."));
        }
        for (key, price) in [
            "sl_trigger_price",
            "sl_limit_price",
            "tgt_trigger_price",
            "tgt_limit_price",
        ]
        .into_iter()
        .zip(prices)
        {
            body.insert(key.into(), json!(price));
        }
        return Ok(Value::Object(body));
    }
    let trigger = single_trigger_price(r);
    if trigger <= 0.0 {
        return Err(outcome::refusal(
            "A trigger price is required to modify a single GTT.",
        ));
    }
    let tick = b
        .resolver()
        .by_symbol(&exchange, &r.key.symbol)
        .map_or(0.0, |s| s.tick_size);
    let limit = limit_for(r, trigger, tick)?;
    if !text(row, "parent_order_id").is_empty() {
        // A one-sided leg of an entry order: INDstocks reads
        // sl_trigger_price alone as a stop-loss and tgt_trigger_price alone
        // as a target, and each needs its limit.
        let leg = if num(row, "sl_trigger_price") > 0.0 {
            "sl"
        } else {
            "tgt"
        };
        if limit <= 0.0 {
            return Err(outcome::refusal(
                "A limit price is required to modify a stop-loss or target leg.",
            ));
        }
        body.insert(format!("{leg}_trigger_price"), json!(trigger));
        body.insert(format!("{leg}_limit_price"), json!(limit));
        return Ok(Value::Object(body));
    }
    body.insert("trigger_price".into(), json!(trigger));
    if limit > 0.0 {
        body.insert("trigger_limit_price".into(), json!(limit));
    }
    Ok(Value::Object(body))
}

pub async fn modify_gtt(
    b: &IndmoneyBroker,
    auth: &AuthToken,
    trigger_id: &str,
    r: &GttRequest,
) -> Result<GttResponse> {
    let book = raw_order_book(b, auth).await?;
    let row = book
        .iter()
        .find(|o| text(o, "id") == trigger_id && is_gtt_row(o))
        .ok_or_else(|| {
            AppError::NotFound(format!(
                "GTT {} was not found in today's IndMoney order book.",
                trigger_id
            ))
        })?;
    let body = modify_body(b, row, r)?;
    let reply = send_write(b, auth, "/smart/order/modify", &body, MAYBE_CHANGED).await?;
    settled(&reply, trigger_id, MODIFY_REFUSED)
}

pub async fn cancel_gtt(
    b: &IndmoneyBroker,
    auth: &AuthToken,
    trigger_id: &str,
) -> Result<GttResponse> {
    let route = orders::route_write(b, auth, trigger_id).await?;
    let body = json!({"order_id": trigger_id, "segment": route.segment});
    let reply = send_write(b, auth, "/smart/order/cancel", &body, MAYBE_CHANGED).await?;
    settled(&reply, trigger_id, CANCEL_REFUSED)
}

/// OpenAlgo GTT book entries from the order book (web `map_gtt_book`). A
/// standalone TRIGGER is reported with its trigger in `tgt_trigger_price`
/// (confirmed live by the web), so a single GTT reads whichever leg is
/// set. Without history only active entries.
pub(crate) fn map_gtt_book(
    b: &IndmoneyBroker,
    book: &[Value],
    include_history: bool,
) -> Vec<GttOrder> {
    book.iter()
        .filter(|o| is_gtt_row(o))
        .filter_map(|o| {
            let raw = text(o, "status").to_ascii_uppercase();
            let status = STATUS_MAP
                .iter()
                .find(|(k, _)| *k == raw)
                .map_or_else(|| raw.to_lowercase(), |(_, v)| (*v).to_string());
            (include_history || status == "active").then(|| gtt_entry(b, o, status))
        })
        .collect()
}

fn gtt_entry(b: &IndmoneyBroker, o: &Value, status: String) -> GttOrder {
    let token = text(o, "security_id");
    let exchange = mapping::resolve_exchange(
        b.resolver(),
        &token,
        &text(o, "exchange"),
        &text(o, "segment"),
    );
    let symbol = (!token.is_empty())
        .then(|| b.resolver().by_token(&exchange, &token))
        .flatten()
        .map_or_else(|| text(o, "name"), |r| r.symbol);
    let (legs, trigger_type): (Vec<(&str, &str)>, &str) = if is_oco_row(o) {
        (
            vec![
                ("sl_trigger_price", "sl_limit_price"),
                ("tgt_trigger_price", "tgt_limit_price"),
            ],
            "two-leg",
        )
    } else if num(o, "sl_trigger_price") > 0.0 {
        (vec![("sl_trigger_price", "sl_limit_price")], "single")
    } else {
        (vec![("tgt_trigger_price", "tgt_limit_price")], "single")
    };
    let action = text(o, "txn_type").to_ascii_uppercase();
    let product = mapping::map_product(&text(o, "product"), &exchange);
    let quantity = num(o, "requested_qty") as i64;
    GttOrder {
        trigger_id: text(o, "id"),
        trigger_type: trigger_type.into(),
        status,
        symbol,
        trigger_prices: legs.iter().map(|(t, _)| num(o, t)).collect(),
        // The order book carries no live price.
        last_price: 0.0,
        legs: legs
            .iter()
            .map(|(_, limit)| GttLeg {
                action: action.clone(),
                quantity,
                price: Some(num(o, limit))
                    .filter(|p| *p != 0.0)
                    .unwrap_or_else(|| num(o, "requested_price")),
                pricetype: "LIMIT".into(),
                product: product.clone(),
                child_order: None,
            })
            .collect(),
        created_at: text(o, "created_at"),
        updated_at: text(o, "updated_at"),
        expires_at: String::new(),
        parent_order_id: Some(text(o, "parent_order_id")),
        exchange,
    }
}

pub async fn get_gtt_book(
    b: &IndmoneyBroker,
    auth: &AuthToken,
    include_history: bool,
) -> Result<Vec<GttOrder>> {
    let book = raw_order_book(b, auth).await?;
    Ok(map_gtt_book(b, &book, include_history))
}
