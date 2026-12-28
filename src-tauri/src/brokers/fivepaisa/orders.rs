//! Orders and books (web `api/order_api.py`).

use super::mapping::{self, int, text};
use super::{session, FivepaisaBroker, Session};
use crate::brokers::common::book_read::{self, Book};
use crate::brokers::common::mapping::{Exchange, PriceType, Product};
use crate::brokers::common::mpp::{instrument_type_from_symbol, protected_price};
use crate::brokers::common::position_read::{says_no_positions, unread, unread_unless};
use crate::brokers::types::*;
use crate::error::{AppError, Result};
use serde_json::{json, Value};
use std::time::Duration;

pub const PLACE: &str = "/VendorsAPI/Service1.svc/V1/PlaceOrderRequest";
pub const MODIFY: &str = "/VendorsAPI/Service1.svc/V1/ModifyOrderRequest";
pub const CANCEL: &str = "/VendorsAPI/Service1.svc/V1/CancelOrderRequest";
pub const ORDER_BOOK: &str = "/VendorsAPI/Service1.svc/V3/OrderBook";
pub const TRADE_BOOK: &str = "/VendorsAPI/Service1.svc/V1/TradeBook";
pub const POSITIONS: &str = "/VendorsAPI/Service1.svc/V2/NetPositionNetWise";
pub const HOLDINGS: &str = "/VendorsAPI/Service1.svc/V3/Holding";

/// web: the positions endpoint needs a 60 s timeout and up to 3 attempts.
const POSITIONS_TIMEOUT: Duration = Duration::from_secs(60);
const POSITIONS_ATTEMPTS: u32 = 3;

fn client_body(s: &Session) -> Value {
    json!({"ClientCode": s.client_code})
}

/// A book's rows (BR-03): the list at `body.<key>`, or an empty book when
/// 5 Paisa's message says there is no data (web `read_position_book`);
/// anything else is a book that was not read, never an empty one. Every
/// row must carry each of `quantities`.
fn book_rows(
    v: &Value,
    key: &str,
    quantities: &[&str],
    unread: impl Fn() -> AppError,
) -> Result<Vec<Value>> {
    match v
        .get("body")
        .and_then(|b| b.get(key))
        .and_then(Value::as_array)
    {
        Some(rows) => {
            book_read::require_quantities(rows, quantities, unread)?;
            Ok(rows.clone())
        }
        None if says_no_positions(v, &["head.statusDescription", "body.Message"]) => Ok(Vec::new()),
        None => Err(unread()),
    }
}

fn unreadable(book: Book) -> impl Fn() -> AppError {
    move || book_read::unreadable("fivepaisa", book)
}

pub(crate) async fn order_book_raw(b: &FivepaisaBroker, s: &Session) -> Result<Vec<Value>> {
    let v = b.post(ORDER_BOOK, client_body(s), s).await?;
    book_rows(&v, "OrderBookDetail", &[], unreadable(Book::Orders))
}

/// The net position answer; a timeout is retried, other failures surface.
async fn positions_answer(b: &FivepaisaBroker, s: &Session) -> Result<Value> {
    let mut attempt = 0;
    loop {
        attempt += 1;
        match b
            .post_with(POSITIONS, client_body(s), s, POSITIONS_TIMEOUT)
            .await
        {
            Ok(v) => return Ok(v),
            Err(AppError::Http(e)) if e.is_timeout() && attempt < POSITIONS_ATTEMPTS => {
                tracing::debug!(broker = "fivepaisa", "Positions timed out, retrying");
            }
            Err(e) => return Err(e),
        }
    }
}

/// The net position rows an answer shows (the Positions page and the
/// funds).
pub(crate) async fn positions_raw(b: &FivepaisaBroker, s: &Session) -> Result<Vec<Value>> {
    shown_positions(&positions_answer(b, s).await?)
}

fn shown_positions(v: &Value) -> Result<Vec<Value>> {
    let unread = unreadable(Book::Positions);
    book_rows(v, "NetPositionDetail", &["NetQty"], unread)
}

/// web `_position_book_ok`: 5 Paisa confirms a read with rows, or with a
/// "Success" head and `body.Status` 0.
pub fn positions_ok(v: &Value) -> bool {
    let Some(body) = v.get("body").filter(|b| b.is_object()) else {
        return false;
    };
    if body
        .get("NetPositionDetail")
        .and_then(Value::as_array)
        .is_some_and(|rows| !rows.is_empty())
    {
        return true;
    }
    if v.get("head")
        .and_then(|h| h.get("statusDescription"))
        .and_then(Value::as_str)
        != Some("Success")
    {
        return false;
    }
    // Python `int(body.get("Status", 0)) == 0`.
    match body.get("Status") {
        None => true,
        Some(Value::Number(n)) => n.as_f64().is_some_and(|f| f.trunc() == 0.0),
        Some(Value::String(t)) => t.trim().parse::<i64>() == Ok(0),
        Some(Value::Bool(b)) => !*b,
        Some(_) => false,
    }
}

/// The rows for a smart order: a read 5 Paisa did not confirm refuses the
/// order instead of reading as flat, unless its message says the book is
/// empty (web `read_position_book` with `head.statusDescription` and
/// `body.Message`).
pub(crate) async fn positions_strict(b: &FivepaisaBroker, s: &Session) -> Result<Vec<Value>> {
    strict_rows(&positions_answer(b, s).await?)
}

/// Whether 5 Paisa says that it read the book, or that it is empty.
fn confirmed(v: &Value) -> bool {
    positions_ok(v) || says_no_positions(v, &["head.statusDescription", "body.Message"])
}

/// The decision of `positions_strict` on one answer.
pub fn strict_rows(v: &Value) -> Result<Vec<Value>> {
    if confirmed(v) {
        return book_rows(v, "NetPositionDetail", &["NetQty"], || unread("5 Paisa"));
    }
    // Read outside the macro: `tracing::error!` brings its own `Value`
    // trait into scope around its arguments.
    let head = v
        .get("head")
        .and_then(|h| h.get("statusDescription"))
        .and_then(Value::as_str)
        .unwrap_or("");
    tracing::error!(
        broker = "fivepaisa",
        "Position book not confirmed: {}",
        head
    );
    Err(unread("5 Paisa"))
}

/// LIMIT price for a MARKET order: the LTP plus/minus the MPP slab, rounded
/// to the tick (5paisa refuses plain market orders from API keys). Falls
/// back to the request price when no LTP is available, like the web.
/// Read before the order is sent: a server error on the quote never counts
/// against the order's own answer (review P2-3).
async fn market_price(b: &FivepaisaBroker, auth: &AuthToken, o: &ResolvedOrder) -> Result<f64> {
    let key = QuoteKey::new(o.exchange.as_str(), o.symbol.clone());
    match crate::brokers::common::outcome::before_send(super::data::get_quote(b, auth, &key)).await
    {
        Ok(q) if q.ltp > 0.0 => {
            let tick = (o.instrument.tick_size > 0.0).then_some(o.instrument.tick_size);
            protected_price(
                q.ltp,
                o.action,
                instrument_type_from_symbol(&o.symbol),
                tick,
            )
        }
        Ok(_) => {
            tracing::warn!(
                broker = "fivepaisa",
                "No LTP for {} on {}; MARKET order sent at the request price",
                o.symbol,
                o.exchange
            );
            Ok(o.price)
        }
        Err(e) => {
            tracing::warn!(
                broker = "fivepaisa",
                "Quote for MARKET protection failed ({}); sent at the request price",
                e.code()
            );
            Ok(o.price)
        }
    }
}

/// The price 5paisa receives for this order.
pub(crate) async fn order_price(
    b: &FivepaisaBroker,
    auth: &AuthToken,
    o: &ResolvedOrder,
) -> Result<f64> {
    match o.pricetype {
        PriceType::Market => market_price(b, auth, o).await,
        PriceType::SlM if o.trigger_price > 0.0 => mapping::slm_protected_price(
            &o.symbol,
            o.action,
            o.trigger_price,
            o.instrument.tick_size,
        ),
        _ => Ok(o.price),
    }
}

pub async fn place_order(
    b: &FivepaisaBroker,
    auth: &AuthToken,
    o: &ResolvedOrder,
) -> Result<OrderResponse> {
    let s = session(auth)?;
    let price = order_price(b, auth, o).await?;
    let body = mapping::place_body(o, price);
    let v = b.post_order(PLACE, body, &s).await?;
    match mapping::placed_order_id(&v) {
        Ok(id) => Ok(OrderResponse {
            order_id: id,
            message: None,
        }),
        Err(_) if mapping::accepted_without_id(&v) => {
            // Success without an order id: the order may exist (LOG-08).
            tracing::warn!(
                broker = "fivepaisa",
                "5paisa accepted an order without an order id"
            );
            Err(AppError::uncertain(
                "5paisa accepted the order but returned no order id. Check the order book before placing it again.",
                None,
            ))
        }
        Err(reason) if mapping::explicit_failure(&v) => {
            tracing::warn!(
                broker = "fivepaisa",
                "5paisa rejected the order: {}",
                reason
            );
            // 5paisa's explicit failure (LOG-08).
            Err(crate::brokers::common::outcome::refusal(reason))
        }
        Err(reason) => {
            // Neither an order id nor a failure (a missing `Status`, `{}`):
            // the order may exist (LOG-08).
            tracing::warn!(
                broker = "fivepaisa",
                "5paisa order answer carried neither an order id nor a failure: {}",
                reason
            );
            Err(AppError::uncertain(
                "5paisa did not confirm the order. Check the order book before placing it again.",
                None,
            ))
        }
    }
}

pub async fn modify_order(
    b: &FivepaisaBroker,
    auth: &AuthToken,
    m: &ResolvedModify,
) -> Result<OrderResponse> {
    let s = session(auth)?;
    let book = order_book_raw(b, &s).await?;
    let Some(row) = book.iter().find(|r| text(r, "BrokerOrderId") == m.order_id) else {
        return Err(AppError::NotFound(format!(
            "Order {} not found in order book",
            m.order_id
        )));
    };
    let exch_id = text(row, "ExchOrderID");
    if exch_id.is_empty() {
        return Err(AppError::Broker(
            "Exchange Order ID not found for this order".into(),
        ));
    }
    let v = b
        .post_order(MODIFY, mapping::modify_body(m, &exch_id), &s)
        .await?;
    let head_status = v.get("head").map(|h| text(h, "status")).unwrap_or_default();
    if head_status == "0" {
        let id = v
            .get("body")
            .map(|bd| text(bd, "BrokerOrderID"))
            .filter(|x| !x.is_empty())
            .unwrap_or_else(|| m.order_id.clone());
        Ok(OrderResponse {
            order_id: id,
            message: None,
        })
    } else {
        let msg = v
            .get("head")
            .map(|h| text(h, "statusDescription"))
            .filter(|x| !x.is_empty())
            .unwrap_or_else(|| "Failed to modify order".into());
        Err(AppError::Broker(msg))
    }
}

pub async fn cancel_order(
    b: &FivepaisaBroker,
    auth: &AuthToken,
    order_id: &str,
) -> Result<OrderResponse> {
    let s = session(auth)?;
    let book = order_book_raw(b, &s).await?;
    cancel_in_book(b, &s, &book, order_id).await
}

async fn cancel_in_book(
    b: &FivepaisaBroker,
    s: &Session,
    book: &[Value],
    order_id: &str,
) -> Result<OrderResponse> {
    let Some(row) = book
        .iter()
        .find(|r| text(r, "ExchOrderID") == order_id || text(r, "BrokerOrderId") == order_id)
    else {
        return Err(AppError::NotFound(format!("Order not found: {}", order_id)));
    };
    let exch_id = text(row, "ExchOrderID");
    if text(row, "OrderStatus") == "Pending" && exch_id.is_empty() {
        return Err(AppError::Broker(
            "Order is still pending at broker level. Cannot cancel until it reaches exchange."
                .into(),
        ));
    }
    let v = b
        .post_order(CANCEL, json!({"ExchOrderID": exch_id}), s)
        .await?;
    if super::head_success(&v) {
        Ok(OrderResponse {
            order_id: order_id.to_string(),
            message: Some("Order cancelled successfully".into()),
        })
    } else {
        let m = v
            .get("body")
            .map(|bd| text(bd, "Message"))
            .filter(|x| !x.is_empty())
            .unwrap_or_else(|| "Failed to cancel order".into());
        Err(AppError::Broker(m))
    }
}

/// web `cancel_all_orders_api`: rows whose raw status is `Pending` or
/// `Modified`, cancelled by broker order id.
pub async fn cancel_all_orders(b: &FivepaisaBroker, auth: &AuthToken) -> Result<CancelAllResult> {
    let s = session(auth)?;
    let book = order_book_raw(b, &s).await?;
    let mut out = CancelAllResult::default();
    for row in book
        .iter()
        .filter(|r| matches!(text(r, "OrderStatus").as_str(), "Pending" | "Modified"))
    {
        let id = text(row, "BrokerOrderId");
        match cancel_in_book(b, &s, &book, &id).await {
            Ok(_) => out.cancelled.push(id),
            Err(e) => {
                tracing::warn!(
                    broker = "fivepaisa",
                    "Cancel of {} failed: {}",
                    id,
                    e.code()
                );
                out.failed.push(id);
            }
        }
    }
    Ok(out)
}

/// web `close_all_positions`: a MARKET order against each non-zero row.
pub async fn close_all_positions(b: &FivepaisaBroker, auth: &AuthToken) -> Result<CloseAllResult> {
    let s = session(auth)?;
    let rows = positions_strict(b, &s).await?;
    let mut out = CloseAllResult::default();
    for row in rows {
        let net = int(&row, "NetQty");
        if net == 0 {
            continue;
        }
        let Some(exchange) =
            mapping::reverse_exchange(&text(&row, "Exch"), &text(&row, "ExchType"))
        else {
            continue;
        };
        let token = text(&row, "ScripCode");
        let label_symbol = b
            .resolver()
            .by_token(exchange, &token)
            .map(|r| r.symbol)
            .unwrap_or_else(|| text(&row, "ScripName"));
        let label = format!("{} ({})", label_symbol, exchange);
        let req = OrderRequest {
            symbol: label_symbol.clone(),
            exchange: exchange.to_string(),
            side: if net > 0 { "SELL" } else { "BUY" }.into(),
            quantity: net.unsigned_abs() as i32,
            price: 0.0,
            order_type: "MARKET".into(),
            product: mapping::reverse_product(&text(&row, "OrderFor"), exchange),
            validity: "DAY".into(),
            trigger_price: None,
            disclosed_quantity: None,
            amo: false,
        };
        let outcome = match ResolvedOrder::resolve(&req, b.resolver()) {
            Ok(o) => crate::brokers::common::outcome::placing(place_order(b, auth, &o)).await,
            Err(e) => Err(e),
        };
        out.record(&label, outcome);
    }
    Ok(out)
}

/// web `get_open_position`: match scrip code, exchange pair and the
/// `OrderFor` product code. A failed read is an error, not "flat".
pub async fn get_open_position(
    b: &FivepaisaBroker,
    auth: &AuthToken,
    symbol: &str,
    exchange: Exchange,
    product: Product,
) -> Result<i64> {
    let s = session(auth)?;
    let ex = exchange.as_str();
    let token = b
        .resolver()
        .token(symbol, ex)
        .ok_or_else(|| mapping::unknown_symbol(symbol, ex))?;
    let rows = positions_strict(b, &s).await?;
    let (ec, et, pc) = (
        mapping::exch_code(ex),
        mapping::exch_type(ex),
        mapping::product_code(product),
    );
    Ok(rows
        .iter()
        .find(|r| {
            text(r, "ScripCode") == token
                && text(r, "Exch") == ec
                && text(r, "ExchType") == et
                && text(r, "OrderFor") == pc
        })
        .map(|r| int(r, "NetQty"))
        .unwrap_or(0))
}

pub async fn get_order_book(b: &FivepaisaBroker, auth: &AuthToken) -> Result<Vec<Order>> {
    let s = session(auth)?;
    let rows = order_book_raw(b, &s).await?;
    Ok(rows
        .iter()
        .map(|r| mapping::to_order(b.resolver(), r))
        .collect())
}

/// The order book for the order reconciler: 5paisa shows a refused
/// cancel or change as the order's status (`TaggedOrder::still_working`).
pub(crate) async fn get_order_book_tagged(
    b: &FivepaisaBroker,
    auth: &AuthToken,
) -> Result<Vec<TaggedOrder>> {
    let s = session(auth)?;
    let rows = order_book_raw(b, &s).await?;
    let row =
        |r| TaggedOrder::shown_as(mapping::to_order(b.resolver(), r), &text(r, "OrderStatus"));
    Ok(rows.iter().map(row).collect())
}

pub async fn get_trade_book(b: &FivepaisaBroker, auth: &AuthToken) -> Result<Vec<Trade>> {
    let rows = trade_book_raw(b, auth).await?;
    let rows = rows.iter().map(|r| mapping::to_trade(b.resolver(), r));
    Ok(rows.collect())
}

async fn trade_book_raw(b: &FivepaisaBroker, auth: &AuthToken) -> Result<Vec<Value>> {
    let s = session(auth)?;
    let v = b.post(TRADE_BOOK, client_body(&s), &s).await?;
    book_rows(&v, "TradeBookDetail", &[], unreadable(Book::Trades))
}

pub(crate) async fn orders_as_proof(
    b: &FivepaisaBroker,
    auth: &AuthToken,
) -> Result<Proof<TaggedOrder>> {
    let rows = order_book_raw(b, &session(auth)?).await?;
    let rows = rows.iter().map(|r| mapping::order_told(b.resolver(), r));
    Ok(rows.collect::<Vec<_>>().into())
}

pub(crate) async fn trades_as_proof(b: &FivepaisaBroker, auth: &AuthToken) -> Result<Proof<Trade>> {
    let rows = trade_book_raw(b, auth).await?;
    let rows = rows.iter().map(|r| mapping::trade_told(b.resolver(), r));
    Ok(rows.collect::<Vec<_>>().into())
}

pub async fn get_positions(b: &FivepaisaBroker, auth: &AuthToken) -> Result<Vec<Position>> {
    Ok(get_positions_and_unread(b, auth).await?.0)
}

/// The position book, and every exchange when 5 Paisa sent an empty list
/// without confirming the read: the page shows such an answer as empty.
pub async fn get_positions_and_unread(
    b: &FivepaisaBroker,
    auth: &AuthToken,
) -> Result<(Vec<Position>, Vec<&'static str>)> {
    let s = session(auth)?;
    let v = positions_answer(b, &s).await?;
    let rows = shown_positions(&v)?;
    let rows = rows.iter().map(|r| mapping::to_position(b.resolver(), r));
    Ok((rows.collect(), unread_unless(confirmed(&v))))
}

pub async fn get_holdings(b: &FivepaisaBroker, auth: &AuthToken) -> Result<Vec<Holding>> {
    let s = session(auth)?;
    let v = b.post(HOLDINGS, client_body(&s), &s).await?;
    Ok(book_rows(&v, "Data", &[], unreadable(Book::Holdings))?
        .iter()
        .map(|r| mapping::to_holding(b.resolver(), r))
        .collect())
}
