//! Chart sync's service: the entry points the routes call (web
//! `services/chart_sync_service.py`, the route halves of
//! `blueprints/chart_sync.py`).
//!
//! Each entry point is async and runs its reads and writes on the blocking
//! pool, so no request waits for a pooled connection or a file on the
//! runtime, and no pooled connection is held across an `.await`. Every
//! entry point reads the credentials the desktop holds first
//! ([`credentials::held`]): while they cannot be read nothing is stored or
//! served (503).
//!
//! What lives where:
//!
//! * [`save`](mod@save): one save merged into the store, with the
//!   drawings budgets in `budget.rs`.
//! * `summary.rs`: the page's own bookkeeping.
//! * `reply.rs`: the state reply (view, ETag, 304, assembly, rescrub,
//!   outgoing check, gzip), and the outgoing check of a device's
//!   instrument facts.
//!
//! A read takes a [`Reader`]: the signed-in browser session, or a device
//! with Charts, which the route's guard admitted on its token alone. A
//! device's manifest lists no custom JavaScript indicator and its module
//! read serves none (`modules`).
//!
//! [`credentials::held`]: super::credentials::held

mod budget;
mod reply;
mod save;
mod summary;

pub(crate) use reply::ReadQuery;

use super::credentials;
use super::document::{self, SaveBody};
use super::modules;
use super::ChartSyncError;
use crate::error::AppError;
use crate::state::AppState;
use serde_json::Value;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// What `writer.openalgo` records: this app's version.
const OPENALGO_VERSION: &str = env!("CARGO_PKG_VERSION");

/// A reply the service built byte for byte (the state reply, a module), as
/// plain data: the route turns it into a response (design review m8).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Reply {
    pub(crate) status: u16,
    pub(crate) headers: Vec<(&'static str, String)>,
    pub(crate) body: Vec<u8>,
}

/// A log line written at most once a period, by exactly one of several
/// callers at once (web `_first_time` over a `LockedTTLCache`).
pub(crate) struct LogGate(Mutex<Option<Instant>>);

impl LogGate {
    pub(crate) const fn new() -> Self {
        LogGate(Mutex::new(None))
    }

    /// True for the one caller that marks the gate first in `period`.
    pub(crate) fn first_in(&self, period: Duration) -> bool {
        let mut last = self.0.lock().unwrap_or_else(|e| e.into_inner());
        let now = Instant::now();
        if last.is_some_and(|at| now.saturating_duration_since(at) < period) {
            return false;
        }
        *last = Some(now);
        true
    }
}

/// Who reads the chart setup: the signed-in browser session, or a device
/// with Charts (`read:charts`), each as the account it belongs to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Reader {
    Session(String),
    Device(String),
}

impl Reader {
    fn user(&self) -> &str {
        match self {
            Reader::Session(user) | Reader::Device(user) => user,
        }
    }

    fn is_device(&self) -> bool {
        matches!(self, Reader::Device(_))
    }
}

/// Whether any device of this account reads its charts now (web
/// `devices_reading`): device sign-in's own reader of live grants holding
/// Charts, uncached, so a sign-out or a narrowing refresh counts at once.
/// Blocking; the entry points call it on the blocking pool.
fn devices_reading(ctx: &AppState, user: &str) -> bool {
    crate::device_auth::reads_charts(ctx, user)
}

/// Run `work` on the blocking pool with the app.
async fn blocking<T: Send + 'static>(
    ctx: &Arc<AppState>,
    work: impl FnOnce(&AppState) -> Result<T, ChartSyncError> + Send + 'static,
) -> Result<T, ChartSyncError> {
    let ctx = ctx.clone();
    tokio::task::spawn_blocking(move || work(&ctx))
        .await
        .map_err(|e| {
            ChartSyncError::Failed(AppError::Internal(format!("chart sync task: {}", e)))
        })?
}

/// `PUT /chart-sync/api/state`: store what changed in this browser's chart
/// setup. Returns the reply's `data`.
pub(crate) async fn save(
    ctx: &Arc<AppState>,
    user: &str,
    body: SaveBody,
) -> Result<Value, ChartSyncError> {
    let user = user.to_string();
    blocking(ctx, move |ctx| {
        let held = credentials::held(ctx)?;
        let request = document::check_save(body, &held.values())?;
        drop(held);
        let conn = ctx.sqlite.conn()?;
        let result = save::save(&conn, &user, &request, OPENALGO_VERSION, ctx.now())?;
        drop(conn);
        if request.removed_private > 0 || request.removed_credentials > 0 {
            tracing::warn!(
                "Chart setup save: removed {} setting(s) named like a key or token and {} \
                 value(s) or name(s) holding a saved key or token before storing it",
                request.removed_private,
                request.removed_credentials
            );
        }
        Ok(result.to_json(devices_reading(ctx, &user)))
    })
    .await
}

/// `GET /chart-sync/api/summary`: the store's identity, revision and pruned
/// contexts, for the page's own bookkeeping. Returns the reply's `data`.
pub(crate) async fn summary(ctx: &Arc<AppState>, user: &str) -> Result<Value, ChartSyncError> {
    let user = user.to_string();
    blocking(ctx, move |ctx| {
        let conn = ctx.sqlite.conn()?;
        let head = super::store::read_head(&conn, &user)?;
        drop(conn);
        Ok(summary::summary(
            head.as_ref(),
            ctx.now(),
            devices_reading(ctx, &user),
        ))
    })
    .await
}

/// `GET /chart-sync/api/state`: the chart setup and the module manifest,
/// with an ETag, a 304 and gzip as the web answers them. A device gets its
/// own manifest and the digest of it.
pub(crate) async fn state(
    ctx: &Arc<AppState>,
    reader: Reader,
    query: ReadQuery,
) -> Result<Reply, ChartSyncError> {
    let version = reply::negotiate_version(query.v.as_deref())?;
    let budget = reply::parse_budget(query.budget.as_deref())?;
    blocking(ctx, move |ctx| {
        let held = credentials::held(ctx)?;
        let manifest = modules::manifest(ctx, &held);
        let (listed, digest) = if reader.is_device() {
            manifest.for_device()
        } else {
            (manifest.to_json(), manifest.digest)
        };
        let read = reply::Read {
            user: reader.user(),
            manifest: &listed,
            manifest_digest: &digest,
            credentials: &held.values(),
            version,
            budget,
            query: &query,
        };
        let conn = ctx.sqlite.conn()?;
        reply::state_reply(&conn, &ctx.trading.chart_sync, &read)
    })
    .await
}

/// `GET /chart-sync/api/modules/{sha256}`: one listed module's bytes, of
/// either kind for the session and OpenScript only for a device. The
/// folders are this computer's, which has one account.
pub(crate) async fn module(
    ctx: &Arc<AppState>,
    reader: Reader,
    sha256: &str,
) -> Result<Reply, ChartSyncError> {
    let sha256 = sha256.to_string();
    blocking(ctx, move |ctx| {
        let held = credentials::held(ctx)?;
        Ok(if reader.is_device() {
            modules::device_module_reply(ctx, &sha256, &held)
        } else {
            modules::module_reply(ctx, &sha256, &held)
        })
    })
    .await
}

/// `GET /chart-sync/api/instrument`: the facts an OpenScript study reads
/// about its instrument, for a device (the same facts `/openscript/instrument`
/// gives the session), searched for every credential before they leave.
/// `symbol` and `exchange` were checked by the shared rule
/// (`trading::names::instrument_query`).
pub(crate) async fn instrument(
    ctx: &Arc<AppState>,
    symbol: String,
    exchange: String,
) -> Result<Reply, ChartSyncError> {
    blocking(ctx, move |ctx| {
        let held = credentials::held(ctx)?;
        let today = ctx
            .now()
            .with_timezone(&chrono_tz::Asia::Kolkata)
            .date_naive();
        let mut facts = ctx.trading.facts.get(ctx, &symbol, &exchange, today);
        if let Some(m) = facts.as_object_mut() {
            m.insert("status".into(), Value::from("success"));
        }
        Ok(reply::checked_reply(&facts, &held.values()))
    })
    .await
}

#[cfg(test)]
mod tests;
