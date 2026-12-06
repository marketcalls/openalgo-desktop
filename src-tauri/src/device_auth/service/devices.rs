//! The signed-in devices (web `live_grant`, `touch`, `list_devices`,
//! `purge_expired`): whether one is signed in now, when it was last used,
//! the Connected devices list, and retention.

use crate::device_auth::catalogue::{self, Scope};
use crate::device_auth::network::network_class;
use crate::device_auth::store::{self, grants::GrantRow};
use crate::error::Result;
use crate::state::AppState;
use chrono::{DateTime, TimeZone, Utc};
use serde::Serialize;
use std::collections::BTreeSet;
use std::time::{Duration, Instant};

/// Last use is written at most this often per device.
pub const TOUCH_EVERY: i64 = 60;
/// The Connected devices "New" label, and how long ended devices stay listed.
pub const NEW_FOR: i64 = 86_400;
pub const RECENT_FOR: i64 = 30 * 86_400;
/// Retention.
pub const REQUEST_RETENTION: i64 = 86_400;
pub const GRANT_RETENTION: i64 = 30 * 86_400;
pub const ROTATED_RETENTION: i64 = 31 * 86_400;
/// A failed `reads_charts` read is logged at most this often.
const READS_CHARTS_LOG_EVERY: Duration = Duration::from_secs(3600);
/// A public id longer than this is not one this server made.
const MAX_PUBLIC_ID: usize = 64;

/// What the `/api/v1` gate and the feed need to know about a live device.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GrantSnapshot {
    pub public_id: String,
    pub username: String,
    pub client_id: String,
    pub scopes: BTreeSet<Scope>,
    /// The end of a Trading approval (epoch seconds), if any.
    pub absolute_expires_at: Option<i64>,
    /// When it lapses unless refreshed (epoch seconds).
    pub expires_at: i64,
}

impl GrantSnapshot {
    fn of(row: &GrantRow) -> Self {
        GrantSnapshot {
            public_id: row.public_id.clone(),
            username: row.username.clone(),
            client_id: row.client_id.clone(),
            scopes: catalogue::scopes_of_text(&row.scopes).into_iter().collect(),
            absolute_expires_at: row.absolute_expires_at,
            expires_at: row.expires_at,
        }
    }

    /// Signed in at `now`: neither lapsed nor past its Trading period.
    pub fn live_at(&self, now: i64) -> bool {
        self.expires_at > now && self.absolute_expires_at.is_none_or(|end| now < end)
    }
}

/// Whether a Trading approval ended by `now`.
pub(crate) fn trading_period_ended(absolute_expires_at: Option<i64>, now: i64) -> bool {
    absolute_expires_at.is_some_and(|end| now >= end)
}

fn load_grant(ctx: &AppState, public_id: &str) -> Result<Option<GrantSnapshot>> {
    let conn = ctx.sqlite.conn()?;
    Ok(store::grants::by_public_id(&conn, public_id)?
        .filter(|g| g.revoked_at.is_none())
        .map(|g| GrantSnapshot::of(&g)))
}

/// The device if it is signed in now (web `live_grant`), through the 30 s
/// cache. `Ok(None)`: signed out, lapsed or past its Trading period. A read
/// that failed is an error, never "signed out", and is never cached
/// (design revision M3): a phone is never told it was signed out because
/// the database was busy. Blocking.
pub fn live_grant(ctx: &AppState, public_id: &str) -> Result<Option<GrantSnapshot>> {
    if public_id.is_empty() || public_id.len() > MAX_PUBLIC_ID {
        return Ok(None);
    }
    let cache = &ctx.device_auth.grants;
    let key = public_id.to_string();
    let now = Instant::now();
    let (hit, generation) = cache.get_with_generation(&key, now);
    let snapshot = match hit {
        Some(s) => s,
        None => {
            let loaded = load_grant(ctx, public_id)?;
            cache.fill(key, loaded.clone(), generation, now);
            loaded
        }
    };
    let at = ctx.now().timestamp();
    Ok(snapshot.filter(|s| s.live_at(at)))
}

/// Record a device's last use (`api`, `ws` or `refresh`), at most once a
/// minute per device. Never fails its caller: a write that failed is
/// logged. Blocking.
pub fn touch(ctx: &AppState, public_id: &str, ip: &str, via: &str) {
    let now = ctx.now().timestamp();
    let cache = &ctx.device_auth.touched;
    let key = public_id.to_string();
    let (last, generation) = cache.get_with_generation(&key, Instant::now());
    if last.is_some_and(|t| now - t < TOUCH_EVERY) {
        return;
    }
    cache.fill(key, now, generation, Instant::now());
    let written = ctx
        .sqlite
        .conn()
        .and_then(|c| store::grants::touch(&c, public_id, now, &first(ip, 45), via));
    if let Err(e) = written {
        tracing::error!("Could not record a device's last use: {}", e);
    }
}

fn first(text: &str, n: usize) -> String {
    text.chars().take(n).collect()
}

/// `2026-12-03T08:00:00Z`, as the web writes it.
pub(crate) fn iso(epoch: Option<i64>) -> Option<String> {
    let t: DateTime<Utc> = Utc.timestamp_opt(epoch?, 0).single()?;
    Some(t.format("%Y-%m-%dT%H:%M:%SZ").to_string())
}

/// One row of Connected devices (web `_device_row`). The fields are in
/// name order, so it serializes with sorted keys, as the web's `jsonify`
/// sends it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct DeviceRow {
    pub approved_at: Option<String>,
    pub approved_ip: Option<String>,
    pub approved_network: Option<String>,
    pub client_id: String,
    pub client_name: String,
    pub device_id: String,
    pub device_name: String,
    /// Only on a device that ended (`recent`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ended_at: Option<String>,
    pub lapses_at: Option<String>,
    pub last_used_at: Option<String>,
    pub last_used_ip: Option<String>,
    pub last_used_network: Option<&'static str>,
    pub last_used_via: Option<String>,
    pub new: bool,
    /// Why it ended: `signed_out`, `device_signed_out`, `password_changed`,
    /// `reuse_detected`, `lapsed` or `trading_period_ended`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    pub requested_ip: Option<String>,
    pub requested_network: Option<String>,
    pub scope_labels: Vec<&'static str>,
    pub scopes: Vec<&'static str>,
    pub trading_ends_at: Option<String>,
}

fn device_row(g: &GrantRow, now: i64) -> DeviceRow {
    let scopes = catalogue::scopes_of_text(&g.scopes);
    let client_name = catalogue::client(&g.client_id)
        .map(|c| c.display_name.to_string())
        .unwrap_or_else(|| g.client_id.clone());
    DeviceRow {
        device_id: g.public_id.clone(),
        device_name: g.device_name.clone(),
        client_id: g.client_id.clone(),
        client_name,
        scopes: scopes.iter().map(|s| s.as_str()).collect(),
        scope_labels: scopes.iter().map(|s| s.label()).collect(),
        new: now - g.created_at < NEW_FOR,
        approved_at: iso(Some(g.created_at)),
        approved_ip: g.approved_ip.clone(),
        approved_network: g.approved_network.clone(),
        requested_ip: g.requested_ip.clone(),
        requested_network: g.requested_network.clone(),
        last_used_at: iso(g.last_used_at),
        last_used_ip: g.last_used_ip.clone(),
        last_used_network: g
            .last_used_ip
            .as_deref()
            .map(|ip| network_class(ip).as_str()),
        last_used_via: g.last_used_via.clone(),
        lapses_at: iso(Some(g.expires_at)),
        trading_ends_at: iso(g.absolute_expires_at),
        ended_at: None,
        reason: None,
    }
}

/// When and why a device ended, or `None` while it is signed in.
fn ended(g: &GrantRow, now: i64) -> Option<(i64, String)> {
    if let Some(at) = g.revoked_at {
        let reason = g
            .revoke_reason
            .clone()
            .unwrap_or_else(|| "signed_out".into());
        return Some((at, reason));
    }
    if let Some(end) = g.absolute_expires_at.filter(|end| now >= *end) {
        return Some((end, "trading_period_ended".into()));
    }
    (g.expires_at <= now).then(|| (g.expires_at, "lapsed".into()))
}

/// Connected devices: the active ones, and those that ended in the last 30
/// days.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct DeviceList {
    pub active: Vec<DeviceRow>,
    pub recent: Vec<DeviceRow>,
}

/// The devices of `username`, newest first (web `list_devices`). Blocking.
pub fn list_devices(ctx: &AppState, username: &str) -> Result<DeviceList> {
    let rows = {
        let conn = ctx.sqlite.conn()?;
        store::grants::for_user(&conn, username)?
    };
    let now = ctx.now().timestamp();
    let mut list = DeviceList::default();
    for g in &rows {
        let mut row = device_row(g, now);
        match ended(g, now) {
            None => list.active.push(row),
            Some((at, reason)) if at >= now - RECENT_FOR => {
                row.new = false;
                row.ended_at = iso(Some(at));
                row.reason = Some(reason);
                list.recent.push(row);
            }
            Some(_) => {}
        }
    }
    Ok(list)
}

/// Retention (web `purge_expired`): requests older than a day, devices gone
/// for 30 days with their refresh tokens, rotated tokens older than 31 days.
/// Run at preparation and on each new sign-in request. Blocking.
pub fn purge_expired(ctx: &AppState) -> Result<store::Purged> {
    let now = ctx.now().timestamp();
    let conn = ctx.sqlite.conn()?;
    store::purge_expired(
        &conn,
        now - REQUEST_RETENTION,
        now - GRANT_RETENTION,
        now - ROTATED_RETENTION,
    )
}

/// Whether any device of `username` may read charts now: device sign-in on
/// and ready, and a live device (not signed out, not lapsed, not past its
/// Trading period) holding `read:charts` (design revision R2.7, for chart
/// sync's "send to your devices"). False on a read that failed, logged at
/// most once an hour. Not cached, so a sign-out, a narrowing refresh, a
/// password change, a fresh start and an account reset count at once.
/// Blocking: call it on the blocking pool.
pub fn reads_charts(ctx: &AppState, username: &str) -> bool {
    if super::super::readiness(ctx) != super::super::Readiness::On {
        return false;
    }
    let now = ctx.now().timestamp();
    let read = ctx
        .sqlite
        .conn()
        .and_then(|c| store::grants::live_scopes_of(&c, username, now));
    match read {
        Ok(rows) => rows
            .iter()
            .any(|text| catalogue::scopes_of_text(text).contains(&Scope::ReadCharts)),
        Err(e) => {
            let mut last = ctx.device_auth.reads_charts_logged.lock();
            if last.is_none_or(|t| t.elapsed() >= READS_CHARTS_LOG_EVERY) {
                *last = Some(Instant::now());
                tracing::error!("Could not read which devices may read charts: {}", e);
            }
            false
        }
    }
}
