//! CoinDCX numbers and book rows <-> OpenAlgo (web `mapping/numbers.py`,
//! `mapping/order_data.py`).
//!
//! Two products share the `CRYPTO` exchange: spot (`SPOT`, keyed by market
//! name such as `BTCINR`, the master's `brsymbol`) and USDT-margined
//! perpetual futures (`PERPFUT`, keyed by pair such as `B-BTC_USDT`, the
//! master's token and `brsymbol`). Raw rows are kept as CoinDCX sent them
//! and tagged with their product ([`Kind`]), as the web tags `_kind`.
//! Spot books report product `CNC`, futures `NRML`.

use crate::brokers::common::symbols::SymbolResolver;
use crate::brokers::types::{ExactRow, Order, Position, Trade, Traded};
use chrono::{DateTime, TimeZone, Utc};
use rust_decimal::prelude::{FromPrimitive, ToPrimitive};
use rust_decimal::Decimal;
use serde_json::Value;
use std::str::FromStr;

/// The OpenAlgo exchange of every CoinDCX instrument.
pub const EXCHANGE: &str = "CRYPTO";
/// The prefix of a spot token (`S:B-BTC_USDT`): the pair alone names the
/// futures contract too.
pub const SPOT_TOKEN_PREFIX: &str = "S:";
/// Futures margin currency (web `FUTURES_MARGIN_CURRENCY`).
pub const MARGIN_CURRENCY: &str = "USDT";

/// A number from the broker (web `to_number`): `None` for null, blank,
/// `-`, NaN and infinity, so a field CoinDCX did not send stays absent and
/// is never read as 0.
pub fn to_number(v: Option<&Value>) -> Option<f64> {
    let x = match v? {
        Value::Number(n) => n.as_f64()?,
        Value::String(s) => {
            let t = s.trim();
            if t.is_empty() || t == "-" {
                return None;
            }
            t.parse::<f64>().ok()?
        }
        _ => return None,
    };
    x.is_finite().then_some(x)
}

/// An exact size from the broker's number or text, for sizes that must not
/// pass through a float (`0.0001` BTC).
pub fn to_decimal(v: Option<&Value>) -> Option<Decimal> {
    match v? {
        Value::String(s) => {
            let t = s.trim();
            Decimal::from_str(t)
                .or_else(|_| Decimal::from_scientific(t))
                .ok()
        }
        Value::Number(n) => match n.as_i64() {
            Some(i) => Some(Decimal::from(i)),
            None => Decimal::from_str(&n.to_string())
                .or_else(|_| Decimal::from_scientific(&n.to_string()))
                .ok(),
        },
        _ => None,
    }
}

/// A decimal string with no exponent and no trailing zeros (web
/// `to_plain_string`: `1e-05` -> `0.00001`, `5.000` -> `5`).
pub fn plain(d: Decimal) -> String {
    let t = d.normalize().to_string();
    if t == "-0" {
        "0".into()
    } else {
        t
    }
}

/// [`plain`] of a float price, read through its shortest text as the web
/// reads `str(float)`.
pub fn plain_f64(x: f64) -> String {
    Decimal::from_str(&format!("{}", x))
        .or_else(|_| Decimal::from_f64(x).ok_or(()))
        .map(plain)
        .unwrap_or_else(|_| "0".into())
}

/// Which product a raw row belongs to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Spot,
    Futures,
}

/// A raw CoinDCX row and its product.
#[derive(Debug, Clone, PartialEq)]
pub struct Row {
    pub kind: Kind,
    pub v: Value,
}

impl Row {
    pub fn new(kind: Kind, v: Value) -> Self {
        Self { kind, v }
    }

    pub fn str(&self, key: &str) -> String {
        text(self.v.get(key))
    }

    pub fn num(&self, key: &str) -> Option<f64> {
        to_number(self.v.get(key))
    }

    pub fn dec(&self, key: &str) -> Option<Decimal> {
        to_decimal(self.v.get(key))
    }

    fn product(&self) -> &'static str {
        match self.kind {
            Kind::Spot => "CNC",
            Kind::Futures => "NRML",
        }
    }
}

/// A field as text: a string as is, a number in its JSON form, else empty.
pub fn text(v: Option<&Value>) -> String {
    match v {
        Some(Value::String(s)) => s.clone(),
        Some(Value::Null) | None => String::new(),
        Some(other) => other.to_string(),
    }
}

/// CoinDCX order status -> OpenAlgo (web `_STATUS`). A stop not yet
/// triggered is `trigger pending` on the web and shown as `open` in its
/// book and statistics, so it is `open` here.
pub fn map_status(status: &str) -> String {
    match status.trim().to_ascii_lowercase().as_str() {
        "init" | "initial" | "open" | "partially_filled" | "untriggered" => "open".into(),
        "filled" => "complete".into(),
        "cancelled" | "canceled" | "partially_cancelled" | "partially_canceled" => {
            "cancelled".into()
        }
        "rejected" => "rejected".into(),
        other => other.to_string(),
    }
}

/// CoinDCX `order_type` -> OpenAlgo price type (web `_PRICETYPE`).
pub fn map_price_type(order_type: &str) -> &'static str {
    match order_type.trim().to_ascii_lowercase().as_str() {
        "market_order" | "market" => "MARKET",
        "limit_order" | "limit" => "LIMIT",
        "stop_limit" | "take_profit_limit" => "SL",
        "stop_market" | "take_profit_market" => "SL-M",
        _ => "",
    }
}

/// Epoch milliseconds or an ISO-8601 text -> `YYYY-MM-DD HH:MM:SS` IST
/// (web `_to_ist`); empty when unreadable.
pub fn to_ist(v: Option<&Value>) -> String {
    epoch_ms(v)
        .and_then(|ms| Utc.timestamp_millis_opt(ms).single())
        .map(|t| {
            t.with_timezone(&crate::clock::ist_offset())
                .format("%Y-%m-%d %H:%M:%S")
                .to_string()
        })
        .unwrap_or_default()
}

/// Epoch milliseconds of a CoinDCX time: a number of ms, or ISO-8601 text
/// (`2026-12-18T04:00:00.000Z`) (web `_created_ms`).
pub fn epoch_ms(v: Option<&Value>) -> Option<i64> {
    match v? {
        Value::Number(n) => n.as_f64().map(|x| x as i64),
        Value::String(s) if !s.trim().is_empty() => {
            let t = s.trim().replace('Z', "+00:00");
            DateTime::parse_from_rfc3339(&t)
                .ok()
                .or_else(|| DateTime::parse_from_str(&t, "%Y-%m-%dT%H:%M:%S%.f%:z").ok())
                .map(|d| d.timestamp_millis())
                .or_else(|| {
                    chrono::NaiveDateTime::parse_from_str(s.trim(), "%Y-%m-%dT%H:%M:%S%.f")
                        .ok()
                        .map(|n| n.and_utc().timestamp_millis())
                })
        }
        _ => None,
    }
}

/// The OpenAlgo symbol of a spot market or a futures pair, else the raw
/// name (web `_symbol_for`).
fn symbol_for(name: &str, symbols: &SymbolResolver) -> String {
    symbols
        .oa_symbol(name, EXCHANGE)
        .unwrap_or_else(|| name.to_string())
}

fn whole(d: Decimal) -> i32 {
    d.trunc().to_i32().unwrap_or(0)
}

/// What an order filled, exactly, or `None` where its row does not say.
///
/// CoinDCX's `remaining_quantity` is what can still fill, so it drops to 0
/// when an order is cancelled and the rest shows as `cancelled_quantity`:
/// `total - remaining` alone (the web's fill) reads a cancelled order as
/// filled in full. Its spot REST rows are documented without the cancelled
/// size; there `cancelled` means nothing filled (a part that did is
/// `partially_cancelled`), unless the row carries an average price.
fn filled_size(o: &Row) -> Option<Decimal> {
    let total = o.dec("total_quantity")?;
    let remaining = o.dec("remaining_quantity")?;
    let cancelled = o.dec("cancelled_quantity").unwrap_or_default();
    let status = o.str("status").trim().to_ascii_lowercase();
    let filled = match status.as_str() {
        "rejected" => Decimal::ZERO,
        "cancelled" | "canceled" | "partially_cancelled" | "partially_canceled" => {
            if cancelled > Decimal::ZERO {
                total - cancelled
            } else if remaining > Decimal::ZERO {
                total - remaining
            } else if status.starts_with("cancel") && o.num("avg_price").unwrap_or(0.0) == 0.0 {
                Decimal::ZERO
            } else {
                return None;
            }
        }
        _ => total - remaining - cancelled,
    };
    Some(filled.max(Decimal::ZERO))
}

/// An order-book row with its exact size (web `map_order_data` and
/// `transform_order_data`). The filled quantity goes out only when it is
/// whole: the shared row carries whole units, and a truncated fill would
/// misstate it.
pub fn map_order(o: &Row, symbols: &SymbolResolver) -> ExactRow<Order> {
    let spot = o.kind == Kind::Spot;
    let name = if spot {
        let m = o.str("market");
        if m.is_empty() {
            o.str("symbol")
        } else {
            m
        }
    } else {
        o.str("pair")
    };
    let total = o.dec("total_quantity");
    let remaining = o.dec("remaining_quantity");
    let filled = filled_size(o);
    let size = total.unwrap_or_default().normalize();
    let row = Order {
        order_id: o.str("id"),
        exchange_order_id: None,
        symbol: symbol_for(&name, symbols),
        exchange: EXCHANGE.into(),
        side: o.str("side").to_ascii_uppercase(),
        quantity: whole(size),
        filled_quantity: filled.map(whole).unwrap_or(0),
        pending_quantity: remaining.map(whole).unwrap_or(0),
        price: o
            .num(if spot { "price_per_unit" } else { "price" })
            .unwrap_or(0.0),
        trigger_price: o.num("stop_price").unwrap_or(0.0),
        average_price: o.num("avg_price").unwrap_or(0.0),
        order_type: map_price_type(&o.str("order_type")).into(),
        product: o.product().into(),
        status: map_status(&o.str("status")),
        validity: "GTC".into(),
        order_timestamp: to_ist(o.v.get("created_at")),
        exchange_timestamp: None,
        rejection_reason: None,
        order_tag: None,
        reported_filled_quantity: filled
            .filter(|f| f.fract().is_zero())
            .and_then(|f| f.to_i32()),
    };
    ExactRow {
        row,
        quantity: size,
        filled,
    }
}

/// A trade-book row with its exact size (web `map_trade_data` and
/// `transform_tradebook_data`): spot fills name their market in `symbol`,
/// futures fills their pair.
pub fn map_trade(t: &Row, symbols: &SymbolResolver) -> ExactRow<Trade> {
    let name = match t.kind {
        Kind::Spot => t.str("symbol"),
        Kind::Futures => t.str("pair"),
    };
    let size = t.dec("quantity").unwrap_or_default().normalize();
    let qty = t.num("quantity").unwrap_or(0.0);
    let price = t.num("price").unwrap_or(0.0);
    let row = Trade {
        order_id: t.str("order_id"),
        trade_id: t.str("id"),
        symbol: symbol_for(&name, symbols),
        exchange: EXCHANGE.into(),
        product: t.product().into(),
        side: t.str("side").to_ascii_uppercase(),
        quantity: whole(size),
        traded: Traded::fill_of(size),
        average_price: price,
        trade_value: qty * price,
        timestamp: to_ist(t.v.get("timestamp")),
        order_tag: None,
    };
    ExactRow {
        row,
        quantity: size,
        filled: None,
    }
}

/// One position: a futures row, or a spot coin balance carried by its
/// market (web `get_positions`).
#[derive(Debug, Clone, PartialEq)]
pub struct RawPosition {
    pub kind: Kind,
    /// Spot: the market (`BTCINR`); futures: the pair.
    pub name: String,
    /// Futures: CoinDCX's position id, which its exit call takes.
    pub id: String,
    /// Signed size: futures `active_pos`, spot the coin's total balance.
    pub size: Decimal,
    pub avg_price: Option<f64>,
    /// Last price from the live snapshot, when it could be read.
    pub ltp: Option<f64>,
}

impl RawPosition {
    pub fn futures(p: &Value) -> Self {
        let r = Row::new(Kind::Futures, p.clone());
        Self {
            kind: Kind::Futures,
            name: r.str("pair"),
            id: r.str("id"),
            size: r.dec("active_pos").unwrap_or_default().normalize(),
            avg_price: r.num("avg_price"),
            ltp: None,
        }
    }

    /// Whether a futures row is a position to show: an open size or an
    /// open order's pending size (web `get_positions`).
    pub fn futures_shown(p: &Value) -> bool {
        let n = |k: &str| to_number(p.get(k)).unwrap_or(0.0);
        n("active_pos") != 0.0 || n("inactive_pos_buy") != 0.0 || n("inactive_pos_sell") != 0.0
    }
}

/// A position-book row with its exact size (web `map_position_data` and
/// `transform_positions_data`). A spot balance carries no entry price, so
/// no P&L is derived for it.
pub fn map_position(p: &RawPosition, symbols: &SymbolResolver) -> ExactRow<Position> {
    let spot = p.kind == Kind::Spot;
    let qty = p.size.to_f64().unwrap_or(0.0);
    let avg = if spot {
        0.0
    } else {
        p.avg_price.unwrap_or(0.0)
    };
    let pnl = match p.ltp {
        Some(ltp) if !spot && avg != 0.0 => (ltp - avg) * qty,
        _ => 0.0,
    };
    let row = Position {
        symbol: symbol_for(&p.name, symbols),
        exchange: EXCHANGE.into(),
        product: if spot { "CNC" } else { "NRML" }.into(),
        quantity: whole(p.size),
        overnight_quantity: 0,
        average_price: avg,
        ltp: p.ltp.unwrap_or(0.0),
        pnl,
        realized_pnl: 0.0,
        unrealized_pnl: pnl,
        buy_quantity: 0,
        buy_value: 0.0,
        sell_quantity: 0,
        sell_value: 0.0,
        average_price_basis: None,
    };
    ExactRow {
        row,
        quantity: p.size,
        filled: None,
    }
}
