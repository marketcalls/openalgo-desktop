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

/// Whether chart sync's device reads are served on this build.
pub(crate) fn offered() -> bool {
    false
}
