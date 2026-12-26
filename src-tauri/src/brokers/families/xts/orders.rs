//! Orders and books (web `api/order_api.py`).
//!
//! Corrections the audit asks for over the Python: cancel and modify
//! succeed on `type == "success"` (the Python checks a `status` key XTS
//! never sends), and the open-position lookup uses the XTS shape (done by
//! the trait default over the normalised position book).

use super::mapping;
use super::protection;
use super::XtsBroker;
use crate::brokers::common::book_read::{self, Book};
use crate::brokers::common::mpp::OrderTerms;
use crate::brokers::common::outcome;
use crate::brokers::common::position_read::unread;
use crate::brokers::types::*;
use crate::error::{AppError, Result};
use chrono::Utc;
use reqwest::Method;
use serde_json::Value;
use std::time::Duration;

fn result(v: &Value) -> &Value {
    v.get("result").unwrap_or(&Value::Null)
}

pub(crate) async fn place_order(
    b: &XtsBroker,
    auth: &AuthToken,
    order: &ResolvedOrder,
) -> Result<OrderResponse> {
    let not_tradable = || {
        AppError::Validation(format!(
            "{} orders cannot be placed on {} with {}.",
            order.symbol, order.exchange, b.cfg.name
        ))
    };
    if mapping::segment(order.exchange).is_none() {
        return Err(not_tradable());
    }
    let priced = protection::price(b, auth, &OrderTerms::from(order)).await?;
    let tag = outcome::new_client_tag();
    let payload = mapping::place_payload(order, priced, &tag).ok_or_else(not_tradable)?;
    place_tagged(b, auth, &payload, &tag).await
}

/// How long an order whose answer was lost on the way back is looked for in
/// the order book by its tag, without sending it again.
pub(crate) const RECOVERY_WINDOW: Duration = Duration::from_secs(2);

/// Symphony's documented rate for the order book (`GET /orders`; "Orderbook /
/// Order History" in its API documents, read 2026-12-24). The lookups of all
/// lost answers share it: read faster, most reads are refused, the trader's
/// own order book and the reconciler's among them.
pub(crate) const ORDER_BOOK_READS_PER_SECOND: f64 = 1.0;

/// Place `payload`, which carries `tag`. One sent whose answer was lost is
/// looked for in the order book (`lost_orders`), never sent again; not found, it
/// stays uncertain with its tag for the order reconciler
/// (marketcalls/openalgo-desktop#250; the web looks for none).
async fn place_tagged(
    b: &XtsBroker,
    auth: &AuthToken,
    payload: &Value,
    tag: &str,
) -> Result<OrderResponse> {
    b.sent_orders.sending(tag, payload, Utc::now());
    let placed = match place_raw(b, auth, payload).await {
        Err(e) if outcome::unanswered(&e) => {
            let read_book = || async {
                b.lookup_pacer.acquire().await?;
                get_order_book_tagged(b, auth).await
            };
            outcome::recover_by_tag(b.cfg.name, tag, b.recovery_window, read_book)
                .await
                .map(|order_id| OrderResponse {
                    order_id,
                    message: None,
                })
                .ok_or(e)
        }
        other => other,
    };
    let placed = outcome::with_client_tag(placed, tag);
    b.sent_orders.answered(tag, &placed, Utc::now());
    placed
}

async fn place_raw(b: &XtsBroker, auth: &AuthToken, payload: &Value) -> Result<OrderResponse> {
    let v = b
        .interactive(Method::POST, "/orders", auth, Some(payload))
        .await?;
    let id = mapping::order_id(result(&v).get("AppOrderID"));
    if id.is_empty() {
        // Accepted without an id: the order may exist (LOG-08).
        tracing::warn!(broker = b.cfg.id, "Order accepted without an order id");
        return Err(AppError::uncertain(
            format!(
                "{} accepted the order but returned no order id. Check the order book before placing it again.",
                b.cfg.name
            ),
            None,
        ));
    }
    Ok(OrderResponse {
        order_id: id,
        message: Some(mapping::error_text(&v)).filter(|m| !m.is_empty()),
    })
}

pub(crate) async fn modify_order(
    b: &XtsBroker,
    auth: &AuthToken,
    m: &ResolvedModify,
) -> Result<OrderResponse> {
    let priced = protection::price(b, auth, &OrderTerms::from(m)).await?;
    let v = b
        .interactive(
            Method::PUT,
            "/orders",
            auth,
            Some(&mapping::modify_payload(m, priced)),
        )
        .await?;
    let id = mapping::order_id(result(&v).get("AppOrderID"));
    Ok(OrderResponse {
        order_id: if id.is_empty() {
            m.order_id.clone()
        } else {
            id
        },
        message: None,
    })
}

pub(crate) async fn cancel_order(
    b: &XtsBroker,
    auth: &AuthToken,
    order_id: &str,
) -> Result<OrderResponse> {
    let id = order_id.trim();
    if id.is_empty() || !id.chars().all(|c| c.is_ascii_digit()) {
        return Err(AppError::Validation(format!(
            "{} is not a valid order id.",
            order_id
        )));
    }
    let path = format!("/orders?appOrderID={}", id);
    b.interactive(Method::DELETE, &path, auth, None).await?;
    Ok(OrderResponse {
        order_id: id.to_string(),
        message: None,
    })
}

/// web `close_all_positions`: one MARKET order per open position, using the
/// position's own segment, instrument id and product, priced on a member
/// with price protection (`protection::square_off`).
pub(crate) async fn close_all_positions(b: &XtsBroker, auth: &AuthToken) -> Result<CloseAllResult> {
    let v = b
        .interactive(
            Method::GET,
            "/portfolio/positions?dayOrNet=NetWise",
            auth,
            None,
        )
        .await?;
    let rows = mapping::position_list(result(&v)).ok_or_else(|| unread(b.cfg.name))?;
    let mut out = CloseAllResult::default();
    for p in rows {
        let qty = mapping::f(p, "Quantity") as i64;
        if qty == 0 {
            continue;
        }
        let segment = mapping::s(p, "ExchangeSegment");
        let Some(instrument) = mapping::position_instrument(p).cloned() else {
            out.failed
                .push(format!("{}: position has no instrument id", segment));
            continue;
        };
        let product = mapping::s(p, "ProductType");
        let token = match &instrument {
            Value::String(s) => s.clone(),
            other => other.to_string(),
        };
        let priced =
            protection::square_off(b, auth, &segment, &token, mapping::exit_action(qty)).await;
        let tag = outcome::new_client_tag();
        let payload = mapping::exit_payload(&segment, &instrument, &product, qty, priced, &tag);
        let label = {
            let ex = mapping::oa_exchange(&segment);
            let sym = b
                .resolver()
                .by_token(&ex, &token)
                .map(|r| r.symbol)
                .unwrap_or_else(|| mapping::s(p, "TradingSymbol"));
            format!("{} ({})", sym, ex)
        };
        // The pacer's refusal comes inside the placement: never sent, so a
        // definite refusal (BRL-05).
        let placed = outcome::placing(async {
            b.order_pacer.acquire().await?;
            place_tagged(b, auth, &payload, &tag).await
        })
        .await;
        out.record(&label, placed);
    }
    Ok(out)
}

/// `result` when it is a list: XTS sends `[]` for an empty book, so any
/// other `result` is a book that was not read (BR-03).
fn result_list<'a>(b: &XtsBroker, v: &'a Value, book: Book) -> Result<&'a Value> {
    let r = result(v);
    if r.is_array() {
        Ok(r)
    } else {
        Err(book_read::unreadable(b.cfg.id, book))
    }
}

pub(crate) async fn get_order_book(b: &XtsBroker, auth: &AuthToken) -> Result<Vec<Order>> {
    let v = b.interactive(Method::GET, "/orders", auth, None).await?;
    Ok(mapping::orders(
        result_list(b, &v, Book::Orders)?,
        b.resolver(),
        &b.cfg.hooks,
    ))
}

/// The order book with the tag each order was sent with and whose order each
/// row is (`lost_orders`): the lost-answer lookup's and the order
/// reconciler's.
pub(crate) async fn get_order_book_tagged(
    b: &XtsBroker,
    auth: &AuthToken,
) -> Result<Vec<TaggedOrder>> {
    let v = b.interactive(Method::GET, "/orders", auth, None).await?;
    let rows = result_list(b, &v, Book::Orders)?;
    let returns_tags = b.cfg.hooks.returns_order_tags;
    let judged = b.sent_orders.judge(rows, returns_tags, Utc::now());
    Ok(mapping::orders(rows, b.resolver(), &b.cfg.hooks)
        .into_iter()
        .zip(judged)
        .map(|(order, (client_tag, standing))| TaggedOrder {
            order,
            client_tag,
            standing,
            still_working: false,
        })
        .collect())
}

/// Cancel every order still working, one paced cancel each. Which ones the
/// member picks from its own order book (`mapping::cancellable`): for
/// 5paisa XTS what XTS calls working (web #2504), for the others what
/// their book reads as open or trigger pending, as the trait's default.
pub(crate) async fn cancel_all_orders(b: &XtsBroker, auth: &AuthToken) -> Result<CancelAllResult> {
    let v = b.interactive(Method::GET, "/orders", auth, None).await?;
    let rows = result_list(b, &v, Book::Orders)?
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or_default();
    let mut out = CancelAllResult::default();
    for row in rows
        .iter()
        .filter(|r| r.is_object() && mapping::cancellable(r, &b.cfg.hooks))
    {
        let id = mapping::order_id(row.get("AppOrderID"));
        let cancelled = async {
            b.order_pacer.acquire().await?;
            cancel_order(b, auth, &id).await
        }
        .await;
        match cancelled {
            Ok(_) => out.cancelled.push(id),
            Err(e) => {
                tracing::warn!(
                    broker = b.cfg.id,
                    "Cancel of order {} failed: {}",
                    id,
                    e.code()
                );
                out.failed.push(id);
            }
        }
    }
    Ok(out)
}

pub(crate) async fn get_trade_book(b: &XtsBroker, auth: &AuthToken) -> Result<Vec<Trade>> {
    let v = b
        .interactive(Method::GET, "/orders/trades", auth, None)
        .await?;
    Ok(mapping::trades(
        result_list(b, &v, Book::Trades)?,
        b.resolver(),
        &b.cfg.hooks,
    ))
}

pub(crate) async fn get_positions(b: &XtsBroker, auth: &AuthToken) -> Result<Vec<Position>> {
    let v = b
        .interactive(
            Method::GET,
            "/portfolio/positions?dayOrNet=NetWise",
            auth,
            None,
        )
        .await?;
    let rows = mapping::position_list(result(&v))
        .ok_or_else(|| book_read::unreadable(b.cfg.id, Book::Positions))?;
    Ok(mapping::positions(rows, b.resolver()))
}

/// web rmoney `get_open_position` (openalgo#2292): the position matched by
/// its instrument, not its name. A book that cannot be read refuses the
/// smart order instead of reading as flat (web #2116).
pub(crate) async fn get_open_position(
    b: &XtsBroker,
    auth: &AuthToken,
    symbol: &str,
    exchange: &str,
    product: &str,
) -> Result<i64> {
    let v = b
        .interactive(
            Method::GET,
            "/portfolio/positions?dayOrNet=NetWise",
            auth,
            None,
        )
        .await?;
    let rows = mapping::position_list(result(&v)).ok_or_else(|| unread(b.cfg.name))?;
    Ok(mapping::open_position(
        rows,
        b.resolver(),
        symbol,
        exchange,
        product,
    ))
}

pub(crate) async fn get_holdings(b: &XtsBroker, auth: &AuthToken) -> Result<Vec<Holding>> {
    let v = b
        .interactive(Method::GET, "/portfolio/holdings", auth, None)
        .await?;
    mapping::holdings(result(&v), b.resolver())
        .ok_or_else(|| book_read::unreadable(b.cfg.id, Book::Holdings))
}
