//! The small shared rules of chart sync's wire: SHA-256 as hex, the one time
//! format every stored and sent instant uses, ETag matching and
//! `Accept-Encoding` (web `document.sha256_hex`,
//! `chart_sync_service.iso/etag_matches/_accepts_gzip`).

use chrono::{DateTime, NaiveDateTime, Utc};
use sha2::{Digest, Sha256};

/// SHA-256 of a text (or a file's bytes) as 64 lower-case hex characters.
pub(crate) fn sha256_hex(data: impl AsRef<[u8]>) -> String {
    hex::encode(Sha256::digest(data.as_ref()))
}

/// The wire and storage form of an instant: `2026-11-28T11:12:40Z`, UTC,
/// to the second. It sorts as it reads, which the eviction and pruning
/// queries rely on, and it is what every reply carries. These are instants
/// the page and the phone compare, never shown to a trader, so the IST
/// display rule does not apply.
pub(crate) fn iso(at: DateTime<Utc>) -> String {
    at.format("%Y-%m-%dT%H:%M:%SZ").to_string()
}

/// Server time as stored: to the second.
pub(crate) fn to_second(at: DateTime<Utc>) -> DateTime<Utc> {
    DateTime::from_timestamp(at.timestamp(), 0).unwrap_or(at)
}

/// A stored or sent time back, or `None` when it is not one (web
/// `_parse_iso`: ISO 8601, `Z` or an offset, or no offset meaning UTC).
pub(crate) fn parse_iso(value: &str) -> Option<DateTime<Utc>> {
    if let Ok(t) = DateTime::parse_from_rfc3339(value) {
        return Some(t.with_timezone(&Utc));
    }
    ["%Y-%m-%dT%H:%M:%S%.f", "%Y-%m-%d %H:%M:%S%.f"]
        .iter()
        .find_map(|f| NaiveDateTime::parse_from_str(value, f).ok())
        .map(|n| n.and_utc())
}

/// An acknowledged time from a first run's `acked_at` (web
/// `document._parse_time`): ISO 8601 with an offset, at most 40 characters;
/// anything else, a time without an offset included, is `None`.
pub(crate) fn parse_acked(value: &str) -> Option<DateTime<Utc>> {
    if value.chars().count() > 40 {
        return None;
    }
    let normal = value.replace(['Z', 'z'], "+00:00");
    DateTime::parse_from_rfc3339(&normal)
        .ok()
        .map(|t| t.with_timezone(&Utc))
}

/// Whether `If-None-Match` names the current entity tag (RFC 9110, GET): a
/// list of tags compared weakly (`W/` ignored on both sides), or `*`, which
/// matches any current representation.
pub(crate) fn etag_matches(header: Option<&str>, current: &str) -> bool {
    let Some(header) = header.filter(|h| !h.is_empty()) else {
        return false;
    };
    if header.trim() == "*" {
        return true;
    }
    let trimmed = current.trim();
    let opaque = match opaque_tags(trimmed).first() {
        Some(tag) if tag.len() + 2 == trimmed.trim_start_matches("W/").len() => *tag,
        _ => trimmed.trim_matches('"'),
    };
    opaque_tags(header).into_iter().any(|tag| tag == opaque)
}

/// The opaque parts of every `W/"..."` or `"..."` in `text`, in order (the
/// web's `(?:W/)?"([^"]*)"` found anywhere).
fn opaque_tags(text: &str) -> Vec<&str> {
    let mut found = Vec::new();
    let mut rest = text;
    while let Some(open) = rest.find('"') {
        let after = &rest[open + 1..];
        let Some(close) = after.find('"') else { break };
        found.push(&after[..close]);
        rest = &after[close + 1..];
    }
    found
}

/// Whether `Accept-Encoding` takes gzip (or `*`) with a quality above 0.
pub(crate) fn accepts_gzip(header: Option<&str>) -> bool {
    header.unwrap_or("").split(',').any(|item| {
        let mut parts = item.split(';');
        let name = parts.next().unwrap_or("").trim().to_ascii_lowercase();
        if name != "gzip" && name != "*" {
            return false;
        }
        let mut quality = 1.0f64;
        for param in parts {
            let (key, number) = param.split_once('=').unwrap_or((param, ""));
            if key.trim().eq_ignore_ascii_case("q") {
                quality = number.trim().parse().unwrap_or(0.0);
            }
        }
        quality > 0.0
    })
}

#[cfg(test)]
mod tests;
