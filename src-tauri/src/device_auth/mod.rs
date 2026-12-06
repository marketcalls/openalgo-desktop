//! Device sign-in: a phone signs in with a short code, not the API key
//! (OAuth 2.0 Device Authorization Grant, RFC 8628, for OpenAlgo Mobile).
//!
//! The trader approves the code on `/device` and ticks what the phone may
//! do; the phone then holds a 15-minute access token and a rotating refresh
//! token, accepted by `/api/v1` (Bearer) and the market data feed next to
//! the API key. Port of the web's `utils/device_auth/`,
//! `services/device_auth_service.py` and `database/device_auth_db.py`
//! (OpenAlgo web 1c88438ec); the design and every Desktop difference are in
//! `.lane/111/design/device-auth.md` (its "Revision for the build" binds)
//! and `docs/mobile.md`.
//!
//! What lives where:
//!
//! - this file: [`DeviceAuth`] (the caches and the change notifier held by
//!   `AppState`) and [`readiness`];
//! - `api_gate`: Bearer device tokens on `/api/v1`, beside the API key;
//! - `catalogue`: the scopes ([`Scope`]) and the two clients, OpenAlgo Mobile and TV;
//! - `charts`: the seam chart sync fills (one switch for `read:charts`);
//! - `codes`: user codes, device codes, refresh tokens and their digest;
//! - `discovery`: what `/.well-known/openalgo-device` answers;
//! - `guard`: the Bearer check of a device request (switch, token, scope,
//!   live grant) and its RFC 6750 refusals;
//! - `limits`: the request windows of the endpoints and the session API;
//! - `network`: which network a caller is on ([`network::Peer`]);
//! - `reply`: the OAuth error shape every machine endpoint answers in;
//! - `audit`: the `device_auth_audit` table in `logs.db`;
//! - `settings`: the admin's two switches;
//! - `signing_key` and `tokens`: the Ed25519 key and the access tokens;
//! - `socket`: device tokens on the live feed (the action table, the close
//!   codes, the check of a socket's token and of its standing);
//! - `service`: the flow (request, approval, poll, refresh, sign-out);
//! - `store`: the tables (migration `103_device_auth`).
//!
//! **Locked means not ready** (KEY-01). The digests are keyed with the
//! vault's pepper and the signing key is encrypted with its data key, so
//! nothing can be checked between a start and the sign-in, or after a
//! logout: every surface says `server_not_ready` and nobody is signed out.
//!
//! The service API is `pub`: the HTTP handlers, the feed and the
//! integration tests (`tests/it`, chart sync's device cases) call it.

pub mod api_gate;
pub mod audit;
pub mod catalogue;
pub(crate) mod charts;
pub mod codes;
pub mod discovery;
pub mod guard;
pub mod limits;
pub mod network;
pub mod reply;
pub mod service;
pub mod settings;
pub mod signing_key;
pub mod socket;
pub mod store;
#[cfg(any(test, feature = "test-support"))]
pub mod testing;
pub mod tokens;

pub use catalogue::Scope;
/// Chart sync asks this before it offers "send to your devices" (design
/// revision R2.7).
pub use service::devices::reads_charts;

use crate::cache::TtlCache;
use crate::error::{AppError, Result};
use crate::state::AppState;
use parking_lot::{Mutex, RwLock};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::sync::watch;

/// How long a process trusts the settings row it read; a save invalidates
/// at once (web `settings.CACHE_SECONDS`).
const SETTINGS_CACHE: Duration = Duration::from_secs(30);
/// How long the grant cache trusts a row; every sign-out invalidates at
/// once (web `GRANT_CACHE_SECONDS`).
const GRANT_CACHE: Duration = Duration::from_secs(30);
/// A failed preparation is tried again on use at most this often.
const PREPARE_RETRY: Duration = Duration::from_secs(60);

/// Whether device sign-in can run now, and why not (web
/// `device_auth_ready`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Readiness {
    On,
    /// The admin's switch is off. Wins over everything.
    TurnedOff,
    NotReady(NotReady),
}

/// Why device sign-in is on but cannot work.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NotReady {
    /// OpenAlgo is locked: between a start and the sign-in, or after a
    /// logout (KEY-01). Nothing can be checked.
    Locked,
    /// Its signing key could not be prepared (design revision M9).
    NotPrepared,
}

impl Readiness {
    /// The `reason` discovery and the machine endpoints give (`None` when
    /// on).
    pub fn reason(self) -> Option<&'static str> {
        match self {
            Readiness::On => None,
            Readiness::TurnedOff => Some("turned_off"),
            Readiness::NotReady(_) => Some("server_not_ready"),
        }
    }
}

/// Whether this process's preparation of device sign-in (its signing key)
/// succeeded. `Unknown` reads as ready: the first use prepares.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Prepared {
    Unknown,
    Ready,
    /// Failed at this instant; tried again at most once a minute on use,
    /// at every unlock and when the admin saves the switch on.
    Failed(Instant),
}

/// Device sign-in's in-memory state, held by `AppState`. Every cache
/// follows the KEY-01 cache rules (`crate::cache::TtlCache`): bounded, with
/// a TTL, filled through the generation read before the query, cleared
/// after the commit that changes it.
pub struct DeviceAuth {
    /// The settings row (one entry).
    pub(crate) settings: TtlCache<(), settings::DeviceSettings>,
    /// When an unreadable settings table was last logged.
    pub(crate) settings_unreadable_logged: Mutex<Option<Instant>>,
    pub(crate) prepared: Mutex<Prepared>,
    /// Public id -> the device as last read (`None`: signed out). Filled
    /// only from reads that succeeded, through the generation read before
    /// them, so a load that overlapped a sign-out is never stored (I-5).
    pub(crate) grants: TtlCache<String, Option<service::devices::GrantSnapshot>>,
    /// Public id -> when its last use was last written.
    pub(crate) touched: TtlCache<String, i64>,
    /// The signing key, in memory from its first use after a sign-in.
    pub(crate) signing: RwLock<Option<Arc<signing_key::ActiveKey>>>,
    /// Held while a signing key is generated or replaced.
    pub(crate) key_gen: Mutex<()>,
    pub(crate) last_unknown_kid_reload: Mutex<Option<Instant>>,
    /// The approval lock per source. Never cleared: not by a logout, not by
    /// [`DeviceAuth::clear`] (design revision M5).
    pub(crate) approvals: service::freshness::ApprovalLocks,
    /// When a failed `reads_charts` read was last logged.
    pub(crate) reads_charts_logged: Mutex<Option<Instant>>,
    /// Bumped after every commit that takes access away (a sign-out, the
    /// switch turned off, a lock): open device sockets re-check their
    /// standing at once. In process, so no message can be lost (the web
    /// publishes on ZeroMQ and sweeps).
    changes: watch::Sender<u64>,
}

impl Default for DeviceAuth {
    fn default() -> Self {
        Self {
            settings: TtlCache::new(1, SETTINGS_CACHE),
            settings_unreadable_logged: Mutex::new(None),
            prepared: Mutex::new(Prepared::Unknown),
            grants: TtlCache::new(2048, GRANT_CACHE),
            touched: TtlCache::new(4096, Duration::from_secs(300)),
            signing: RwLock::new(None),
            key_gen: Mutex::new(()),
            last_unknown_kid_reload: Mutex::new(None),
            approvals: Default::default(),
            reads_charts_logged: Mutex::new(None),
            changes: watch::channel(0).0,
        }
    }
}

impl DeviceAuth {
    /// Moves after every change that takes access away from a device.
    pub fn changes(&self) -> watch::Receiver<u64> {
        self.changes.subscribe()
    }

    /// Tell every listener that access may have been taken away. Call
    /// after the commit and after the caches it made stale were cleared.
    pub(crate) fn announce(&self) {
        self.changes.send_modify(|g| *g = g.wrapping_add(1));
    }

    /// Every cache, and the preparation state (the next use after an
    /// unlock prepares again), then announce. Called by
    /// `AuthService::clear_caches`: a password change, a fresh start, a
    /// logout, an account reset.
    pub fn clear(&self) {
        self.settings.clear();
        self.grants.clear();
        self.touched.clear();
        *self.signing.write() = None;
        *self.prepared.lock() = Prepared::Unknown;
        self.announce();
    }
}

/// Whether device sign-in can run now: the switch (a plain table, readable
/// while locked) first, then the lock, then the preparation.
pub fn readiness(ctx: &AppState) -> Readiness {
    if !settings::current(ctx).enabled {
        return Readiness::TurnedOff;
    }
    if !ctx.security.is_unlocked() {
        return Readiness::NotReady(NotReady::Locked);
    }
    if preparation_failed(ctx) {
        return Readiness::NotReady(NotReady::NotPrepared);
    }
    Readiness::On
}

/// Whether the last preparation failed less than a minute ago; after that
/// the next use tries again.
pub fn preparation_failed(ctx: &AppState) -> bool {
    matches!(*ctx.device_auth.prepared.lock(), Prepared::Failed(at) if at.elapsed() < PREPARE_RETRY)
}

pub(crate) fn mark_prepared(ctx: &AppState) {
    *ctx.device_auth.prepared.lock() = Prepared::Ready;
}

/// Preparation failed: logged once as an ERROR, in a trader's words, never
/// with key material.
pub(crate) fn mark_not_prepared(ctx: &AppState, e: &AppError) {
    let mut p = ctx.device_auth.prepared.lock();
    if !matches!(*p, Prepared::Failed(_)) {
        tracing::error!(
            "Device sign-in is not ready: its signing key could not be prepared. Once the \
             cause is fixed, save it on again in Admin, Device sign-in. ({})",
            e
        );
    }
    *p = Prepared::Failed(Instant::now());
}

/// Make device sign-in ready in this process (web `startup.prepare`): its
/// signing key, then retention. Run when the admin turns it on and lazily
/// on first use after an unlock. A retention failure is logged and never a
/// preparation failure (design revision M9).
pub fn prepare(ctx: &AppState) -> Result<()> {
    match signing_key::ensure_active(ctx) {
        Ok(_) => mark_prepared(ctx),
        Err(AppError::Locked) => return Err(AppError::Locked),
        Err(e) => {
            mark_not_prepared(ctx, &e);
            return Err(e);
        }
    }
    if let Err(e) = service::devices::purge_expired(ctx) {
        tracing::warn!(
            "Device sign-in: old sign-in requests could not be cleared: {}",
            e
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests;
