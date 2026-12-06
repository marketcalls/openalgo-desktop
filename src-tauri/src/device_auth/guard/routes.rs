//! The guards of a route outside `/api/v1` that a device may call (web
//! `guard.session_or_device` and `guard.device_only`; design 7.2, revision
//! R2.3 to R2.5). No route of this lane uses them: they are the seam chart
//! sync registers its device reads on (`Access::SessionOrDevice`,
//! `Access::DeviceOnly`), and its handlers read the user through
//! [`Caller`] instead of the session.

use super::{authenticate, bearer_token, count_junk, record_refusal, refusal_response};
use super::{DeviceIdentity, DeviceRefusal, NO_SIGN_IN};
use crate::device_auth::api_gate::scope_map::Required;
use crate::device_auth::network::Peer;
use crate::device_auth::service::devices::touch;
use crate::device_auth::Scope;
use crate::server::envelope::not_authenticated;
use crate::server::middleware::{
    overflow_deferred, require_user, source_of, too_many_requests, AuthedUser,
};
use crate::server::source::{Source, ThroughBuiltInTunnel};
use crate::services::monitor::NotAnInvalidKey;
use crate::state::AppState;
use axum::extract::{FromRequestParts, Request, State};
use axum::http::request::Parts;
use axum::middleware::Next;
use axum::response::Response;
use std::sync::Arc;

/// Who called a route a device may also call: the signed-in browser
/// session or a device (R2.4).
#[derive(Clone, Debug)]
pub enum Caller {
    Session(AuthedUser),
    Device(DeviceIdentity),
}

impl Caller {
    /// The session's user, or the device's account (the token's `sub`).
    pub fn username(&self) -> &str {
        match self {
            Caller::Session(u) => &u.username,
            Caller::Device(d) => &d.username,
        }
    }

    /// The device, for a device's request.
    pub fn device(&self) -> Option<&DeviceIdentity> {
        match self {
            Caller::Device(d) => Some(d),
            Caller::Session(_) => None,
        }
    }
}

impl<S: Send + Sync> FromRequestParts<S> for Caller {
    type Rejection = Response;

    /// The caller the guard stored; only a route registered without one of
    /// these guards (or `Access::User`) can see the 401.
    async fn from_request_parts(parts: &mut Parts, _state: &S) -> Result<Self, Self::Rejection> {
        if let Some(c) = parts.extensions.get::<Caller>() {
            return Ok(c.clone());
        }
        match parts.extensions.get::<AuthedUser>() {
            Some(u) => Ok(Caller::Session(u.clone())),
            None => Err(not_authenticated()),
        }
    }
}

/// The guard's state: the context and the permission the route needs.
type Guarded = State<(Arc<AppState>, Scope)>;

/// `Access::SessionOrDevice(scope)`: a request with a Bearer header is
/// decided by the token alone, the cookie beside it ignored; without one it
/// is exactly `Access::User`, except through a tunnel, where no session
/// path exists (401 `invalid_request`).
pub async fn session_or_device(State((ctx, scope)): Guarded, req: Request, next: Next) -> Response {
    if bearer_token(req.headers()).is_some() {
        return device_request(ctx, scope, req, next).await;
    }
    if source_of(req.extensions()) == Source::Tunnel {
        return refusal_response(&DeviceRefusal::unauthorized("invalid_request", NO_SIGN_IN));
    }
    require_user(req, next).await
}

/// `Access::DeviceOnly(scope)`: the token alone; no Bearer header is 401
/// `invalid_request` whatever cookie or API key comes with it.
pub async fn device_only(State((ctx, scope)): Guarded, req: Request, next: Next) -> Response {
    device_request(ctx, scope, req, next).await
}

/// The token path: the guard on the blocking pool (an admitted device's
/// use recorded, a genuine token's refusal audited), junk counted on the
/// caller's failure budget, and the admitted request run as the device.
async fn device_request(
    ctx: Arc<AppState>,
    scope: Scope,
    mut req: Request,
    next: Next,
) -> Response {
    let token = bearer_token(req.headers()).map(str::to_string);
    let source = source_of(req.extensions());
    let deferred = overflow_deferred(req.extensions());
    let tunnel = req.extensions().get::<ThroughBuiltInTunnel>().is_some();
    let peer = Peer::new(source, tunnel);
    let endpoint = req.uri().path().to_string();
    let worker = ctx.clone();
    let decided = tokio::task::spawn_blocking(move || {
        let decided = authenticate(&worker, Required::Scope(scope), token.as_deref());
        match &decided {
            Ok(device) => touch(&worker, &device.grant_id, &peer.address, "api"),
            Err(r) => record_refusal(&worker, r, &peer.address, &endpoint),
        }
        decided
    })
    .await;
    let refusal = match decided {
        Ok(Ok(device)) => {
            req.extensions_mut().insert(Caller::Device(device));
            let mut resp = next.run(req).await;
            resp.extensions_mut().insert(NotAnInvalidKey);
            return resp;
        }
        Ok(Err(r)) => r,
        Err(_) => DeviceRefusal::server_trouble(),
    };
    if refusal.junk {
        count_junk(&ctx, source.ip());
    }
    // Over the resource guard (`middleware::credential_route`), only a valid
    // token passes. Every refusal is answered as over the limit, as an
    // invalid key is on `/api/v1`, so invalid traffic stays bounded: not
    // only junk, but also what needs no genuine token (OpenAlgo locked, a
    // key that cannot be read). A device whose token lapsed refreshes on
    // `/oauth/device/token`, which the guard lets through.
    if deferred {
        return too_many_requests(req.uri().path());
    }
    refusal_response(&refusal)
}
