//! The Bearer check for device tokens (web `utils/device_auth/guard.py`):
//! the switch, the `Authorization` header, the token (its signature before
//! any database read), the scope, then the live grant. The `/api/v1` gate
//! (`device_auth::api_gate`) is this plus the API-key precedence rule, the
//! scope map and the key substitution.
//!
//! A request with a Bearer header is decided by the token alone: nothing
//! here reads the session cookie, so the 03:00 boundary and a logout never
//! touch a device. Tokens are read from the header only, never from a query
//! string or a body field.
//!
//! `routes`: the guards of a route a device may also call, or only a
//! device ([`Caller`], `Access::SessionOrDevice` and `Access::DeviceOnly`;
//! design 7.2 and revision R2.3 to R2.5, the seam chart sync uses).

mod routes;

pub use routes::{device_only, session_or_device, Caller};

use super::api_gate::scope_map::Required;
use super::catalogue::grantable;
use super::service::devices::live_grant;
use super::service::NOT_READY_LOCKED;
use super::tokens::{verify, TokenError};
use super::{audit, readiness, settings, NotReady, Readiness, Scope};
use crate::server::envelope::json_response;
use crate::server::middleware::{count_failure, failures_exhausted};
use crate::server::ratelimit::Bucket;
use crate::services::monitor::{InvalidCredential, NotAnInvalidKey};
use crate::state::AppState;
use axum::http::{header, HeaderMap, HeaderValue, StatusCode};
use axum::response::Response;
use serde_json::{json, Value};
use std::borrow::Cow;
use std::collections::BTreeSet;
use std::net::IpAddr;

const REALM: &str = "openalgo";

pub const TURNED_OFF: &str = "Device sign-in is turned off on this server.";
pub const NOT_READY: &str =
    "Device sign-in is not ready on this server. Admin, Device sign-in says why.";
pub const NO_SIGN_IN: &str =
    "This request did not carry a valid sign-in. Sign in again from the app.";
pub const NOT_VALID: &str = "This device's sign-in is not valid. Sign in again from the app.";
pub const EXPIRED: &str =
    "This device's sign-in has expired. The app renews it on its own; try again.";
pub const SIGNED_OUT: &str = "This device was signed out. Sign in again from the app.";
pub const NOT_FOR_DEVICES: &str =
    "Signed-in devices cannot use this part of the API. Use your API key for it.";
pub const TRADING_OFF: &str = "Trading from signed-in devices is turned off on this server.";
pub const NOTHING_GRANTED: &str =
    "This device has no permissions left. Sign it out and sign it in again.";
/// Desktop: a read that failed is a server error, never "signed out".
pub const CHECK_FAILED: &str =
    "OpenAlgo could not check this device's sign-in. Try again in a moment.";

/// Who a verified device request is, and what it may do now.
#[derive(Clone, Debug)]
pub struct DeviceIdentity {
    /// The OpenAlgo username (the token's `sub`).
    pub username: String,
    pub client_id: String,
    /// The device's public id (the token's `did`), never a row id.
    pub grant_id: String,
    /// The token's scopes that the grant still holds and the server grants.
    pub scopes: BTreeSet<Scope>,
    pub jti: String,
    /// Epoch seconds.
    pub exp: i64,
}

/// A device request refused (web `DeviceAuthError`).
#[derive(Clone, Debug)]
pub struct DeviceRefusal {
    pub status: StatusCode,
    /// The RFC 6750 code: `invalid_request`, `invalid_token`,
    /// `insufficient_scope` (or `server_error`).
    pub error: &'static str,
    pub message: Cow<'static, str>,
    /// The scope that was needed, named in `WWW-Authenticate`.
    pub scope: Option<Scope>,
    /// Not a token this server issued: counted on the caller's failure
    /// budget and by the monitor as an invalid key. Never a genuine token
    /// that expired.
    pub junk: bool,
    /// The device, when the token was genuine.
    pub device_id: Option<String>,
    /// Audited as `api.refused` (`scope`, `not_for_devices`, `signed_out`,
    /// `no_api_key`), or `None`.
    pub audited: Option<&'static str>,
}

impl DeviceRefusal {
    fn new(status: StatusCode, error: &'static str, message: &'static str) -> Self {
        DeviceRefusal {
            status,
            error,
            message: Cow::Borrowed(message),
            scope: None,
            junk: false,
            device_id: None,
            audited: None,
        }
    }

    fn unauthorized(error: &'static str, message: &'static str) -> Self {
        Self::new(StatusCode::UNAUTHORIZED, error, message)
    }

    /// A check that could not be made (a read that failed, a panicked
    /// worker): a server error, never "signed out", never counted.
    pub fn server_trouble() -> Self {
        Self::new(
            StatusCode::INTERNAL_SERVER_ERROR,
            "server_error",
            CHECK_FAILED,
        )
    }

    fn insufficient(message: Cow<'static, str>, device_id: &str, audited: &'static str) -> Self {
        DeviceRefusal {
            message,
            device_id: Some(device_id.to_string()),
            audited: Some(audited),
            ..Self::new(StatusCode::FORBIDDEN, "insufficient_scope", "")
        }
    }

    /// A refusal of a genuine token's request (no API key, a body that is
    /// not an object).
    pub fn for_device(
        status: StatusCode,
        error: &'static str,
        message: &'static str,
        device: &DeviceIdentity,
        audited: Option<&'static str>,
    ) -> Self {
        DeviceRefusal {
            device_id: Some(device.grant_id.clone()),
            audited,
            ..Self::new(status, error, message)
        }
    }
}

/// The token of an `Authorization: Bearer` header; `None` when there is
/// none or another scheme, `Some("")` for an empty one (web `bearer_token`).
pub fn bearer_token(headers: &HeaderMap) -> Option<&str> {
    let value = headers.get(header::AUTHORIZATION)?.to_str().ok()?.trim();
    let (scheme, token) = value.split_once(' ').unwrap_or((value, ""));
    scheme
        .eq_ignore_ascii_case("bearer")
        .then_some(token.trim())
}

/// RFC 6750 section 2.1 `b64token`: `[A-Za-z0-9-._~+/]+=*`.
fn is_b64token(token: &str) -> bool {
    let body = token.trim_end_matches('=');
    !body.is_empty()
        && body
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-._~+/".contains(&b))
}

fn what(scope: Scope) -> &'static str {
    match scope {
        Scope::ReadMarket => "to read market data",
        Scope::ReadAccount => "to see your account",
        Scope::WriteOrders => "to trade",
        Scope::ReadCharts => "to read charts",
    }
}

/// Whether `granted` allows `required` (web `_scope_refusal`).
fn check_scope(
    required: Required,
    granted: &BTreeSet<Scope>,
    write_enabled: bool,
    device_id: &str,
) -> Result<(), DeviceRefusal> {
    let needed = match required {
        Required::NotForDevices => {
            let msg = Cow::Borrowed(NOT_FOR_DEVICES);
            return Err(DeviceRefusal::insufficient(
                msg,
                device_id,
                "not_for_devices",
            ));
        }
        Required::Any if granted.is_empty() => {
            let msg = Cow::Borrowed(NOTHING_GRANTED);
            return Err(DeviceRefusal::insufficient(msg, device_id, "scope"));
        }
        Required::Any => return Ok(()),
        Required::Scope(s) => s,
    };
    let message = if needed == Scope::WriteOrders && !write_enabled {
        Cow::Borrowed(TRADING_OFF)
    } else if granted.contains(&needed) {
        return Ok(());
    } else {
        Cow::Owned(format!(
            "This device was not allowed {}. Sign it out and sign it in again with {} ticked.",
            what(needed),
            needed.label()
        ))
    };
    Err(DeviceRefusal {
        scope: Some(needed),
        ..DeviceRefusal::insufficient(message, device_id, "scope")
    })
}

fn token_refusal(e: TokenError) -> DeviceRefusal {
    match e {
        TokenError::Expired => DeviceRefusal::unauthorized("invalid_token", EXPIRED),
        TokenError::Locked => DeviceRefusal::unauthorized("invalid_token", NOT_READY_LOCKED),
        TokenError::Unavailable => DeviceRefusal::server_trouble(),
        TokenError::Malformed | TokenError::BadSignature | TokenError::WrongToken => {
            DeviceRefusal {
                junk: e.is_junk(),
                ..DeviceRefusal::unauthorized("invalid_token", NOT_VALID)
            }
        }
    }
}

/// The switch and readiness (web `device_auth_ready`).
pub fn ready(ctx: &AppState) -> Result<(), DeviceRefusal> {
    let message = match readiness(ctx) {
        Readiness::On => return Ok(()),
        Readiness::TurnedOff => TURNED_OFF,
        Readiness::NotReady(NotReady::Locked) => NOT_READY_LOCKED,
        Readiness::NotReady(NotReady::NotPrepared) => NOT_READY,
    };
    Err(DeviceRefusal::unauthorized("invalid_token", message))
}

/// Verify a device request's Bearer `token` for `required` (web
/// `authenticate_device_request`). Blocking: run it on the blocking pool.
pub fn authenticate(
    ctx: &AppState,
    required: Required,
    token: Option<&str>,
) -> Result<DeviceIdentity, DeviceRefusal> {
    ready(ctx)?;
    let no_sign_in = DeviceRefusal::unauthorized("invalid_request", NO_SIGN_IN);
    let token = match token {
        None | Some("") => return Err(no_sign_in),
        // A header that is not an RFC 6750 token at all counts as junk
        // (design revision R2.5; the web leaves it uncounted).
        Some(t) if !is_b64token(t) => {
            return Err(DeviceRefusal {
                junk: true,
                ..no_sign_in
            })
        }
        Some(t) => t,
    };
    let claims = verify(ctx, token).map_err(token_refusal)?;
    let device_id = claims.did.as_str();
    let current = settings::current(ctx);
    let mut granted: BTreeSet<Scope> = claims
        .scope
        .split_whitespace()
        .filter_map(Scope::parse)
        .filter(|s| grantable(*s, &current))
        .collect();
    check_scope(required, &granted, current.write_enabled, device_id)?;
    let grant = live_grant(ctx, device_id).map_err(|e| {
        tracing::error!("Could not read a device's sign-in: {}", e);
        DeviceRefusal::server_trouble()
    })?;
    let grant = grant
        .filter(|g| g.username == claims.sub && g.client_id == claims.client_id)
        .ok_or_else(|| DeviceRefusal {
            device_id: Some(device_id.to_string()),
            audited: Some("signed_out"),
            ..DeviceRefusal::unauthorized("invalid_token", SIGNED_OUT)
        })?;
    // A refresh may have narrowed the grant since this token was issued.
    granted.retain(|s| grant.scopes.contains(s));
    check_scope(required, &granted, current.write_enabled, device_id)?;
    Ok(DeviceIdentity {
        username: claims.sub,
        client_id: claims.client_id,
        grant_id: claims.did,
        scopes: granted,
        jti: claims.jti,
        exp: claims.exp,
    })
}

/// Count a junk token on `caller`'s failure budget, as an invalid API key
/// is counted (unless the budget is already spent).
pub fn count_junk(ctx: &AppState, caller: IpAddr) {
    if !failures_exhausted(ctx, caller, Bucket::ApiKeyFail) {
        count_failure(ctx, caller, Bucket::ApiKeyFail);
    }
}

/// Audit a genuine token's refusal as `api.refused` (web `record_refusal`;
/// the junk count is the caller's, it needs the request's window).
/// Blocking.
pub fn record_refusal(ctx: &AppState, r: &DeviceRefusal, ip: &str, endpoint: &str) {
    if let Some(reason) = r.audited {
        let fields = audit::fields([
            ("device_id", json!(r.device_id)),
            ("endpoint", json!(endpoint)),
            ("reason", json!(reason)),
        ]);
        audit::audit(ctx, "api.refused", Some(ip), fields);
    }
}

/// The API's error shape plus the OAuth code and `WWW-Authenticate`
/// (RFC 6750), never cached. A junk token's answer is marked for the
/// monitor as an invalid key; any other is marked as not one.
pub fn refusal_response(r: &DeviceRefusal) -> Response {
    let body: Value = json!({"status": "error", "message": r.message, "error": r.error});
    let mut resp = json_response(r.status, body);
    let mut challenge = format!("Bearer realm=\"{}\", error=\"{}\"", REALM, r.error);
    if let Some(scope) = r.scope {
        challenge.push_str(&format!(", scope=\"{}\"", scope.as_str()));
    }
    let headers = resp.headers_mut();
    if let Ok(v) = HeaderValue::from_str(&challenge) {
        headers.insert(header::WWW_AUTHENTICATE, v);
    }
    headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    if r.junk {
        resp.extensions_mut().insert(InvalidCredential);
    } else {
        resp.extensions_mut().insert(NotAnInvalidKey);
    }
    resp
}

#[cfg(test)]
mod tests;
