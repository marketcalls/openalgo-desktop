//! Admin, Device sign-in: the two switches (web `blueprints/admin.py`,
//! `api_device_sign_in_get` and `api_device_sign_in_put`; design 6.8).
//! Signed-in user; the PUT is CSRF-checked and limited to 30 a minute.

use super::{send, within};
use crate::device_auth::limits::DeviceLimit;
use crate::device_auth::service::pages;
use crate::server::middleware::{keyed_limiter_key, User};
use crate::server::silent_json::SilentJson;
use crate::services::core::Reply;
use crate::state::AppState;
use axum::extract::State;
use axum::response::Response;
use serde_json::Value;
use std::sync::Arc;

type Ctx = State<Arc<AppState>>;

fn failed(what: &str) -> Reply {
    Reply::error(
        500,
        format!("The device sign-in settings could not be {}.", what),
    )
}

/// GET /admin/api/device-sign-in
pub async fn settings(State(ctx): Ctx, User(u): User) -> Response {
    let done = ctx
        .off_runtime(move |ctx| pages::admin_settings(ctx, &u.username))
        .await
        .ok();
    send(done.unwrap_or_else(|| failed("read")))
}

/// PUT /admin/api/device-sign-in (any of `enabled`, `write_enabled`).
pub async fn save(State(ctx): Ctx, User(u): User, body: SilentJson) -> Response {
    let key = keyed_limiter_key("device-admin", &u.username);
    if !within(&ctx, key, &[DeviceLimit::AdminSave], true) {
        return send(Reply::error(
            429,
            "Too many changes in a minute. Wait a minute and save again.",
        ));
    }
    let body = body.into_value().unwrap_or(Value::Null);
    let done = ctx
        .off_runtime(move |ctx| pages::admin_save(ctx, &body, &u.username))
        .await
        .ok();
    send(done.unwrap_or_else(|| failed("saved")))
}
