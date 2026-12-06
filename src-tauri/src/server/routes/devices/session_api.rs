//! `/devices/api/*`: the approval page and Connected devices (web
//! `blueprints/devices.py`; design 6.7). Every route needs the signed-in
//! user and every POST the session's CSRF token (`middleware::
//! session_layer`). The limits are the web's, keyed by the signed-in user,
//! so the trader's own sessions share one budget and nobody else's traffic
//! can spend it; over one the page is told `busy`. The approval steps
//! (lookup, confirmation, approve and deny) are keyed by the user on each
//! source, as the approval lock is (design 2.9, G5): a second session on a
//! network device never makes this computer's `busy`. The answers are
//! built in `device_auth::service::pages`.

use super::{off_runtime, send, within};
use crate::device_auth::limits::DeviceLimit;
use crate::device_auth::network::Peer;
use crate::device_auth::service::freshness::password_is_fresh;
use crate::device_auth::service::pages::{self, Approving, Confirming};
use crate::server::middleware::{
    keyed_limiter_key, sign_in_refused, sign_in_source, AuthedUser, Sess, Src, User,
};
use crate::server::silent_json::SilentJson;
use crate::server::source::Source;
use crate::services::core::Reply;
use crate::state::AppState;
use axum::extract::{Path, State};
use axum::http::HeaderMap;
use axum::response::Response;
use serde_json::{Map, Value};
use std::sync::Arc;

type Ctx = State<Arc<AppState>>;

/// Whether `user` is within `limits` (counted).
fn user_within(ctx: &AppState, user: &AuthedUser, limits: &[DeviceLimit]) -> bool {
    let key = keyed_limiter_key("devices-user", &user.username);
    within(ctx, key, limits, true)
}

/// Whether `user` on `src` is within an approval step's `limits`
/// (counted): this computer, the tunnel and each network address (an IPv6
/// /64) have their own window, as they have their own approval lock.
fn step_within(ctx: &AppState, user: &AuthedUser, src: Source, limits: &[DeviceLimit]) -> bool {
    let scope = format!("{}/{:?}", user.username, sign_in_source(src));
    within(ctx, keyed_limiter_key("devices-user", &scope), limits, true)
}

/// Build the reply on the blocking pool and send it.
async fn reply_with(
    ctx: &Arc<AppState>,
    work: impl FnOnce(&AppState) -> Reply + Send + 'static,
) -> Response {
    send(
        off_runtime(ctx, work)
            .await
            .unwrap_or_else(|| pages::refuse("failed")),
    )
}

/// The body as an object; anything else is `{}` (web `_body`).
fn object(body: SilentJson) -> Map<String, Value> {
    body.into_object().unwrap_or_default()
}

/// The approving browser. A session route is never served through the
/// built-in tunnel (`server::tunnel::reach`), so it is never over TLS.
fn viewer(source: Source) -> Peer {
    Peer::new(source, false)
}

/// GET /devices/api/catalogue, 60 a minute.
pub async fn catalogue(State(ctx): Ctx, User(u): User, Sess(s): Sess, Src(src): Src) -> Response {
    if !user_within(&ctx, &u, &[DeviceLimit::Catalogue]) {
        return send(pages::refuse("busy"));
    }
    let fresh = s.as_ref().is_some_and(|s| password_is_fresh(s, ctx.now()));
    reply_with(&ctx, move |ctx| {
        pages::catalogue(ctx, &u.username, fresh, src)
    })
    .await
}

/// POST /devices/api/request/lookup, 10 a minute and 50 an hour.
pub async fn lookup(State(ctx): Ctx, User(u): User, Src(src): Src, body: SilentJson) -> Response {
    let limits = [DeviceLimit::LookupMinute, DeviceLimit::LookupHour];
    if !step_within(&ctx, &u, src, &limits) {
        return send(pages::refuse("busy"));
    }
    let peer = viewer(src);
    let body = object(body);
    reply_with(&ctx, move |ctx| {
        pages::lookup(ctx, &body, &u.username, &peer)
    })
    .await
}

/// POST /devices/api/confirm-password, 5 a minute: a cross-site request is
/// refused before anything is counted.
pub async fn confirm_password(
    State(ctx): Ctx,
    User(u): User,
    Src(src): Src,
    headers: HeaderMap,
    body: SilentJson,
) -> Response {
    if let Some(refused) = sign_in_refused(&ctx, &headers, src) {
        return refused;
    }
    if !step_within(&ctx, &u, src, &[DeviceLimit::Confirm]) {
        return send(pages::refuse("busy"));
    }
    let peer = viewer(src);
    let body = object(body);
    reply_with(&ctx, move |ctx| {
        let who = Confirming {
            session_id: &u.session_id,
            username: &u.username,
            peer: &peer,
        };
        pages::confirm(ctx, &body, &who)
    })
    .await
}

/// POST /devices/api/request/approve, 10 a minute shared with deny.
pub async fn approve(
    State(ctx): Ctx,
    User(u): User,
    Sess(s): Sess,
    Src(src): Src,
    body: SilentJson,
) -> Response {
    if !step_within(&ctx, &u, src, &[DeviceLimit::Decide]) {
        return send(pages::refuse("busy"));
    }
    let fresh = s.as_ref().is_some_and(|s| password_is_fresh(s, ctx.now()));
    let peer = viewer(src);
    let body = object(body);
    reply_with(&ctx, move |ctx| {
        let who = Approving {
            username: &u.username,
            peer: &peer,
            password_fresh: fresh,
        };
        pages::approve(ctx, &body, &who)
    })
    .await
}

/// POST /devices/api/request/deny, shared with approve.
pub async fn deny(State(ctx): Ctx, User(u): User, Src(src): Src, body: SilentJson) -> Response {
    if !step_within(&ctx, &u, src, &[DeviceLimit::Decide]) {
        return send(pages::refuse("busy"));
    }
    let peer = viewer(src);
    let body = object(body);
    reply_with(&ctx, move |ctx| pages::deny(ctx, &body, &peer)).await
}

/// GET /devices/api/list, 30 a minute shared with the sign-outs.
pub async fn list(State(ctx): Ctx, User(u): User) -> Response {
    if !user_within(&ctx, &u, &[DeviceLimit::Manage]) {
        return send(pages::refuse("busy"));
    }
    reply_with(&ctx, move |ctx| pages::list(ctx, &u.username)).await
}

/// POST /devices/api/{device_id}/sign-out.
pub async fn sign_out(State(ctx): Ctx, User(u): User, Path(device_id): Path<String>) -> Response {
    if !user_within(&ctx, &u, &[DeviceLimit::Manage]) {
        return send(pages::refuse("busy"));
    }
    reply_with(&ctx, move |ctx| {
        pages::sign_out(ctx, &u.username, &device_id)
    })
    .await
}

/// POST /devices/api/sign-out-all (`{replace_signing_key?: true}`).
pub async fn sign_out_all(State(ctx): Ctx, User(u): User, body: SilentJson) -> Response {
    if !user_within(&ctx, &u, &[DeviceLimit::Manage]) {
        return send(pages::refuse("busy"));
    }
    let body = object(body);
    reply_with(&ctx, move |ctx| {
        pages::sign_out_all(ctx, &u.username, &body)
    })
    .await
}
