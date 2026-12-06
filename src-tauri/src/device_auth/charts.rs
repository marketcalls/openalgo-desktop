//! The seam chart sync fills: one switch for what devices may read of the
//! chart setup (`docs/mobile.md` section 7; design revision R2.2).
//!
//! `read:charts` is grantable, in OpenAlgo Mobile's defaults and in
//! discovery's `scopes_supported`, and discovery carries the `chart_sync`
//! and `watchlists` blocks, exactly when [`offered`] is true. Chart sync
//! owns the switch and the blocks (`trading::chart_sync::discovery`); a
//! test pins it to its device routes being registered with a device access
//! level (`server/tests/chart_sync_devices.rs`).

use crate::trading::chart_sync::discovery;
use serde_json::Value;

/// Whether chart sync's device reads are served on this build.
pub(crate) fn offered() -> bool {
    discovery::OFFERED
}

/// Discovery's `chart_sync` and `watchlists` blocks, each built from the
/// device-facing origin `base` (web `_chart_sync_block`,
/// `_watchlists_block`), only while [`offered`].
pub(crate) fn discovery_blocks(base: &str) -> Vec<(&'static str, Value)> {
    if !offered() {
        return Vec::new();
    }
    vec![
        ("chart_sync", discovery::chart_sync_block(base)),
        ("watchlists", discovery::watchlists_block(base)),
    ]
}
