//! Orders and books (web `api/order_api.py`).

use super::mapping::{self, AngelOrder, AngelPortfolio, AngelPosition, AngelTrade};
use super::{angel_error, session_expired, AngelBroker, Category};
use crate::brokers::common::book_read::{self, Book};
use crate::brokers::common::de::string_lenient;
use crate::brokers::common::mapping::{Exchange, Product};
use crate::brokers::common::outcome;
use crate::brokers::common::position_read::unread;
use crate::brokers::common::redact::url_safe_error;
use crate::brokers::types::*;
use crate::error::{AppError, Result};
use reqwest::{Method, StatusCode};
use serde::Deserialize;
use serde_json::Value;

pub const PLACE_PATH: &str = "/rest/secure/angelbroking/order/v1/placeOrder";
pub const MODIFY_PATH: &str = "/rest/secure/angelbroking/order/v1/modifyOrder";
pub const CANCEL_PATH: &str = "/rest/secure/angelbroking/order/v1/cancelOrder";
pub const ORDER_BOOK_PATH: &str = "/rest/secure/angelbroking/order/v1/getOrderBook";
pub const TRADE_BOOK_PATH: &str = "/rest/secure/angelbroking/order/v1/getTradeBook";
pub const POSITIONS_PATH: &str = "/rest/secure/angelbroking/order/v1/getPosition";
pub const HOLDINGS_PATH: &str = "/rest/secure/angelbroking/portfolio/v1/getAllHolding";

#[derive(Deserialize, Default)]
#[serde(default)]
struct OrderIdData {
    #[serde(deserialize_with = "string_lenient")]
    orderid: String,
}

/// What one `placeOrder` answer says about the order.
#[derive(Debug, PartialEq, Eq)]
pub enum PlaceOutcome {
    /// `status: true` with an order id.
    Placed(String),
    /// `status: false`: Angel refused it; the order was not placed.
    Refused { errorcode: String, message: String },
    /// Anything else (transport error, empty or unreadable body, a success
    /// without an order id, a gateway page): the order may have been placed.
    Ambiguous,
}

/// Classify a `placeOrder` body (web `place_order_api`, #2176). Only an
/// explicit `status: false` is a refusal; only `status: true` with a non-empty
/// `data.orderid` is a placement.
pub fn classify_place_reply(body: &[u8]) -> PlaceOutcome {
    let Ok(Value::Object(v)) = serde_json::from_slice::<Value>(body) else {
        return PlaceOutcome::Ambiguous;
    };
    let text = |k: &str| match v.get(k) {
        Some(Value::String(s)) => s.clone(),
        Some(Value::Null) | None => String::new(),
        Some(other) => other.to_string(),
    };
    match v.get("status") {
        Some(Value::Bool(false)) => PlaceOutcome::Refused {
            errorcode: text("errorcode"),
            message: text("message"),
        },
        Some(Value::Bool(true)) => {
            let id = match v.get("data").and_then(|d| d.get("orderid")) {
                Some(Value::String(s)) => s.trim().to_string(),
                Some(Value::Number(n)) => n.to_string(),
                _ => String::new(),
            };
            if id.is_empty() {
                PlaceOutcome::Ambiguous
            } else {
                PlaceOutcome::Placed(id)
            }
        }
        _ => PlaceOutcome::Ambiguous,
    }
}

/// The one order in the book carrying `ordertag` and matching the request's
/// symbol, token, exchange, side and quantity. Zero or several matches give
/// `None`: an order is never claimed on a guess.
pub fn reconcile_by_tag<'a>(
    rows: &'a [AngelOrder],
    ordertag: &str,
    body: &Value,
) -> Option<&'a AngelOrder> {
    let want = |k: &str| body.get(k).and_then(Value::as_str).unwrap_or_default();
    let mut hits = rows.iter().filter(|r| {
        r.ordertag == ordertag
            && r.tradingsymbol == want("tradingsymbol")
            && r.symboltoken == want("symboltoken")
            && r.exchange == want("exchange")
            && r.transactiontype == want("transactiontype")
            && r.quantity.to_string() == want("quantity")
    });
    let first = hits.next()?;
    hits.next().is_none().then_some(first)
}

/// What an answer to `placeOrder` says, or that nothing was placed: Angel
/// refused it at the gateway, for the session or for too many requests.
fn read_place_reply(status: StatusCode, bytes: &[u8]) -> Result<PlaceOutcome> {
    let said = classify_place_reply(bytes);
    if said != PlaceOutcome::Ambiguous {
        return Ok(said);
    }
    if outcome::answer::is_rate_limit(status.as_u16(), bytes) {
        return Err(outcome::refusal(
            "Angel One is limiting requests right now. Wait a moment and try again.",
        ));
    }
    let rate = || {
        String::from_utf8_lossy(bytes)
            .to_ascii_lowercase()
            .contains("rate")
    };
    if status == StatusCode::UNAUTHORIZED || (status == StatusCode::FORBIDDEN && !rate()) {
        return Err(session_expired());
    }
    Ok(PlaceOutcome::Ambiguous)
}

/// Place one order. The POST is never retried: an answer that does not say
/// clearly whether the order was taken is settled by looking the order up by
/// its tag in the order book, so a lost reply is neither reported as a
/// failure nor retried into a duplicate (web #2176). So is an error that
/// Angel has answered for an order it had taken, like "Something Went Wrong,
/// Please Try After Sometime" (AB1004; web openalgo#2909).
pub async fn place_order(
    b: &AngelBroker,
    auth: &AuthToken,
    o: &ResolvedOrder,
) -> Result<OrderResponse> {
    let (api_key, jwt) = auth.pair().ok_or_else(session_expired)?;
    let ordertag = mapping::new_ordertag();
    let body = mapping::place_order_body(o, &ordertag);
    b.pace(Category::Order).await?;
    let sent = b
        .request(Method::POST, PLACE_PATH, api_key, Some(jwt))
        .json(&body)
        .send()
        .await;
    let said = match sent {
        Ok(resp) => {
            let status = resp.status();
            match resp.bytes().await {
                Ok(bytes) => {
                    outcome::note_answer(status.as_u16(), &bytes);
                    let said = read_place_reply(status, &bytes)?;
                    if said == PlaceOutcome::Ambiguous {
                        tracing::warn!(
                            status = status.as_u16(),
                            "Ambiguous Angel One order reply; looking up tag {}",
                            ordertag
                        );
                    }
                    said
                }
                Err(e) => {
                    tracing::warn!("Angel One order reply was cut off: {}", url_safe_error(&e));
                    PlaceOutcome::Ambiguous
                }
            }
        }
        Err(e) => {
            tracing::warn!(
                "Angel One order request failed in transit: {}",
                url_safe_error(&e)
            );
            if !outcome::after_send(&e) {
                // The connection never opened: nothing was sent.
                return Err(outcome::refusal(
                    "Could not reach Angel One to place the order. Check your internet connection and try again.",
                ));
            }
            PlaceOutcome::Ambiguous
        }
    };
    match said {
        PlaceOutcome::Placed(id) => Ok(OrderResponse {
            order_id: id,
            message: None,
        }),
        PlaceOutcome::Refused { errorcode, message } => {
            tracing::warn!(code = %errorcode, "Angel One refused the order: {}", message);
            // `status: false` is Angel's definite refusal (LOG-08), unless
            // it came with a server error, or says only that something
            // broke: then the order is looked up, and Angel's words stay
            // the answer when it is not found.
            match outcome::definite(angel_error(&errorcode, &message)) {
                AppError::Broker(said) if outcome::order_may_exist() => {
                    settle_by_tag(b, auth, &ordertag, &body, &said).await
                }
                e => Err(e),
            }
        }
        PlaceOutcome::Ambiguous => settle_by_tag(b, auth, &ordertag, &body, UNCONFIRMED).await,
    }
}

const UNCONFIRMED: &str = "Angel One did not confirm this order and it was not found in the order book yet. It may have been placed: check the order book before placing it again.";

/// An order whose reply was lost or ambiguous: found in the order book by
/// its tag, or unconfirmed, with `unconfirmed` as its text (LOG-08; the book
/// can lag the order, so absence is not proof it was not placed).
async fn settle_by_tag(
    b: &AngelBroker,
    auth: &AuthToken,
    ordertag: &str,
    body: &Value,
    unconfirmed: &str,
) -> Result<OrderResponse> {
    let rows = match raw_orders(b, auth).await {
        Ok(rows) => rows,
        Err(e) => {
            tracing::error!(
                "Could not read the Angel One order book to settle tag {}: {}",
                ordertag,
                e.code()
            );
            Vec::new()
        }
    };
    match reconcile_by_tag(&rows, ordertag, body) {
        Some(r) => {
            tracing::info!(
                "Angel One order {} found by its tag {}",
                r.orderid,
                ordertag
            );
            Ok(OrderResponse {
                order_id: r.orderid.clone(),
                message: None,
            })
        }
        None => {
            // Not proof of absence: the book can lag the order. The
            // outcome is unknown and the reconciler keeps looking
            // for this tag (LOG-08).
            tracing::error!("Angel One order with tag {} is unconfirmed", ordertag);
            Err(AppError::uncertain(unconfirmed, Some(ordertag.to_string())))
        }
    }
}

pub async fn modify_order(
    b: &AngelBroker,
    auth: &AuthToken,
    m: &ResolvedModify,
) -> Result<OrderResponse> {
    let body = mapping::modify_order_body(m);
    let env = b
        .call_env::<OrderIdData>(
            Method::POST,
            MODIFY_PATH,
            auth,
            Some(&body),
            Category::Order,
        )
        .await?;
    // web: `status == "true" or message == "SUCCESS"`.
    if !(env.status || env.message == "SUCCESS") {
        tracing::warn!(code = %env.errorcode, "Angel One refused modify: {}", env.message);
        return Err(angel_error(&env.errorcode, &env.message));
    }
    Ok(OrderResponse {
        order_id: env
            .data
            .map(|d| d.orderid)
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| m.order_id.clone()),
        message: None,
    })
}

pub async fn cancel_order(
    b: &AngelBroker,
    auth: &AuthToken,
    order_id: &str,
) -> Result<OrderResponse> {
    let body = mapping::cancel_order_body(order_id);
    b.call::<OrderIdData>(
        Method::POST,
        CANCEL_PATH,
        auth,
        Some(&body),
        Category::Order,
    )
    .await?;
    // web returns the requested id on success.
    Ok(OrderResponse {
        order_id: order_id.to_string(),
        message: None,
    })
}

pub(crate) async fn raw_orders(b: &AngelBroker, auth: &AuthToken) -> Result<Vec<AngelOrder>> {
    Ok(
        b.call::<Vec<AngelOrder>>(Method::GET, ORDER_BOOK_PATH, auth, None, Category::Other)
            .await?
            .unwrap_or_default(),
    )
}

pub(crate) async fn raw_positions(b: &AngelBroker, auth: &AuthToken) -> Result<Vec<AngelPosition>> {
    net_positions(b, auth, || book_read::unreadable("angel", Book::Positions)).await
}

/// The position book, read with `unread` when it cannot be (BR-03): Angel
/// answers no positions with `data: null` (the web reads that as flat), and
/// any other list must be a list whose every row carries `netqty`.
async fn net_positions(
    b: &AngelBroker,
    auth: &AuthToken,
    unread: impl Fn() -> AppError,
) -> Result<Vec<AngelPosition>> {
    let data = b
        .call::<Value>(Method::GET, POSITIONS_PATH, auth, None, Category::Other)
        .await?;
    match data {
        None => Ok(Vec::new()),
        Some(Value::Array(rows)) => book_read::positions(&rows, &["netqty"], unread),
        Some(_) => Err(unread()),
    }
}

/// web `cancel_all_orders_api`: cancel rows whose raw status is `open` or
/// `trigger pending`.
pub async fn cancel_all_orders(b: &AngelBroker, auth: &AuthToken) -> Result<CancelAllResult> {
    let mut result = CancelAllResult::default();
    for o in raw_orders(b, auth).await? {
        if o.status != "open" && o.status != "trigger pending" {
            continue;
        }
        match cancel_order(b, auth, &o.orderid).await {
            Ok(_) => result.cancelled.push(o.orderid),
            Err(e) => {
                tracing::warn!("Cancel of order {} failed: {}", o.orderid, e.code());
                result.failed.push(o.orderid)
            }
        }
    }
    Ok(result)
}

/// web `get_open_position`: the OpenAlgo symbol converted to Angel's
/// tradingsymbol, matched with exchange and Angel producttype on the raw
/// position book; `netqty`, 0 when not found.
pub async fn get_open_position(
    b: &AngelBroker,
    auth: &AuthToken,
    symbol: &str,
    exchange: Exchange,
    product: Product,
) -> Result<i64> {
    let ex = exchange.as_str();
    let br = b
        .resolver()
        .br_symbol(symbol, ex)
        .unwrap_or_else(|| symbol.to_string());
    let producttype = mapping::map_product_type(product.as_str());
    Ok(net_positions(b, auth, || unread("Angel One"))
        .await?
        .into_iter()
        .find(|p| p.tradingsymbol == br && p.exchange == ex && p.producttype == producttype)
        .map(|p| p.netqty)
        .unwrap_or(0))
}

/// web `close_all_positions`: one MARKET order per non-zero net position,
/// symbol by token, product reverse-mapped.
pub async fn close_all_positions(b: &AngelBroker, auth: &AuthToken) -> Result<CloseAllResult> {
    let symbols = b.resolver().clone();
    let mut result = CloseAllResult::default();
    for p in net_positions(b, auth, || unread("Angel One")).await? {
        if p.netqty == 0 {
            continue;
        }
        let symbol = mapping::oa_symbol(&symbols, &p.symboltoken, &p.tradingsymbol, &p.exchange);
        let label = format!("{} ({})", symbol, p.exchange);
        let product = mapping::reverse_map_product_type(&p.producttype)
            .unwrap_or("MIS")
            .to_string();
        let req = OrderRequest {
            symbol,
            exchange: p.exchange.clone(),
            side: if p.netqty > 0 { "SELL" } else { "BUY" }.into(),
            quantity: i32::try_from(p.netqty.abs()).unwrap_or(i32::MAX),
            price: 0.0,
            order_type: "MARKET".into(),
            product,
            validity: "DAY".into(),
            trigger_price: None,
            disclosed_quantity: None,
            amo: false,
        };
        let placed = match ResolvedOrder::resolve(&req, &symbols) {
            Ok(o) => crate::brokers::common::outcome::placing(place_order(b, auth, &o)).await,
            Err(e) => Err(e),
        };
        result.record(&label, placed);
    }
    Ok(result)
}

pub async fn get_order_book(b: &AngelBroker, auth: &AuthToken) -> Result<Vec<Order>> {
    Ok(mapping::map_orders(
        raw_orders(b, auth).await?,
        b.resolver(),
    ))
}

/// The order book with each row's `ordertag` (the reconciler's lookup).
pub async fn get_order_book_tagged(b: &AngelBroker, auth: &AuthToken) -> Result<Vec<TaggedOrder>> {
    let rows = raw_orders(b, auth).await?;
    let tags: Vec<Option<String>> = rows
        .iter()
        .map(|r| Some(r.ordertag.trim().to_string()).filter(|t| !t.is_empty()))
        .collect();
    Ok(mapping::map_orders(rows, b.resolver())
        .into_iter()
        .zip(tags)
        .map(|(order, client_tag)| TaggedOrder::unjudged(order, client_tag))
        .collect())
}

pub async fn get_trade_book(b: &AngelBroker, auth: &AuthToken) -> Result<Vec<Trade>> {
    let rows = b
        .call::<Vec<AngelTrade>>(Method::GET, TRADE_BOOK_PATH, auth, None, Category::Other)
        .await?
        .unwrap_or_default();
    Ok(mapping::map_trades(rows, b.resolver()))
}

pub async fn get_positions(b: &AngelBroker, auth: &AuthToken) -> Result<Vec<Position>> {
    Ok(mapping::map_positions(
        raw_positions(b, auth).await?,
        b.resolver(),
    ))
}

pub(crate) async fn raw_portfolio(b: &AngelBroker, auth: &AuthToken) -> Result<AngelPortfolio> {
    Ok(
        b.call::<AngelPortfolio>(Method::GET, HOLDINGS_PATH, auth, None, Category::Other)
            .await?
            .unwrap_or_default(),
    )
}

pub async fn get_holdings(b: &AngelBroker, auth: &AuthToken) -> Result<Vec<Holding>> {
    Ok(mapping::map_holdings(
        raw_portfolio(b, auth).await?,
        b.resolver(),
    ))
}

/// Holdings with Angel's own `totalholding` figures (web
/// `calculate_portfolio_statistics`).
pub async fn get_holdings_with_totals(b: &AngelBroker, auth: &AuthToken) -> Result<HoldingsBook> {
    let p = raw_portfolio(b, auth).await?;
    let totals = p.stats();
    Ok(HoldingsBook {
        holdings: mapping::map_holdings(p, b.resolver()),
        totals: Some(totals),
    })
}
