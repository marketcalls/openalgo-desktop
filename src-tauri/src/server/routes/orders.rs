//! Web `blueprints/orders.py` session routes: order actions from the pages
//! and the Action Center. CSRF is checked by the session layer; every route
//! needs the signed-in user.

use crate::server::api_v1::send;
use crate::server::envelope::{json_response, not_found};
use crate::server::middleware::User;
use crate::server::routes::webui::{int_id, JsonBody};
use crate::services::core::Reply;
use crate::services::{
    action_center_service as ac, order_strategies_service as sent,
    position_strategies_service as held, running_positions as running, ui_order_service as ui,
};
use crate::state::AppState;
use crate::strategy::RunMode;
use axum::{
    extract::{Path, Query, State},
    http::StatusCode,
    response::Response,
};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::Arc;

type Ctx = State<Arc<AppState>>;

fn field(body: &JsonBody, k: &str) -> Option<String> {
    body.non_empty(k)
}

/// The mode a request names, Live or Sandbox.
fn mode_named(name: Option<&Value>) -> Result<RunMode, Reply> {
    name.and_then(Value::as_str)
        .and_then(RunMode::parse)
        .ok_or_else(|| Reply::error(400, "Choose Live or Sandbox."))
}

/// The mode of the positions a close was pressed on, when the page names it.
fn mode_shown(body: &JsonBody) -> Result<Option<RunMode>, Reply> {
    match body.0.get("mode") {
        None => Ok(None),
        named => mode_named(named).map(Some),
    }
}

/// POST /close_position (json: symbol, exchange, product, and optionally the
/// mode of the position shown: 409 when OpenAlgo is in the other one)
pub async fn close_position(State(ctx): Ctx, body: JsonBody) -> Response {
    let (Some(symbol), Some(exchange), Some(product)) = (
        field(&body, "symbol"),
        field(&body, "exchange"),
        field(&body, "product"),
    ) else {
        return send(Reply::error(
            400,
            "Missing required parameters (symbol, exchange, product)",
        ));
    };
    match mode_shown(&body) {
        Ok(shown) => send(ui::close_position(&ctx, &symbol, &exchange, &product, shown).await),
        Err(refused) => send(refused),
    }
}

/// POST /close_all_positions (json, optional: the mode of the positions
/// shown, as for `/close_position`)
pub async fn close_all_positions(State(ctx): Ctx, body: JsonBody) -> Response {
    match mode_shown(&body) {
        Ok(shown) => send(ui::close_all_positions(&ctx, shown).await),
        Err(refused) => send(refused),
    }
}

/// GET /positions/strategies?mode=live|sandbox: which strategy holds each
/// position in one mode.
pub async fn position_strategies(
    State(ctx): Ctx,
    Query(asked): Query<HashMap<String, String>>,
) -> Response {
    let mode = asked.get("mode").map(|name| json!(name));
    match mode_named(mode.as_ref()) {
        Ok(mode) => send(held::position_strategies(&ctx, mode).await),
        Err(refused) => send(refused),
    }
}

/// More orders than any broker lets one account send in a day.
const MOST_ORDERIDS: usize = 20_000;

/// The order ids a request lists, or `None` when it does not send a list of
/// text that a day of orders fits in.
fn orderids_in(body: &JsonBody) -> Option<Vec<String>> {
    let listed = body.0.get("orderids")?.as_array()?;
    if listed.len() > MOST_ORDERIDS {
        return None;
    }
    let ids = listed.iter().map(|id| id.as_str().map(str::to_string));
    ids.collect()
}

/// POST /orders/strategies (json: mode, orderids, and trades: true for the
/// orders of the Trade Book): which strategy sent each order.
pub async fn order_strategies(State(ctx): Ctx, body: JsonBody) -> Response {
    let mode = match mode_named(body.0.get("mode")) {
        Ok(mode) => mode,
        Err(refused) => return send(refused),
    };
    let Some(orderids) = orderids_in(&body) else {
        return send(Reply::error(
            400,
            &format!("Send the order ids as a list of up to {MOST_ORDERIDS} strings."),
        ));
    };
    let trades = body.0.get("trades") == Some(&Value::Bool(true));
    send(sent::order_strategies(&ctx, mode, orderids, trades).await)
}

/// GET /positions/running?mode=live|sandbox: which running strategies and
/// scripts hold a position in one mode, for the question before a close.
pub async fn running_positions(
    State(ctx): Ctx,
    Query(asked): Query<HashMap<String, String>>,
) -> Response {
    let mode = asked.get("mode").map(|name| json!(name));
    match mode_named(mode.as_ref()) {
        Ok(mode) => send(running::running_positions(&ctx, mode).await),
        Err(refused) => send(refused),
    }
}

/// POST /positions/strategies/undecided (json: strategy, mode): whether a
/// strategy's positions from before the modes were kept apart were Live.
pub async fn settle_undecided_positions(State(ctx): Ctx, body: JsonBody) -> Response {
    let strategy = body.0.get("strategy").and_then(Value::as_str);
    let Some(strategy) = strategy.filter(|name| !name.is_empty()) else {
        return send(Reply::error(400, "Choose a strategy."));
    };
    match mode_named(body.0.get("mode")) {
        Ok(mode) => send(held::settle_undecided(&ctx, strategy, mode).await),
        Err(refused) => send(refused),
    }
}

/// POST /cancel_all_orders
pub async fn cancel_all_orders(State(ctx): Ctx) -> Response {
    send(ui::cancel_all_orders(&ctx).await)
}

/// POST /cancel_order (json: orderid)
pub async fn cancel_order(State(ctx): Ctx, body: JsonBody) -> Response {
    send(ui::cancel_order(&ctx, &body.0).await)
}

/// GET /order_prices?orderid= (desktop only): the prices the Modify form
/// starts from.
pub async fn order_prices(State(ctx): Ctx, Query(q): Query<HashMap<String, String>>) -> Response {
    let Some(orderid) = q.get("orderid").filter(|o| !o.is_empty()) else {
        return send(Reply::error(400, "Order ID is required"));
    };
    send(crate::services::account_service::order_prices(&ctx, orderid).await)
}

/// POST /modify_order
pub async fn modify_order(State(ctx): Ctx, body: JsonBody) -> Response {
    send(ui::modify_order(&ctx, &body.0).await)
}

/// POST /modify_gtt_order
pub async fn modify_gtt_order(State(ctx): Ctx, body: JsonBody) -> Response {
    send(ui::modify_gtt_order(&ctx, &body.0).await)
}

/// POST /cancel_gtt_order
pub async fn cancel_gtt_order(State(ctx): Ctx, body: JsonBody) -> Response {
    send(ui::cancel_gtt_order(&ctx, &body.0).await)
}

// ------------------------------------------------------------------ Action Center

/// POST /action-center/approve/{id}
pub async fn approve(State(ctx): Ctx, User(u): User, Path(id): Path<String>) -> Response {
    let Some(id) = int_id(&id) else {
        return not_found("/action-center/approve");
    };
    send(ac::approve(&ctx, id, &u.username).await)
}

/// POST /action-center/reject/{id} (json: reason)
pub async fn reject(
    State(ctx): Ctx,
    User(u): User,
    Path(id): Path<String>,
    body: JsonBody,
) -> Response {
    let Some(id) = int_id(&id) else {
        return not_found("/action-center/reject");
    };
    let reason = match body.0.get("reason") {
        Some(Value::String(s)) => s.clone(),
        Some(Value::Null) | None => "No reason provided".to_string(),
        Some(other) => other.to_string(),
    };
    send(ac::reject(&ctx, id, &u.username, &reason))
}

/// DELETE /action-center/delete/{id}
pub async fn delete(State(ctx): Ctx, User(u): User, Path(id): Path<String>) -> Response {
    let Some(id) = int_id(&id) else {
        return not_found("/action-center/delete");
    };
    send(ac::delete(&ctx, id, &u.username))
}

/// GET /action-center/count
pub async fn count(State(ctx): Ctx, User(u): User) -> Response {
    send(ac::count(&ctx, &u.username))
}

/// POST /action-center/approve-all
pub async fn approve_all(State(ctx): Ctx, User(u): User) -> Response {
    send(ac::approve_all(&ctx, &u.username).await)
}

/// GET /action-center/api/data?status=pending|approved|rejected|all
pub async fn data(
    State(ctx): Ctx,
    User(u): User,
    Query(q): Query<HashMap<String, String>>,
) -> Response {
    let status = q.get("status").map(String::as_str).unwrap_or("pending");
    let filter = (!status.is_empty() && status != "all").then_some(status);
    match ac::data_text(&ctx, &u.username, filter).await {
        Ok(body) => crate::server::routes::webui::ok_text(body),
        Err(e) => {
            tracing::error!("Action Center data failed: {}", e);
            json_response(
                StatusCode::INTERNAL_SERVER_ERROR,
                json!({
                    "status": "error",
                    "message": "Could not load the Action Center. Try again.",
                    "data": {"orders": [], "statistics": {
                        "total_pending": 0, "total_approved": 0, "total_rejected": 0,
                        "total_buy_orders": 0, "total_sell_orders": 0,
                    }},
                }),
            )
        }
    }
}
