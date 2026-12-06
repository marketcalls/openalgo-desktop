//! The page's own bookkeeping (web `chart_sync_service.summary`): the
//! store's identity and revision, and the contexts pruned or dropped in the
//! last 90 days with when, so every browser forgets what it believed the
//! server held for them.

use super::super::store::Head;
use super::save::{when, PRUNED_RETENTION_DAYS};
use chrono::{DateTime, Duration, Utc};
use serde_json::{json, Map, Value};

/// The summary's `data`; keys sorted, as Flask's `jsonify` writes them.
pub(super) fn summary(head: Option<&Head>, now: DateTime<Utc>, devices_reading: bool) -> Value {
    let Some(head) = head else {
        return json!({
            "store_id": null,
            "revision": 0,
            "saved_at": null,
            "writer_id": null,
            "devices_reading": devices_reading,
            "pruned_contexts": {},
        });
    };
    let cutoff = super::super::canonical::to_second(now) - Duration::days(PRUNED_RETENTION_DAYS);
    let pruned: Map<String, Value> = head
        .contexts_pruned
        .iter()
        .filter(|(_, at)| when(Some(at)) >= cutoff)
        .map(|(name, at)| (name.clone(), Value::String(at.clone())))
        .collect();
    json!({
        "store_id": head.store_id,
        "revision": head.revision,
        "saved_at": head.saved_at,
        "writer_id": head.writer_id,
        "devices_reading": devices_reading,
        "pruned_contexts": pruned,
    })
}
