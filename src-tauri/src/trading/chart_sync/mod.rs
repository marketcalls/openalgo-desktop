//! Chart sync: the store /trading saves its chart setup to, and the read a
//! signed-in browser or a signed-in device with Charts (`read:charts`)
//! takes of it. A port of the web's `utils/chart_sync/`,
//! `services/chart_sync_service.py`, `services/chart_sync_modules.py` and
//! `database/chart_sync_db.py`, byte-compatible on the wire: same routes,
//! JSON keys, reason codes, status codes, headers, ETag formats, limits and
//! merge rules. The design is the web's `docs/prd/chart-sync.md`; what the
//! desktop does differently, and why, is `docs/port/chart-sync.md`.
//!
//! What lives where:
//!
//! * [`tree`]: the ordered JSON tree a save is read into (keys in the order
//!   the browser wrote them, as Python's dict keeps them), the lone
//!   surrogate repair, the value budget counted while parsing, and the one
//!   canonical text every part is stored, hashed and sized as.
//! * [`canonical`]: SHA-256, the wire time format, ETag matching and
//!   `Accept-Encoding`.
//! * [`document`]: a save's body checked and scrubbed (`parse_save_request`).
//! * [`credentials`]: every credential the desktop holds, read strictly.
//! * [`store`]: the two tables and every statement on them.
//! * [`service`]: the save, the summary, the state reply, a module and a
//!   device's instrument facts.
//! * [`modules`]: the trader's indicator and OpenScript files listed by
//!   content hash, and one served by its hash.
//! * [`discovery`]: the one switch for devices, and the blocks device
//!   sign-in's discovery document carries.

pub(crate) mod canonical;
pub(crate) mod credentials;
pub(crate) mod discovery;
pub(crate) mod document;
pub(crate) mod modules;
pub(crate) mod service;
pub(crate) mod store;
pub(crate) mod tree;

use crate::cache::TtlCache;
use std::sync::Arc;
use std::time::Duration;

/// The document a device reads (`format` of the state reply).
pub(crate) const FORMAT: &str = "openalgo.chart-setup";

/// The openalgo-charts the carried /trading is built with
/// (`tests/fixtures/chart_sync/versions.json`).
#[cfg(test)]
pub(crate) const LIBRARY: &str = "2.7.5";

/// The versions this server accepts, pinned to `versions.json` by a test.
pub(crate) const ENVELOPE_VERSIONS: &[u32] = &[1];
/// The workspace's own chart state versions: the library checks them, the
/// server only records them (as the web does), so only the pin reads it.
#[cfg(test)]
pub(crate) const CHART_STATE_VERSIONS: &[u32] = &[1, 2];
pub(crate) const DRAWINGS_VERSIONS: &[u32] = &[2, 3];
pub(crate) const TIMEFRAMES_VERSIONS: &[u32] = &[1];

/// The secrets rule stored rows record (`scrub_version`). A row scrubbed
/// with an older rule is scrubbed again before it is read out.
pub(crate) const SCRUB_VERSION: i64 = 2;

/// The design's limits (web `document.LIMITS`), pinned by a test.
pub(crate) mod limits {
    pub(crate) const REQUEST: usize = 1_048_576;
    pub(crate) const ENTRIES: usize = 1_000;
    pub(crate) const WORKSPACE: usize = 524_288;
    pub(crate) const DOCUMENT: usize = 524_288;
    pub(crate) const PREFERENCES: usize = 65_536;
    pub(crate) const CUSTOM_IDS: usize = 512;
    pub(crate) const NODES: usize = 250_000;
    pub(crate) const DEPTH: usize = 64;
    pub(crate) const CONTEXTS: usize = 16;
    pub(crate) const PANES: usize = 16;
    pub(crate) const INSTRUMENTS: usize = 2_000;
    pub(crate) const STORED_DRAWINGS: i64 = 8_388_608;
}

/// Chart sync's caches, each bounded with an expiry and cleared with every
/// other cache (`AuthService::clear_caches`: logout, password change, key
/// rotation, broker switch). None holds a credential.
pub(crate) struct Caches {
    /// One compressed state reply per (account, ETag): the ETag names the
    /// exact content.
    pub(crate) gzip: TtlCache<(String, String), Option<Arc<Vec<u8>>>>,
    /// A module file's hash and size, by its path, size and times.
    pub(crate) module_hashes: TtlCache<modules::HashKey, Option<(String, u64)>>,
    /// Which credential a module's bytes hold, by the file's hash and the
    /// credential set's fingerprint: a position, never a value or a kind.
    pub(crate) module_checks: TtlCache<(String, String), Option<modules::Check>>,
}

impl Default for Caches {
    fn default() -> Self {
        const DAY: Duration = Duration::from_secs(24 * 60 * 60);
        Caches {
            gzip: TtlCache::new(8, Duration::from_secs(600)),
            module_hashes: TtlCache::new(512, DAY),
            module_checks: TtlCache::new(512, DAY),
        }
    }
}

impl Caches {
    pub(crate) fn clear(&self) {
        self.gzip.clear();
        self.module_hashes.clear();
        self.module_checks.clear();
    }
}

/// The headers every read reply to a reader carries, 200 and 304 alike: the
/// state reply, a device's instrument facts and its watchlists (web
/// `chart_sync_service._HEADERS`, which `blueprints/watchlist.py` pins
/// equal).
pub(crate) const READ_HEADERS: [(&str, &str); 3] = [
    ("Cache-Control", "private, no-cache"),
    ("Vary", "Authorization, Cookie, Accept-Encoding"),
    ("X-Content-Type-Options", "nosniff"),
];

/// A credential shorter than this is not looked for: it cannot be told from
/// ordinary text, and an empty one would blank every string in the setup.
pub(crate) const MIN_SECRET_LENGTH: usize = 8;

/// One drawings document's place: (context, pane, instrument).
pub(crate) type Key = (String, String, String);

pub(crate) const MALFORMED_MESSAGE: &str =
    "The chart setup could not be read. Reload the page and try again.";
pub(crate) const TOO_LARGE_MESSAGE: &str =
    "This change is too large to save at once. It will be saved in parts.";
pub(crate) const VERSION_MESSAGE: &str =
    "The chart setup could not be read. Update the app and try again.";
pub(crate) const CONFLICT_MESSAGE: &str = "The chart setup was saved from another window at the same moment. It will be saved again with your next change.";
pub(crate) const UNAVAILABLE_MESSAGE: &str =
    "Chart setup cannot be saved yet. Restart OpenAlgo to finish its update.";
/// Web `credentials.UNAVAILABLE_MESSAGE`: the 503 `check_unavailable`.
pub(crate) const CHECK_UNAVAILABLE_MESSAGE: &str = "Chart sync is paused: a saved key or token could not be read. Generate the API key again or log in to the broker again.";
/// While OpenAlgo is locked (KEY-01) nothing can be decrypted, so nothing
/// can be checked: the answer every locked surface gives, never the advice
/// to generate a key again (design review m9).
pub(crate) const LOCKED_MESSAGE: &str = "Sign in to OpenAlgo to sync the chart setup. It is off after OpenAlgo starts and after you log out, until you sign in again.";
pub(crate) const SERVER_MESSAGE: &str =
    "The chart setup could not be saved or read. Try again in a minute.";

/// Why a chart sync request was not answered with its data. The route turns
/// each into the web's error shape (`{"status":"error","message","reason"}`).
#[derive(Debug)]
pub(crate) enum ChartSyncError {
    /// 400 `malformed`, 409 `conflict` or 413 `request_too_large`.
    Refused {
        status: u16,
        reason: &'static str,
        message: &'static str,
    },
    /// 503 `check_unavailable`: a credential could not be read, or survived
    /// a rescrub, or the view changed on every read.
    CheckUnavailable,
    /// 503 with no reason: OpenAlgo is locked, so nothing can be checked.
    Locked,
    /// 503 `unavailable`: the tables are missing (an unfinished update).
    Unavailable,
    /// 500, logged with its context once, where it is answered.
    Failed(crate::error::AppError),
}

impl ChartSyncError {
    pub(crate) fn malformed() -> Self {
        Self::Refused {
            status: 400,
            reason: "malformed",
            message: MALFORMED_MESSAGE,
        }
    }

    pub(crate) fn too_large() -> Self {
        Self::Refused {
            status: 413,
            reason: "request_too_large",
            message: TOO_LARGE_MESSAGE,
        }
    }

    pub(crate) fn bad_query() -> Self {
        Self::Refused {
            status: 400,
            reason: "malformed",
            message: VERSION_MESSAGE,
        }
    }

    pub(crate) fn conflict() -> Self {
        Self::Refused {
            status: 409,
            reason: "conflict",
            message: CONFLICT_MESSAGE,
        }
    }
}

impl From<crate::error::AppError> for ChartSyncError {
    fn from(e: crate::error::AppError) -> Self {
        if store::schema_missing(&e) {
            return store::unavailable();
        }
        ChartSyncError::Failed(e)
    }
}

impl From<rusqlite::Error> for ChartSyncError {
    fn from(e: rusqlite::Error) -> Self {
        crate::error::AppError::from(e).into()
    }
}

#[cfg(test)]
pub(crate) mod testkit;
#[cfg(test)]
mod tests;
