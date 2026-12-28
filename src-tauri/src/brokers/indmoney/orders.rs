//! Orders and books (web `api/order_api.py`, `mapping/transform_data.py`).
//!
//! * MARKET is sent as a LIMIT at LTP +0.1% (BUY) / -0.1% (SELL) when a
//!   quote is available, else as a native MARKET order. On MCX it stays a
//!   native MARKET order: INDstocks prices it to the tick itself and
//!   refuses one with a `limit_price`.
//! * MCX goes as exchange MCX, segment COMMODITY: DAY only, no `is_amo`.
//! * SL / SL-M have no stop type on `/order`; they go to `/smart/order` as
//!   `order_type: TRIGGER` (NSE, NFO and MCX, validity DAY) with a
//!   trigger-limit: SL uses its limit price (or the MPP-protected trigger
//!   when none), SL-M always the MPP-protected trigger.
//! * Cancel / modify of a smart order (a `GTT-` id, or a book row whose type
//!   is TRIGGER / OCO / GTT_*) use the `/smart/order/*` endpoints. The
//!   segment comes from the id's prefix (`EQ-`, `DRV-`, `COM-`); a `GTT-` id
//!   names none, so its row in the order book says it.

use super::mapping::{self, text};
use super::{data, token, unwrap_account, IndmoneyBroker};
use crate::brokers::common::book_read::{self, Book};
use crate::brokers::common::mapping::{Action, Exchange, PriceType, Product, Validity};
use crate::brokers::common::mpp::{instrument_type_from_symbol, protected_price, py_round};
use crate::brokers::common::outcome;
use crate::brokers::common::streaming::OrderUpdate;
use crate::brokers::types::*;
use crate::error::{AppError, Result};
use reqwest::Method;
use serde_json::{json, Map, Value};
use std::collections::HashSet;

/// web `_protective_limit`: the MPP-protected limit off a trigger, or the
/// trigger itself when the instrument has no tick size.
pub fn protective_limit(trigger: f64, action: Action, symbol: &str, tick: f64) -> Result<f64> {
    if tick > 0.0 {
        protected_price(
            trigger,
            action,
            instrument_type_from_symbol(symbol),
            Some(tick),
        )
    } else {
        Ok(trigger)
    }
}

/// The body `place_order_api` posts (web `transform_data`). `ltp` is the
/// quote used to price a MARKET order (`None` or 0 sends native MARKET).
/// Returns the endpoint and the body.
pub fn place_body(o: &ResolvedOrder, ltp: Option<f64>) -> Result<(&'static str, Value)> {
    if !mapping::exchange_is_placeable(o.exchange) {
        return Err(AppError::Validation(format!(
            "INDmoney does not accept orders on {}.",
            o.exchange
        )));
    }
    let ex = o.exchange.as_str();
    let api_ex = mapping::api_exchange(ex);
    let mut m = Map::new();
    m.insert("txn_type".into(), json!(o.action.as_str()));
    m.insert("exchange".into(), json!(api_ex));
    m.insert("segment".into(), json!(mapping::segment(ex)));
    m.insert("product".into(), json!(mapping::product(o.product)));
    m.insert("security_id".into(), json!(o.token()));
    m.insert("qty".into(), json!(o.quantity));
    m.insert("algo_id".into(), json!(mapping::algo_id(api_ex)));

    if matches!(o.pricetype, PriceType::Sl | PriceType::SlM) {
        return stop_body(o, api_ex, m);
    }

    let mut order_type = mapping::order_type(o.pricetype);
    let mut limit = o.price;
    let commodity = o.exchange == Exchange::Mcx;
    if o.pricetype == PriceType::Market && !commodity {
        match ltp.filter(|p| *p > 0.0) {
            Some(l) => {
                let factor = match o.action {
                    Action::Buy => 1.001,
                    Action::Sell => 0.999,
                };
                limit = py_round(l * factor, 2);
                order_type = "LIMIT";
            }
            None => tracing::warn!(
                "No LTP for {} to price a MARKET order; sending a native MARKET order",
                o.symbol
            ),
        }
    }
    m.insert("order_type".into(), json!(order_type));
    m.insert(
        "validity".into(),
        json!(if o.validity == Validity::Ioc && !commodity {
            "IOC"
        } else {
            "DAY"
        }),
    );
    // Commodity orders are DAY only and take no is_amo: INDstocks queues
    // an order placed while MCX is shut as O-PENDING.
    if !commodity {
        m.insert("is_amo".into(), json!(o.amo));
    }
    if order_type == "LIMIT" {
        m.insert("limit_price".into(), json!(limit));
    }
    Ok(("/order", Value::Object(m)))
}

/// An SL / SL-M order: a `TRIGGER` smart order with its trigger-limit,
/// on top of the fields `place_body` filled in `m`.
fn stop_body(
    o: &ResolvedOrder,
    api_ex: &str,
    mut m: Map<String, Value>,
) -> Result<(&'static str, Value)> {
    let trigger = o.trigger_price;
    if trigger <= 0.0 {
        return Err(AppError::Validation(format!(
            "A trigger price is required for an {} order ({}).",
            o.pricetype, o.symbol
        )));
    }
    // Smart orders are documented for NSE and MCX (web
    // `SMART_ORDER_EXCHANGES`); NFO rides NSE.
    if !matches!(api_ex, "NSE" | "MCX") {
        return Err(AppError::Validation(format!(
            "INDmoney supports stop orders (SL/SL-M) on NSE, NFO and MCX only; {} was requested for {}.",
            o.exchange, o.symbol
        )));
    }
    let tick = o.instrument.tick_size;
    let limit = if o.pricetype == PriceType::Sl && o.price > 0.0 {
        o.price
    } else {
        protective_limit(trigger, o.action, &o.symbol, tick)?
    };
    m.insert("order_type".into(), json!("TRIGGER"));
    m.insert("validity".into(), json!("DAY"));
    m.insert("trigger_price".into(), json!(trigger));
    m.insert("trigger_limit_price".into(), json!(limit));
    Ok(("/smart/order", Value::Object(m)))
}

/// Order id of a placement answer: `/order` -> `data.order_id`,
/// `/smart/order` -> `data.order_data[n].order_id`.
pub fn extract_order_id(v: &Value) -> Option<String> {
    let data = v.get("data")?;
    let id = text(data, "order_id");
    if !id.is_empty() {
        return Some(id);
    }
    data.get("order_data")?
        .as_array()?
        .iter()
        .map(|e| text(e, "order_id"))
        .find(|s| !s.is_empty())
}

/// web `place_order_api` response handling.
pub fn place_outcome(status: u16, v: &Value) -> Result<String> {
    if status == 401 || status == 403 {
        return Err(super::session_expired());
    }
    let st = v.get("status").and_then(Value::as_str);
    if (status == 200 || status == 201) && st == Some("success") {
        return extract_order_id(v).ok_or_else(|| {
            AppError::uncertain(
                "INDmoney accepted the order but returned no order id. Check the order book.",
                None,
            )
        });
    }
    if (status == 200 || status == 201) && st == Some("failure") {
        if let Some(msg) = v
            .get("error")
            .and_then(|e| e.get("msg"))
            .and_then(Value::as_str)
        {
            if msg
                .to_ascii_lowercase()
                .contains("no order number in rs response")
            {
                // The web answers with the made-up id `ORDER_PLACED`; an id
                // no book carries is worse than none. The outcome is
                // unknown, and the reconciler looks the order up (LOG-08).
                tracing::warn!("INDmoney order likely placed despite: {}", msg);
                return Err(AppError::uncertain(
                    "INDmoney did not return an order number. The order was likely placed: check the order book before placing it again.",
                    None,
                ));
            }
        }
    }
    if status == 429 {
        // Turned away before processing: not placed (review P2-3), like
        // every other adapter's rate limit.
        return Err(outcome::refusal(
            "INDmoney is limiting orders right now. Wait a moment and try again.",
        ));
    }
    let message = super::error_message(v).unwrap_or_else(|| "INDmoney rejected the order.".into());
    if !v.is_object() {
        // An answer that could not be read says nothing about the order
        // (LOG-08).
        tracing::warn!(status, "INDmoney order answer was unreadable");
        return Err(AppError::uncertain(
            "INDmoney did not confirm the order. Check the order book before placing it again.",
            None,
        ));
    }
    // Only INDmoney's explicit failure (`status: failure`, an error
    // object) is a refusal (LOG-08); a 2xx without one and a 5xx leave the
    // order unknown.
    let failed = st
        .is_some_and(|s| s.eq_ignore_ascii_case("failure") || s.eq_ignore_ascii_case("error"))
        || v.get("error").is_some_and(|e| !e.is_null());
    Err(outcome::not_accepted(status, failed, message))
}

pub async fn place_order(
    b: &IndmoneyBroker,
    auth: &AuthToken,
    o: &ResolvedOrder,
) -> Result<OrderResponse> {
    let tok = token(auth)?;
    // An MCX MARKET order stays native MARKET, so it spends no quote call.
    let ltp = if o.pricetype == PriceType::Market
        && mapping::exchange_is_placeable(o.exchange)
        && o.exchange != Exchange::Mcx
    {
        // Before the order is sent: never counts against its answer.
        match outcome::before_send(data::get_quote(
            b,
            auth,
            &QuoteKey::new(o.exchange.as_str(), &o.symbol),
        ))
        .await
        {
            Ok(q) => Some(q.ltp),
            Err(e) => {
                tracing::warn!("Quote for MARKET order pricing failed: {}", e.code());
                None
            }
        }
    } else {
        None
    };
    let (path, body) = place_body(o, ltp)?;
    let r = b.send(Method::POST, path, &[], Some(&body), tok).await?;
    let id = place_outcome(r.status, &r.json)?;
    b.remember_order_ids([id.as_str()]);
    Ok(OrderResponse {
        order_id: id,
        message: None,
    })
}

/// The raw order book.
pub async fn raw_order_book(b: &IndmoneyBroker, auth: &AuthToken) -> Result<Vec<Value>> {
    let v = b
        .account_call(Method::GET, "/order-book", &[], None, auth)
        .await?;
    let rows = mapping::rows(&v).ok_or_else(|| book_read::unreadable("indmoney", Book::Orders))?;
    b.remember_order_ids(
        rows.iter()
            .filter_map(|o| o.get("id").and_then(Value::as_str)),
    );
    Ok(rows)
}

/// An order update whose bare stream id no placement or book read has
/// mapped (an order placed outside the desktop), with its canonical
/// `EQ-`/`DRV-` id read from the order book, as the web's
/// `_canonical_order_id` reads it (indmoney_order_adapter.py:69-126): at
/// most once per order in 5 s, learning every id the book lists. A book
/// that cannot be read leaves the bare id: an unresolved id is better than
/// a dropped update.
pub(crate) async fn complete_order_update(
    b: &IndmoneyBroker,
    auth: &AuthToken,
    mut u: OrderUpdate,
) -> OrderUpdate {
    let raw = u.orderid.trim().to_string();
    if raw.is_empty() || raw.contains('-') {
        return u;
    }
    let mapped = b.order_id_map().lock().canonical(&raw);
    if mapped != raw {
        u.orderid = mapped;
        return u;
    }
    if !b.claim_book_read(&raw) {
        return u;
    }
    match raw_order_book(b, auth).await {
        Ok(_) => u.orderid = b.order_id_map().lock().canonical(&raw),
        Err(e) => tracing::warn!(
            "INDmoney order {} kept its stream id: the order book could not be read ({})",
            raw,
            e.code()
        ),
    }
    u
}

/// Whether `order_id` belongs to the smart-order book (web
/// `_is_smart_order`; on any doubt, the regular endpoint).
pub fn is_smart(order_id: &str, book: &[Value]) -> bool {
    if order_id.starts_with("GTT-") {
        return true;
    }
    book.iter()
        .find(|o| text(o, "id") == order_id)
        .map(|o| mapping::is_smart_type(&text(o, "order_type")))
        .unwrap_or(false)
}

/// How a modify or cancel of an order goes out: which endpoint, the
/// segment to send and, for a smart order, its `algo_id`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WriteRoute {
    pub smart: bool,
    pub segment: &'static str,
    pub algo_id: &'static str,
}

/// The route of a write on `order_id` (web `_is_smart_order`,
/// `_order_segment`, `_smart_algo_id`), `book` the order book when it
/// could be read. A `GTT-` id's segment comes from its row there (a
/// derivative or commodity GTT leg sent as EQUITY is refused), and its
/// `algo_id` from the row's exchange; any other id's segment from its
/// prefix, with `99999` as the web sends it.
pub fn write_route(order_id: &str, book: Option<&[Value]>) -> WriteRoute {
    let smart = book.map_or(order_id.starts_with("GTT-"), |b| is_smart(order_id, b));
    if !order_id.starts_with("GTT-") {
        return WriteRoute {
            smart,
            segment: mapping::segment_from_order_id(order_id),
            algo_id: "99999",
        };
    }
    let row = book.and_then(|b| b.iter().find(|o| text(o, "id") == order_id));
    let segment = match row.map(|r| text(r, "segment").to_ascii_uppercase()) {
        Some(s) if s == "EQUITY" => "EQUITY",
        Some(s) if s == "DERIVATIVE" => "DERIVATIVE",
        Some(s) if s == "COMMODITY" => "COMMODITY",
        _ => {
            tracing::warn!(
                "Segment of {} not found in the INDmoney order book; sending EQUITY",
                order_id
            );
            "EQUITY"
        }
    };
    let bse = row.is_some_and(|r| text(r, "exchange").eq_ignore_ascii_case("BSE"));
    WriteRoute {
        smart,
        segment,
        algo_id: mapping::algo_id(if bse { "BSE" } else { "NSE" }),
    }
}

/// Read the order book to route a write on `order_id`: always for a
/// `GTT-` id (its segment), else to tell a smart order. For a `GTT-` id a
/// read refused before it was sent (`AppError::Busy`) is the answer, never
/// "not found" (web `_find_order`); any other failure routes as the id
/// alone says, as the web does.
pub(crate) async fn route_write(
    b: &IndmoneyBroker,
    auth: &AuthToken,
    order_id: &str,
) -> Result<WriteRoute> {
    match raw_order_book(b, auth).await {
        Ok(book) => Ok(write_route(order_id, Some(&book))),
        Err(e @ AppError::Busy(_)) if order_id.starts_with("GTT-") => Err(e),
        Err(e) => {
            tracing::warn!(
                "Could not read order {} from the order book: {}",
                order_id,
                e.code()
            );
            Ok(write_route(order_id, None))
        }
    }
}

/// web `transform_modify_order_data` (+ the smart-order extras).
pub fn modify_body(m: &ResolvedModify, route: &WriteRoute) -> Value {
    let mut body = Map::new();
    body.insert("segment".into(), json!(route.segment));
    body.insert("order_id".into(), json!(m.order_id));
    body.insert("qty".into(), json!(m.quantity));
    if route.smart {
        body.insert("algo_id".into(), json!(route.algo_id));
        if m.trigger_price != 0.0 {
            body.insert("trigger_price".into(), json!(m.trigger_price));
            body.insert("trigger_limit_price".into(), json!(m.price));
            return Value::Object(body);
        }
    }
    body.insert("limit_price".into(), json!(m.price));
    Value::Object(body)
}

fn write_outcome(status: u16, v: &Value, order_id: &str, what: &str) -> Result<OrderResponse> {
    if status == 401 || status == 403 {
        return Err(super::session_expired());
    }
    if status == 200 && v.get("status").and_then(Value::as_str) == Some("success") {
        return Ok(OrderResponse {
            order_id: order_id.to_string(),
            message: None,
        });
    }
    Err(AppError::Broker(
        super::error_message(v).unwrap_or_else(|| format!("Failed to {} order", what)),
    ))
}

pub async fn modify_order(
    b: &IndmoneyBroker,
    auth: &AuthToken,
    m: &ResolvedModify,
) -> Result<OrderResponse> {
    let tok = token(auth)?;
    let route = route_write(b, auth, &m.order_id).await?;
    let body = modify_body(m, &route);
    let path = if route.smart {
        "/smart/order/modify"
    } else {
        "/order/modify"
    };
    let r = b.send(Method::POST, path, &[], Some(&body), tok).await?;
    write_outcome(r.status, &r.json, &m.order_id, "modify")
}

pub fn cancel_body(order_id: &str, route: &WriteRoute) -> Value {
    json!({"segment": route.segment, "order_id": order_id})
}

async fn cancel_with(
    b: &IndmoneyBroker,
    tok: &str,
    order_id: &str,
    route: &WriteRoute,
) -> Result<OrderResponse> {
    let path = if route.smart {
        "/smart/order/cancel"
    } else {
        "/order/cancel"
    };
    let r = b
        .send(
            Method::POST,
            path,
            &[],
            Some(&cancel_body(order_id, route)),
            tok,
        )
        .await?;
    write_outcome(r.status, &r.json, order_id, "cancel")
}

pub async fn cancel_order(
    b: &IndmoneyBroker,
    auth: &AuthToken,
    order_id: &str,
) -> Result<OrderResponse> {
    let tok = token(auth)?;
    let route = route_write(b, auth, order_id).await?;
    cancel_with(b, tok, order_id, &route).await
}

/// Cancel every open / trigger-pending order, classifying each from the one
/// order book read rather than re-reading it per order.
pub async fn cancel_all_orders(b: &IndmoneyBroker, auth: &AuthToken) -> Result<CancelAllResult> {
    let tok = token(auth)?;
    let book = raw_order_book(b, auth).await?;
    let mut out = CancelAllResult::default();
    for o in book
        .iter()
        .filter(|o| mapping::is_cancellable(&text(o, "status")))
    {
        let id = text(o, "id");
        if id.is_empty() {
            continue;
        }
        let route = write_route(&id, Some(&book));
        match cancel_with(b, tok, &id, &route).await {
            Ok(_) => out.cancelled.push(id),
            Err(e) => {
                tracing::warn!("Cancel of INDmoney order {} failed: {}", id, e.code());
                out.failed.push(id);
            }
        }
    }
    Ok(out)
}

pub async fn get_order_book(b: &IndmoneyBroker, auth: &AuthToken) -> Result<Vec<Order>> {
    let book = raw_order_book(b, auth).await?;
    Ok(book
        .iter()
        .map(|o| mapping::map_order(b.resolver(), o))
        .collect())
}

/// The order book as proof: what a row leaves out stays empty.
pub async fn orders_as_proof(b: &IndmoneyBroker, auth: &AuthToken) -> Result<Proof<TaggedOrder>> {
    let book = raw_order_book(b, auth).await?;
    let told = book.iter().map(|o| mapping::order_told(b.resolver(), o));
    let rows = told.map(|order| TaggedOrder::unjudged(order, None));
    Ok(rows.collect::<Vec<_>>().into())
}

/// The trade book's rows, each with the segment it came from, and the
/// segments that could not be read.
type RawTrades = (Vec<(Value, &'static str)>, HashSet<&'static str>);

async fn raw_trades(b: &IndmoneyBroker, auth: &AuthToken) -> Result<RawTrades> {
    let mut raw = Vec::new();
    let mut failed = HashSet::new();
    // /trade-book takes one segment per call (docs 09-order-management).
    for seg in SEGMENTS {
        match b
            .account_call(
                Method::GET,
                "/trade-book",
                &[("segment", seg.to_string())],
                None,
                auth,
            )
            .await
        {
            Ok(v) => match mapping::rows(&v) {
                Some(rows) => {
                    raw.extend(rows.into_iter().map(|t| (t, seg)));
                    continue;
                }
                None => tracing::warn!("INDmoney {} trade book is not a list", seg),
            },
            Err(e @ AppError::Auth(_)) => return Err(e),
            Err(e) => tracing::warn!("INDmoney {} trade book failed: {}", seg, e.code()),
        }
        failed.insert(seg);
    }
    // BR-03: no segment read is a trade book that was not read.
    if failed.len() == SEGMENTS.len() {
        return Err(book_read::unreadable("indmoney", Book::Trades));
    }
    Ok((raw, failed))
}

pub async fn get_trade_book(b: &IndmoneyBroker, auth: &AuthToken) -> Result<Vec<Trade>> {
    let (raw, _) = raw_trades(b, auth).await?;
    let book = match raw_order_book(b, auth).await {
        Ok(b) => b,
        Err(e @ AppError::Auth(_)) => return Err(e),
        Err(_) => Vec::new(),
    };
    let facts = mapping::order_facts(&book);
    Ok(raw
        .iter()
        .map(|(t, seg)| mapping::map_trade(b.resolver(), t, seg, &facts))
        .collect())
}

/// The trade book as proof: with the exchanges whose segment could not be
/// read, and none without the order book, which has the side and the number
/// of each trade's order.
pub async fn trades_as_proof(b: &IndmoneyBroker, auth: &AuthToken) -> Result<Proof<Trade>> {
    let (raw, failed) = raw_trades(b, auth).await?;
    let facts = mapping::order_facts(&raw_order_book(b, auth).await?);
    let told = |(t, seg): &(Value, &str)| mapping::trade_told(b.resolver(), t, seg, &facts);
    Ok(Proof {
        rows: raw.iter().map(told).collect(),
        unread: exchanges_of(&failed),
    })
}

/// INDstocks' segments, as the trade book names them.
const SEGMENTS: [&str; 3] = ["EQUITY", "DERIVATIVE", "COMMODITY"];

/// The exchanges whose rows are in the `failed` segments.
pub(super) fn exchanges_of(failed: &HashSet<&'static str>) -> &'static [&'static str] {
    let all: &'static [&'static str] = &["NSE", "BSE", "MCX", "NFO", "BFO"];
    let lacks = |segment: &str| failed.iter().any(|f| f.eq_ignore_ascii_case(segment));
    match SEGMENTS.map(lacks) {
        [true, true, true] => all,
        [true, false, true] => &all[..3],
        [false, true, true] => &all[2..],
        [true, true, false] => &["NSE", "BSE", "NFO", "BFO"],
        [true, false, false] => &all[..2],
        [false, true, false] => &all[3..],
        [false, false, true] => &all[2..3],
        [false, false, false] => &[],
    }
}

/// The six position queries (web `position_queries`).
pub const POSITION_QUERIES: &[(&str, &str)] = &[
    ("derivative", "margin"),
    ("derivative", "intraday"),
    ("equity", "cnc"),
    ("equity", "intraday"),
    ("commodity", "margin"),
    ("commodity", "intraday"),
];

/// The segments `POSITION_QUERIES` reads: when none of them could be read
/// and nothing came back, the position book was not read at all.
const POSITION_SEGMENTS: usize = 3;

const EMPTY_BOOK_MARKERS: &[&str] = &[
    "no data",
    "nodata",
    "no_data",
    "no-data",
    "no position",
    "no open position",
    "no record",
    "have any position",
];

/// web `says_no_positions`: an error whose message means an empty book.
pub fn says_no_positions(v: &Value) -> bool {
    [
        "emsg",
        "message",
        "msg",
        "errorMessage",
        "statusMessage",
        "errMsg",
        "description",
        "s",
    ]
    .iter()
    .filter_map(|k| v.get(*k).and_then(Value::as_str))
    .chain(
        v.get("error")
            .and_then(|e| e.get("msg"))
            .and_then(Value::as_str),
    )
    .filter(|s| s.len() <= 2000)
    .any(|s| {
        let l = s.to_ascii_lowercase();
        EMPTY_BOOK_MARKERS.iter().any(|m| l.contains(m))
    })
}

/// Every position row tagged with its query, plus the query segments that
/// could not be read.
pub async fn fetch_positions(
    b: &IndmoneyBroker,
    auth: &AuthToken,
) -> Result<(Vec<Value>, HashSet<&'static str>)> {
    let tok = token(auth)?;
    let mut rows = Vec::new();
    let mut failed = HashSet::new();
    for (seg, prod) in POSITION_QUERIES {
        let r = b
            .send(
                Method::GET,
                "/portfolio/positions",
                &[("segment", seg.to_string()), ("product", prod.to_string())],
                None,
                tok,
            )
            .await;
        let v = match r {
            Ok(r) => match unwrap_account("/portfolio/positions", &r) {
                Ok(v) => v,
                Err(e @ AppError::Auth(_)) => return Err(e),
                Err(_) if says_no_positions(&r.json) => Value::Array(vec![]),
                Err(e) => {
                    tracing::warn!("INDmoney {} {} positions failed: {}", seg, prod, e.code());
                    failed.insert(*seg);
                    continue;
                }
            },
            Err(e) => {
                tracing::warn!("INDmoney {} {} positions failed: {}", seg, prod, e.code());
                failed.insert(*seg);
                continue;
            }
        };
        // A segment answered without a list, or with a row whose net
        // quantity cannot be read, was not read (BR-03).
        let Some(seg_rows) = mapping::rows(&v).filter(|r| r.iter().all(mapping::has_quantity))
        else {
            tracing::warn!("INDmoney {} {} positions were not readable", seg, prod);
            failed.insert(*seg);
            continue;
        };
        for mut p in seg_rows {
            if let Some(o) = p.as_object_mut() {
                o.insert("query_segment".into(), json!(seg));
                o.insert("query_product".into(), json!(prod));
            }
            rows.push(p);
        }
    }
    Ok((rows, failed))
}

/// Attach `last_traded_price` from one batched `/market/quotes/ltp` call
/// (positions carry no live price). Failures leave the rows unpriced.
async fn enrich_ltp(b: &IndmoneyBroker, auth: &AuthToken, rows: &mut [Value]) {
    let mut codes: Vec<Option<String>> = Vec::with_capacity(rows.len());
    for p in rows.iter() {
        let token = text(p, "security_id");
        let code = if mapping::position_qty(p) == 0 || token.is_empty() {
            None
        } else {
            let ex = mapping::position_exchange(b.resolver(), p);
            matches!(ex.as_str(), "NSE" | "BSE" | "NFO" | "BFO" | "MCX")
                .then(|| format!("{}_{}", ex, token))
        };
        codes.push(code);
    }
    let mut unique: Vec<String> = codes.iter().flatten().cloned().collect();
    unique.sort();
    unique.dedup();
    if unique.is_empty() {
        return;
    }
    let quotes = match data::market_call(b, auth, "/market/quotes/ltp", &unique.join(",")).await {
        Ok(v) => v,
        Err(e) => {
            tracing::warn!("Could not price INDmoney positions: {}", e.message());
            return;
        }
    };
    for (p, code) in rows.iter_mut().zip(codes) {
        let Some(code) = code else { continue };
        if let Some(lp) = quotes.get(&code).and_then(|q| q.get("live_price")) {
            if !lp.is_null() {
                if let Some(o) = p.as_object_mut() {
                    o.insert("last_traded_price".into(), lp.clone());
                }
            }
        }
    }
}

/// The position book, and the exchanges of each segment INDmoney did not
/// return: the page shows the other segments' rows alone.
pub async fn get_positions_and_unread(
    b: &IndmoneyBroker,
    auth: &AuthToken,
) -> Result<(Vec<Position>, Vec<&'static str>)> {
    let (mut rows, failed) = fetch_positions(b, auth).await?;
    if failed.len() == POSITION_SEGMENTS && rows.is_empty() {
        return Err(AppError::Broker(
            "INDmoney did not return the position book. Try again shortly.".into(),
        ));
    }
    enrich_ltp(b, auth, &mut rows).await;
    let rows = rows.iter().map(|p| mapping::map_position(b.resolver(), p));
    Ok((rows.collect(), exchanges_of(&failed).to_vec()))
}

/// A position segment as a trader names it.
fn segment_name(segment: &str) -> &'static str {
    match segment {
        "derivative" => "F&O",
        "commodity" => "Commodity",
        _ => "Equity",
    }
}

/// Square off every open position at MARKET (web `close_all_positions`).
/// A segment whose positions could not be read stays in `failed`: its
/// positions may still be open, so close all is never complete while one is
/// unread (BR-03, as Groww's NEW-PAR-01; the default read the other
/// segment alone and reported success).
pub async fn close_all_positions(b: &IndmoneyBroker, auth: &AuthToken) -> Result<CloseAllResult> {
    let (rows, failed) = fetch_positions(b, auth).await?;
    if failed.len() == POSITION_SEGMENTS && rows.is_empty() {
        return Err(AppError::Broker(
            "INDmoney did not return the position book. Try again shortly.".into(),
        ));
    }
    let mut result = CloseAllResult::default();
    let mut unread: Vec<&str> = failed.into_iter().collect();
    unread.sort_unstable();
    for segment in unread {
        let name = segment_name(segment);
        result.failed.push(format!(
            "{} positions: INDmoney did not return them, so any open there were not squared off. Check them on INDmoney.",
            name
        ));
    }
    let positions = rows.iter().map(|p| mapping::map_position(b.resolver(), p));
    for p in positions.filter(|p| p.quantity != 0) {
        let label = format!("{} ({})", p.symbol, p.exchange);
        let req = OrderRequest {
            symbol: p.symbol.clone(),
            exchange: p.exchange.clone(),
            side: if p.quantity > 0 { "SELL" } else { "BUY" }.into(),
            quantity: p.quantity.abs(),
            price: 0.0,
            order_type: PriceType::Market.as_str().into(),
            product: p.product.clone(),
            validity: "DAY".into(),
            trigger_price: None,
            disclosed_quantity: None,
            amo: false,
        };
        let placed = match ResolvedOrder::resolve(&req, b.resolver()) {
            Ok(o) => {
                outcome::placing(async { place_order(b, auth, &o).await.map_err(super::redact) })
                    .await
            }
            Err(e) => Err(e),
        };
        result.record(&label, placed);
    }
    Ok(result)
}

fn segment_of(exchange: Exchange) -> Option<&'static str> {
    match exchange {
        Exchange::Nse | Exchange::Bse => Some("equity"),
        Exchange::Nfo | Exchange::Bfo => Some("derivative"),
        Exchange::Mcx => Some("commodity"),
        _ => None,
    }
}

/// web `get_open_position`: first row whose token (or broker symbol) and
/// resolved exchange match. Like the web, the product is not compared. A
/// read that failed for the symbol's segment is an error, never "flat".
pub async fn get_open_position(
    b: &IndmoneyBroker,
    auth: &AuthToken,
    symbol: &str,
    exchange: Exchange,
    _product: Product,
) -> Result<i64> {
    let row = b.resolver().by_symbol(exchange.as_str(), symbol);
    let target_token = row.as_ref().map(|r| r.token.clone()).unwrap_or_default();
    let brsymbol = row
        .as_ref()
        .map(|r| r.br_symbol().to_string())
        .unwrap_or_else(|| symbol.to_string());
    let (rows, failed) = fetch_positions(b, auth).await?;
    if !failed.is_empty() {
        match segment_of(exchange) {
            Some(seg) if !failed.contains(seg) => {}
            _ => {
                return Err(AppError::Broker(
                    "INDmoney did not return the position book, so the open position is unknown. Try again shortly."
                        .into(),
                ))
            }
        }
    }
    for p in &rows {
        let tok = text(p, "security_id");
        let sym = Some(text(p, "symbol"))
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| text(p, "trading_symbol"));
        let token_match = !target_token.is_empty() && tok == target_token;
        if (token_match || sym == brsymbol)
            && mapping::position_exchange(b.resolver(), p) == exchange.as_str()
        {
            return Ok(mapping::position_qty(p));
        }
    }
    Ok(0)
}

pub async fn get_holdings(b: &IndmoneyBroker, auth: &AuthToken) -> Result<Vec<Holding>> {
    let v = b
        .account_call(Method::GET, "/portfolio/holdings", &[], None, auth)
        .await?;
    Ok(mapping::rows(&v)
        .ok_or_else(|| book_read::unreadable("indmoney", Book::Holdings))?
        .iter()
        .map(|h| mapping::map_holding(b.resolver(), h))
        .collect())
}
