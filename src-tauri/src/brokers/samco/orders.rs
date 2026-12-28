//! Orders and books (web `api/order_api.py`).

use super::mapping::{self, text, Resolved};
use super::{data, is_success, samco_error, SamcoBroker};
use crate::brokers::common::book_read::{self, Book};
use crate::brokers::common::http;
use crate::brokers::common::mapping::{Exchange, PriceType, Product};
use crate::brokers::common::outcome;
use crate::brokers::common::position_read::{says_no_positions, unread, unread_unless};
use crate::brokers::types::*;
use crate::error::{AppError, Result};
use reqwest::Method;
use serde_json::Value;

/// The prices of an order to place or modify, before market price
/// protection.
struct OrderPrices<'a> {
    key: &'a QuoteKey,
    instrument_tick: f64,
    pricetype: PriceType,
    action: crate::brokers::common::mapping::Action,
    price: f64,
    trigger_price: f64,
}

/// MPP for MARKET / SL-M, fetching the LTP for a MARKET order.
async fn resolve(b: &SamcoBroker, auth: &AuthToken, o: OrderPrices<'_>) -> Result<Resolved> {
    let OrderPrices {
        key,
        instrument_tick,
        pricetype,
        action,
        price,
        trigger_price,
    } = o;
    let ltp = if pricetype == PriceType::Market {
        match data::get_quote(b, auth, key).await {
            Ok(q) => Some(q.ltp),
            Err(e) => {
                tracing::warn!(
                    "Samco quote for market price protection failed: {}",
                    e.code()
                );
                return Err(AppError::Broker(format!(
                    "MARKET order failed: the live price of {} could not be read, so a protected price could not be set. Try again, or place a LIMIT order.",
                    key.symbol
                )));
            }
        }
    } else {
        None
    };
    mapping::resolve_order_type(
        pricetype,
        action,
        &key.symbol,
        price,
        trigger_price,
        Some(instrument_tick),
        ltp,
    )
    .map_err(AppError::Validation)
}

pub async fn place_order(
    b: &SamcoBroker,
    auth: &AuthToken,
    o: &ResolvedOrder,
) -> Result<OrderResponse> {
    let key = QuoteKey::new(o.exchange.as_str(), &o.symbol);
    // The price-protection quote comes before the order is sent: its
    // failure is "not placed", and a server error it meets never counts
    // against the order's own answer (LOG-08).
    let r = outcome::before_send(resolve(
        b,
        auth,
        OrderPrices {
            key: &key,
            instrument_tick: o.instrument.tick_size,
            pricetype: o.pricetype,
            action: o.action,
            price: o.price,
            trigger_price: o.trigger_price,
        },
    ))
    .await?;
    let body = mapping::place_body(o, &r);
    // Orders take their own turn (RATE-03); refused before sending past it.
    b.order_pacer.acquire().await?;
    let (status, v) = b
        .send(Method::POST, "/order/placeOrder", auth, Some(&body))
        .await?;
    // `send` reads an empty or unreadable body as `{}`.
    let blank = v.as_object().is_some_and(|m| m.is_empty());
    if is_success(&v) || (blank && !status.is_client_error()) {
        let id = text(v.get("orderNumber"));
        if !id.is_empty() {
            return Ok(OrderResponse {
                order_id: id,
                message: None,
            });
        }
        // A success without an order number, or an answer that could not
        // be read: the order may exist.
        tracing::warn!(
            status = status.as_u16(),
            "Samco did not return an order number for an order"
        );
        return Err(AppError::uncertain(
            "Samco did not confirm the order. Check the order book before placing it again.",
            None,
        ));
    }
    tracing::warn!(status = status.as_u16(), "Samco refused an order");
    // Only Samco's explicit `Failure` is a refusal (LOG-08); a 2xx without
    // it (`null`, another shape) and a 5xx leave the order unknown.
    let failed = v
        .get("status")
        .and_then(Value::as_str)
        .is_some_and(|s| s.trim().eq_ignore_ascii_case("failure"));
    Err(outcome::not_accepted_err(
        status.as_u16(),
        failed,
        samco_error(status, &v, "Samco did not accept the order."),
    ))
}

pub async fn modify_order(
    b: &SamcoBroker,
    auth: &AuthToken,
    m: &ResolvedModify,
) -> Result<OrderResponse> {
    let key = QuoteKey::new(m.exchange.as_str(), &m.symbol);
    let r = resolve(
        b,
        auth,
        OrderPrices {
            key: &key,
            instrument_tick: m.instrument.tick_size,
            pricetype: m.pricetype,
            action: m.action,
            price: m.price,
            trigger_price: m.trigger_price,
        },
    )
    .await?;
    let body = mapping::modify_body(m, &r);
    let path = format!("/order/modifyOrder/{}", super::url_quote(m.order_id.trim()));
    b.order_pacer.acquire().await?;
    let (status, v) = b.send(Method::PUT, &path, auth, Some(&body)).await?;
    if is_success(&v) {
        // The documented key is `orderNumber`; the actual body says
        // `ordernumber`. Fall back to the id we were given.
        let id = [text(v.get("orderNumber")), text(v.get("ordernumber"))]
            .into_iter()
            .find(|s| !s.is_empty())
            .unwrap_or_else(|| m.order_id.clone());
        return Ok(OrderResponse {
            order_id: id,
            message: None,
        });
    }
    Err(samco_error(status, &v, "Failed to modify order"))
}

pub async fn cancel_order(
    b: &SamcoBroker,
    auth: &AuthToken,
    order_id: &str,
) -> Result<OrderResponse> {
    let path = format!(
        "/order/cancelOrder?orderNumber={}",
        super::url_quote(order_id.trim())
    );
    b.order_pacer.acquire().await?;
    let (status, v) = b.send(Method::DELETE, &path, auth, None).await?;
    if is_success(&v) {
        return Ok(OrderResponse {
            order_id: order_id.to_string(),
            message: None,
        });
    }
    Err(samco_error(status, &v, "Failed to cancel order"))
}

/// A `Failure` answer whose short `statusMessage` says the book is empty
/// (`position_read` phrases, or "no order" for the order book). Anything
/// else, including an empty or unreadable body, is not an empty book.
fn says_empty_book(v: &Value) -> bool {
    if says_no_positions(v, &["statusMessage"]) {
        return true;
    }
    let msg = text(v.get("statusMessage"));
    msg.chars().count() <= 200 && msg.to_ascii_lowercase().contains("no order")
}

/// Book reads (BR-02): a confirmed `Success`, the details array itself, or
/// a `Failure` that says the book is empty; anything else (an empty or
/// non-JSON body, an error page, another `Failure`) is an error, never an
/// empty book.
fn book_or_error(status: reqwest::StatusCode, v: Value, key: &str) -> Result<Value> {
    // BR-03: a server error is no answer, and a `Success` without its list
    // is a book that was not read; every position carries `netQuantity`.
    if status.is_server_error() {
        return Err(http::server_error("samco", status));
    }
    if let Some(rows) = v.get(key).and_then(Value::as_array) {
        if key == "positionDetails" {
            let unread = || book_read::unreadable("samco", Book::Positions);
            book_read::require_quantities(rows, &["netQuantity"], unread)?;
        }
        return Ok(v);
    }
    if says_empty_book(&v) {
        return Ok(Value::Null);
    }
    tracing::warn!(
        status = status.as_u16(),
        "Samco book not confirmed: {}",
        text(v.get("statusMessage"))
    );
    Err(samco_error(status, &v, "Samco could not load this book."))
}

pub async fn get_order_book(b: &SamcoBroker, auth: &AuthToken) -> Result<Vec<Order>> {
    let (status, v) = b.send(Method::GET, "/order/orderBook", auth, None).await?;
    let v = book_or_error(status, v, "orderBookDetails")?;
    Ok(mapping::order_book(&v, b.resolver()))
}

pub async fn get_trade_book(b: &SamcoBroker, auth: &AuthToken) -> Result<Vec<Trade>> {
    let (status, v) = b.send(Method::GET, "/trade/tradeBook", auth, None).await?;
    let v = book_or_error(status, v, "tradeBookDetails")?;
    Ok(mapping::trade_book(&v, b.resolver()))
}

async fn raw_positions(
    b: &SamcoBroker,
    auth: &AuthToken,
    kind: &str,
) -> Result<(reqwest::StatusCode, Value)> {
    b.send(
        Method::GET,
        &format!("/position/getPositions?positionType={}", kind),
        auth,
        None,
    )
    .await
}

/// The position book is the DAY book (web `get_positions` default).
pub async fn get_positions(b: &SamcoBroker, auth: &AuthToken) -> Result<Vec<Position>> {
    Ok(get_positions_and_unread(b, auth).await?.0)
}

/// The position book, and every exchange when Samco did not confirm it.
pub async fn get_positions_and_unread(
    b: &SamcoBroker,
    auth: &AuthToken,
) -> Result<(Vec<Position>, Vec<&'static str>)> {
    let (rows, confirmed) = position_book(b, auth, "DAY").await?;
    Ok((rows, unread_unless(confirmed)))
}

/// One of Samco's two position books, and whether Samco confirmed it: it can
/// send a list, empty or not, with a "Failure" beside it.
async fn position_book(
    b: &SamcoBroker,
    auth: &AuthToken,
    kind: &str,
) -> Result<(Vec<Position>, bool)> {
    let (status, v) = raw_positions(b, auth, kind).await?;
    let confirmed = positions_ok(&v) || says_no_positions(&v, &["statusMessage"]);
    let v = book_or_error(status, v, "positionDetails")?;
    Ok((mapping::positions(&v, b.resolver()), confirmed))
}

fn same_position(a: &Position, b: &Position) -> bool {
    a.symbol == b.symbol && a.exchange == b.exchange && a.product == b.product
}

/// Whether the two books state a position differently of which something was
/// carried over. Samco does not say whether the DAY book counts that part: one
/// carried over and sold today can be a short position there and none at all
/// in the NET book.
fn disputed(day: &Position, net: &Position) -> bool {
    let carried = [net.quantity, net.overnight_quantity, day.overnight_quantity];
    day.quantity != net.quantity && carried.iter().any(|q| *q != 0)
}

/// The DAY book, and the positions carried over from an earlier day, which
/// only the NET book lists (web `_collect_open_positions`). Delivery shares of
/// an earlier day are holdings.
///
/// Such a position is as large as the NET book says only while the contract
/// was not traded today. When it was, when the order book does not say, or
/// when the two books state a position differently, nobody knows what is open:
/// it is left out and its exchange counts as not read, so that no exit is sent
/// for what is gone. The web goes by the DAY book there.
pub async fn get_held_positions(
    b: &SamcoBroker,
    auth: &AuthToken,
) -> Result<(Vec<Position>, Vec<&'static str>)> {
    let (day, net) = tokio::join!(position_book(b, auth, "DAY"), position_book(b, auth, "NET"));
    let (mut day, day_read) = day?;
    let (net, net_read) = net.unwrap_or_else(|e| {
        tracing::warn!("Samco NET positions failed: {}", e.code());
        (Vec::new(), false)
    });
    if !(day_read && net_read) {
        // Nothing to hold a position against of which a part was carried over.
        day.retain(|d| d.overnight_quantity == 0);
        return Ok((day, unread_unless(false)));
    }
    let (both, mut carried): (Vec<_>, Vec<_>) = net
        .into_iter()
        .filter(|n| n.product != Product::Cnc.as_str())
        .partition(|n| day.iter().any(|d| same_position(d, n)));
    let clear = |d: &Position| !both.iter().any(|n| same_position(d, n) && disputed(d, n));
    let (mut held, mut unknown): (Vec<_>, Vec<_>) = day.into_iter().partition(clear);
    carried.retain(|p| p.quantity != 0);
    if !carried.is_empty() {
        let orders = get_order_book(b, auth).await;
        if let Err(e) = &orders {
            tracing::warn!("Samco order book failed: {}", e.code());
        }
        for p in carried {
            let of_it = |o: &Order| {
                o.symbol == p.symbol && o.exchange == p.exchange && o.product == p.product
            };
            let traded = |o: &Order| o.filled_quantity > 0 && of_it(o);
            let untouched = orders.as_ref().is_ok_and(|o| !o.iter().any(traded));
            if untouched {
                held.push(p);
            } else {
                unknown.push(p);
            }
        }
    }
    let exchange = |p: &Position| p.exchange.parse::<Exchange>().ok().map(Exchange::as_str);
    Ok((held, unknown.iter().filter_map(exchange).collect()))
}

pub async fn get_holdings(b: &SamcoBroker, auth: &AuthToken) -> Result<Vec<Holding>> {
    let (status, v) = b
        .send(Method::GET, "/holding/getHoldings", auth, None)
        .await?;
    let v = book_or_error(status, v, "holdingDetails")?;
    Ok(mapping::holdings(&v, b.resolver()))
}

/// web `cancel_all_orders_api`: every order whose raw status is open,
/// pending or trigger pending. BR-02: an order book Samco did not confirm
/// is an error, never "nothing to cancel" (the web returns no orders and
/// reports success): only a `Success` with the order list, or a `Failure`
/// that says the book is empty, is read; an expired session keeps its
/// sign-in message.
pub async fn cancel_all_orders(b: &SamcoBroker, auth: &AuthToken) -> Result<CancelAllResult> {
    let (status, v) = b.send(Method::GET, "/order/orderBook", auth, None).await?;
    // A server error is no answer, whatever its body says (BR-03).
    let answered = !status.is_server_error();
    let mut result = CancelAllResult::default();
    let orders: Vec<Value> = match v.get("orderBookDetails") {
        Some(Value::Array(a)) if answered && is_success(&v) => a.clone(),
        _ if answered && !is_success(&v) && says_empty_book(&v) => Vec::new(),
        _ => {
            tracing::error!(
                status = status.as_u16(),
                "Samco order book not confirmed for cancel all: {}",
                text(v.get("statusMessage"))
            );
            return Err(match samco_error(status, &v, "") {
                e @ AppError::Auth(_) => e,
                _ => AppError::Broker(
                    "Samco could not load the order book, so no order was cancelled. Check your orders on Samco and try again."
                        .into(),
                ),
            });
        }
    };
    let ids: Vec<String> = orders
        .iter()
        .filter(|o| {
            matches!(
                text(o.get("orderStatus")).to_ascii_lowercase().as_str(),
                "open" | "pending" | "trigger pending"
            )
        })
        .map(|o| text(o.get("orderNumber")))
        .filter(|id| !id.trim().is_empty())
        .collect();
    for id in ids {
        match cancel_order(b, auth, &id).await {
            Ok(_) => result.cancelled.push(id),
            Err(e) => {
                tracing::warn!("Samco cancel of order {} failed: {}", id, e.code());
                result.failed.push(id);
            }
        }
    }
    Ok(result)
}

/// web `_collect_open_positions`: DAY then NET, deduplicated on
/// (tradingSymbol, exchange, productCode) with DAY winning. Returns the
/// books that could not be read.
pub async fn collect_open_positions(
    b: &SamcoBroker,
    auth: &AuthToken,
) -> (Vec<Value>, Vec<&'static str>) {
    let mut merged: Vec<Value> = Vec::new();
    let mut seen = std::collections::HashSet::new();
    let mut failed = Vec::new();
    for kind in ["DAY", "NET"] {
        // BR-03: a confirmed book carries its list, and every row its
        // `netQuantity`; a server error is no answer.
        let read = |s: reqwest::StatusCode, v: &Value| {
            !s.is_server_error()
                && is_success(v)
                && v.get("positionDetails")
                    .and_then(Value::as_array)
                    .is_some_and(|rows| {
                        rows.iter()
                            .all(|p| book_read::quantity(p, "netQuantity").is_some())
                    })
        };
        let v = match raw_positions(b, auth, kind).await {
            Ok((s, v)) if read(s, &v) => v,
            Ok(_) => {
                tracing::warn!("Samco {} positions could not be read", kind);
                failed.push(kind);
                continue;
            }
            Err(e) => {
                tracing::warn!("Samco {} positions failed: {}", kind, e.code());
                failed.push(kind);
                continue;
            }
        };
        for p in v
            .get("positionDetails")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default()
        {
            let k = (
                text(p.get("tradingSymbol")),
                text(p.get("exchange")),
                text(p.get("productCode")),
            );
            if seen.insert(k) {
                merged.push(p);
            }
        }
    }
    (merged, failed)
}

/// web `close_all_positions`: refuse when either book is unreadable, then
/// one MARKET exit per open position.
pub async fn close_all_positions(b: &SamcoBroker, auth: &AuthToken) -> Result<CloseAllResult> {
    let (positions, failed_types) = collect_open_positions(b, auth).await;
    if !failed_types.is_empty() {
        return Err(AppError::Broker(format!(
            "Could not read the {} position book, so positions may remain open. No square-off was attempted. Please retry.",
            failed_types.join(" and ")
        )));
    }
    let mut result = CloseAllResult::default();
    for p in positions {
        let net = mapping::signed_net(&p);
        if net == 0 {
            continue;
        }
        let (symbol, exchange) = mapping::oa_symbol(
            b.resolver(),
            &text(p.get("tradingSymbol")),
            &text(p.get("exchange")),
        );
        let label = format!("{} ({})", symbol, exchange);
        let req = OrderRequest {
            symbol,
            exchange,
            // A long (BUY) position is closed with a SELL and vice versa.
            side: if text(p.get("transactionType")) == "SELL" {
                "BUY"
            } else {
                "SELL"
            }
            .into(),
            quantity: net.unsigned_abs() as i32,
            price: 0.0,
            order_type: "MARKET".into(),
            product: mapping::reverse_product(&text(p.get("productCode"))).into(),
            validity: "DAY".into(),
            trigger_price: None,
            disclosed_quantity: None,
            amo: false,
        };
        let outcome = match ResolvedOrder::resolve(&req, b.resolver()) {
            Ok(o) => crate::brokers::common::outcome::placing(place_order(b, auth, &o)).await,
            Err(e) => Err(e),
        };
        result.record(&label, outcome);
    }
    Ok(result)
}

/// web `_position_book_ok`: Samco says `status` "Success" for a read that
/// worked and "Failure" otherwise; an empty body is not a read.
pub fn positions_ok(v: &Value) -> bool {
    v.get("status")
        .and_then(Value::as_str)
        .is_some_and(|s| s.eq_ignore_ascii_case("success"))
}

/// web `get_open_position`: the DAY book row with the same trading symbol,
/// exchange and product, signed by `transactionType`. A book Samco did not
/// confirm refuses the order unless its `statusMessage` says the book is
/// empty (web `read_position_book`, #2116).
pub async fn get_open_position(
    b: &SamcoBroker,
    auth: &AuthToken,
    symbol: &str,
    exchange: Exchange,
    product: Product,
) -> Result<i64> {
    let br = b
        .resolver()
        .br_symbol(symbol, exchange.as_str())
        .unwrap_or_else(|| symbol.to_string());
    let (status, v) = raw_positions(b, auth, "DAY").await?;
    if status.is_server_error() {
        return Err(http::server_error("samco", status));
    }
    if !positions_ok(&v) {
        if says_no_positions(&v, &["statusMessage"]) {
            return Ok(0);
        }
        // Never report flat on a book we could not read (web #2116): an
        // expired session keeps its own sign-in message.
        tracing::error!(
            "Samco position book not confirmed: {}",
            text(v.get("statusMessage"))
        );
        return Err(match samco_error(status, &v, "") {
            e @ AppError::Auth(_) => e,
            _ => unread("Samco"),
        });
    }
    // BR-03: a confirmed book carries its list, and every row its quantity.
    let rows = v
        .get("positionDetails")
        .and_then(Value::as_array)
        .ok_or_else(|| unread("Samco"))?;
    book_read::require_quantities(rows, &["netQuantity"], || unread("Samco"))?;
    Ok(rows
        .iter()
        .find(|p| {
            text(p.get("tradingSymbol")) == br
                && mapping::oa_exchange(&text(p.get("exchange"))) == exchange.as_str()
                && text(p.get("productCode")) == product.as_str()
        })
        .map(mapping::signed_net)
        .unwrap_or(0))
}
