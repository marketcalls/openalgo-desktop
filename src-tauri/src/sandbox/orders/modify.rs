//! Changing a resting order (web `OrderManager.modify_order`,
//! openalgo#2891 and #2908). The new terms are checked as a
//! whole, and the margin the order holds moves with them; a change that is
//! refused leaves the order and the funds as they were.

use super::{get_by_orderid, given, ModifyRequest};
use crate::sandbox::config::SandboxConfig;
use crate::sandbox::core::{blocking, Core};
use crate::sandbox::db::OrderRow;
use crate::sandbox::placement::undeliverable;
use crate::sandbox::replies::OrderMessage;
use crate::sandbox::types::{
    dec_to_db, Action, PriceType, Product, SandboxError, SbResult, CRYPTO, LOT_SIZE_EXCHANGES,
};
use crate::sandbox::{funds, holdings, positions, stop_triggers};
use rusqlite::{params, Connection};
use rust_decimal::Decimal;
use std::sync::Arc;

/// Why a stop loss that fired keeps its trigger.
const ALREADY_TRIGGERED: &str = "This stop loss has already triggered and is now a limit order, so its trigger price cannot be changed. Change the price or quantity, or cancel it and place a new stop loss order.";

/// Change an order's quantity, price or trigger price.
pub(crate) async fn modify(
    core: &Arc<Core>,
    orderid: &str,
    m: ModifyRequest,
) -> SbResult<OrderMessage> {
    let orderid = orderid.to_string();
    blocking(core, move |c| {
        c.db.with_tx(|tx| {
            let Some(order) = get_by_orderid(tx, c.user(), &orderid)? else {
                return Err(SandboxError::not_found(format!(
                    "Order {orderid} not found"
                )));
            };
            if !order.order_status.is_pending() {
                return Err(SandboxError::bad_request(format!(
                    "Cannot modify order in {} status",
                    order.order_status.as_str()
                )));
            }
            let changed = with_new_terms(c, &order, &m)?;
            if changed.trigger_price != order.trigger_price {
                // A touch of the trigger it had says nothing about the new one,
                // also when the trigger comes back later.
                stop_triggers::forget(tx, &order)?;
            }
            apply(tx, c, &order, changed)?;
            Ok(OrderMessage::new(
                order.orderid,
                "Order modified successfully",
            ))
        })
    })
    .await
}

/// `order` with the new terms, or why it does not take them. Nothing is
/// written.
fn with_new_terms(core: &Core, order: &OrderRow, m: &ModifyRequest) -> SbResult<OrderRow> {
    let mut changed = order.clone();
    let refuse = |message: String| Err(SandboxError::bad_request(message));
    if let Some(quantity) = m.quantity {
        if quantity <= 0 {
            return refuse("Quantity must be positive".to_string());
        }
        if LOT_SIZE_EXCHANGES.contains(&order.exchange.as_str()) {
            if let Some(meta) = core.symbol(&order.symbol, &order.exchange) {
                let lot = if meta.lotsize > 0 { meta.lotsize } else { 1 };
                if quantity % lot != 0 {
                    return refuse(format!("Quantity must be in multiples of lot size {lot}"));
                }
            }
        }
        changed.quantity = quantity;
        changed.pending_quantity = quantity;
    }
    let kind = order.price_type;
    if let Some(price) = given(m.price) {
        if !kind.has_price() {
            return refuse(format!("{} orders do not accept a price", kind.as_str()));
        }
        changed.price = Some(price);
    }
    if let Some(trigger) = given(m.trigger_price) {
        if !kind.has_trigger() {
            return refuse(format!(
                "{} orders do not accept a trigger_price",
                kind.as_str()
            ));
        }
        if kind != PriceType::Sl || order.awaits_trigger() {
            changed.trigger_price = Some(trigger);
        } else if !same_as_reported(order, trigger) {
            return refuse(ALREADY_TRIGGERED.to_string());
        }
    }
    Ok(changed)
}

/// Whether a client that sends `trigger` sends back what it was shown: the
/// books report a crypto price in full and any other to two decimals.
fn same_as_reported(order: &OrderRow, trigger: Decimal) -> bool {
    order.trigger_price.is_some_and(|kept| {
        kept == trigger || (order.exchange != CRYPTO && kept.round_dp(2) == trigger.round_dp(2))
    })
}

/// Write the new terms and move the reservation to what the order needs with
/// them. A refusal rolls the whole change back.
fn apply(tx: &Connection, core: &Core, order: &OrderRow, changed: OrderRow) -> SbResult<()> {
    let unchanged = |reason: &str| {
        SandboxError::bad_request(format!(
            "{}. The order is unchanged.",
            reason.trim_end_matches('.')
        ))
    };
    let cfg = SandboxConfig::load(tx)?;
    let position = positions::get(
        tx,
        &order.user_id,
        &order.symbol,
        &order.exchange,
        order.product.as_str(),
    )?
    .map_or(0, |p| p.quantity);
    let delivers = order.product == Product::Cnc && order.action == Action::Sell;
    if delivers && changed.quantity != order.quantity {
        let held = holdings::get(tx, &order.user_id, &order.symbol, &order.exchange)?
            .map_or(0, |h| h.quantity.max(0));
        if let Some(reason) = undeliverable(&order.symbol, changed.quantity, position, held) {
            return Err(unchanged(&reason));
        }
    }
    let size = core.contract_value(&order.symbol, &order.exchange);
    let margin = positions::margin_needed_at_fill(&cfg, &changed, position, size);
    // An instrument the broker dropped from its list has no size to work with.
    let listed = core.symbol(&order.symbol, &order.exchange).is_some();
    if positions::margin_price(&changed) <= Decimal::ZERO || (margin > Decimal::ZERO && !listed) {
        return Err(unchanged(
            "The margin for the new quantity and price could not be worked out",
        ));
    }
    let now = core.now_ts();
    let moved = funds::apply(tx, &order.user_id, cfg.starting_capital, &now, |f| {
        funds::margin_delta(f, margin - order.margin_blocked)
    })?;
    if let Err(refusal) = moved {
        return Err(unchanged(&refusal.0));
    }
    tx.execute(
        "UPDATE sandbox_orders SET quantity = ?1, pending_quantity = ?1, price = ?2,
           trigger_price = ?3, margin_blocked = ?4, update_timestamp = ?5
         WHERE id = ?6",
        params![
            changed.quantity,
            changed.price.map(dec_to_db),
            changed.trigger_price.map(dec_to_db),
            dec_to_db(margin),
            now,
            order.id
        ],
    )?;
    Ok(())
}
