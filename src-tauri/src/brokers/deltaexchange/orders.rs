//! Orders, books and leverage (web `api/order_api.py`).

use super::mapping::{
    self, DeltaFill, DeltaOrder, DeltaPosition, RawPosition, WalletBalance, EXCHANGE,
};
use super::DeltaBroker;
use crate::brokers::common::book_read::{self, Book};
use crate::brokers::common::book_span::Span;
use crate::brokers::common::mapping::{Action, Exchange, PriceType, Product, Validity};
use crate::brokers::common::position_read::unread;
use crate::brokers::types::*;
use crate::error::{AppError, Result};
use reqwest::Method;
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::HashSet;

#[derive(Deserialize)]
struct Placed {
    #[serde(
        default,
        deserialize_with = "crate::brokers::common::de::string_lenient"
    )]
    id: String,
    #[serde(
        default,
        deserialize_with = "crate::brokers::common::de::string_lenient"
    )]
    product_id: String,
}

/// `POST /v2/orders` with an exact size. Returns the composite order id.
pub async fn place_order(
    b: &DeltaBroker,
    auth: &AuthToken,
    o: &ResolvedOrder,
    q: &CryptoQuantity,
) -> Result<OrderResponse> {
    let payload = mapping::place_payload(o, q)?;
    let placed: Placed = b
        .signed(auth, Method::POST, "/v2/orders", &[], Some(&payload))
        .await?;
    let product_id = if placed.product_id.is_empty() {
        payload["product_id"].to_string()
    } else {
        placed.product_id
    };
    if placed.id.is_empty() {
        return Err(AppError::uncertain(
            "Delta Exchange accepted the order but returned no order id. Check the order book.",
            None,
        ));
    }
    Ok(OrderResponse {
        order_id: format!("{}:{}", product_id, placed.id),
        message: None,
    })
}

/// `PUT /v2/orders`. Echoes the OpenAlgo order id like the web.
pub async fn modify_order(
    b: &DeltaBroker,
    auth: &AuthToken,
    m: &ResolvedModify,
    q: &CryptoQuantity,
) -> Result<OrderResponse> {
    let payload = mapping::modify_payload(m, q)?;
    let _: Value = b
        .signed(auth, Method::PUT, "/v2/orders", &[], Some(&payload))
        .await?;
    Ok(OrderResponse {
        order_id: m.order_id.clone(),
        message: None,
    })
}

/// `DELETE /v2/orders` with `{id, product_id}` from the composite id.
pub async fn cancel_order(
    b: &DeltaBroker,
    auth: &AuthToken,
    order_id: &str,
) -> Result<OrderResponse> {
    let body = mapping::cancel_body(order_id)?;
    if body.get("product_id").is_none() {
        tracing::warn!("Delta Exchange cancel with a bare order id; the product is unknown");
    }
    let _: Value = b
        .signed(auth, Method::DELETE, "/v2/orders", &[], Some(&body))
        .await?;
    Ok(OrderResponse {
        order_id: order_id.to_string(),
        message: None,
    })
}

/// Bulk `DELETE /v2/orders/all`; when Delta refuses it, cancel each open or
/// pending order one by one (web `cancel_all_orders_api`). The bulk path
/// reports `["all"]` like the web.
pub async fn cancel_all_orders(b: &DeltaBroker, auth: &AuthToken) -> Result<CancelAllResult> {
    let body = json!({
        "cancel_limit_orders": true,
        "cancel_stop_orders": true,
        "cancel_reduce_only_orders": true,
    });
    match b
        .signed_envelope(auth, Method::DELETE, "/v2/orders/all", &[], Some(&body))
        .await
    {
        Ok(_) => {
            return Ok(CancelAllResult {
                cancelled: vec!["all".into()],
                failed: Vec::new(),
            })
        }
        Err(e @ AppError::Auth(_)) => return Err(e),
        Err(e) => tracing::warn!(
            "Delta Exchange bulk cancel failed ({}); cancelling one by one",
            e.code()
        ),
    }
    let open: Vec<DeltaOrder> = b
        .signed(
            auth,
            Method::GET,
            "/v2/orders",
            &[("state", "open".into())],
            None,
        )
        .await?;
    let mut result = CancelAllResult::default();
    for o in open
        .iter()
        .filter(|o| matches!(o.state.as_str(), "open" | "pending"))
    {
        let id = o.composite_id();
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

/// `POST /v2/products/{product_id}/orders/leverage {"leverage": "10"}`.
pub async fn set_leverage(
    b: &DeltaBroker,
    auth: &AuthToken,
    inst: &SymbolData,
    leverage: u32,
) -> Result<()> {
    let path = format!("/v2/products/{}/orders/leverage", product_id(inst)?);
    let body = json!({"leverage": leverage.to_string()});
    let _: Value = b
        .signed(auth, Method::POST, &path, &[], Some(&body))
        .await?;
    tracing::debug!(
        "Delta Exchange leverage set to {}x for {}",
        leverage,
        inst.symbol
    );
    Ok(())
}

/// `GET /v2/products/{product_id}/orders/leverage` -> `result.leverage`.
pub async fn get_leverage(b: &DeltaBroker, auth: &AuthToken, inst: &SymbolData) -> Result<f64> {
    let path = format!("/v2/products/{}/orders/leverage", product_id(inst)?);
    let v: Value = b.signed(auth, Method::GET, &path, &[], None).await?;
    match v.get("leverage") {
        Some(Value::Number(n)) => n.as_f64(),
        Some(Value::String(s)) => s.trim().parse().ok(),
        _ => None,
    }
    .ok_or_else(|| {
        AppError::Broker("Delta Exchange did not report the leverage for this contract.".into())
    })
}

fn product_id(inst: &SymbolData) -> Result<i64> {
    inst.token.trim().parse::<i64>().map_err(|_| {
        AppError::Validation(format!(
            "{} has no Delta Exchange product id. Download the master contract again from the broker page.",
            inst.symbol
        ))
    })
}

/// Today's orders, open and historical (web `get_order_book`).
pub async fn get_order_book(b: &DeltaBroker, auth: &AuthToken) -> Result<Vec<Order>> {
    Ok(get_order_book_exact(b, auth)
        .await?
        .into_iter()
        .map(|o| o.row)
        .collect())
}

/// The first page of a list, and whether there are more.
async fn first_page<T: serde::de::DeserializeOwned>(
    b: &DeltaBroker,
    auth: &AuthToken,
    path: &str,
    params: &[(&str, String)],
) -> Result<(Vec<T>, bool)> {
    let env = b
        .signed_envelope(auth, Method::GET, path, params, None)
        .await?;
    let next = env.meta.get("after").and_then(Value::as_str);
    let more = next.is_some_and(|after| !after.is_empty());
    Ok((super::decode_result(env, path)?, more))
}

/// `get_order_book` with exact sizes: every working order, whatever day
/// it was placed, plus the orders placed or ended today. The web keeps
/// those placed today only, so a stop still working at Delta leaves its
/// book at midnight.
pub async fn get_order_book_exact(
    b: &DeltaBroker,
    auth: &AuthToken,
) -> Result<Vec<ExactRow<Order>>> {
    Ok(order_book(b, auth, Span::Today).await?.rows)
}

/// That book, with what ended in `span`. It is not whole while there are more
/// open orders than the first page has, or the first page of the ended ones does
/// not reach back past today's. As proof that is far enough too: with more than
/// a page of them a day no book would ever be whole.
pub async fn order_book(
    b: &DeltaBroker,
    auth: &AuthToken,
    span: Span,
) -> Result<Proof<ExactRow<Order>>> {
    let state = [("state", "open".to_string())];
    let (open, more_open) = first_page::<DeltaOrder>(b, auth, "/v2/orders", &state).await?;
    let (mut ended, more_ended) =
        first_page::<DeltaOrder>(b, auth, "/v2/orders/history", &[]).await?;
    let now = b.now() * 1000;
    let times = |o: &DeltaOrder| [&o.created_at, &o.updated_at].map(|at| mapping::utc_ms(at));
    let reaches_back = ended
        .iter()
        .any(|o| Span::Today.begins_after(now, &times(o)));
    let whole = !more_open && (!more_ended || reaches_back);
    ended.retain(|o| span.has(now, &times(o)));
    let symbols = b.resolver();
    let mut seen = HashSet::new();
    let rows = open.into_iter().chain(ended);
    let rows = rows.filter(|o| seen.insert(o.composite_id()));
    let rows = rows.map(|o| mapping::map_order_exact(&o, symbols));
    Ok(Proof::read(rows.collect(), whole, &[EXCHANGE]))
}

/// Today's fills (web `get_trade_book`).
pub async fn get_trade_book(b: &DeltaBroker, auth: &AuthToken) -> Result<Vec<Trade>> {
    Ok(get_trade_book_exact(b, auth)
        .await?
        .into_iter()
        .map(|t| t.row)
        .collect())
}

/// `get_trade_book` with exact sizes.
pub async fn get_trade_book_exact(
    b: &DeltaBroker,
    auth: &AuthToken,
) -> Result<Vec<ExactRow<Trade>>> {
    Ok(trade_book(b, auth, Span::Today).await?.rows)
}

/// That book, with the trades of `span`: it is not whole while the first page
/// does not reach back past today's ([`order_book`]).
pub async fn trade_book(
    b: &DeltaBroker,
    auth: &AuthToken,
    span: Span,
) -> Result<Proof<ExactRow<Trade>>> {
    let (mut fills, more) = first_page::<DeltaFill>(b, auth, "/v2/fills", &[]).await?;
    let now = b.now() * 1000;
    let time = |t: &DeltaFill| [mapping::utc_ms(&t.created_at)];
    let reaches_back = fills
        .iter()
        .any(|t| Span::Today.begins_after(now, &time(t)));
    let whole = !more || reaches_back;
    fills.retain(|t| span.has(now, &time(t)));
    let symbols = b.resolver();
    let rows = fills.iter().map(|t| mapping::map_trade_exact(t, symbols));
    Ok(Proof::read(rows.collect(), whole, &[EXCHANGE]))
}

/// The positions Delta returned.
struct PositionRead {
    rows: Vec<RawPosition>,
    /// The wallet, whose balances are the spot positions, could not be read.
    spot_unread: bool,
}

/// Half of the positions could not be read for a decision to trade: the
/// trader is told that no order was sent (web `position_read_failed`). A
/// session that ended and a refusal that says why keep their own words.
fn not_read(e: AppError) -> AppError {
    match e {
        AppError::Auth(_) | AppError::Refused(_) | AppError::Busy(_) => e,
        e => {
            tracing::warn!("Delta Exchange positions could not be read: {}", e.code());
            unread("Delta Exchange")
        }
    }
}

/// Derivative positions plus spot wallet balances (web `get_positions`).
/// With `strict`, a half that cannot be read is an error (a missing half
/// reads as flat to a smart order or a close); otherwise it is logged and
/// left out, which is right for the position book, and `spot_unread` says
/// so.
async fn read_positions(b: &DeltaBroker, auth: &AuthToken, strict: bool) -> Result<PositionRead> {
    // BR-03: the derivative positions are the book; one that cannot be
    // read, or a row whose size cannot, is an error for every reader, never
    // a flat book. Only the spot balances are best effort outside a
    // decision to trade.
    let positions = b
        .signed::<Vec<DeltaPosition>>(auth, Method::GET, "/v2/positions/margined", &[], None)
        .await
        .map_err(|e| if strict { not_read(e) } else { e })?;
    if positions
        .iter()
        .any(|p| p.size.trim().parse::<rust_decimal::Decimal>().is_err())
    {
        tracing::warn!("A Delta Exchange position without a readable size");
        return Err(if strict {
            unread("Delta Exchange")
        } else {
            book_read::unreadable("deltaexchange", Book::Positions)
        });
    }
    let mut rows: Vec<RawPosition> = positions.iter().map(RawPosition::from).collect();
    let mut spot_unread = false;
    match b
        .signed::<Vec<WalletBalance>>(auth, Method::GET, "/v2/wallet/balances", &[], None)
        .await
    {
        Ok(w) => rows.extend(mapping::spot_positions(&w)),
        Err(e) if strict => return Err(not_read(e)),
        Err(e @ AppError::Auth(_)) => return Err(e),
        Err(e) => {
            tracing::warn!(
                "Delta Exchange wallet balances could not be read: {}",
                e.code()
            );
            spot_unread = true;
        }
    }
    Ok(PositionRead { rows, spot_unread })
}

pub async fn get_positions(b: &DeltaBroker, auth: &AuthToken) -> Result<Vec<Position>> {
    Ok(get_positions_and_unread(b, auth).await?.0)
}

/// The position book, and `CRYPTO` when the spot balances are missing from
/// it. The contracts share that exchange, so a contract the book shows is
/// held and one it does not show is not known.
pub async fn get_positions_and_unread(
    b: &DeltaBroker,
    auth: &AuthToken,
) -> Result<(Vec<Position>, Vec<&'static str>)> {
    let read = read_positions(b, auth, false).await?;
    let row = |p| mapping::map_position(p, b.resolver());
    let rows = read.rows.iter().filter_map(row).collect();
    let unread = read.spot_unread.then_some(Exchange::Crypto.as_str());
    Ok((rows, unread.into_iter().collect()))
}

/// Every position with its exact size, fractional spot balances included.
pub async fn get_positions_exact(
    b: &DeltaBroker,
    auth: &AuthToken,
) -> Result<Vec<ExactRow<Position>>> {
    let raw = read_positions(b, auth, false).await?.rows;
    let symbols = b.resolver();
    Ok(raw
        .iter()
        .map(|p| mapping::map_position_exact(p, symbols))
        .collect())
}

/// Net size of one instrument, matched on the broker symbol whatever the
/// product (web `get_open_position`: Delta has no product types), exact: a
/// spot balance can be fractional. Read strictly, for a decision to trade.
pub async fn get_open_position_exact(
    b: &DeltaBroker,
    auth: &AuthToken,
    symbol: &str,
    exchange: Exchange,
) -> Result<rust_decimal::Decimal> {
    let br = b
        .resolver()
        .br_symbol(symbol, exchange.as_str())
        .unwrap_or_else(|| symbol.to_string());
    let raw = read_positions(b, auth, true).await?.rows;
    Ok(raw
        .iter()
        .find(|p| p.product_symbol == br)
        .map(|p| p.size)
        .unwrap_or_default())
}

/// [`get_open_position_exact`] in whole units; a fractional spot balance is
/// truncated.
pub async fn get_open_position(
    b: &DeltaBroker,
    auth: &AuthToken,
    symbol: &str,
    exchange: Exchange,
) -> Result<i64> {
    use rust_decimal::prelude::ToPrimitive;
    let size = get_open_position_exact(b, auth, symbol, exchange).await?;
    Ok(size.trunc().to_i64().unwrap_or(0))
}

/// Square off every derivative position and spot balance with a market
/// order of its exact size (web `close_all_positions`). Spot balances that
/// could not be read stay in `failed`, so close all is never complete
/// without them (the web leaves them out and reports success).
pub async fn close_all_positions(b: &DeltaBroker, auth: &AuthToken) -> Result<CloseAllResult> {
    let read = read_positions(b, auth, false).await?;
    let symbols = b.resolver();
    let mut result = CloseAllResult::default();
    if read.spot_unread {
        result.failed.push(
            "Your spot balances: Delta Exchange did not return them, so none of them was sold. Check them on Delta Exchange."
                .into(),
        );
    }
    for p in read.rows.iter().filter(|p| !p.size.is_zero()) {
        let Some(row) = mapping::position_row(p, symbols) else {
            result.failed.push(format!(
                "{} (CRYPTO): not in the master contract; download it again from the broker page",
                p.product_symbol
            ));
            continue;
        };
        let label = format!("{} (CRYPTO)", row.symbol);
        let Some(q) = CryptoQuantity::from_decimal(p.size.abs()) else {
            continue;
        };
        let order = ResolvedOrder {
            symbol: row.symbol.clone(),
            exchange: Exchange::Crypto,
            action: if p.size.is_sign_positive() {
                Action::Sell
            } else {
                Action::Buy
            },
            quantity: q.truncated(),
            price: 0.0,
            trigger_price: 0.0,
            pricetype: PriceType::Market,
            product: if p.is_spot {
                Product::Cnc
            } else {
                Product::Nrml
            },
            validity: Validity::Day,
            disclosed_quantity: 0,
            amo: false,
            instrument: row,
        };
        let placed =
            crate::brokers::common::outcome::placing(place_order(b, auth, &order, &q)).await;
        result.record(&label, placed);
    }
    Ok(result)
}
