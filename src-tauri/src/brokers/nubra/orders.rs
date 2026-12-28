//! Orders and books (web `api/order_api.py`).
//!
//! Writes go to `/sentinel/orders/{create,modify,cancel}` with the item
//! wrapped in `{"orders": [..]}`; success is 200/201 (cancel also 204) and
//! the order id is `orders[0].intentOrderId`. Orders and trades both come
//! from the bucketed `GET /sentinel/orders`.

use super::mapping;
use super::{refused, NubraBroker};
use crate::brokers::common::book_read::{self, Book};
use crate::brokers::common::mapping::{same_product, Exchange, PriceType, Product};
use crate::brokers::common::outcome;
use crate::brokers::common::position_read::unread;
use crate::brokers::types::*;
use crate::error::{AppError, Result};
use reqwest::Method;
use serde_json::{json, Value};

/// The order buckets that hold working orders (web `_WORKING_BUCKETS`).
const WORKING_BUCKETS: &[&str] = &["open", "gtt"];

fn intent_id(v: &Value) -> Option<String> {
    v.get("orders")
        .and_then(|o| o.get(0))
        .and_then(|o| o.get("intentOrderId"))
        .and_then(|x| match x {
            Value::Number(n) => Some(n.to_string()),
            Value::String(s) if !s.trim().is_empty() => Some(s.trim().to_string()),
            _ => None,
        })
}

fn numeric_order_id(order_id: &str) -> Result<i64> {
    order_id.trim().parse::<i64>().map_err(|_| {
        AppError::Validation(format!("Order id {} is not a Nubra order id.", order_id))
    })
}

pub async fn place_order(
    b: &NubraBroker,
    auth: &AuthToken,
    o: &ResolvedOrder,
) -> Result<OrderResponse> {
    let ref_id = mapping::ref_id(o.token()).ok_or_else(|| {
        AppError::Validation(format!(
            "{} on {} has no Nubra instrument id. Download the master contract again.",
            o.symbol, o.exchange
        ))
    })?;
    if matches!(o.pricetype, PriceType::Sl | PriceType::SlM) && mapping::paise(o.trigger_price) == 0
    {
        return Err(AppError::Validation(format!(
            "{} orders need a trigger price for {} on {}.",
            o.pricetype, o.symbol, o.exchange
        )));
    }
    let body = json!({"orders": [mapping::place_item(o, ref_id)]});
    let (status, v) = b
        .api
        .call(Method::POST, "/sentinel/orders/create", auth, Some(&body))
        .await?;
    match intent_id(&v) {
        Some(id) if matches!(status, 200 | 201) => Ok(OrderResponse {
            order_id: id,
            message: None,
        }),
        // A success without an order id, or one whose body could not be
        // read: the order may exist (LOG-08).
        _ if (200..300).contains(&status) => {
            tracing::warn!(status, "Nubra did not return an order id for an order");
            Err(AppError::uncertain(
                "Nubra did not confirm the order. Check the order book before placing it again.",
                None,
            ))
        }
        _ => {
            tracing::warn!(status, "Nubra refused an order");
            // A refusal (LOG-08); a server error leaves it unknown.
            Err(match refused(&v, status) {
                AppError::Broker(m) => outcome::refusal_with_status(status, m),
                other => other,
            })
        }
    }
}

pub async fn modify_order(
    b: &NubraBroker,
    auth: &AuthToken,
    m: &ResolvedModify,
) -> Result<OrderResponse> {
    let id = numeric_order_id(&m.order_id)?;
    let body = json!({"orders": [mapping::modify_item(m, id)]});
    let (status, v) = b
        .api
        .call(Method::POST, "/sentinel/orders/modify", auth, Some(&body))
        .await?;
    if matches!(status, 200 | 201) {
        return Ok(OrderResponse {
            order_id: intent_id(&v).unwrap_or_else(|| m.order_id.clone()),
            message: None,
        });
    }
    tracing::warn!(status, "Nubra refused a modify");
    Err(refused(&v, status))
}

pub async fn cancel_order(
    b: &NubraBroker,
    auth: &AuthToken,
    order_id: &str,
) -> Result<OrderResponse> {
    let id = numeric_order_id(order_id)?;
    let body = json!({"orders": [{"orderId": id}]});
    let (status, v) = b
        .api
        .call(Method::POST, "/sentinel/orders/cancel", auth, Some(&body))
        .await?;
    if matches!(status, 200 | 201 | 204) {
        return Ok(OrderResponse {
            order_id: order_id.to_string(),
            message: None,
        });
    }
    tracing::warn!(status, "Nubra refused a cancel");
    Err(refused(&v, status))
}

/// Raw bucketed order response. BR-03: without its `orders` buckets it is
/// a book that was not read, never an empty one.
async fn raw_orders(b: &NubraBroker, auth: &AuthToken) -> Result<Value> {
    let resp = b.api.get_ok("/sentinel/orders", auth).await?;
    if resp.get("orders").is_some_and(Value::is_object) {
        Ok(resp)
    } else {
        Err(book_read::unreadable("nubra", Book::Orders))
    }
}

pub async fn cancel_all_orders(b: &NubraBroker, auth: &AuthToken) -> Result<CancelAllResult> {
    let resp = raw_orders(b, auth).await?;
    let mut out = CancelAllResult::default();
    for (_, o) in mapping::flatten_buckets(&resp, Some(WORKING_BUCKETS)) {
        let id = match o.get("intentOrderId") {
            Some(Value::Number(n)) => n.to_string(),
            Some(Value::String(s)) if !s.is_empty() => s.clone(),
            _ => continue,
        };
        let cancelled = match b.loop_pacer.acquire().await {
            Ok(()) => cancel_order(b, auth, &id).await,
            Err(e) => Err(e),
        };
        match cancelled {
            Ok(_) => out.cancelled.push(id),
            Err(e @ AppError::Auth(_)) => return Err(e),
            Err(e) => {
                tracing::warn!("Nubra cancel of {} failed: {}", id, e.code());
                out.failed.push(id)
            }
        }
    }
    Ok(out)
}

/// The position answer, read with `unread` when it is not a book (BR-03):
/// its list (`portfolio.positions`, or a bare list) must be there and every
/// row must carry its net quantity (web `extract_positions`; Nubra sends
/// `positions: []` for no positions).
async fn raw_positions(
    b: &NubraBroker,
    auth: &AuthToken,
    unread: impl Fn() -> AppError,
) -> Result<Value> {
    let resp = b.api.get_ok("/sentinel/portfolio/positions", auth).await?;
    let rows = resp
        .as_array()
        .or_else(|| resp.get("portfolio")?.get("positions")?.as_array())
        .ok_or_else(&unread)?;
    let net = |p: &Value| {
        book_read::quantity(p, "netQty")
            .or_else(|| book_read::quantity(p, "netQuantity"))
            .is_some()
    };
    if !rows.iter().all(net) {
        tracing::warn!("A Nubra position row without its net quantity");
        return Err(unread());
    }
    Ok(resp)
}

pub async fn close_all_positions(b: &NubraBroker, auth: &AuthToken) -> Result<CloseAllResult> {
    let resp = raw_positions(b, auth, || unread("Nubra")).await?;
    let symbols = b.resolver().clone();
    let mut out = CloseAllResult::default();
    for p in mapping::positions_list(&resp) {
        let net = mapping::position_net_qty(&p);
        if net == 0 {
            continue;
        }
        let (symbol, exchange) = mapping::resolve_position(&symbols, &p);
        let label = format!("{} ({})", symbol, exchange);
        let req = OrderRequest {
            symbol: symbol.clone(),
            exchange: exchange.clone(),
            side: if net > 0 { "SELL" } else { "BUY" }.to_string(),
            quantity: i32::try_from(net.abs()).unwrap_or(i32::MAX),
            price: 0.0,
            order_type: "MARKET".to_string(),
            product: mapping::product_from(
                p.get("deliveryType").and_then(Value::as_str).unwrap_or(""),
            )
            .to_string(),
            validity: "DAY".to_string(),
            trigger_price: None,
            disclosed_quantity: None,
            amo: false,
        };
        let outcome = match ResolvedOrder::resolve(&req, &symbols) {
            // The pacer's refusal comes inside the placement: never sent,
            // so a definite refusal (BRL-05).
            Ok(order) => {
                crate::brokers::common::outcome::placing(async {
                    b.loop_pacer.acquire().await?;
                    place_order(b, auth, &order).await
                })
                .await
            }
            Err(e) => Err(e),
        };
        out.record(&label, outcome);
    }
    Ok(out)
}

pub async fn get_open_position(
    b: &NubraBroker,
    auth: &AuthToken,
    symbol: &str,
    exchange: Exchange,
    product: Product,
) -> Result<i64> {
    let resp = raw_positions(b, auth, || unread("Nubra")).await?;
    let symbols = b.resolver();
    for p in mapping::positions_list(&resp) {
        let (s, e) = mapping::resolve_position(symbols, &p);
        let prod =
            mapping::product_from(p.get("deliveryType").and_then(Value::as_str).unwrap_or(""));
        // The web compares the words, and so finds no NRML position: Nubra's
        // own word for it is CNC.
        let same = same_product(exchange.as_str(), &prod, product.as_str());
        if s == symbol && e == exchange.as_str() && same {
            return Ok(mapping::position_net_qty(&p));
        }
    }
    Ok(0)
}

pub async fn get_order_book(b: &NubraBroker, auth: &AuthToken) -> Result<Vec<Order>> {
    let resp = raw_orders(b, auth).await?;
    Ok(mapping::order_book(&resp, b.resolver()))
}

pub async fn get_trade_book(b: &NubraBroker, auth: &AuthToken) -> Result<Vec<Trade>> {
    let resp = raw_orders(b, auth).await?;
    Ok(mapping::trade_book(&resp, b.resolver()))
}

pub async fn orders_as_proof(b: &NubraBroker, auth: &AuthToken) -> Result<Proof<TaggedOrder>> {
    let resp = raw_orders(b, auth).await?;
    Ok(mapping::orders_as_proof(&resp, b.resolver()))
}

pub async fn trades_as_proof(b: &NubraBroker, auth: &AuthToken) -> Result<Proof<Trade>> {
    let resp = raw_orders(b, auth).await?;
    Ok(mapping::trades_as_proof(&resp, b.resolver()))
}

pub async fn get_positions(b: &NubraBroker, auth: &AuthToken) -> Result<Vec<Position>> {
    let resp = raw_positions(b, auth, || book_read::unreadable("nubra", Book::Positions)).await?;
    Ok(mapping::positions(&resp, b.resolver()))
}

pub async fn get_holdings(b: &NubraBroker, auth: &AuthToken) -> Result<Vec<Holding>> {
    let resp = b.api.get_ok("/sentinel/portfolio/holdings", auth).await?;
    // BR-03: without its holdings list the answer is not a book.
    if !resp
        .get("portfolio")
        .and_then(|p| p.get("holdings"))
        .is_some_and(Value::is_array)
    {
        return Err(book_read::unreadable("nubra", Book::Holdings));
    }
    Ok(mapping::holdings(&resp, b.resolver()))
}
