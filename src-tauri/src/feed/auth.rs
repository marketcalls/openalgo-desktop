//! Authentication for feed clients: the API key, and a signed-in device's
//! access token (`crate::device_auth::socket`, design 9.2).
//!
//! Production goes through `ApiKeyService::check` (HMAC index, Argon2,
//! bounded caches), run on the blocking pool because Argon2 is CPU-bound.
//! While OpenAlgo is locked no key is checked (`AuthOutcome::Locked`).

use crate::db::sqlite::user;
use crate::device_auth::guard::NOT_VALID;
use crate::device_auth::socket::{self, DeviceSocket, SocketRefusal, Standing, Verified};
use crate::services::apikey_service::{ApiKeyService, KeyCheck};
use crate::state::AppState;
use std::sync::Arc;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AuthOutcome {
    /// Key valid and a broker is connected.
    Ok {
        user_id: String,
        broker: String,
    },
    /// Key valid but no broker session: the web marks the socket
    /// authenticated and answers `BROKER_ERROR`.
    NoBroker {
        user_id: String,
    },
    Invalid,
    /// OpenAlgo is locked (nobody has signed in since it started, or the
    /// trader logged out): no key was checked (KEY-01).
    Locked,
}

/// The error frame's message while OpenAlgo is locked. Nothing was checked
/// and nothing counts against the caller; the socket stays
/// unauthenticated.
pub const FEED_LOCKED: &str = "OpenAlgo is locked. Sign in to OpenAlgo to stream market data: \
the feed is off after OpenAlgo starts and after you log out, until you sign in again.";

#[async_trait::async_trait]
pub trait FeedAuth: Send + Sync + 'static {
    async fn authenticate(&self, api_key: &str) -> AuthOutcome;

    /// Broker adapter status reported by `get_broker_info`.
    fn adapter_status(&self) -> &'static str {
        "connected"
    }

    /// Whether a connection from `peer` is refused before anything else is
    /// read from it: a banned address on the network, from the same ban
    /// list every HTTP surface checks.
    fn refused(&self, _peer: std::net::IpAddr) -> bool {
        false
    }

    /// Count a key that failed for `caller` against the failure budget
    /// `/api/v1` and `/mcp` share. It only ever refuses invalid
    /// credentials; a valid key is never refused by it.
    fn failed(&self, _caller: std::net::IpAddr) {}

    /// Count one `authenticate` from `caller` against the resource guard
    /// every request passes (well above legitimate use); `false` when over
    /// it. Over it, the key is still checked: a valid key proceeds, an
    /// invalid one is answered and the connection closed at once.
    fn admit(&self, _caller: std::net::IpAddr) -> bool {
        true
    }

    /// Whether `caller` has spent its failure budget: its failed
    /// `authenticate` is then answered and the connection closed.
    fn spent(&self, _caller: std::net::IpAddr) -> bool {
        false
    }

    /// Moves whenever every authenticated client must authenticate again:
    /// the trader signed out, the broker session ended or changed, or the
    /// API key was regenerated. `None`: it never moves.
    fn credentials_changed(&self) -> Option<tokio::sync::watch::Receiver<u64>> {
        None
    }

    /// Check a device access token for a socket from `address` (device
    /// sign-in's name for the caller). Without device sign-in (test fakes,
    /// the soak harness) every token is refused as not valid.
    async fn authenticate_device(&self, _token: Option<&str>, _address: &str) -> Verified {
        Verified::Refused(SocketRefusal::new(NOT_VALID, "malformed"))
    }

    /// Moves after every change that may take access away from a device (a
    /// sign-out, the switch turned off, a lock, a wake). `None`: never.
    fn device_changes(&self) -> Option<tokio::sync::watch::Receiver<u64>> {
        None
    }

    /// Whether an open device socket may stay.
    async fn device_standing(&self, socket: &DeviceSocket) -> Standing {
        Standing::Live(socket.scopes.clone())
    }

    /// The broker of the session streaming now, if one is logged in.
    fn broker(&self) -> Option<String> {
        None
    }

    /// Now, in epoch seconds, on the clock device tokens are issued by.
    fn epoch_now(&self) -> i64 {
        chrono::Utc::now().timestamp()
    }
}

/// Authentication against the app's stored API key and broker session.
pub struct AppAuth {
    ctx: Arc<AppState>,
}

impl AppAuth {
    pub fn new(ctx: Arc<AppState>) -> Self {
        Self { ctx }
    }
}

#[async_trait::async_trait]
impl FeedAuth for AppAuth {
    /// Bans apply to devices on the network only (this computer and tunnel
    /// callers are never banned), compared as canonical addresses.
    fn refused(&self, peer: std::net::IpAddr) -> bool {
        let ip = crate::server::addr::canonical(peer);
        !ip.is_loopback()
            && !crate::server::addr::is_own_address(ip)
            && self.ctx.monitor.is_banned_peer(ip, self.ctx.now())
    }

    fn failed(&self, caller: std::net::IpAddr) {
        use crate::server::ratelimit::Bucket;
        crate::server::middleware::count_failure(&self.ctx, caller, Bucket::ApiKeyFail)
    }

    fn admit(&self, caller: std::net::IpAddr) -> bool {
        crate::server::middleware::within_guard(&self.ctx, caller)
    }

    fn spent(&self, caller: std::net::IpAddr) -> bool {
        use crate::server::ratelimit::Bucket;
        crate::server::middleware::failures_exhausted(&self.ctx, caller, Bucket::ApiKeyFail)
    }

    async fn authenticate(&self, api_key: &str) -> AuthOutcome {
        let ctx = self.ctx.clone();
        let key = api_key.to_string();
        let checked = tokio::task::spawn_blocking(move || {
            match ApiKeyService::check(&ctx, &key) {
                KeyCheck::Valid(_) => {}
                KeyCheck::Invalid => return None,
                KeyCheck::Locked => return Some(None),
            }
            let user_id = ctx
                .sqlite
                .conn()
                .ok()
                .and_then(|c| user::find_first(&c).ok().flatten())
                .map(|u| u.username)
                .or_else(|| ctx.signed_in_user())
                .unwrap_or_default();
            Some(Some(user_id))
        })
        .await;
        let user_id = match checked {
            Ok(Some(Some(u))) => u,
            Ok(Some(None)) => return AuthOutcome::Locked,
            Ok(None) => return AuthOutcome::Invalid,
            Err(e) => {
                tracing::error!("Feed API key check did not complete: {}", e);
                return AuthOutcome::Invalid;
            }
        };
        match self.ctx.get_broker_session() {
            Some(s) => AuthOutcome::Ok {
                user_id,
                broker: s.broker_id,
            },
            None => AuthOutcome::NoBroker { user_id },
        }
    }

    fn adapter_status(&self) -> &'static str {
        if self.ctx.is_broker_connected() {
            "connected"
        } else {
            "disconnected"
        }
    }

    /// Every change the API-key cache is cleared for: a regenerated key,
    /// and a broker session that ended (logout, the daily boundary, a
    /// switch, account reset) or started.
    fn credentials_changed(&self) -> Option<tokio::sync::watch::Receiver<u64>> {
        Some(self.ctx.api_keys.subscribe())
    }

    /// On the blocking pool: the check reads SQLite.
    async fn authenticate_device(&self, token: Option<&str>, address: &str) -> Verified {
        let ctx = self.ctx.clone();
        let (token, address) = (token.map(str::to_string), address.to_string());
        let checked = tokio::task::spawn_blocking(move || {
            socket::verify_for_socket(&ctx, token.as_deref(), &address)
        })
        .await;
        checked.unwrap_or_else(|e| {
            tracing::error!("Feed device sign-in check did not complete: {}", e);
            Verified::Fault
        })
    }

    fn device_changes(&self) -> Option<tokio::sync::watch::Receiver<u64>> {
        Some(self.ctx.device_auth.changes())
    }

    /// On the blocking pool: the grant may be read from SQLite. A check
    /// that did not complete keeps the socket.
    async fn device_standing(&self, device: &DeviceSocket) -> Standing {
        let (ctx, owned) = (self.ctx.clone(), device.clone());
        let now = self.epoch_now();
        tokio::task::spawn_blocking(move || socket::standing(&ctx, &owned, now))
            .await
            .unwrap_or_else(|_| Standing::Live(device.scopes.clone()))
    }

    fn broker(&self) -> Option<String> {
        self.ctx.get_broker_session().map(|s| s.broker_id)
    }

    fn epoch_now(&self) -> i64 {
        self.ctx.now().timestamp()
    }
}

/// Fixed-answer authenticator for tests and the soak harness.
pub struct StaticAuth {
    pub api_key: String,
    pub user_id: String,
    pub broker: Option<String>,
}

#[async_trait::async_trait]
impl FeedAuth for StaticAuth {
    async fn authenticate(&self, api_key: &str) -> AuthOutcome {
        use subtle::ConstantTimeEq;
        if api_key
            .as_bytes()
            .ct_eq(self.api_key.as_bytes())
            .unwrap_u8()
            != 1
        {
            return AuthOutcome::Invalid;
        }
        match &self.broker {
            Some(b) => AuthOutcome::Ok {
                user_id: self.user_id.clone(),
                broker: b.clone(),
            },
            None => AuthOutcome::NoBroker {
                user_id: self.user_id.clone(),
            },
        }
    }
}
