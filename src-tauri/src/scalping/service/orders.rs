//! Scalping orders: the lot rules on an entry, entries, and where a Close
//! begins (`closes` carries it out).

use super::closes;
use super::{
    allowed_products, err, is_derivative, is_order_exchange, mode_name, py_int, text,
    MAX_ORDER_QUANTITY, VALID_ACTIONS,
};
use crate::scalping::monitor::{Entry, NotClosed, MAX_LOTS, SCALPING_STRATEGY};
use crate::scalping::unconfirmed::{self, NewPending};
use crate::services::core::{analyze_mode, Reply};
use crate::services::order_service::Route;
use crate::state::AppState;
use serde_json::{json, Map, Value};
use std::sync::Arc;

/// The lot rules on an entry: whole lots, at most `MAX_LOTS`, under the
/// exchange freeze.
pub fn validate_quantity(
    ctx: &AppState,
    symbol: &str,
    exchange: &str,
    quantity: i64,
) -> Option<String> {
    let lot = ctx
        .symbols
        .by_symbol(exchange, symbol)
        .map(|r| i64::from(r.lot_size))
        .filter(|l| *l > 0);
    let Some(lot) = lot else {
        return Some(format!(
            "Unknown symbol or lot size unavailable: {}",
            symbol
        ));
    };
    if quantity % lot != 0 {
        return Some(format!(
            "quantity must be a whole number of lots (lot size {})",
            lot
        ));
    }
    if quantity > MAX_LOTS * lot {
        return Some(format!("quantity exceeds the {}-lot cap", MAX_LOTS));
    }
    let freeze = ctx.freeze.for_option(symbol, exchange);
    if freeze > 0 && quantity > freeze {
        return Some(format!(
            "quantity exceeds the exchange freeze limit ({})",
            freeze
        ));
    }
    None
}

pub(super) struct OrderFields {
    pub symbol: String,
    pub exchange: String,
    pub action: String,
    pub product: String,
    pub quantity: i64,
}

fn order_fields(body: &Map<String, Value>, default_product: &str) -> Result<OrderFields, Reply> {
    let symbol = text(body, "symbol");
    let exchange = text(body, "exchange").to_uppercase();
    let action = text(body, "action").to_uppercase();
    let product = {
        let p = text(body, "product").to_uppercase();
        if p.is_empty() {
            default_product.to_string()
        } else {
            p
        }
    };
    let quantity = py_int(body.get("quantity")).unwrap_or(0);
    if symbol.is_empty() {
        return Err(err(400, "symbol is required"));
    }
    if !is_order_exchange(&exchange) {
        return Err(err(400, format!("Invalid exchange: {}", exchange)));
    }
    if !VALID_ACTIONS.contains(&action.as_str()) {
        return Err(err(400, format!("Invalid action: {}", action)));
    }
    if !allowed_products(&exchange).contains(&product.as_str()) {
        return Err(err(
            400,
            format!("Invalid product for {}: {}", exchange, product),
        ));
    }
    if quantity <= 0 {
        return Err(err(400, "quantity must be positive"));
    }
    if quantity > MAX_ORDER_QUANTITY {
        return Err(err(400, "quantity exceeds the safety limit"));
    }
    Ok(OrderFields {
        symbol,
        exchange,
        action,
        product,
        quantity,
    })
}

fn accepted(r: &Reply) -> bool {
    r.is_success() && r.body.get("status").and_then(Value::as_str) != Some("error")
}

/// `POST /scalping/api/order`: one MARKET entry.
pub async fn place(ctx: &AppState, body: &Map<String, Value>) -> Reply {
    let f = match order_fields(body, "MIS") {
        Ok(f) => f,
        Err(r) => return r,
    };
    if is_derivative(&f.exchange) {
        if let Some(lots) = body.get("lots").filter(|v| !v.is_null()) {
            let Ok(lots) = py_int(Some(lots)) else {
                return err(400, "lots must be an integer");
            };
            if !(1..=MAX_LOTS).contains(&lots) {
                return err(400, format!("lots must be between 1 and {}", MAX_LOTS));
            }
        }
        if let Some(e) = validate_quantity(ctx, &f.symbol, &f.exchange, f.quantity) {
            return err(400, e);
        }
    }
    let req = json!({
        "strategy": SCALPING_STRATEGY,
        "symbol": f.symbol,
        "exchange": f.exchange,
        "action": f.action,
        "pricetype": "MARKET",
        "product": f.product,
        "quantity": f.quantity,
        "price": 0,
        "trigger_price": 0,
        "disclosed_quantity": 0,
    });
    // The side is decided once, before the order goes out, and the list row
    // names that side: read after the await, a toggle flipped while the
    // order was in flight tagged a live entry as a sandbox one (LOG-09).
    let analyze = match analyze_mode(ctx) {
        Ok(a) => a,
        Err(r) => return r,
    };
    let mode = mode_name(analyze);
    if let Some(r) = unconfirmed::refuse_repeat(ctx, mode, &f.symbol, &f.exchange, &f.product) {
        return r;
    }
    let monitor = &ctx.scalping.monitor;
    let leg = monitor.exit_leg(mode, &f.symbol, &f.exchange, &f.product);
    if let Err(NotClosed::Refused(status, why)) = monitor.entry_allowed(&leg).await {
        return err(status, why);
    }
    let sent_at = ctx.now();
    let r = crate::services::order_service::place_order_decided(
        ctx,
        &req,
        Route::INTERNAL,
        analyze,
        true,
    )
    .await;
    if r.is_uncertain() {
        return unconfirmed::note(
            ctx,
            &NewPending {
                mode,
                kind: "entry",
                symbol: &f.symbol,
                exchange: &f.exchange,
                product: &f.product,
                action: &f.action,
                quantity: f.quantity,
                client_tag: r.client_tag(),
            },
        );
    }
    if accepted(&r) {
        if let Err(e) = ctx
            .scalping
            .store
            .track(&f.symbol, &f.exchange, &f.product, mode)
        {
            tracing::error!("Scalping list could not record {}: {}", f.symbol, e);
        }
        let entry = Entry {
            order_id: r.body["orderid"].as_str().unwrap_or_default(),
            action: &f.action,
            quantity: f.quantity,
            sent_at,
        };
        monitor.entered(&leg, entry).await;
    }
    r
}

/// `POST /scalping/api/close_leg`: one position, at most the quantity asked.
pub async fn close_leg(ctx: &AppState, body: &Map<String, Value>) -> Reply {
    let f = match order_fields(body, "NRML") {
        Ok(f) => f,
        Err(r) => return r,
    };
    let analyze = match analyze_mode(ctx) {
        Ok(a) => a,
        Err(r) => return r,
    };
    closes::close_row(ctx, analyze, &f).await
}

/// `POST /scalping/api/close_all`: only the scalping list's open positions.
pub async fn close_all(ctx: &Arc<AppState>) -> Reply {
    // One side for the list, the position book and every exit.
    match analyze_mode(ctx) {
        Ok(analyze) => closes::close_listed(ctx, analyze).await,
        Err(r) => r,
    }
}

/// `POST /scalping/api/cancel_all`.
pub async fn cancel_all(ctx: &AppState) -> Reply {
    crate::services::order_service::cancel_all_orders(ctx, &json!({}), Route::INTERNAL).await
}
