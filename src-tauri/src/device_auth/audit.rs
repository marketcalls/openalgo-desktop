//! The device sign-in audit log (web `utils/device_auth/audit.py`), kept in
//! `logs.db` (`device_auth_audit`, the newest 5,000 rows) instead of the
//! web's `log/device_auth.jsonl`.
//!
//! Never written, whatever a caller passes: access and refresh tokens,
//! device and user codes, passwords, authenticator codes, the API key,
//! request bodies ([`FORBIDDEN_KEYS`]). Approvals, reuse detections,
//! sign-outs, key replacements, failed confirmations and settings changes
//! go through [`warn`], which also writes one WARN line: Desktop's
//! Diagnostics page captures every WARN (`services::error_log`), so no
//! marker is needed. Auditing never fails its caller.

use crate::state::AppState;
use serde_json::{Map, Value};

/// Keys dropped from every entry.
pub const FORBIDDEN_KEYS: [&str; 12] = [
    "access_token",
    "refresh_token",
    "device_code",
    "user_code",
    "typed_code",
    "password",
    "totp_code",
    "apikey",
    "api_key",
    "token",
    "body",
    "request_body",
];

fn clean(mut fields: Map<String, Value>) -> Map<String, Value> {
    for k in FORBIDDEN_KEYS {
        fields.remove(k);
    }
    fields
}

/// Append one entry. Runs on the caller's thread (a service on the
/// blocking pool); a failure is logged, never returned.
pub fn audit(ctx: &AppState, event: &str, ip: Option<&str>, fields: Map<String, Value>) {
    let fields = clean(fields);
    let written = ctx.logs.conn().and_then(|c| {
        super::store::audit::insert(
            &c,
            &crate::db::sqlite::monitor::ts(ctx.now()),
            event,
            ip,
            &Value::Object(fields).to_string(),
        )
    });
    if let Err(e) = written {
        tracing::error!(
            "Could not write the device sign-in audit entry {}: {}",
            event,
            e
        );
    }
}

/// [`audit`] plus one WARN line, so the event shows on Diagnostics.
pub fn warn(ctx: &AppState, event: &str, ip: Option<&str>, fields: Map<String, Value>) {
    let fields = clean(fields);
    let detail: Vec<String> = fields
        .iter()
        .map(|(k, v)| match v {
            Value::String(s) => format!("{}={}", k, s),
            other => format!("{}={}", k, other),
        })
        .collect();
    tracing::warn!(
        "[device sign-in] {} ip={} {}",
        event,
        ip.unwrap_or("None"),
        detail.join(" ")
    );
    audit(ctx, event, ip, fields);
}

/// The fields of an entry, from `(name, value)` pairs.
pub fn fields<const N: usize>(pairs: [(&str, Value); N]) -> Map<String, Value> {
    pairs.into_iter().map(|(k, v)| (k.to_string(), v)).collect()
}

#[cfg(test)]
mod tests;
