//! Device sign-in on the live market data feed (8765; web
//! `websocket_proxy/device_auth.py`, design section 9). A device sends
//! `{"action": "authenticate", "access_token": "<token>"}` instead of the
//! API key, the same token it uses on `/api/v1`, and every action it sends
//! afterwards is checked against [`ACTION_SCOPES`].
//!
//! This is the part that does not depend on the feed: the action table,
//! the close codes and sentences the app acts on, [`verify_for_socket`] and
//! [`standing`]. The session's part (the per-action check, the sign-in and
//! its renewal, the connection loop's arms) is `feed::server::device`.
//!
//! The web sweeps every 15 s for sockets whose sign-out message its
//! ZeroMQ bus dropped. Desktop announces in process
//! (`DeviceAuth::changes`), so no message can be lost: each device socket
//! re-checks its [`standing`] at once.

use super::catalogue::grantable;
use super::guard::{NOT_READY, NOT_VALID, SIGNED_OUT, TURNED_OFF};
use super::service::devices::{live_grant, touch};
use super::tokens::{verify, TokenError, LEEWAY};
use super::{readiness, settings, NotReady, Readiness, Scope};
use crate::state::AppState;
use std::collections::BTreeSet;

/// What each action needs on a device socket; `None` is any valid device
/// token. An action not listed is refused for device sockets (web
/// `ACTION_SCOPES`).
pub const ACTION_SCOPES: &[(&str, Option<Scope>)] = &[
    ("authenticate", None),
    ("auth", None),
    ("ping", None),
    ("get_broker_info", None),
    ("get_supported_brokers", None),
    ("subscribe", Some(Scope::ReadMarket)),
    ("unsubscribe", Some(Scope::ReadMarket)),
    ("unsubscribe_all", Some(Scope::ReadMarket)),
    ("subscribe_orders", Some(Scope::ReadAccount)),
    ("unsubscribe_orders", Some(Scope::ReadAccount)),
];

/// Refused sign-ins after which a socket is closed.
pub const MAX_AUTH_FAILURES: u8 = 3;
/// How long past its token's expiry a device socket may stay open.
pub const EXPIRY_GRACE: i64 = LEEWAY;

/// Close codes the app acts on: 4401 refresh and reconnect, 4403 stop the
/// feed (one refresh tells it why), 1012 reconnect at once.
pub const CLOSE_EXPIRED: (u16, &str) = (4401, "sign-in expired");
pub const CLOSE_FAILED: (u16, &str) = (4401, "sign-in failed");
pub const CLOSE_SIGNED_OUT: (u16, &str) = (4403, "device signed out");
pub const CLOSE_TURNED_OFF: (u16, &str) = (4403, "device sign-in turned off");
/// Desktop: a logout locks OpenAlgo (KEY-01); nobody is signed out.
pub const CLOSE_LOCKED: (u16, &str) = (4403, "OpenAlgo is locked");
pub const CLOSE_BROKER_CHANGED: (u16, &str) = (1012, "Broker credentials changed");

/// The web's sentences (the `/api/v1` guard's where both say the same).
pub const LAPSED: &str = "Your device's sign-in has lapsed. Refresh it and connect again.";
pub const OTHER_WAY: &str =
    "This connection is already signed in another way. Open a new connection.";
pub const OTHER_DEVICE: &str =
    "This connection is signed in for another device. Open a new connection.";
pub const UNKNOWN_KIND: &str =
    "This connection's sign-in could not be confirmed. Open a new connection.";
pub const NO_MARKET: &str = "This device was not given market data access.";
pub const NO_ACCOUNT: &str = "This device was not given account access.";
pub const NOT_FOR_DEVICES: &str = "Signed-in devices cannot do that on the live feed.";
pub const SERVER_FAULT: &str = "The live feed could not finish signing in. Try again in a moment.";

/// What `action` needs on a device socket: `None` when it is not in the
/// table (refused), `Some(None)` for any valid token.
pub fn needed_scope(action: &str) -> Option<Option<Scope>> {
    ACTION_SCOPES
        .iter()
        .find(|(name, _)| *name == action)
        .map(|(_, scope)| *scope)
}

/// The sentence for a scope a device socket lacks.
pub fn missing(scope: Scope) -> &'static str {
    if scope == Scope::ReadAccount {
        NO_ACCOUNT
    } else {
        NO_MARKET
    }
}

/// A socket signed in with a device token (web `DeviceSocket`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DeviceSocket {
    /// The device's public id (the token's `did`).
    pub grant_id: String,
    /// The OpenAlgo user (the token's `sub`).
    pub username: String,
    pub client_id: String,
    /// What the token allows, the device still holds and the server grants.
    pub scopes: BTreeSet<Scope>,
    /// When the token lapses, epoch seconds.
    pub exp: i64,
    /// The caller's address as device sign-in names it (`unknown` through
    /// a tunnel).
    pub address: String,
}

impl DeviceSocket {
    /// The scopes in catalogue order, as the frames list them.
    pub fn scope_list(&self) -> Vec<&'static str> {
        self.scopes.iter().map(|s| s.as_str()).collect()
    }

    /// Past its token's expiry and the grace at `now` (epoch seconds).
    pub fn lapsed(&self, now: i64) -> bool {
        now > self.exp.saturating_add(EXPIRY_GRACE)
    }
}

/// A device token refused on a socket (web `DeviceSocketError`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SocketRefusal {
    /// The sentence the socket is answered with.
    pub message: &'static str,
    /// `turned_off`, `server_not_ready`, `expired`, `malformed`,
    /// `bad_signature`, `wrong_token`, `signed_out` or `other_device`.
    pub reason: &'static str,
    /// The device the token named, when the token was genuine.
    pub grant_id: Option<String>,
    /// Not a token this server issued: counted on the caller's failure
    /// budget, as an invalid API key is. Never a genuine token.
    pub junk: bool,
}

impl SocketRefusal {
    pub fn new(message: &'static str, reason: &'static str) -> Self {
        SocketRefusal {
            message,
            reason,
            grant_id: None,
            junk: false,
        }
    }
}

/// What checking a device token for a socket found.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Verified {
    Device(DeviceSocket),
    Refused(SocketRefusal),
    /// OpenAlgo is locked (KEY-01): nothing was checked, nothing counts.
    Locked,
    /// A check that could not be made (a read that failed): never a
    /// refusal, never counted.
    Fault,
}

fn token_refusal(e: TokenError) -> Verified {
    let (message, reason) = match e {
        TokenError::Expired => (LAPSED, "expired"),
        TokenError::Locked => return Verified::Locked,
        TokenError::Unavailable => return Verified::Fault,
        TokenError::Malformed => (NOT_VALID, "malformed"),
        TokenError::BadSignature => (NOT_VALID, "bad_signature"),
        TokenError::WrongToken => (NOT_VALID, "wrong_token"),
    };
    Verified::Refused(SocketRefusal {
        junk: e.is_junk(),
        ..SocketRefusal::new(message, reason)
    })
}

/// The token's scopes the grant still holds and the server grants now.
fn allowed(
    ctx: &AppState,
    asked: impl IntoIterator<Item = Scope>,
    held: &BTreeSet<Scope>,
) -> BTreeSet<Scope> {
    let current = settings::current(ctx);
    asked
        .into_iter()
        .filter(|s| held.contains(s) && grantable(*s, &current))
        .collect()
}

/// Verify a device access token and its device for a socket from `address`
/// (web `verify_for_socket`): the switch, the signature before any other
/// read, then the device must be signed in and belong to the token's user
/// and app. A verified device's use is recorded (at most once a minute).
/// Blocking: SQLite.
pub fn verify_for_socket(ctx: &AppState, token: Option<&str>, address: &str) -> Verified {
    match readiness(ctx) {
        Readiness::On => {}
        Readiness::TurnedOff => {
            return Verified::Refused(SocketRefusal::new(TURNED_OFF, "turned_off"))
        }
        Readiness::NotReady(NotReady::Locked) => return Verified::Locked,
        Readiness::NotReady(NotReady::NotPrepared) => {
            return Verified::Refused(SocketRefusal::new(NOT_READY, "server_not_ready"))
        }
    }
    let Some(token) = token.filter(|t| !t.is_empty()) else {
        return Verified::Refused(SocketRefusal::new(NOT_VALID, "malformed"));
    };
    let claims = match verify(ctx, token) {
        Ok(c) => c,
        Err(e) => return token_refusal(e),
    };
    let grant = match live_grant(ctx, &claims.did) {
        Ok(g) => g,
        Err(e) => {
            tracing::error!("Could not read a device's sign-in for the live feed: {}", e);
            return Verified::Fault;
        }
    };
    let Some(grant) = grant.filter(|g| g.username == claims.sub && g.client_id == claims.client_id)
    else {
        return Verified::Refused(SocketRefusal {
            grant_id: Some(claims.did),
            ..SocketRefusal::new(SIGNED_OUT, "signed_out")
        });
    };
    let asked = claims.scope.split_whitespace().filter_map(Scope::parse);
    let socket = DeviceSocket {
        scopes: allowed(ctx, asked, &grant.scopes),
        grant_id: claims.did,
        username: claims.sub,
        client_id: claims.client_id,
        exp: claims.exp,
        address: address.to_string(),
    };
    touch(ctx, &socket.grant_id, address, "ws");
    Verified::Device(socket)
}

/// Whether an open device socket may stay.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Standing {
    /// Still signed in, with these scopes now.
    Live(BTreeSet<Scope>),
    SignedOut,
    TurnedOff,
    Locked,
    /// Its token lapsed (a sleep held the expiry timer back).
    Lapsed,
}

/// An open device socket's standing now, at `now` (epoch seconds): after
/// `DeviceAuth::changes` moved (a sign-out, the switch, a lock, a wake) or
/// the broker credentials changed. A read that failed keeps the socket: an
/// unreadable store never closes a socket a working one would keep (web
/// `_sweep_device_sockets`). Blocking: SQLite.
pub fn standing(ctx: &AppState, socket: &DeviceSocket, now: i64) -> Standing {
    match readiness(ctx) {
        Readiness::TurnedOff => return Standing::TurnedOff,
        Readiness::NotReady(NotReady::Locked) => return Standing::Locked,
        Readiness::On | Readiness::NotReady(NotReady::NotPrepared) => {}
    }
    if socket.lapsed(now) {
        return Standing::Lapsed;
    }
    match live_grant(ctx, &socket.grant_id) {
        Ok(Some(g)) if g.username == socket.username && g.client_id == socket.client_id => {
            Standing::Live(allowed(ctx, socket.scopes.iter().copied(), &g.scopes))
        }
        Ok(_) => Standing::SignedOut,
        Err(e) => {
            tracing::warn!(
                "Could not read whether a device on the live feed is still signed in; keeping it: {}",
                e
            );
            Standing::Live(socket.scopes.clone())
        }
    }
}

#[cfg(test)]
mod tests;
