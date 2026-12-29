//! Books and account (web `orderbook_service.py`, `tradebook_service.py`,
//! `positionbook_service.py`, `holdings_service.py`, `funds_service.py`,
//! `orderstatus_service.py`, `openposition_service.py`, `pnl_symbols.py`).
//!
//! In analyzer mode every call is answered by the sandbox engine with its
//! analyze-mode shape (`"mode":"analyze"`); live calls go to the broker and
//! are shaped like the web's broker `transform_*` functions. Books always
//! carry OpenAlgo symbols (the adapters translate).

use super::core::{
    analyze_mode, analyzer_logged, broker_handle, float, round2, s, BrokerHandle, Reply, UNEXPECTED,
};
use crate::brokers::common::mapping::position_product;
use crate::brokers::common::order_poll;
use crate::brokers::common::symbols::SymbolResolver;
use crate::brokers::types::{ExactRow, Funds, Holding, Order, Position, Trade, Traded};
use crate::scalping::store::{MODE_ANALYZE, MODE_LIVE};
use crate::state::AppState;
use rust_decimal::prelude::ToPrimitive;
use rust_decimal::Decimal;
use serde_json::{json, Value};

fn sandbox<T: serde::Serialize>(r: crate::sandbox::SbResult<T>) -> Reply {
    match r {
        Ok(v) => Reply::from_ser(&v),
        Err(e) => Reply::sandbox(&e),
    }
}

fn broker_fail(e: &crate::error::AppError) -> Reply {
    match e {
        crate::error::AppError::Unsupported(_) => Reply::error(501, e.client_message()),
        _ => {
            tracing::warn!("Broker book request failed: {}", e.code());
            Reply::broker_failure(e, 500)
        }
    }
}

fn handle(ctx: &AppState) -> Result<BrokerHandle, Reply> {
    broker_handle(ctx)
}

// ------------------------------------------------------------------ shaping

/// Web orderbook row (`transform_order_data` + `format_order_data`).
pub fn order_row(o: &Order) -> Value {
    let mut row = json!({
        "symbol": o.symbol,
        "exchange": o.exchange,
        "action": o.side,
        "quantity": o.quantity,
        "price": order_poll::book_price(o),
        "trigger_price": round2(o.trigger_price),
        "pricetype": o.order_type,
        "product": o.product,
        "orderid": o.order_id,
        "order_status": o.status,
        "timestamp": o.order_timestamp,
    });
    with_order_tag(&mut row, o.order_tag.as_deref());
    // The fill the broker confirmed, where its web book rows carry one
    // (Zerodha, web #2506); other rows have no such key.
    if let Some(filled) = o.reported_filled_quantity {
        row["filled_quantity"] = json!(filled);
    }
    row
}

/// An order row with the prices as the broker gave them, for code that
/// compares them with what was sent or sends them back. The public book
/// rounds to two decimals, as the web's does, which is not the order's
/// price on a finer tick (currency at 0.0025, most crypto).
pub fn unrounded_order_row(o: &Order) -> Value {
    let mut row = order_row(o);
    if !o.order_type.eq_ignore_ascii_case("MARKET") {
        set(&mut row, "price", json!(o.price));
    }
    set(&mut row, "trigger_price", json!(o.trigger_price));
    row
}

/// The `order_tag` key a broker's web book rows carry (Kotak `GuiOrdId`,
/// web #2145); other brokers' rows have no such key.
fn with_order_tag(row: &mut Value, tag: Option<&str>) {
    if let (Some(tag), Some(map)) = (tag, row.as_object_mut()) {
        map.insert("order_tag".into(), Value::String(tag.to_string()));
    }
}

/// Web `calculate_order_statistics`.
pub fn order_statistics(orders: &[Order]) -> Value {
    let count = |f: &dyn Fn(&Order) -> bool| orders.iter().filter(|o| f(o)).count() as i64;
    json!({
        "total_buy_orders": count(&|o| o.side.eq_ignore_ascii_case("BUY")),
        "total_sell_orders": count(&|o| o.side.eq_ignore_ascii_case("SELL")),
        "total_completed_orders": count(&|o| o.status == "complete"),
        "total_open_orders": count(&|o| o.status == "open"),
        "total_rejected_orders": count(&|o| o.status == "rejected"),
    })
}

pub fn trade_row(t: &Trade) -> Value {
    let mut row = json!({
        "symbol": t.symbol,
        "exchange": t.exchange,
        "product": t.product,
        "action": t.side,
        "quantity": t.quantity,
        "average_price": round2(t.average_price),
        "trade_value": round2(t.trade_value),
        "orderid": t.order_id,
        "tradeid": t.trade_id,
        "timestamp": t.timestamp,
    });
    with_order_tag(&mut row, t.order_tag.as_deref());
    row
}

/// A trade for whoever needs proof of a fill, never on the wire: the public
/// row's quantity is the whole order's at some brokers, so what the row says
/// has traded is beside it, as `fill` or as `filled_so_far`.
pub fn trade_proof(t: &Trade) -> Value {
    let mut row = trade_row(t);
    match t.traded {
        Traded::Fill(quantity) => row["fill"] = json!(quantity),
        Traded::SoFar(quantity) => row["filled_so_far"] = json!(quantity),
        Traded::NotTold => {}
    }
    row
}

pub fn position_row(p: &Position) -> Value {
    let mut row = json!({
        "symbol": p.symbol,
        "exchange": p.exchange,
        "product": p.product,
        "quantity": p.quantity,
        "pnl": round2(p.pnl),
        "average_price": format!("{:.2}", p.average_price),
        "ltp": round2(p.ltp),
    });
    // Present only when the average is not an entry price (web
    // docs/api/account-services/positionbook.md, "When the Entry Price Is
    // Not Available"); absent on every other row.
    if let Some(basis) = &p.average_price_basis {
        row["average_price_basis"] = json!(basis);
    }
    row
}

pub fn holding_row(h: &Holding) -> Value {
    let pnlpercent = if h.average_price == 0.0 || h.ltp == 0.0 {
        0.0
    } else {
        round2((h.ltp - h.average_price) / h.average_price * 100.0)
    };
    json!({
        "symbol": h.symbol,
        "exchange": h.exchange,
        "quantity": h.quantity,
        "product": h.product,
        "average_price": float(h.average_price),
        "ltp": float(h.ltp),
        "pnl": round2(h.pnl),
        "pnlpercent": pnlpercent,
    })
}

/// The `statistics` object from portfolio totals (the broker's own when it
/// reports them, else computed from the rows).
pub fn statistics_json(stats: &crate::brokers::types::PortfolioStats) -> Value {
    json!({
        "totalholdingvalue": round2(stats.totalholdingvalue),
        "totalinvvalue": round2(stats.totalinvvalue),
        "totalprofitandloss": round2(stats.totalprofitandloss),
        "totalpnlpercentage": round2(stats.totalpnlpercentage),
    })
}

/// The margin in use: the broker's utilised debits, else its used margin.
pub(crate) fn utilised(f: &Funds) -> f64 {
    if f.utilised_debits != 0.0 {
        f.utilised_debits
    } else {
        f.used_margin
    }
}

/// Live funds: the web's broker modules format every value to two decimals
/// as strings.
pub fn live_funds(f: &Funds) -> Value {
    let used = utilised(f);
    json!({
        "availablecash": format!("{:.2}", f.available_cash),
        "collateral": format!("{:.2}", f.collateral),
        "m2mrealized": format!("{:.2}", f.m2m_realized),
        "m2munrealized": format!("{:.2}", f.m2m_unrealized),
        "utiliseddebits": format!("{:.2}", used),
    })
}

// ------------------------------------------------------------- crypto sizes
// A crypto venue (Delta Exchange) reports exact, possibly fractional sizes.
// The web's Delta mapping returns them as Python floats (`float(size)`) for
// positions and trades and as the raw size for orders, and adds the
// contract multiplier as `lot_size` to position rows. Only `CRYPTO` rows of
// a `crypto` venue take this branch; every other book is unchanged.

fn crypto_venue(h: &BrokerHandle) -> bool {
    h.broker.broker_type() == "crypto"
}

fn is_crypto_row(exchange: &str) -> bool {
    exchange == "CRYPTO"
}

/// Python `float(size)`.
pub fn crypto_float(d: Decimal) -> Value {
    json!(d.to_f64().unwrap_or(0.0))
}

/// The raw order size: an integer for whole contracts, else a float.
pub fn crypto_size(d: Decimal) -> Value {
    match d.fract().is_zero().then(|| d.to_i64()).flatten() {
        Some(n) => json!(n),
        None => crypto_float(d),
    }
}

fn set(row: &mut Value, key: &str, v: Value) {
    if let Some(m) = row.as_object_mut() {
        m.insert(key.into(), v);
    }
}

pub fn exact_order_row(e: &ExactRow<Order>) -> Value {
    let mut row = order_row(&e.row);
    if is_crypto_row(&e.row.exchange) {
        set(&mut row, "quantity", crypto_size(e.quantity));
        if let Some(filled) = e.filled {
            set(&mut row, "filled_quantity", crypto_size(filled));
        }
    }
    row
}

pub fn exact_trade_row(e: &ExactRow<Trade>) -> Value {
    let mut row = trade_row(&e.row);
    if is_crypto_row(&e.row.exchange) {
        set(&mut row, "quantity", crypto_float(e.quantity));
    }
    row
}

pub fn exact_position_row(e: &ExactRow<Position>, symbols: &SymbolResolver) -> Value {
    let mut row = position_row(&e.row);
    if is_crypto_row(&e.row.exchange) {
        set(&mut row, "quantity", crypto_float(e.quantity));
        let lot = symbols
            .contract_value(&e.row.symbol, &e.row.exchange)
            .filter(|v| *v > 0.0)
            .unwrap_or(1.0);
        set(&mut row, "lot_size", json!(lot));
    }
    row
}

// ------------------------------------------------------------------ endpoints

/// `orderbook`.
pub async fn orderbook(ctx: &AppState) -> Reply {
    let analyze = match analyze_mode(ctx) {
        Ok(a) => a,
        Err(r) => return r,
    };
    if analyze {
        return sandbox(ctx.sandbox.orderbook().await);
    }
    let h = match handle(ctx) {
        Ok(h) => h,
        Err(r) => return r,
    };
    if crypto_venue(&h) {
        return match h.broker.get_order_book_exact(&h.auth).await {
            Ok(rows) => {
                let orders: Vec<Order> = rows.iter().map(|e| e.row.clone()).collect();
                Reply::ok(json!({"status": "success", "data": {
                    "orders": rows.iter().map(exact_order_row).collect::<Vec<_>>(),
                    "statistics": order_statistics(&orders),
                }}))
            }
            Err(e) => broker_fail(&e),
        };
    }
    match h.broker.get_order_book(&h.auth).await {
        Ok(orders) => Reply::ok(json!({"status": "success", "data": {
            "orders": orders.iter().map(order_row).collect::<Vec<_>>(),
            "statistics": order_statistics(&orders),
        }})),
        Err(e) => broker_fail(&e),
    }
}

/// `tradebook`.
pub async fn tradebook(ctx: &AppState) -> Reply {
    let analyze = match analyze_mode(ctx) {
        Ok(a) => a,
        Err(r) => return r,
    };
    if analyze {
        return sandbox(ctx.sandbox.tradebook().await);
    }
    let h = match handle(ctx) {
        Ok(h) => h,
        Err(r) => return r,
    };
    if crypto_venue(&h) {
        return match h.broker.get_trade_book_exact(&h.auth).await {
            Ok(t) => Reply::ok(json!({"status": "success",
                "data": t.iter().map(exact_trade_row).collect::<Vec<_>>()})),
            Err(e) => broker_fail(&e),
        };
    }
    match h.broker.get_trade_book(&h.auth).await {
        Ok(t) => Reply::ok(json!({"status": "success",
            "data": t.iter().map(trade_row).collect::<Vec<_>>()})),
        Err(e) => broker_fail(&e),
    }
}

/// `positionbook`.
pub async fn positionbook(ctx: &AppState) -> Reply {
    let analyze = match analyze_mode(ctx) {
        Ok(a) => a,
        Err(r) => return r,
    };
    positionbook_on(ctx, analyze).await
}

/// `positionbook` from a side the caller decided once (`analyze`: the
/// sandbox), so a caller sizing orders from it sends them to the same side.
///
/// The scalping monitor notes what was read, so that the next order of the
/// page does not have to wait for the broker to know what is held. A crypto
/// venue's rows are not in the shape it reads, and a book that leaves open
/// positions out does not say what is held.
pub async fn positionbook_on(ctx: &AppState, analyze: bool) -> Reply {
    let monitor = &ctx.scalping.monitor;
    if analyze {
        let reading = monitor.reading_positions(MODE_ANALYZE);
        let reply = sandbox(ctx.sandbox.positionbook().await);
        if reply.is_success() {
            monitor.positions_read(reading, &reply.body, &[]);
        }
        return reply;
    }
    let h = match handle(ctx) {
        Ok(h) => h,
        Err(r) => return r,
    };
    if crypto_venue(&h) {
        return match h.broker.get_positions_exact(&h.auth).await {
            Ok(p) => Reply::ok(json!({"status": "success",
                "data": p.iter().map(|e| exact_position_row(e, &ctx.symbols)).collect::<Vec<_>>()})),
            Err(e) => broker_fail(&e),
        };
    }
    let reading = monitor.reading_positions(MODE_LIVE);
    match h.broker.get_positions_and_unread(&h.auth).await {
        Ok((p, unread)) => {
            let body = json!({"status": "success",
                "data": p.iter().map(position_row).collect::<Vec<_>>()});
            if h.broker.shows_every_position() {
                monitor.positions_read(reading, &body, &unread);
            }
            Reply::ok(body)
        }
        Err(e) => broker_fail(&e),
    }
}

/// `holdings`.
pub async fn holdings(ctx: &AppState) -> Reply {
    let analyze = match analyze_mode(ctx) {
        Ok(a) => a,
        Err(r) => return r,
    };
    if analyze {
        return sandbox(ctx.sandbox.holdings().await);
    }
    let h = match handle(ctx) {
        Ok(h) => h,
        Err(r) => return r,
    };
    match h.broker.get_holdings_with_totals(&h.auth).await {
        Ok(book) => Reply::ok(json!({"status": "success", "data": {
            "holdings": book.holdings.iter().map(holding_row).collect::<Vec<_>>(),
            "statistics": statistics_json(&book.statistics()),
        }})),
        Err(e) => broker_fail(&e),
    }
}

/// `funds`.
pub async fn funds(ctx: &AppState) -> Reply {
    let analyze = match analyze_mode(ctx) {
        Ok(a) => a,
        Err(r) => return r,
    };
    if analyze {
        return sandbox(ctx.sandbox.funds().await);
    }
    let h = match handle(ctx) {
        Ok(h) => h,
        Err(r) => return r,
    };
    match h.broker.get_funds(&h.auth).await {
        Ok(f) => Reply::ok(json!({"status": "success", "data": live_funds(&f)})),
        Err(e) => {
            tracing::warn!("Funds request failed: {}", e.code());
            Reply::broker_failure(&e, 500)
        }
    }
}

/// Average price of a complete order from its trade book rows, `None` when
/// the book has no row for it. The web (`orderstatus_service.py`) answers
/// the first row with the order's id.
///
/// A web defect not copied: where the order has more than one row and their
/// quantities add up to what it filled, the rows are its fills and the first
/// is one fill's price, not the order's. Flattrade's book is read that way
/// since #2480 (each row its own `flqty` and `flprc`), so the web answers a
/// SELL 120 filled 60 at 316.05 and 60 at 315.99 with 316.05 or 315.99, by
/// the book's order, never its 316.02. Such rows answer their
/// quantity-weighted average, to two decimals like the web's trade book.
/// Rows that repeat the order's quantity (Shoonya, Zebu and TradeSmart: one
/// row per fill, each with the order's `qty` and running `avgprc`) add up
/// to more than it filled and keep the web's reading, as does a single row.
pub(crate) fn traded_average_price(order: &Order, trades: &[Trade]) -> Option<f64> {
    let mut rows = trades.iter().filter(|t| t.order_id == order.order_id);
    let first = rows.next()?;
    let (mut quantity, mut value, mut count) = (
        i64::from(first.quantity),
        f64::from(first.quantity) * first.average_price,
        1_usize,
    );
    for t in rows {
        quantity += i64::from(t.quantity);
        value += f64::from(t.quantity) * t.average_price;
        count += 1;
    }
    let filled = if order.filled_quantity > 0 {
        order.filled_quantity
    } else {
        order.quantity
    };
    if count > 1 && quantity > 0 && quantity == i64::from(filled) {
        Some(round2(value / quantity as f64))
    } else {
        Some(first.average_price)
    }
}

/// `orderstatus`.
pub async fn order_status(ctx: &AppState, req: &Value) -> Reply {
    let orderid = s(req, "orderid");
    let analyze = match analyze_mode(ctx) {
        Ok(a) => a,
        Err(r) => return r,
    };
    if analyze && !orderid.is_empty() {
        return sandbox(ctx.sandbox.order_status(&orderid).await);
    }
    let h = match handle(ctx) {
        Ok(h) => h,
        Err(r) => return r,
    };
    let found = match live_order(&h, &orderid).await {
        Ok(found) => found,
        Err(e) => return broker_fail(&e),
    };
    let Some(exact) = found else {
        return Reply::error(404, format!("Order {} not found", orderid));
    };
    let order = &exact.row;
    let mut average_price = 0.0;
    if order.status.eq_ignore_ascii_case("complete") {
        if let Ok(trades) = h.broker.get_trade_book(&h.auth).await {
            average_price = traded_average_price(order, &trades).unwrap_or(0.0);
        }
    }
    let mut row = exact_order_row(&exact);
    set(&mut row, "average_price", float(average_price));
    Reply::ok(json!({"status": "success", "data": row}))
}

/// One order from the connected broker's book, with its exact size on a
/// crypto venue.
async fn live_order(
    h: &BrokerHandle,
    orderid: &str,
) -> crate::error::Result<Option<ExactRow<Order>>> {
    let rows = h.broker.get_order_book_exact(&h.auth).await?;
    Ok(rows.into_iter().find(|e| e.row.order_id == orderid))
}

/// The limit and trigger price of one order as the broker holds them, for
/// the Order Book page's Modify form: the public book it lists from rounds
/// both to two decimals, and a modification sends the form's price back.
pub async fn order_prices(ctx: &AppState, orderid: &str) -> Reply {
    let analyze = match analyze_mode(ctx) {
        Ok(a) => a,
        Err(r) => return r,
    };
    if analyze {
        return match ctx.sandbox.order_prices(orderid).await {
            Ok((price, trigger)) => prices_reply(crypto_float(price), crypto_float(trigger)),
            Err(e) => Reply::sandbox(&e),
        };
    }
    let h = match handle(ctx) {
        Ok(h) => h,
        Err(r) => return r,
    };
    match live_order(&h, orderid).await {
        Ok(Some(e)) => prices_reply(json!(e.row.price), json!(e.row.trigger_price)),
        Ok(None) => Reply::error(404, "This order is no longer in the order book."),
        Err(e) => broker_fail(&e),
    }
}

fn prices_reply(price: Value, trigger_price: Value) -> Reply {
    Reply::ok(json!({"status": "success", "data": {
        "price": price, "trigger_price": trigger_price,
    }}))
}

/// Whether a row that shows `shown` is the position of `product`: that is its
/// word, as OpenAlgo web compares it, or its broker's word for that product
/// (Nubra shows an NRML position as CNC). A question for CNC is never answered
/// with the size of an NRML row.
fn answers_for(exchange: &str, shown: &str, product: &str) -> bool {
    shown == product || position_product(exchange, shown) == product
}

/// `openposition`.
pub async fn open_position(ctx: &AppState, req: &Value) -> Reply {
    let (symbol, exchange, product) = (s(req, "symbol"), s(req, "exchange"), s(req, "product"));
    let analyze = match analyze_mode(ctx) {
        Ok(a) => a,
        Err(r) => return r,
    };
    if analyze {
        let reply = sandbox(
            ctx.sandbox
                .open_position(&symbol, &exchange, &product)
                .await,
        );
        // Logged like the web: every answer, a flat position included.
        if reply.is_success() {
            analyzer_logged(ctx, "openposition", req, &reply);
        }
        return reply;
    }
    let h = match handle(ctx) {
        Ok(h) => h,
        Err(r) => return r,
    };
    if crypto_venue(&h) {
        // Web: the position book's `quantity` (a float for crypto), or 0.
        return match h.broker.get_positions_exact(&h.auth).await {
            Ok(rows) => {
                let q = rows
                    .iter()
                    .find(|e| {
                        e.row.symbol == symbol
                            && e.row.exchange == exchange
                            && e.row.product == product
                    })
                    .map(|e| crypto_float(e.quantity))
                    .unwrap_or(json!(0));
                Reply::ok(json!({"quantity": q, "status": "success"}))
            }
            Err(e) => Reply::broker_failure(&e, 500),
        };
    }
    match h.broker.get_positions(&h.auth).await {
        Ok(rows) => {
            let q = rows
                .iter()
                .find(|p| {
                    p.symbol == symbol
                        && p.exchange == exchange
                        && answers_for(&exchange, &p.product, &product)
                })
                .map(|p| p.quantity)
                .unwrap_or(0);
            Reply::ok(json!({"quantity": q, "status": "success"}))
        }
        Err(e) => Reply::broker_failure(&e, 500),
    }
}

/// `pnl/symbols` (sandbox only, as on the web).
pub async fn pnl_symbols(ctx: &AppState) -> Reply {
    sandbox(ctx.sandbox.pnl_symbols().await)
}

pub const PNL_LIVE_MESSAGE: &str = "This endpoint is only available in sandbox/analyzer mode";

/// Funds for the dashboard route (`/auth/dashboard-data`): the data object
/// and, in analyzer mode, `Some("analyze")`.
pub async fn funds_payload(ctx: &AppState) -> crate::error::Result<(Value, Option<&'static str>)> {
    let r = funds(ctx).await;
    if !r.is_success() {
        return Err(crate::error::AppError::Broker(if r.message().is_empty() {
            UNEXPECTED.to_string()
        } else {
            r.message()
        }));
    }
    let mode = r
        .body
        .get("mode")
        .and_then(Value::as_str)
        .map(|_| "analyze");
    Ok((r.body.get("data").cloned().unwrap_or(Value::Null), mode))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn order(side: &str, status: &str, pricetype: &str) -> Order {
        Order {
            order_tag: None,
            reported_filled_quantity: None,
            order_id: "1".into(),
            exchange_order_id: None,
            symbol: "SBIN".into(),
            exchange: "NSE".into(),
            side: side.into(),
            quantity: 10,
            filled_quantity: 0,
            pending_quantity: 10,
            price: 801.256,
            trigger_price: 0.0,
            average_price: 0.0,
            order_type: pricetype.into(),
            product: "MIS".into(),
            status: status.into(),
            validity: "DAY".into(),
            order_timestamp: "2026-10-05 10:00:00".into(),
            exchange_timestamp: None,
            rejection_reason: None,
        }
    }

    #[test]
    fn live_order_rows_match_the_web_transform() {
        let r = order_row(&order("BUY", "open", "LIMIT"));
        let keys: Vec<&String> = r.as_object().unwrap().keys().collect();
        assert_eq!(keys.len(), 11);
        assert_eq!(r["price"], json!(801.26));
        assert_eq!(
            order_row(&order("BUY", "complete", "MARKET"))["price"],
            json!(0.0)
        );
        let st = order_statistics(&[
            order("BUY", "open", "LIMIT"),
            order("SELL", "complete", "MARKET"),
            order("SELL", "rejected", "MARKET"),
        ]);
        assert_eq!(
            st,
            json!({"total_buy_orders": 1, "total_sell_orders": 2, "total_completed_orders": 1,
                "total_open_orders": 1, "total_rejected_orders": 1})
        );
    }

    fn trade(order_id: &str, quantity: i32, average_price: f64) -> Trade {
        Trade {
            order_tag: None,
            trade_id: order_id.into(),
            order_id: order_id.into(),
            symbol: "SBIN".into(),
            exchange: "NSE".into(),
            product: "MIS".into(),
            side: "SELL".into(),
            quantity,
            traded: Traded::NotTold,
            average_price,
            trade_value: f64::from(quantity) * average_price,
            timestamp: "10:00:00".into(),
        }
    }

    /// What a row says has traded is for the app alone: neither the public
    /// row nor the trade itself names it.
    #[test]
    fn what_a_trade_proves_is_never_on_the_wire() {
        let shown = trade_row(&trade("1", 130, 100.0));
        for (traded, key) in [
            (Traded::Fill(65), "fill"),
            (Traded::SoFar(65), "filled_so_far"),
        ] {
            let t = Trade {
                traded,
                ..trade("1", 130, 100.0)
            };
            assert_eq!(trade_row(&t), shown);
            let wire = serde_json::to_value(&t).unwrap();
            assert!(wire.get("traded").is_none(), "{wire}");
            let mut proof = shown.clone();
            proof[key] = json!(65);
            assert_eq!(trade_proof(&t), proof);
        }
        assert_eq!(trade_proof(&trade("1", 130, 100.0)), shown);
    }

    /// The web's first trade book row, unless the order's rows are its fills
    /// (Flattrade since #2480, the Flattrade orderstatus tests).
    #[test]
    fn a_traded_price_averages_the_rows_only_when_they_are_the_fills() {
        let mut o = order("SELL", "complete", "MARKET");
        o.filled_quantity = 10;
        let price = |rows: &[Trade]| traded_average_price(&o, rows);
        assert_eq!(price(&[trade("2", 10, 5.0)]), None);
        // One row, as the book has it.
        assert_eq!(price(&[trade("1", 10, 801.256)]), Some(801.256));
        // Fills making up the 10: their average, to two decimals; another
        // order's row is not one of them.
        let fills = [
            trade("1", 4, 100.0),
            trade("2", 6, 1.0),
            trade("1", 6, 101.0),
        ];
        assert_eq!(price(&fills), Some(100.6));
        // Rows repeating the order's quantity, or a fill the book lacks.
        assert_eq!(
            price(&[trade("1", 10, 100.0), trade("1", 10, 100.5)]),
            Some(100.0)
        );
        assert_eq!(
            price(&[trade("1", 4, 100.0), trade("1", 4, 101.0)]),
            Some(100.0)
        );
        // A book with no filled quantity: the order's quantity is what filled.
        o.filled_quantity = 0;
        let price = |rows: &[Trade]| traded_average_price(&o, rows);
        assert_eq!(
            price(&[trade("1", 4, 100.0), trade("1", 6, 101.0)]),
            Some(100.6)
        );
        // Rows of no quantity never divide by zero.
        o.quantity = 0;
        let price = |rows: &[Trade]| traded_average_price(&o, rows);
        assert_eq!(
            price(&[trade("1", 0, 100.0), trade("1", 0, 101.0)]),
            Some(100.0)
        );
    }

    #[test]
    fn live_funds_are_two_decimal_strings() {
        let f = Funds {
            available_cash: 125000.5,
            used_margin: 2500.25,
            collateral: 1000.0,
            ..Default::default()
        };
        assert_eq!(
            live_funds(&f),
            json!({"availablecash": "125000.50", "collateral": "1000.00", "m2mrealized": "0.00",
                "m2munrealized": "0.00", "utiliseddebits": "2500.25"})
        );
    }
}
