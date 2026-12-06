//! What device sign-in's discovery document says about chart sync (web
//! `blueprints/device_oauth.py`, `_chart_sync_block` and
//! `_watchlists_block`; `docs/mobile.md` section 7).
//!
//! [`OFFERED`] is the one switch (design revision R2.2): `read:charts` is
//! grantable, in OpenAlgo Mobile's defaults and in `scopes_supported`, and
//! discovery carries both blocks, exactly when it is true. It is true on
//! this build because the device reads are registered with a device
//! access level (`server::routes::chart_sync::table`,
//! `server::routes::watchlist::device_table`); a test pins the three
//! together, so no phone is approved for a scope the server cannot serve.

use crate::services::watchlist_service::DEVICE_LISTS_VERSION;
use serde_json::{json, Value};

/// Whether chart sync's device reads are served on this build.
pub(crate) const OFFERED: bool = true;

/// The chart sync read API's version, in discovery's `chart_sync` block.
pub(crate) const CHART_SYNC_VERSION: u32 = 1;

/// Discovery's `chart_sync` block, built from the device-facing origin
/// `base` (scheme, host and port the phone used).
pub(crate) fn chart_sync_block(base: &str) -> Value {
    json!({
        "version": CHART_SYNC_VERSION,
        "state_endpoint": format!("{}/chart-sync/api/state", base),
        "module_endpoint": format!("{}/chart-sync/api/modules/", base),
        "instrument_endpoint": format!("{}/chart-sync/api/instrument", base),
    })
}

/// Discovery's `watchlists` block: where a device reads the account's
/// watchlists, and the version of that reply.
pub(crate) fn watchlists_block(base: &str) -> Value {
    json!({
        "version": DEVICE_LISTS_VERSION,
        "lists_endpoint": format!("{}/watchlist/api/device/lists", base),
    })
}
