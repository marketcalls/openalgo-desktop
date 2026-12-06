//! Web `blueprints/watchlist.py` and `blueprints/alerts.py`: the charting
//! terminal's watchlists and its alert firing log, per signed-in user.
//!
//! Devices read, on a table of their own ([`device_table`]): `GET
//! /watchlist/api/device/lists` gives a signed-in device the account's
//! lists, read only, with a device token holding Charts (`read:charts`) and
//! nothing else (`Access::DeviceOnly`, as chart sync's instrument read): no
//! Bearer header is the guard's 401 whatever session cookie or API key
//! comes with it. Every other watchlist route keeps the session alone, so a
//! device token reaches none of them.

use super::chart_sync::{Counted, Window};
use super::RouteSpec;
use crate::db::sqlite::alert_log;
use crate::server::envelope::{error, json_response, not_found};
use crate::server::middleware::User;
use crate::server::ratelimit::Bucket;
use crate::server::routes::webui::{failed, int_id, ok, JsonBody};
use crate::services::watchlist_service::DeviceListsReply;
use crate::services::{alert_log_service, watchlist_service};
use crate::state::AppState;
use crate::trading::chart_sync::READ_HEADERS;
use axum::{
    body::Body,
    extract::{Path, Query, State},
    http::{header, HeaderMap, HeaderName, HeaderValue, StatusCode},
    response::Response,
};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::Arc;

type Ctx = State<Arc<AppState>>;

pub const MAX_NAME_LENGTH: usize = 64;

/// The list name the body sends, trimmed; `Err` is the trader's message.
fn name_from(body: &JsonBody) -> Result<String, String> {
    let name = match body.0.get("name") {
        Some(Value::String(s)) => s.trim().to_string(),
        _ => String::new(),
    };
    if name.is_empty() {
        return Err("Name is required".into());
    }
    if name.chars().count() > MAX_NAME_LENGTH {
        return Err(format!(
            "Name must be {} characters or fewer",
            MAX_NAME_LENGTH
        ));
    }
    Ok(name)
}

fn db_failed(what: &str, e: crate::error::AppError) -> Response {
    failed(what, e, "Could not update your watchlists. Try again.")
}

/// GET /watchlist/api/lists
pub async fn lists(State(ctx): Ctx, User(u): User) -> Response {
    match watchlist_service::lists(&ctx, &u.username) {
        Ok(l) => ok(json!({"status": "success", "data": l})),
        Err(e) => {
            tracing::error!("Reading watchlists failed: {}", e);
            ok(json!({"status": "success", "data": []}))
        }
    }
}

/// POST /watchlist/api/lists (json: name, items?)
pub async fn create(State(ctx): Ctx, User(u): User, body: JsonBody) -> Response {
    let name = match name_from(&body) {
        Ok(n) => n,
        Err(m) => return error(StatusCode::BAD_REQUEST, m),
    };
    let items: Vec<(String, String)> = match body.0.get("items") {
        None | Some(Value::Null) => Vec::new(),
        Some(Value::Array(a)) => a
            .iter()
            .map(|i| {
                let s = |k: &str| {
                    i.get(k)
                        .and_then(Value::as_str)
                        .unwrap_or_default()
                        .to_string()
                };
                (s("symbol"), s("exchange"))
            })
            .collect(),
        Some(_) => return error(StatusCode::BAD_REQUEST, "items must be a list"),
    };
    match watchlist_service::create(&ctx, &u.username, &name, &items) {
        Ok(Some(l)) => json_response(StatusCode::CREATED, json!({"status": "success", "data": l})),
        Ok(None) => error(
            StatusCode::CONFLICT,
            format!("A list named \"{}\" already exists", name),
        ),
        Err(e) => db_failed("Creating a watchlist", e),
    }
}

/// PATCH /watchlist/api/lists/{id} (json: name)
pub async fn rename(
    State(ctx): Ctx,
    User(u): User,
    Path(id): Path<String>,
    body: JsonBody,
) -> Response {
    let Some(id) = int_id(&id) else {
        return not_found("/watchlist/api/lists");
    };
    let name = match name_from(&body) {
        Ok(n) => n,
        Err(m) => return error(StatusCode::BAD_REQUEST, m),
    };
    match watchlist_service::rename(&ctx, &u.username, id, &name) {
        Ok(true) => ok(json!({"status": "success"})),
        Ok(false) => error(
            StatusCode::CONFLICT,
            "List not found, or that name is already used",
        ),
        Err(e) => db_failed("Renaming a watchlist", e),
    }
}

/// DELETE /watchlist/api/lists/{id}
pub async fn delete(State(ctx): Ctx, User(u): User, Path(id): Path<String>) -> Response {
    let Some(id) = int_id(&id) else {
        return not_found("/watchlist/api/lists");
    };
    match watchlist_service::delete(&ctx, &u.username, id) {
        Ok(true) => ok(json!({"status": "success"})),
        Ok(false) => error(StatusCode::NOT_FOUND, "List not found"),
        Err(e) => db_failed("Deleting a watchlist", e),
    }
}

/// POST /watchlist/api/lists/{id}/clear
pub async fn clear(State(ctx): Ctx, User(u): User, Path(id): Path<String>) -> Response {
    let Some(id) = int_id(&id) else {
        return not_found("/watchlist/api/lists");
    };
    match watchlist_service::clear(&ctx, &u.username, id) {
        Ok(true) => ok(json!({"status": "success"})),
        Ok(false) => error(StatusCode::NOT_FOUND, "List not found"),
        Err(e) => db_failed("Clearing a watchlist", e),
    }
}

/// POST /watchlist/api/lists/{id}/items (json: symbol, exchange)
pub async fn add_item(
    State(ctx): Ctx,
    User(u): User,
    Path(id): Path<String>,
    body: JsonBody,
) -> Response {
    let Some(id) = int_id(&id) else {
        return not_found("/watchlist/api/lists");
    };
    let s = |k: &str| match body.0.get(k) {
        Some(Value::String(s)) => s.trim().to_string(),
        _ => String::new(),
    };
    let (symbol, exchange) = (s("symbol"), s("exchange"));
    if symbol.is_empty() || exchange.is_empty() {
        return error(StatusCode::BAD_REQUEST, "symbol and exchange are required");
    }
    match watchlist_service::add_item(&ctx, &u.username, id, &symbol, &exchange) {
        Ok(Some(item)) => json_response(
            StatusCode::CREATED,
            json!({"status": "success", "data": item}),
        ),
        Ok(None) => error(
            StatusCode::CONFLICT,
            format!(
                "List not found, or it already holds {} instruments",
                watchlist_service::MAX_ITEMS_PER_LIST
            ),
        ),
        Err(e) => db_failed("Adding to a watchlist", e),
    }
}

/// DELETE /watchlist/api/lists/{id}/items/{item_id}
pub async fn remove_item(
    State(ctx): Ctx,
    User(u): User,
    Path((id, item)): Path<(String, String)>,
) -> Response {
    let (Some(id), Some(item)) = (int_id(&id), int_id(&item)) else {
        return not_found("/watchlist/api/lists");
    };
    match watchlist_service::remove_item(&ctx, &u.username, id, item) {
        Ok(true) => ok(json!({"status": "success"})),
        Ok(false) => error(StatusCode::NOT_FOUND, "Instrument not found"),
        Err(e) => db_failed("Removing from a watchlist", e),
    }
}

/// PUT /watchlist/api/lists/{id}/items/order (json: order)
pub async fn reorder(
    State(ctx): Ctx,
    User(u): User,
    Path(id): Path<String>,
    body: JsonBody,
) -> Response {
    let Some(id) = int_id(&id) else {
        return not_found("/watchlist/api/lists");
    };
    let Some(Value::Array(order)) = body.0.get("order") else {
        return error(StatusCode::BAD_REQUEST, "order must be a list of ids");
    };
    let ids: Vec<i64> = order.iter().filter_map(Value::as_i64).collect();
    match watchlist_service::reorder(&ctx, &u.username, id, &ids) {
        Ok(true) => ok(json!({"status": "success"})),
        Ok(false) => error(StatusCode::NOT_FOUND, "List not found"),
        Err(e) => db_failed("Reordering a watchlist", e),
    }
}

// ------------------------------------------------------------------ alerts

/// POST /alerts/fired
pub async fn alert_fired(State(ctx): Ctx, User(u): User, body: JsonBody) -> Response {
    let delivered: Vec<Value> = match body.0.get("delivered") {
        Some(Value::Array(a)) => a.clone(),
        _ => Vec::new(),
    };
    let Some(fire) = alert_log::Fire::from_payload(&body.0, &delivered) else {
        return error(
            StatusCode::BAD_REQUEST,
            "That alert could not be identified",
        );
    };
    match alert_log_service::record(&ctx, &u.username, &fire) {
        Ok(row) => ok(json!({"status": "success", "fire": row})),
        Err(e) => failed(
            "Recording an alert",
            e,
            "The alert fired but could not be added to the log",
        ),
    }
}

/// GET /alerts/log?limit=
pub async fn alert_log_list(
    State(ctx): Ctx,
    User(u): User,
    Query(q): Query<HashMap<String, String>>,
) -> Response {
    let limit = q.get("limit").map(String::as_str);
    match alert_log_service::list(&ctx, &u.username, limit) {
        Ok(rows) => ok(json!({"status": "success", "fires": rows})),
        Err(e) => {
            tracing::error!("Reading the alert log failed: {}", e);
            ok(json!({"status": "success", "fires": []}))
        }
    }
}

/// DELETE /alerts/log?alertId=
pub async fn alert_log_clear(
    State(ctx): Ctx,
    User(u): User,
    Query(q): Query<HashMap<String, String>>,
) -> Response {
    let alert = q.get("alertId").map(String::as_str);
    let removed = alert_log_service::clear(&ctx, &u.username, alert).unwrap_or_else(|e| {
        tracing::error!("Clearing the alert log failed: {}", e);
        0
    });
    ok(json!({"status": "success", "removed": removed}))
}

// ---------------------------------------------------------------------------
// Devices: the lists, read only
// ---------------------------------------------------------------------------

pub const DEVICE_READ_FAILED_MESSAGE: &str =
    "Your watchlists could not be read. Try again in a minute.";
pub const DEVICE_RATE_LIMITED_MESSAGE: &str = "Too many watchlist requests. Try again in a minute.";

/// The one watchlist route a device token reaches (web
/// `watchlist_device_bp`).
pub fn device_table() -> Vec<RouteSpec> {
    vec![r!(
        GET,
        "/watchlist/api/device/lists",
        DeviceOnly(ReadCharts),
        device_lists
    )]
}

/// A device's lists window: chart sync's state read rate, per device.
pub(crate) struct DeviceListsWindow;

impl Window for DeviceListsWindow {
    const BUCKET: Bucket = Bucket::DeviceWatchlists;

    fn over() -> Response {
        let mut r = json_response(
            StatusCode::TOO_MANY_REQUESTS,
            json!({"status": "error", "message": DEVICE_RATE_LIMITED_MESSAGE,
                   "reason": "rate_limited"}),
        );
        r.headers_mut()
            .insert(header::RETRY_AFTER, HeaderValue::from_static("60"));
        r
    }
}

/// The reply's bytes as they are, with chart sync's read headers; a 304
/// carries the ETag and no body or content type.
fn device_reply(reply: DeviceListsReply) -> Response {
    let mut response = match reply.body {
        Some(body) => {
            let mut r = Response::new(Body::from(body));
            r.headers_mut().insert(
                header::CONTENT_TYPE,
                HeaderValue::from_static("application/json"),
            );
            r
        }
        None => {
            let mut r = Response::new(Body::empty());
            *r.status_mut() = StatusCode::NOT_MODIFIED;
            r
        }
    };
    let headers = response.headers_mut();
    if let Ok(etag) = HeaderValue::from_str(&reply.etag) {
        headers.insert(header::ETAG, etag);
    }
    for (name, value) in READ_HEADERS {
        if let Ok(name) = HeaderName::try_from(name) {
            headers.insert(name, HeaderValue::from_static(value));
        }
    }
    response
}

/// GET /watchlist/api/device/lists (a device with Charts only): the
/// account's lists in display order, each with its instruments in order,
/// with a strong ETag. The account is the token's; the session is never
/// read.
pub(crate) async fn device_lists(
    State(ctx): Ctx,
    Counted(caller, _): Counted<DeviceListsWindow>,
    headers: HeaderMap,
) -> Response {
    let if_none_match = headers
        .get(header::IF_NONE_MATCH)
        .and_then(|v| v.to_str().ok())
        .map(String::from);
    match watchlist_service::device_lists(&ctx, caller.username(), if_none_match).await {
        Ok(reply) => device_reply(reply),
        Err(e) => {
            tracing::error!("Watchlists could not be read for a device: {}", e);
            json_response(
                StatusCode::INTERNAL_SERVER_ERROR,
                json!({"status": "error", "message": DEVICE_READ_FAILED_MESSAGE}),
            )
        }
    }
}
