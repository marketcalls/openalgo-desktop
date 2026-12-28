//! Orders and books (web `api/order_api.py`).
//!
//! Place, modify and cancel are not rate limited (AliceBlue does not limit
//! them); every book read draws on the 1800-per-15-minutes budget.

use super::mapping::{self, s};
use super::{broker_error, status_ok, text, AliceBlueBroker};
use crate::brokers::common::book_read;
use crate::brokers::common::http;
use crate::brokers::common::mapping::{Exchange, OrderStatus, PriceType, Product};
use crate::brokers::common::position_read::unread_unless;
use crate::brokers::types::*;
use crate::error::{AppError, Result};
use reqwest::{Method, StatusCode};
use serde_json::{json, Value};

pub const PLACE: &str = "/open-api/od/v1/orders/placeorder";
pub const MODIFY: &str = "/open-api/od/v1/orders/modify";
pub const CANCEL: &str = "/open-api/od/v1/orders/cancel";
pub const ORDER_BOOK: &str = "/open-api/od/v1/orders/book";
pub const TRADE_BOOK: &str = "/open-api/od/v1/orders/trades";
pub const POSITIONS: &str = "/open-api/od/v1/positions";
pub const HOLDINGS: &str = "/open-api/od/v1/holdings/CNC";

/// Which book a refusal came from: decides whether AliceBlue's answer
/// means "empty" (web `get_order_book` / `get_trade_book` /
/// `get_positions` / `get_holdings`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Book {
    Orders,
    /// Cancel all (BR-02): only AliceBlue's own "no orders" answer (EC916)
    /// is an empty book; "Failed to retrieve" (EC915) is a failed read.
    OrdersStrict,
    Trades,
    /// The Positions page (`strict=False`).
    Positions,
    /// The smart-order read (`strict=True`), close all, and whether the
    /// book was read at all: a failed read is an error.
    PositionsStrict,
    Holdings,
}

/// Whether a non-`Ok` answer with this message is the broker's way of
/// saying the book is empty. The web matches the message text; AliceBlue
/// also answers with the bare code, so the codes of the same sentences
/// count too.
pub fn means_empty(book: Book, message: &str) -> bool {
    let lower = message.to_ascii_lowercase();
    let has = |code: &str| message.contains(code);
    match book {
        Book::Orders => {
            message.contains("Failed to retrieve")
                || lower.contains("no orders")
                || has("EC915")
                || has("EC916")
        }
        Book::OrdersStrict => {
            (lower.contains("no orders") || has("EC916"))
                && !has("EC915")
                && !message.contains("Failed to retrieve")
        }
        Book::Trades => {
            message.contains("No trades")
                || lower.contains("not found")
                || has("EC926")
                || has("EC927")
        }
        Book::Positions => {
            message.contains("No position")
                || lower.contains("not found")
                || message.contains("Failed to retrieve")
                || has("EC919")
                || has("EC920")
        }
        // "Not found" said of the user or the session is no answer about the
        // positions.
        Book::PositionsStrict => {
            let nothing_there = ["position", "data", "record"]
                .iter()
                .any(|what| lower.contains(what));
            (message.contains("No position")
                || (lower.contains("not found") && nothing_there)
                || has("EC920"))
                && !has("EC919")
                && !message.contains("Failed to retrieve")
        }
        Book::Holdings => {
            message.contains("No holding")
                || lower.contains("not found")
                || message.contains("Failed to retrieve")
                || has("EC921")
                || has("EC922")
        }
    }
}

fn unreadable() -> AppError {
    AppError::Broker("AliceBlue could not return the book. Try again shortly.".into())
}

/// Rows of a book, or empty when AliceBlue says there are none.
pub async fn read_book(
    b: &AliceBlueBroker,
    auth: &AuthToken,
    path: &str,
    book: Book,
) -> Result<Vec<Value>> {
    let (status, v) = answer(b, auth, path).await?;
    book_rows(status, &v, book)
}

/// AliceBlue's answer to a book request; a server error is no answer.
async fn answer(b: &AliceBlueBroker, auth: &AuthToken, path: &str) -> Result<(StatusCode, Value)> {
    let (status, v) = b.call(Method::GET, path, auth, None, true).await?;
    if status.is_server_error() {
        return Err(http::server_error("aliceblue", status));
    }
    Ok((status, v))
}

/// The rows `book` reads in an answer (`read_book`).
fn book_rows(status: StatusCode, v: &Value, book: Book) -> Result<Vec<Value>> {
    if status_ok(v) {
        // BR-03: an `Ok` without its rows (or with rows of another type) is
        // a book that was not read, for every reader; a position whose
        // `netQuantity` cannot be read is not flat.
        return match v.get("result") {
            Some(Value::Array(rows)) => {
                if matches!(book, Book::Positions | Book::PositionsStrict) {
                    book_read::require_quantities(rows, &["netQuantity"], unreadable)?;
                }
                Ok(rows.clone())
            }
            Some(Value::Null) => Ok(Vec::new()),
            _ => {
                tracing::warn!("AliceBlue answered Ok without the book's rows");
                Err(unreadable())
            }
        };
    }
    let msg = text(v.get("message"));
    // A request AliceBlue refused is no answer about the positions, though
    // its text reads "not found" (web `_REQUEST_FAILURE_PREFIXES`).
    let answered = status.is_success() || book != Book::PositionsStrict;
    if answered && means_empty(book, &msg) {
        tracing::debug!("AliceBlue reports an empty book: {}", msg);
        return Ok(Vec::new());
    }
    tracing::warn!("AliceBlue book read refused: {}", mapping::describe(&msg));
    Err(broker_error(
        v,
        "AliceBlue could not return the book. Try again shortly.",
    ))
}

pub async fn place_order(
    b: &AliceBlueBroker,
    auth: &AuthToken,
    o: &ResolvedOrder,
) -> Result<OrderResponse> {
    let body = json!([mapping::place_payload(o)]);
    let (status, v) = b
        .call(Method::POST, PLACE, auth, Some(&body), false)
        .await?;
    if !status_ok(&v) {
        tracing::warn!(
            "AliceBlue refused an order: {}",
            mapping::describe(&s(&v, "message"))
        );
        // Only a status that says not ok is a refusal; a 2xx without one
        // (`{}`) may be a placed order (LOG-08).
        let st = s(&v, "status");
        let failed = !st.is_empty() && !st.eq_ignore_ascii_case("ok");
        return Err(crate::brokers::common::outcome::not_accepted_err(
            status.as_u16(),
            failed,
            broker_error(&v, "AliceBlue did not accept the order."),
        ));
    }
    let first = v
        .get("result")
        .and_then(Value::as_array)
        .and_then(|a| a.first())
        .cloned()
        .unwrap_or(Value::Null);
    let order_id = s(&first, "brokerOrderId");
    let result_status = s(&first, "status");
    if !result_status.is_empty() && result_status != "Ok" && order_id.is_empty() {
        tracing::warn!(
            "AliceBlue refused an order ({}): {}",
            result_status,
            mapping::describe(&s(&first, "message"))
        );
        return Err(crate::brokers::common::outcome::definite(broker_error(
            &first,
            "AliceBlue did not accept the order.",
        )));
    }
    if order_id.is_empty() {
        return Err(AppError::uncertain(
            "AliceBlue accepted the request but returned no order id. Check the order book before retrying.",
            None,
        ));
    }
    Ok(OrderResponse {
        order_id,
        message: None,
    })
}

pub async fn modify_order(
    b: &AliceBlueBroker,
    auth: &AuthToken,
    m: &ResolvedModify,
) -> Result<OrderResponse> {
    let body = mapping::modify_payload(m);
    let (_, v) = b
        .call(Method::POST, MODIFY, auth, Some(&body), false)
        .await?;
    if !status_ok(&v) {
        return Err(broker_error(&v, "Failed to modify order"));
    }
    let id = v
        .get("result")
        .and_then(Value::as_array)
        .and_then(|a| a.first())
        .map(|r| s(r, "brokerOrderId"))
        .filter(|id| !id.is_empty())
        .unwrap_or_else(|| m.order_id.clone());
    Ok(OrderResponse {
        order_id: id,
        message: None,
    })
}

pub async fn cancel_order(
    b: &AliceBlueBroker,
    auth: &AuthToken,
    order_id: &str,
) -> Result<OrderResponse> {
    let body = json!({ "brokerOrderId": order_id });
    let (_, v) = b
        .call(Method::POST, CANCEL, auth, Some(&body), false)
        .await?;
    if !status_ok(&v) {
        return Err(broker_error(&v, "Failed to cancel order"));
    }
    let id = v
        .get("result")
        .and_then(Value::as_array)
        .and_then(|a| a.first())
        .map(|r| s(r, "brokerOrderId"))
        .filter(|id| !id.is_empty())
        .unwrap_or_else(|| order_id.to_string());
    Ok(OrderResponse {
        order_id: id,
        message: None,
    })
}

pub async fn get_order_book(b: &AliceBlueBroker, auth: &AuthToken) -> Result<Vec<Order>> {
    let rows = read_book(b, auth, ORDER_BOOK, Book::Orders).await?;
    Ok(rows
        .iter()
        .map(|r| mapping::order_from(r, &b.symbols))
        .collect())
}

pub async fn get_trade_book(b: &AliceBlueBroker, auth: &AuthToken) -> Result<Vec<Trade>> {
    let rows = read_book(b, auth, TRADE_BOOK, Book::Trades).await?;
    Ok(rows
        .iter()
        .map(|r| mapping::trade_from(r, &b.symbols))
        .collect())
}

pub async fn get_positions(b: &AliceBlueBroker, auth: &AuthToken) -> Result<Vec<Position>> {
    positions(b, auth, Book::Positions).await
}

/// The position book, and every exchange when AliceBlue's answer shows an
/// empty book without saying that it is one: "Failed to retrieve the
/// position book" (EC919) is a read that failed.
pub async fn get_positions_and_unread(
    b: &AliceBlueBroker,
    auth: &AuthToken,
) -> Result<(Vec<Position>, Vec<&'static str>)> {
    let (status, v) = answer(b, auth, POSITIONS).await?;
    let rows = book_rows(status, &v, Book::Positions)?;
    let confirmed = book_rows(status, &v, Book::PositionsStrict).is_ok();
    Ok((position_rows(b, &rows), unread_unless(confirmed)))
}

async fn positions(b: &AliceBlueBroker, auth: &AuthToken, book: Book) -> Result<Vec<Position>> {
    let rows = read_book(b, auth, POSITIONS, book).await?;
    Ok(position_rows(b, &rows))
}

fn position_rows(b: &AliceBlueBroker, rows: &[Value]) -> Vec<Position> {
    rows.iter()
        .map(|r| mapping::position_from(r, &b.symbols))
        .collect()
}

pub async fn get_holdings(b: &AliceBlueBroker, auth: &AuthToken) -> Result<Vec<Holding>> {
    let rows = read_book(b, auth, HOLDINGS, Book::Holdings).await?;
    Ok(rows
        .iter()
        .filter_map(|r| mapping::holding_from(r, &b.symbols))
        .collect())
}

/// web `get_open_position`: the strict read, so a failed position book
/// is an error rather than a flat position.
pub async fn get_open_position(
    b: &AliceBlueBroker,
    auth: &AuthToken,
    symbol: &str,
    exchange: Exchange,
    product: Product,
) -> Result<i64> {
    let book = positions(b, auth, Book::PositionsStrict).await?;
    Ok(book
        .iter()
        .find(|p| {
            p.symbol == symbol && p.exchange == exchange.as_str() && p.product == product.as_str()
        })
        .map(|p| i64::from(p.quantity))
        .unwrap_or(0))
}

/// web `cancel_all_orders_api`, with BR-02: an order book that could not be
/// read is an error, never "nothing to cancel" (the web reports success
/// with no orders). Only AliceBlue's own "no orders" answer is empty.
pub async fn cancel_all_orders(b: &AliceBlueBroker, auth: &AuthToken) -> Result<CancelAllResult> {
    let book: Vec<Order> = match read_book(b, auth, ORDER_BOOK, Book::OrdersStrict).await {
        Ok(rows) => rows
            .iter()
            .map(|r| mapping::order_from(r, &b.symbols))
            .collect(),
        Err(e @ AppError::Auth(_)) => return Err(e),
        Err(e) => {
            tracing::warn!(
                "AliceBlue order book unavailable for cancel-all: {}",
                e.code()
            );
            return Err(AppError::Broker(
                "AliceBlue could not load the order book, so no order was cancelled. Check your orders on AliceBlue and try again."
                    .into(),
            ));
        }
    };
    let mut out = CancelAllResult::default();
    for o in book {
        let pending = o
            .status
            .parse::<OrderStatus>()
            .map(OrderStatus::is_pending)
            .unwrap_or(false);
        if !pending {
            continue;
        }
        match cancel_order(b, auth, &o.order_id).await {
            Ok(_) => out.cancelled.push(o.order_id),
            Err(e) => {
                tracing::warn!("Cancel of order {} failed: {}", o.order_id, e.code());
                out.failed.push(o.order_id)
            }
        }
    }
    Ok(out)
}

/// web `close_all_positions`: one MARKET exit per open position, product
/// from the position. BR-02: the book is read strictly, so one that could
/// not be read is an error, never "no positions" (the web closes nothing
/// and reports success).
pub async fn close_all_positions(b: &AliceBlueBroker, auth: &AuthToken) -> Result<CloseAllResult> {
    let book = match positions(b, auth, Book::PositionsStrict).await {
        Ok(book) => book,
        Err(e @ AppError::Auth(_)) => return Err(e),
        Err(e) => {
            tracing::warn!(
                "AliceBlue position book unavailable for close-all: {}",
                e.code()
            );
            return Err(AppError::Broker(
                "AliceBlue could not load your positions, so no position was closed. Check your positions on AliceBlue and try again."
                    .into(),
            ));
        }
    };
    let mut out = CloseAllResult::default();
    for p in book.into_iter().filter(|p| p.quantity != 0) {
        let label = format!("{} ({})", p.symbol, p.exchange);
        let req = OrderRequest {
            symbol: p.symbol.clone(),
            exchange: p.exchange.clone(),
            side: if p.quantity > 0 { "SELL" } else { "BUY" }.to_string(),
            quantity: p.quantity.abs(),
            price: 0.0,
            order_type: PriceType::Market.as_str().to_string(),
            product: p.product.clone(),
            validity: "DAY".to_string(),
            trigger_price: None,
            disclosed_quantity: None,
            amo: false,
        };
        let outcome = match ResolvedOrder::resolve(&req, &b.symbols) {
            Ok(order) => {
                crate::brokers::common::outcome::placing(place_order(b, auth, &order)).await
            }
            Err(e) => Err(e),
        };
        out.record(&label, outcome);
    }
    Ok(out)
}
