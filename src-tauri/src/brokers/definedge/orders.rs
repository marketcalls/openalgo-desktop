//! Orders and books (web `api/order_api.py`).
//!
//! * place `POST /placeorder` -> `{"status":"SUCCESS","order_id"}` (or the
//!   Noren `stat/norenordno`); a success without an order id leaves the
//!   order unknown (LOG-08).
//! * modify `POST /modify`, cancel `GET /cancel/{orderid}`.
//! * books `GET /orders`, `/trades`, `/positions`, `/holdings`.

use super::mapping::{self, rows};
use super::{broker_error, is_success, text, DefinedgeBroker, DefinedgeSession};
use crate::brokers::common::book_read::{self, Book};
use crate::brokers::common::mapping::{Exchange, Product};
use crate::brokers::common::outcome;
use crate::brokers::common::position_read::unread;
use crate::brokers::types::*;
use crate::error::{AppError, Result};
use reqwest::Method;
use serde_json::Value;

async fn write(
    b: &DefinedgeBroker,
    s: &DefinedgeSession,
    method: Method,
    path: &str,
    body: Option<&Value>,
) -> Result<Value> {
    let url = format!("{}{}", b.urls.trade, path);
    let (status, txt) = b.send(method, &url, &s.api_session_key, body, true).await?;
    if status == reqwest::StatusCode::UNAUTHORIZED || status == reqwest::StatusCode::FORBIDDEN {
        return Err(super::session_expired());
    }
    outcome::note_answer(status.as_u16(), txt.as_bytes());
    match serde_json::from_str::<Value>(&txt) {
        Ok(v) => Ok(v),
        Err(_) => {
            tracing::warn!(
                broker = "definedge",
                status = status.as_u16(),
                "Unreadable order response from Definedge"
            );
            Err(AppError::uncertain(
                "Definedge did not confirm the order request. Check the order book before trying again.",
                None,
            ))
        }
    }
}

pub async fn place_order(
    b: &DefinedgeBroker,
    auth: &AuthToken,
    o: &ResolvedOrder,
) -> Result<OrderResponse> {
    let s = DefinedgeSession::parse(auth)?;
    let body = mapping::place_body(o);
    let v = write(b, &s, Method::POST, "/placeorder", Some(&body)).await?;
    if !is_success(&v) {
        // Only Definedge's explicit failure is a refusal (LOG-08), and
        // never after a server error; a body without one (`{}`) may be a
        // placed order.
        let failed = text(&v, "stat").eq_ignore_ascii_case("not_ok")
            || matches!(
                text(&v, "status").to_ascii_uppercase().as_str(),
                "ERROR" | "FAILURE" | "FAILED"
            )
            || !text(&v, "emsg").is_empty();
        let e = broker_error(&v, "Definedge did not accept the order.");
        if !failed {
            tracing::warn!("Definedge order answer carried neither an id nor a failure");
            return Err(match e {
                AppError::Broker(m) => AppError::uncertain(m, None),
                other => other,
            });
        }
        return Err(outcome::definite(e));
    }
    let id = Some(text(&v, "norenordno"))
        .filter(|x| !x.is_empty())
        .unwrap_or_else(|| text(&v, "order_id"));
    if id.is_empty() {
        // Accepted without an id: the order may exist.
        tracing::warn!("Definedge accepted an order without an id");
        return Err(AppError::uncertain(
            "Definedge accepted the order but returned no order id. Check the order book before placing it again.",
            None,
        ));
    }
    Ok(OrderResponse {
        order_id: id,
        message: None,
    })
}

pub async fn modify_order(
    b: &DefinedgeBroker,
    auth: &AuthToken,
    m: &ResolvedModify,
) -> Result<OrderResponse> {
    let s = DefinedgeSession::parse(auth)?;
    let body = mapping::modify_body(m);
    let v = write(b, &s, Method::POST, "/modify", Some(&body)).await?;
    if !is_success(&v) {
        return Err(broker_error(&v, "Definedge did not accept the change."));
    }
    let id = Some(text(&v, "order_id"))
        .filter(|x| !x.is_empty())
        .or_else(|| Some(text(&v, "norenordno")).filter(|x| !x.is_empty()))
        .unwrap_or_else(|| m.order_id.clone());
    Ok(OrderResponse {
        order_id: id,
        message: None,
    })
}

pub async fn cancel_order(
    b: &DefinedgeBroker,
    auth: &AuthToken,
    order_id: &str,
) -> Result<OrderResponse> {
    let s = DefinedgeSession::parse(auth)?;
    let path = format!("/cancel/{}", urlencoding::encode(order_id));
    let v = write(b, &s, Method::GET, &path, None).await?;
    if text(&v, "status") != "SUCCESS" {
        return Err(broker_error(&v, "Definedge could not cancel the order."));
    }
    Ok(OrderResponse {
        order_id: Some(text(&v, "order_id"))
            .filter(|x| !x.is_empty())
            .unwrap_or_else(|| order_id.to_string()),
        message: None,
    })
}

async fn book(b: &DefinedgeBroker, auth: &AuthToken, path: &str) -> Result<Value> {
    let s = DefinedgeSession::parse(auth)?;
    let v = b.trade_json(&s, Method::GET, path, None).await?;
    let status = text(&v, "status");
    if status == "ERROR" || text(&v, "stat") == "Not_Ok" {
        return Err(broker_error(
            &v,
            "Definedge could not return your account data. Try again shortly.",
        ));
    }
    Ok(v)
}

/// Raw order rows (cancel-all reads the broker statuses).
async fn raw_orders(b: &DefinedgeBroker, auth: &AuthToken) -> Result<Vec<Value>> {
    let v = book(b, auth, "/orders").await?;
    let r = if v.get("orders").is_some() {
        rows(&v, "orders")
    } else {
        rows(&v, "orderbook")
    };
    r.map(<[Value]>::to_vec)
        .ok_or_else(unreadable(Book::Orders))
}

fn unreadable(book: Book) -> impl Fn() -> AppError {
    move || book_read::unreadable("definedge", book)
}

pub async fn get_order_book(b: &DefinedgeBroker, auth: &AuthToken) -> Result<Vec<Order>> {
    let orders = raw_orders(b, auth).await?;
    Ok(orders
        .iter()
        .filter(|o| o.is_object())
        .map(|o| mapping::map_order(o, b.resolver()))
        .collect())
}

pub async fn get_trade_book(b: &DefinedgeBroker, auth: &AuthToken) -> Result<Vec<Trade>> {
    let v = book(b, auth, "/trades").await?;
    Ok(rows(&v, "trades")
        .ok_or_else(unreadable(Book::Trades))?
        .iter()
        .filter(|t| t.is_object())
        .map(|t| mapping::map_trade(t, b.resolver()))
        .collect())
}

pub async fn get_positions(b: &DefinedgeBroker, auth: &AuthToken) -> Result<Vec<Position>> {
    positions_read(b, auth, unreadable(Book::Positions)).await
}

/// The position book (BR-03): its list, every row carrying
/// `net_quantity`, or `unread()`.
async fn positions_read(
    b: &DefinedgeBroker,
    auth: &AuthToken,
    unread: impl Fn() -> AppError,
) -> Result<Vec<Position>> {
    let v = book(b, auth, "/positions").await?;
    let list = rows(&v, "positions").ok_or_else(&unread)?;
    book_read::require_quantities(list, &["net_quantity"], unread)?;
    Ok(list
        .iter()
        .filter(|p| p.is_object())
        .map(|p| mapping::map_position(p, b.resolver()))
        .collect())
}

pub async fn get_holdings(b: &DefinedgeBroker, auth: &AuthToken) -> Result<Vec<Holding>> {
    let v = book(b, auth, "/holdings").await?;
    let list = rows(&v, "holdings").ok_or_else(unreadable(Book::Holdings))?;
    Ok(mapping::map_holdings(list, b.resolver()))
}

/// web `cancel_all_orders_api`: every order whose broker status is in the
/// cancellable set, one cancel each.
pub async fn cancel_all_orders(b: &DefinedgeBroker, auth: &AuthToken) -> Result<CancelAllResult> {
    let orders = raw_orders(b, auth).await?;
    let mut result = CancelAllResult::default();
    for o in orders.iter().filter(|o| mapping::is_cancellable(o)) {
        let id = mapping::order_id(o);
        if id.is_empty() {
            continue;
        }
        match cancel_order(b, auth, &id).await {
            Ok(_) => result.cancelled.push(id),
            Err(e) => {
                tracing::warn!("Cancel of order {} failed: {}", id, e.code());
                result.failed.push(id)
            }
        }
    }
    Ok(result)
}

/// web `get_open_position`: net quantity of the broker symbol on this
/// exchange and product, 0 when flat.
pub async fn get_open_position(
    b: &DefinedgeBroker,
    auth: &AuthToken,
    symbol: &str,
    exchange: Exchange,
    product: Product,
) -> Result<i64> {
    let positions = positions_read(b, auth, || unread("Definedge")).await?;
    Ok(positions
        .iter()
        .find(|p| {
            p.symbol == symbol && p.exchange == exchange.as_str() && p.product == product.as_str()
        })
        .map(|p| i64::from(p.quantity))
        .unwrap_or(0))
}
