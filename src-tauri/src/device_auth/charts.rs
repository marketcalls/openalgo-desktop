//! The seam chart sync fills: one switch for what devices may read of the
//! chart setup (`docs/mobile.md` section 7; design revision R2.2).
//!
//! `read:charts` is grantable, in OpenAlgo Mobile's defaults and in
//! discovery's `scopes_supported`, and discovery carries the `chart_sync`
//! and `watchlists` blocks, exactly when [`offered`] is true. Until chart
//! sync serves its device routes it is false, so no phone is approved for
//! a scope the server cannot serve. The chart-sync lane replaces the body
//! with its own constant when its device routes land, with a test pinning
//! it to those routes being registered with a device access level.

use serde_json::{json, Value};

/// Whether chart sync's device reads are served on this build.
pub(crate) fn offered() -> bool {
    false
}

/// The chart sync read API's version, in discovery's `chart_sync` block.
const CHART_SYNC_VERSION: u32 = 1;
/// The device watchlists reply's version, in discovery's `watchlists`
/// block.
const WATCHLISTS_VERSION: u32 = 1;

/// Discovery's `chart_sync` and `watchlists` blocks, each built from the
/// device-facing origin `base` (web `_chart_sync_block`,
/// `_watchlists_block`), only while [`offered`].
pub(crate) fn discovery_blocks(base: &str) -> Vec<(&'static str, Value)> {
    if !offered() {
        return Vec::new();
    }
    vec![
        (
            "chart_sync",
            json!({
                "version": CHART_SYNC_VERSION,
                "state_endpoint": format!("{}/chart-sync/api/state", base),
                "module_endpoint": format!("{}/chart-sync/api/modules/", base),
                "instrument_endpoint": format!("{}/chart-sync/api/instrument", base),
            }),
        ),
        (
            "watchlists",
            json!({
                "version": WATCHLISTS_VERSION,
                "lists_endpoint": format!("{}/watchlist/api/device/lists", base),
            }),
        ),
    ]
}
