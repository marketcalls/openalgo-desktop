//! CoinDCX order writes (web `api/order_api.py`,
//! `mapping/transform_data.py`).
//!
//! * spot: `POST /exchange/v1/orders/create` (market name, MARKET and
//!   LIMIT only); futures: `POST .../derivatives/futures/orders/create`
//!   wrapped as `{"order": ...}`, USDT margined, with the leverage set
//!   just before (`set_leverage`) carried in the payload so CoinDCX refuses
//!   an order whose leverage does not match the position rather than
//!   trading at one nobody chose;
//! * CoinDCX has no API for option orders: an option is refused with the
//!   way forward;
//! * spot order ids are numbers, futures ids UUIDs: cancel and modify are
//!   routed by the id's shape;
//! * a refusal answered over HTTP 200 is a refusal, when it says so: an
//!   error status, an `error` or a failure code. A `message` alone does
//!   not: CoinDCX's success answers carry one;
//! * a server error or a web page answers nothing: an order may have been
//!   placed (unconfirmed), a change may have been made.

use super::client::Reply;
use super::mapping::{plain, plain_f64, to_number, EXCHANGE, MARGIN_CURRENCY};
use super::ratelimit::Clock;
use super::CoinDcxBroker;
use crate::brokers::common::mapping::{Exchange, PriceType, Validity};
use crate::brokers::common::outcome;
use crate::brokers::common::symbols::SymToken;
use crate::brokers::types::*;
use crate::error::{AppError, Result};
use reqwest::Method;
use rust_decimal::Decimal;
use serde_json::{json, Value};

/// The product an order goes to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tradable {
    Spot,
    Perpetual,
}

/// The way forward for an option order (web `resolve_instrument`).
pub fn option_refusal(symbol: &str) -> String {
    format!(
        "{} is a CoinDCX option. OpenAlgo shows its prices and option chain, but CoinDCX has no API for option orders, so place option orders in the CoinDCX app or website.",
        symbol
    )
}

/// Whether an instrument can be traded here (web `resolve_instrument`):
/// `CRYPTO` only, spot or perpetual, never an option.
pub fn tradable(symbol: &str, exchange: Exchange, row: &SymToken) -> Result<Tradable> {
    if exchange != Exchange::Crypto {
        return Err(outcome::refusal(format!(
            "CoinDCX trades only on the {} exchange, not '{}'",
            EXCHANGE,
            exchange.as_str()
        )));
    }
    match row.instrument_type.as_str() {
        "SPOT" => Ok(Tradable::Spot),
        "PERPFUT" => Ok(Tradable::Perpetual),
        "CE" | "PE" => Err(outcome::refusal(option_refusal(symbol))),
        other => Err(outcome::refusal(format!(
            "Instrument type '{}' is not tradable on CoinDCX",
            other
        ))),
    }
}

fn positive(x: f64, name: &str) -> Result<String> {
    if x.is_finite() && x > 0.0 {
        Ok(plain_f64(x))
    } else {
        Err(outcome::refusal(format!(
            "{} must be a positive number",
            name
        )))
    }
}

/// A fresh `client_order_id` (CoinDCX caps it at 36 characters).
pub fn new_client_order_id() -> String {
    uuid::Uuid::new_v4().simple().to_string()
}

/// The spot create body (web `build_spot_order`).
pub fn spot_payload(o: &ResolvedOrder, q: &CryptoQuantity, client_order_id: &str) -> Result<Value> {
    let order_type = match o.pricetype {
        PriceType::Market => "market_order",
        PriceType::Limit => "limit_order",
        other => {
            return Err(outcome::refusal(format!(
                "CoinDCX spot supports MARKET and LIMIT orders; '{}' is not available",
                other.as_str()
            )))
        }
    };
    let mut p = json!({
        "market": o.instrument.brsymbol,
        "side": o.action.as_str().to_ascii_lowercase(),
        "order_type": order_type,
        "total_quantity": plain(q.as_decimal()),
        "client_order_id": client_order_id,
    });
    if o.pricetype == PriceType::Limit {
        p["price_per_unit"] = json!(positive(o.price, "price")?);
    }
    Ok(p)
}

/// The futures order (web `build_futures_order`); the caller wraps it as
/// `{"order": ...}`. No `time_in_force` on the market variants.
pub fn futures_payload(
    o: &ResolvedOrder,
    q: &CryptoQuantity,
    leverage: Option<u32>,
) -> Result<Value> {
    let order_type = match o.pricetype {
        PriceType::Market => "market_order",
        PriceType::Limit => "limit_order",
        PriceType::Sl => "stop_limit",
        PriceType::SlM => "stop_market",
    };
    let mut p = json!({
        "side": o.action.as_str().to_ascii_lowercase(),
        "pair": o.instrument.brsymbol,
        "order_type": order_type,
        "total_quantity": plain(q.as_decimal()),
        "notification": "no_notification",
        "margin_currency_short_name": MARGIN_CURRENCY,
    });
    if matches!(o.pricetype, PriceType::Limit | PriceType::Sl) {
        p["price"] = json!(positive(o.price, "price")?);
        p["time_in_force"] = json!(if o.validity == Validity::Ioc {
            "immediate_or_cancel"
        } else {
            "good_till_cancel"
        });
    }
    if matches!(o.pricetype, PriceType::Sl | PriceType::SlM) {
        p["stop_price"] = json!(positive(o.trigger_price, "trigger_price")?);
    }
    if let Some(l) = leverage {
        p["leverage"] = json!(l);
    }
    Ok(p)
}

/// Spot ids are numbers; futures ids UUIDs (web `is_spot_order_id`).
pub fn is_spot_order_id(id: &str) -> bool {
    let t = id.trim();
    !t.is_empty() && t.bytes().all(|b| b.is_ascii_digit())
}

/// CoinDCX acknowledges cancel and edit calls with `{message, status,
/// code}` (web `_ok`).
pub fn acknowledged(data: Option<&Value>) -> bool {
    let Some(Value::Object(o)) = data else {
        return false;
    };
    let code_ok = match o.get("code") {
        None | Some(Value::Null) => true,
        Some(Value::Number(n)) => n.as_i64() == Some(200),
        Some(Value::String(s)) => s == "200",
        _ => false,
    };
    let status = o
        .get("status")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_ascii_lowercase();
    code_ok && !matches!(status.as_str(), "error" | "failed" | "failure")
}

/// The first created order's id: `{orders: [{id}]}` for spot, a list or
/// `{orders}` for futures.
pub fn created_id(r: &Reply) -> Option<String> {
    let rows = match r.data.as_ref()? {
        Value::Array(a) => a,
        Value::Object(o) => o.get("orders")?.as_array()?,
        _ => return None,
    };
    let id = rows.first()?.get("id")?;
    let id = super::mapping::text(Some(id));
    (r.ok() && !id.is_empty()).then_some(id)
}

/// What a trader reads when a cancel or a change got no definite answer.
pub const UNCONFIRMED_CHANGE: &str = "CoinDCX did not confirm this change. It may have been made: check the order book before trying again.";

/// CoinDCX's own failure in a body: an error status, an `error`, or a code
/// of 400 and up. A `message` alone is not one (`{"message": "success"}`).
fn says_failed(data: Option<&Value>) -> bool {
    let Some(Value::Object(o)) = data else {
        return false;
    };
    let failure_code = |k: &str| to_number(o.get(k)).is_some_and(|n| n >= 400.0);
    let status = super::mapping::text(o.get("status")).to_ascii_lowercase();
    matches!(status.as_str(), "error" | "failed" | "failure")
        || failure_code("status")
        || failure_code("code")
        || !super::mapping::text(o.get("error")).is_empty()
}

/// A placement (or a position exit) that was not acknowledged: a refusal
/// on a 4xx or a 2xx that carries CoinDCX's own failure (the web's refusal
/// over 200), unknown on a server error, a web page or a 2xx that says
/// nothing.
fn not_placed(r: &Reply) -> AppError {
    if r.data.is_none() && r.inconclusive() {
        outcome::note_server_error();
        return AppError::uncertain(outcome::UNCERTAIN_MESSAGE, None);
    }
    outcome::not_accepted(r.status, says_failed(r.data.as_ref()), r.message())
}

/// A cancel or a change CoinDCX did not acknowledge: its refusal, or that
/// it may have been made.
fn not_changed(r: &Reply) -> AppError {
    if r.inconclusive() {
        return AppError::Broker(UNCONFIRMED_CHANGE.into());
    }
    outcome::refusal_with_status(if r.status == 200 { 400 } else { r.status }, r.message())
}

impl CoinDcxBroker {
    pub(crate) async fn place(
        &self,
        auth: &AuthToken,
        o: &ResolvedOrder,
        q: &CryptoQuantity,
    ) -> Result<OrderResponse> {
        let kind = tradable(&o.symbol, o.exchange, &o.instrument)?;
        let r = match kind {
            Tradable::Spot => {
                let body = spot_payload(o, q, &new_client_order_id())?;
                self.write(auth, "/exchange/v1/orders/create", &body, Clock::Order)
                    .await?
            }
            Tradable::Perpetual => {
                let leverage = self.leverage_for(&o.instrument.brsymbol);
                let body = json!({"order": futures_payload(o, q, leverage)?});
                self.write(
                    auth,
                    "/exchange/v1/derivatives/futures/orders/create",
                    &body,
                    Clock::Order,
                )
                .await?
            }
        };
        match created_id(&r) {
            Some(order_id) => {
                if kind == Tradable::Spot {
                    self.touched.touch(&o.instrument.brsymbol);
                }
                Ok(OrderResponse {
                    order_id,
                    message: None,
                })
            }
            None => Err(not_placed(&r)),
        }
    }

    /// Set a futures position's leverage before the order (web
    /// `_set_leverage`). The value is kept for the order that follows even
    /// when CoinDCX refuses the update, so a mismatch fails at the broker.
    pub(crate) async fn update_leverage(
        &self,
        auth: &AuthToken,
        row: &SymToken,
        leverage: u32,
    ) -> Result<()> {
        if row.instrument_type != "PERPFUT" {
            return Ok(());
        }
        self.leverages.lock().insert(row.brsymbol.clone(), leverage);
        let body = json!({
            "leverage": leverage.to_string(),
            "pair": row.brsymbol,
            "margin_currency_short_name": MARGIN_CURRENCY,
        });
        let r = self
            .write(
                auth,
                "/exchange/v1/derivatives/futures/positions/update_leverage",
                &body,
                Clock::Private,
            )
            .await?;
        if r.ok() && acknowledged(r.data.as_ref()) {
            Ok(())
        } else {
            Err(AppError::Broker(r.message()))
        }
    }

    /// The leverage set for `pair` just before this order, taken once.
    fn leverage_for(&self, pair: &str) -> Option<u32> {
        self.leverages.lock().remove(pair)
    }

    /// Cancel one order, routed by its id's shape (web `cancel_order`).
    pub(crate) async fn cancel(&self, auth: &AuthToken, order_id: &str) -> Result<OrderResponse> {
        let id = order_id.trim();
        let (path, body) = if is_spot_order_id(id) {
            let n: i64 = id
                .parse()
                .map_err(|_| outcome::refusal("CoinDCX order id is not valid"))?;
            ("/exchange/v1/orders/cancel", json!({"id": n}))
        } else {
            (
                "/exchange/v1/derivatives/futures/orders/cancel",
                json!({"id": id}),
            )
        };
        let r = self.write(auth, path, &body, Clock::Order).await?;
        if r.ok() && acknowledged(r.data.as_ref()) {
            Ok(OrderResponse {
                order_id: id.to_string(),
                message: None,
            })
        } else {
            Err(not_changed(&r))
        }
    }

    /// Change a resting LIMIT order (web `modify_order`): spot changes the
    /// price only, futures price and quantity. A change CoinDCX cannot make
    /// is refused, never ignored.
    pub(crate) async fn modify(
        &self,
        auth: &AuthToken,
        m: &ResolvedModify,
        q: &CryptoQuantity,
    ) -> Result<OrderResponse> {
        if m.pricetype != PriceType::Limit {
            return Err(outcome::refusal(
                "CoinDCX can modify the price of LIMIT orders only",
            ));
        }
        let price = positive(m.price, "price")?;
        let id = m.order_id.trim();
        let (path, body) = if is_spot_order_id(id) {
            let cur = self
                .signed(
                    auth,
                    Method::POST,
                    "/exchange/v1/orders/status",
                    &json!({"id": id}),
                    Clock::Order,
                )
                .await?;
            if !cur.ok() || cur.object().is_none() {
                return Err(outcome::refusal(cur.message()));
            }
            let current = cur
                .data
                .as_ref()
                .and_then(|d| super::mapping::to_decimal(d.get("total_quantity")));
            if current.is_some_and(|c| (c - q.as_decimal()).abs() > Decimal::new(1, 12)) {
                return Err(outcome::refusal(
                    "CoinDCX spot orders can change price only, not quantity",
                ));
            }
            (
                "/exchange/v1/orders/edit",
                json!({"id": id, "price_per_unit": price}),
            )
        } else {
            (
                "/exchange/v1/derivatives/futures/orders/edit",
                json!({"id": id, "total_quantity": plain(q.as_decimal()), "price": price}),
            )
        };
        let r = self.write(auth, path, &body, Clock::Order).await?;
        if r.ok() && (r.list().is_some() || acknowledged(r.data.as_ref())) {
            Ok(OrderResponse {
                order_id: id.to_string(),
                message: None,
            })
        } else {
            Err(not_changed(&r))
        }
    }

    /// Cancel every open order (web `cancel_all_orders_api`): futures with
    /// one bulk call after reading them, spot per market. A read that fails
    /// lists its orders as failed.
    pub(crate) async fn cancel_all(&self, auth: &AuthToken) -> Result<CancelAllResult> {
        let mut out = CancelAllResult::default();
        let open = match self.open_futures_order_ids(auth).await {
            Ok(ids) => ids,
            Err(e @ AppError::Busy(_)) => return Err(e),
            Err(e) => {
                tracing::error!("CoinDCX cancel all: futures read failed: {}", e.code());
                out.failed.push("futures orders (read failed)".into());
                return Ok(out);
            }
        };
        if !open.is_empty() {
            let r = self
                .signed(
                    auth,
                    Method::POST,
                    "/exchange/v1/derivatives/futures/positions/cancel_all_open_orders",
                    &json!({"margin_currency_short_name": [MARGIN_CURRENCY]}),
                    Clock::Order,
                )
                .await?;
            let done = r.ok() && acknowledged(r.data.as_ref());
            (if done {
                &mut out.cancelled
            } else {
                &mut out.failed
            })
            .extend(open);
        }
        let spot = async {
            let markets = self.spot_markets_now(auth).await?;
            self.spot_open_orders(auth, &markets).await
        };
        let spot = match spot.await {
            Ok(s) => s,
            Err(e @ AppError::Busy(_)) => return Err(e),
            Err(e) => {
                tracing::error!("CoinDCX cancel all: spot read failed: {}", e.code());
                out.failed.push("spot orders (read failed)".into());
                return Ok(out);
            }
        };
        let mut by_market: std::collections::BTreeMap<String, Vec<String>> = Default::default();
        for o in &spot {
            by_market
                .entry(o.str("market"))
                .or_default()
                .push(o.str("id"));
        }
        for (market, ids) in by_market {
            let r = self
                .signed(
                    auth,
                    Method::POST,
                    "/exchange/v1/orders/cancel_all",
                    &json!({"market": market}),
                    Clock::CancelAll,
                )
                .await?;
            let done = r.ok() && acknowledged(r.data.as_ref());
            (if done {
                &mut out.cancelled
            } else {
                &mut out.failed
            })
            .extend(ids);
        }
        Ok(out)
    }

    /// Exit every open futures position with CoinDCX's Exit Position call
    /// (web `close_all_positions`). Spot coins are not positions and are
    /// left alone: squaring off would sell coins held as investments.
    pub(crate) async fn close_all(&self, auth: &AuthToken) -> Result<CloseAllResult> {
        let positions: Vec<Value> = self
            .futures_positions(auth)
            .await?
            .into_iter()
            .filter(|p| to_number(p.get("active_pos")).unwrap_or(0.0) != 0.0)
            .collect();
        let mut out = CloseAllResult::default();
        for p in &positions {
            let pair = super::mapping::text(p.get("pair"));
            let id = super::mapping::text(p.get("id"));
            let symbol = self.resolver().oa_symbol_or_raw(&pair, EXCHANGE);
            let label = format!(
                "{} ({})",
                if symbol.is_empty() { &id } else { &symbol },
                EXCHANGE
            );
            let exit = async {
                let r = self
                    .write(
                        auth,
                        "/exchange/v1/derivatives/futures/positions/exit",
                        &json!({"id": id}),
                        Clock::Order,
                    )
                    .await?;
                if r.ok() && acknowledged(r.data.as_ref()) {
                    Ok(OrderResponse {
                        order_id: id.clone(),
                        message: None,
                    })
                } else {
                    Err(not_placed(&r))
                }
            };
            out.record(&label, outcome::placing(exit).await);
        }
        Ok(out)
    }

    /// Net size of a symbol: positive long, negative short, 0 flat (web
    /// `get_open_position`). A read that fails is an error, never flat.
    pub(crate) async fn open_position(
        &self,
        auth: &AuthToken,
        symbol: &str,
        exchange: Exchange,
    ) -> Result<Decimal> {
        let row = self
            .resolver()
            .by_symbol(exchange.as_str(), symbol)
            .ok_or_else(|| {
                outcome::refusal(format!(
                    "Symbol '{}' not found on {}. Download the master contract and retry.",
                    symbol, EXCHANGE
                ))
            })?;
        let kind = tradable(symbol, exchange, &row)?;
        let positions = self.raw_positions(auth).await?;
        let want = match kind {
            Tradable::Spot => super::mapping::Kind::Spot,
            Tradable::Perpetual => super::mapping::Kind::Futures,
        };
        Ok(positions
            .iter()
            .find(|p| p.kind == want && p.name == row.brsymbol)
            .map(|p| p.size)
            .unwrap_or_default())
    }
}
