//! Device sign-in's services (web `services/device_auth_service.py` and
//! `utils/device_auth/freshness.py`): a device starts a request
//! (`start`), the trader looks it up and approves or denies it on `/device`
//! (`approval`, after a password check within ten minutes: `freshness`),
//! the device polls until it collects its tokens (`poll`), refreshes them
//! (`refresh`), and is signed out (`sign_out`); `devices` lists them and
//! answers whether one is signed in now.
//!
//! Every entry point is blocking (SQLite, Argon2): the HTTP handlers call
//! them on the blocking pool. A read that fails is never "unknown": it is
//! a server error, or "not ready" when OpenAlgo locked meanwhile (design
//! revision M3), never `invalid_grant`, which signs a phone out.

pub mod approval;
pub mod devices;
pub mod freshness;
pub mod pages;
pub mod poll;
pub mod refresh;
pub mod sign_out;
pub mod start;

use super::network::Peer;
use super::{NotReady, Readiness};
use crate::error::AppError;
use crate::state::AppState;
use serde::Serialize;

/// Life of a sign-in request and its codes.
pub const DEVICE_CODE_TTL: i64 = 600;
/// The polling interval a device starts with, and what `slow_down` adds.
pub const POLL_INTERVAL: i64 = 5;
pub const SLOW_DOWN_STEP: i64 = 5;
pub const MAX_POLL_INTERVAL: i64 = 60;
/// Pending requests allowed at once, per install and per address.
pub const MAX_PENDING_INSTALL: i64 = 20;
pub const MAX_PENDING_PER_ADDRESS: i64 = 3;
/// Wrong typed codes that deny a request.
pub const MAX_CODE_MISMATCHES: i64 = 3;
/// A refresh token lapses this long after it was issued (rolling).
pub const REFRESH_TTL: i64 = 30 * 86_400;
/// Absolute life of a device that may trade (M-5).
pub const TRADING_GRANT_LIFETIME: i64 = 90 * 86_400;
/// A rotated token presented again within this, once, gets a fresh
/// successor (M-4).
pub const RETRY_GRACE: i64 = 60;

pub const TOO_MANY_PENDING: &str =
    "Too many sign-in requests are waiting. Try again in a few minutes.";
pub const NO_LONGER_VALID: &str =
    "This device's sign-in is no longer valid. Sign in again from the app.";
pub const INCOMPLETE: &str =
    "The app's sign-in request is incomplete. Update the app and try again.";
pub const NOT_A_CLIENT: &str = "This app is not one that can sign in here.";
pub const TURNED_OFF: &str = "Device sign-in is turned off on this server.";
pub const NOT_READY: &str =
    "Device sign-in is not ready on this server. Admin, Device sign-in says why.";
pub const NOT_READY_LOCKED: &str = concat!(
    crate::product_name!(),
    " is locked until you sign in on its \
computer. Sign in there, then try again."
);
pub const TOO_MANY_REQUESTS: &str = "Too many sign-in requests. Wait a minute and try again.";

/// A refusal of a machine endpoint in the RFC 6749 / RFC 8628 shape
/// (`{"error", "error_description"}`), with its HTTP status.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DeviceFlowError {
    /// The OAuth error code (`authorization_pending`, ...).
    pub error: &'static str,
    /// A sentence for the trader (the app shows it as it is).
    pub description: &'static str,
    pub status: u16,
    /// Seconds for a `Retry-After` header.
    pub retry_after: Option<u32>,
    /// The new polling interval on `slow_down`.
    pub interval: Option<i64>,
    /// The device code or refresh token presented is not one this server
    /// knows: the handler counts a failure on the caller's budget. Never
    /// set for a credential that exists, nor for a lookup that failed.
    pub unknown_credential: bool,
}

impl DeviceFlowError {
    pub fn new(error: &'static str, description: &'static str) -> Self {
        DeviceFlowError {
            error,
            description,
            status: 400,
            retry_after: None,
            interval: None,
            unknown_credential: false,
        }
    }

    fn with_status(mut self, status: u16) -> Self {
        self.status = status;
        self
    }

    /// A 429 `temporarily_unavailable` with `Retry-After: 60`.
    pub fn busy(description: &'static str) -> Self {
        let mut e = Self::new("temporarily_unavailable", description).with_status(429);
        e.retry_after = Some(60);
        e
    }

    /// The 404 an app reads as "read discovery again" (`docs/mobile.md`
    /// section 3): never `invalid_grant`.
    pub fn not_ready(why: NotReady) -> Self {
        let description = match why {
            NotReady::Locked => NOT_READY_LOCKED,
            NotReady::NotPrepared => NOT_READY,
        };
        Self::new("server_not_ready", description).with_status(404)
    }

    /// A 500 `server_error`.
    pub fn server_error(description: &'static str) -> Self {
        Self::new("server_error", description).with_status(500)
    }
}

/// Whether the machine endpoints (`code`, `token`) may run now; the 404
/// `turned_off` or `server_not_ready` otherwise.
pub fn machine_gate(ctx: &AppState) -> Result<(), DeviceFlowError> {
    match super::readiness(ctx) {
        Readiness::On => Ok(()),
        Readiness::TurnedOff => {
            Err(DeviceFlowError::new("turned_off", TURNED_OFF).with_status(404))
        }
        Readiness::NotReady(why) => Err(DeviceFlowError::not_ready(why)),
    }
}

/// What a lookup that failed answers: "not ready" when OpenAlgo locked
/// meanwhile (the digest needs the keys), else a server error, logged.
/// Never counted, never cached (design revision M3).
pub(crate) fn lookup_failed(
    ctx: &AppState,
    e: &AppError,
    description: &'static str,
) -> DeviceFlowError {
    if matches!(e, AppError::Locked) || !ctx.security.is_unlocked() {
        return DeviceFlowError::not_ready(NotReady::Locked);
    }
    tracing::error!("Device sign-in: a sign-in could not be checked: {}", e);
    DeviceFlowError::server_error(description)
}

/// The token endpoint's success answer, for both grants. The fields are in
/// name order, so it serializes with sorted keys, as the web's `jsonify`
/// sends it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct TokenResponse {
    pub access_token: String,
    pub device_id: String,
    pub expires_in: i64,
    pub refresh_token: String,
    pub scope: String,
    pub token_type: &'static str,
}

/// A known credential's own request window: the handler charges it (20 a
/// minute a device code, 10 a refresh token, 20 a token's revocation) only
/// after the credential was found, so an invented one never gets a limiter
/// entry.
#[derive(Clone, Copy, Debug)]
pub struct CredentialWindow<'a> {
    /// `device_code`, `refresh` or `revoke`.
    pub kind: &'static str,
    pub digest: &'a str,
}

/// The token endpoint's form, as sent.
#[derive(Clone, Copy, Debug, Default)]
pub struct TokenRequest<'a> {
    pub grant_type: Option<&'a str>,
    pub client_id: Option<&'a str>,
    pub device_code: Option<&'a str>,
    pub refresh_token: Option<&'a str>,
    pub scope: Option<&'a str>,
}

pub const DEVICE_CODE_GRANT: &str = "urn:ietf:params:oauth:grant-type:device_code";
pub const REFRESH_GRANT: &str = "refresh_token";

/// `POST /oauth/device/token` after the gate and the form (design 6.3):
/// the plain-HTTP rule, the grant type, the client, then the grant.
/// `admit` charges a known credential's own window; `false` is a 429.
pub fn token(
    ctx: &AppState,
    req: &TokenRequest<'_>,
    peer: &Peer,
    admit: &mut dyn FnMut(CredentialWindow<'_>) -> bool,
) -> Result<TokenResponse, DeviceFlowError> {
    if let Some(why) = peer.plain_http_refusal() {
        return Err(DeviceFlowError::new("invalid_request", why));
    }
    let grant = match req.grant_type.filter(|g| !g.is_empty()) {
        None => return Err(DeviceFlowError::new("invalid_request", INCOMPLETE)),
        Some(g) => g,
    };
    if grant != DEVICE_CODE_GRANT && grant != REFRESH_GRANT {
        return Err(DeviceFlowError::new(
            "unsupported_grant_type",
            "This server signs devices in with a code only.",
        ));
    }
    let client_id = match req.client_id.filter(|c| !c.is_empty()) {
        None => return Err(DeviceFlowError::new("invalid_request", INCOMPLETE)),
        Some(c) => c,
    };
    if super::catalogue::client(client_id).is_none() {
        return Err(DeviceFlowError::new("invalid_client", NOT_A_CLIENT));
    }
    if grant == DEVICE_CODE_GRANT {
        poll::poll(ctx, req.device_code.unwrap_or(""), client_id, peer, admit)
    } else {
        let r = refresh::Refresh {
            refresh_token: req.refresh_token.unwrap_or(""),
            client_id,
            scope: req.scope,
        };
        refresh::refresh(ctx, &r, peer, admit)
    }
}

/// The signing key, before a token is issued: "not ready" while locked;
/// a key that cannot be prepared marks preparation failed (discovery then
/// says `server_not_ready`) and answers a server error.
pub(crate) fn signing_key_ready(
    ctx: &AppState,
    description: &'static str,
) -> Result<(), DeviceFlowError> {
    match super::signing_key::ensure_active(ctx) {
        Ok(_) => {
            super::mark_prepared(ctx);
            Ok(())
        }
        Err(AppError::Locked) => Err(DeviceFlowError::not_ready(NotReady::Locked)),
        Err(e) => {
            super::mark_not_prepared(ctx, &e);
            Err(DeviceFlowError::server_error(description))
        }
    }
}

#[cfg(test)]
mod tests;
