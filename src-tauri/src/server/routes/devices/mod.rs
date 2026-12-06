//! Device sign-in's HTTP surface (design sections 6 and 12, revision R1
//! M7). The flow itself is `crate::device_auth`; these handlers read the
//! request, charge its request windows (`device_auth::limits`) and call one
//! service function on the blocking pool (every entry point there reads
//! SQLite, and the password confirmation runs Argon2).
//!
//! - `machine`: discovery and the three machine endpoints a phone calls
//!   (public; the device code or refresh token is the credential; CSRF
//!   exempt; every refusal in the OAuth shape, `device_auth::reply`);
//! - `session_api`: `/devices/api/*`, behind the approval page and
//!   Connected devices (signed-in user, CSRF on the POSTs);
//! - `admin`: Admin, Device sign-in's two switches;
//! - `tunnel_page`: what `/device` answers through the built-in tunnel.

use super::RouteSpec;
use crate::device_auth::limits::DeviceLimit;
use crate::server::ratelimit::{Admission, Bucket};
use crate::services::core::Reply;
use crate::state::AppState;
use axum::http::{header, HeaderValue};
use axum::response::Response;
use std::net::IpAddr;
use std::sync::Arc;

mod admin;
mod machine;
mod session_api;
pub(crate) mod tunnel_page;

/// Count one request in each of `limits` for `key`: false when one is
/// over. A caller with a valid credential or session (`credentialed`) is
/// refused only by its own window, never by a window strangers share (the
/// overflow window, a network's aggregate): availability guarantees G1, G2.
fn within(ctx: &AppState, key: IpAddr, limits: &[DeviceLimit], credentialed: bool) -> bool {
    let now = ctx.limiter.now();
    limits
        .iter()
        .all(|l| match ctx.limiter.admit(Bucket::Device(*l), key, now) {
            Admission::Allowed => true,
            Admission::OverflowOver(_) => credentialed,
            Admission::Over(_) => false,
        })
}

/// Send a page's reply (the session API, the admin), never cached by the
/// browser.
fn send(reply: Reply) -> Response {
    let mut resp = crate::server::api_v1::send(reply);
    resp.headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    resp
}

/// Run blocking service work on the blocking pool; `None` if it panicked.
async fn off_runtime<T: Send + 'static>(
    ctx: &Arc<AppState>,
    work: impl FnOnce(&AppState) -> T + Send + 'static,
) -> Option<T> {
    let ctx = ctx.clone();
    tokio::task::spawn_blocking(move || work(&ctx)).await.ok()
}

/// Every route of device sign-in, with its access rule (design 12).
pub fn table() -> Vec<RouteSpec> {
    vec![
        // Public: discovery says what is offered and where; the three
        // machine endpoints each take their own credential (none for a new
        // code, which is bounded by its caps and windows).
        r!(
            GET,
            "/.well-known/openalgo-device",
            Public,
            machine::discovery
        ),
        r!(POST, "/oauth/device/code", Public, machine::code),
        r!(POST, "/oauth/device/token", Public, machine::token),
        r!(POST, "/oauth/device/revoke", Public, machine::revoke),
        r!(GET, "/devices/api/catalogue", User, session_api::catalogue),
        r!(
            POST,
            "/devices/api/request/lookup",
            User,
            session_api::lookup
        ),
        r!(
            POST,
            "/devices/api/confirm-password",
            User,
            session_api::confirm_password
        ),
        r!(
            POST,
            "/devices/api/request/approve",
            User,
            session_api::approve
        ),
        r!(POST, "/devices/api/request/deny", User, session_api::deny),
        r!(GET, "/devices/api/list", User, session_api::list),
        r!(
            POST,
            "/devices/api/{device_id}/sign-out",
            User,
            session_api::sign_out
        ),
        r!(
            POST,
            "/devices/api/sign-out-all",
            User,
            session_api::sign_out_all
        ),
        r!(GET, "/admin/api/device-sign-in", User, admin::settings),
        r!(PUT, "/admin/api/device-sign-in", User, admin::save),
    ]
}
