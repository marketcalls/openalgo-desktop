//! Which strategy, or which of OpenAlgo's own pages, sent each order (web
//! `services/order_strategies_service.py`).
//!
//! The Order Book and the Trade Book ask for it by order id, the only thing a
//! broker's order and OpenAlgo's record of it have in common. In Live that
//! record is the order's tag in the strategy book, and an order without one
//! is not known to be OpenAlgo's. In Sandbox every order is, and carries the
//! strategy itself.

use crate::error::{AppError, Result};
use crate::services::core::Reply;
use crate::services::strategy_names::{page_name, saved_names, Holder, Names};
use crate::state::AppState;
use crate::strategy::book::TaggedOrder;
use crate::strategy::RunMode;
use serde::Serialize;
use serde_json::json;
use std::collections::HashMap;
use std::sync::Arc;

/// Brokers whose trade book numbers a trade by the exchange's order id.
/// 5paisa's TradeBook answer has ExchOrderID and no BrokerOrderId, which is
/// what it returns for an order that is placed.
const TRADES_BY_EXCHANGE_ID: [&str; 1] = ["fivepaisa"];

/// Who sent one order.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct OrderOrigin {
    pub orderid: String,
    /// The tag the order carries.
    pub strategy: String,
    pub name: String,
    /// `true` is a page of OpenAlgo's, which `name` names, and not a
    /// strategy.
    pub manual: bool,
}

/// `POST /orders/strategies`: who sent each order of the Order Book, or with
/// `trades` of the Trade Book.
///
/// `matched` is false where the broker's trades do not say which order they
/// are of. An order missing from `orders` is otherwise not one of OpenAlgo's.
pub async fn order_strategies(
    ctx: &Arc<AppState>,
    mode: RunMode,
    orderids: Vec<String>,
    trades: bool,
) -> Reply {
    let matched = !trades || names_orders_of_trades(ctx, mode);
    let orders = if matched {
        order_origins(ctx, mode, orderids).await
    } else {
        Ok(Vec::new())
    };
    match orders {
        Ok(orders) => Reply::ok(json!({
            "status": "success",
            "mode": mode.as_str(),
            "matched": matched,
            "orders": orders,
        })),
        Err(e) => {
            tracing::error!("Could not read which strategy sent each order: {}", e);
            Reply::error(
                503,
                "OpenAlgo could not read which strategy sent each order. The orders \
                 themselves are not affected. Try again in a moment.",
            )
        }
    }
}

/// Whether a trade carries the id its order was placed under.
fn names_orders_of_trades(ctx: &AppState, mode: RunMode) -> bool {
    let session = ctx.get_broker_session();
    let by_exchange_id =
        session.is_some_and(|s| TRADES_BY_EXCHANGE_ID.contains(&s.broker_id.as_str()));
    mode != RunMode::Live || !by_exchange_id
}

/// The strategy or page behind each order that OpenAlgo has a record of
/// sending, in the order they were asked for.
///
/// Fails when the record cannot be read: an empty answer would say that no
/// order came from OpenAlgo.
async fn order_origins(
    ctx: &Arc<AppState>,
    mode: RunMode,
    orderids: Vec<String>,
) -> Result<Vec<OrderOrigin>> {
    let sent = match mode {
        RunMode::Live => {
            let asked = orderids.clone();
            let read = move |ctx: &AppState| ctx.strategy.book.tagged_orders(mode, &asked);
            ctx.blocking(read).await?
        }
        RunMode::Sandbox => {
            let read = ctx.sandbox.senders(orderids.clone()).await;
            read.map_err(|e| AppError::Internal(e.to_string()))?
        }
    };
    ctx.blocking(move |ctx| named(ctx, mode, &orderids, &sent))
        .await
}

fn named(
    ctx: &AppState,
    mode: RunMode,
    orderids: &[String],
    sent: &HashMap<String, TaggedOrder>,
) -> Result<Vec<OrderOrigin>> {
    let holders: Vec<Holder> = sent.values().map(Holder::of_sender).collect();
    let saved = saved_names(ctx, sent.values().map(|order| order.strategy.as_str()))?;
    let names = Names::of(holders.iter(), &saved, mode);
    let found = orderids.iter().filter_map(|id| Some((id, sent.get(id)?)));
    Ok(found
        .map(|(orderid, order)| OrderOrigin {
            orderid: orderid.clone(),
            strategy: order.strategy.clone(),
            name: names.get(&order.strategy),
            manual: page_name(&order.strategy).is_some(),
        })
        .collect())
}
