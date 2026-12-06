//! `device_grants`: the signed-in devices. A grant lives until it is
//! signed out (`revoked_at`), lapses (`expires_at`, mirroring its current
//! refresh token: 30 days without use) or reaches the end of a Trading
//! approval (`absolute_expires_at`, 90 days).

use crate::error::Result;
use rusqlite::{params, Connection, OptionalExtension};

pub const TABLE: &str = "device_grants";

/// One device.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GrantRow {
    pub id: i64,
    pub public_id: String,
    pub username: String,
    pub client_id: String,
    pub device_name: String,
    pub scopes: String,
    pub created_at: i64,
    pub approved_ip: Option<String>,
    pub approved_network: Option<String>,
    pub requested_ip: Option<String>,
    pub requested_network: Option<String>,
    pub absolute_expires_at: Option<i64>,
    pub last_used_at: Option<i64>,
    pub last_used_ip: Option<String>,
    pub last_used_via: Option<String>,
    pub last_refresh_at: Option<i64>,
    pub expires_at: i64,
    pub revoked_at: Option<i64>,
    pub revoke_reason: Option<String>,
}

const COLUMNS: &str = "id, public_id, username, client_id, device_name, scopes, created_at,
    approved_ip, approved_network, requested_ip, requested_network, absolute_expires_at,
    last_used_at, last_used_ip, last_used_via, last_refresh_at, expires_at, revoked_at,
    revoke_reason";

fn row(r: &rusqlite::Row<'_>) -> rusqlite::Result<GrantRow> {
    Ok(GrantRow {
        id: r.get(0)?,
        public_id: r.get(1)?,
        username: r.get(2)?,
        client_id: r.get(3)?,
        device_name: r.get(4)?,
        scopes: r.get(5)?,
        created_at: r.get(6)?,
        approved_ip: r.get(7)?,
        approved_network: r.get(8)?,
        requested_ip: r.get(9)?,
        requested_network: r.get(10)?,
        absolute_expires_at: r.get(11)?,
        last_used_at: r.get(12)?,
        last_used_ip: r.get(13)?,
        last_used_via: r.get(14)?,
        last_refresh_at: r.get(15)?,
        expires_at: r.get(16)?,
        revoked_at: r.get(17)?,
        revoke_reason: r.get(18)?,
    })
}

/// A device to create.
pub struct NewGrant<'a> {
    pub public_id: &'a str,
    pub username: &'a str,
    pub client_id: &'a str,
    pub device_name: &'a str,
    pub scopes: &'a str,
    pub created_at: i64,
    pub approved_ip: Option<&'a str>,
    pub approved_network: Option<&'a str>,
    pub requested_ip: Option<&'a str>,
    pub requested_network: Option<&'a str>,
    pub absolute_expires_at: Option<i64>,
    pub expires_at: i64,
}

pub fn insert(conn: &Connection, g: &NewGrant<'_>) -> Result<i64> {
    conn.execute(
        "INSERT INTO device_grants (public_id, username, client_id, device_name, scopes,
             created_at, approved_ip, approved_network, requested_ip, requested_network,
             absolute_expires_at, last_refresh_at, expires_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?6, ?12)",
        params![
            g.public_id,
            g.username,
            g.client_id,
            g.device_name,
            g.scopes,
            g.created_at,
            g.approved_ip,
            g.approved_network,
            g.requested_ip,
            g.requested_network,
            g.absolute_expires_at,
            g.expires_at
        ],
    )?;
    Ok(conn.last_insert_rowid())
}

pub fn by_id(conn: &Connection, id: i64) -> Result<Option<GrantRow>> {
    Ok(conn
        .query_row(
            &format!("SELECT {} FROM device_grants WHERE id = ?1", COLUMNS),
            [id],
            row,
        )
        .optional()?)
}

pub fn by_public_id(conn: &Connection, public_id: &str) -> Result<Option<GrantRow>> {
    Ok(conn
        .query_row(
            &format!("SELECT {} FROM device_grants WHERE public_id = ?1", COLUMNS),
            [public_id],
            row,
        )
        .optional()?)
}

/// Every device of `username`, newest first.
pub fn for_user(conn: &Connection, username: &str) -> Result<Vec<GrantRow>> {
    let mut st = conn.prepare(&format!(
        "SELECT {} FROM device_grants WHERE username = ?1 ORDER BY created_at DESC, id DESC",
        COLUMNS
    ))?;
    let rows = st
        .query_map([username], row)?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(rows)
}

/// Sign the device out: the grant (compare-and-set on `revoked_at IS
/// NULL`) and every live refresh token of it, in the caller's transaction.
/// True when this call signed a live device out.
pub fn revoke(conn: &Connection, id: i64, now: i64, reason: &str) -> Result<bool> {
    let won = super::claim(
        conn,
        TABLE,
        id,
        &[("revoked_at", None)],
        &[("revoked_at", &now), ("revoke_reason", &reason)],
    )?;
    if won {
        super::refresh_tokens::revoke_all_of(conn, id, now)?;
    }
    Ok(won)
}

/// What [`sign_out_all_in`] ended.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SignedOutAll {
    /// The requests not yet collected that were denied.
    pub requests: Vec<i64>,
    /// The public ids of the devices signed out.
    pub devices: Vec<String>,
}

/// Sign every device of `username` out (every device on the install for
/// `None`: a password change, a fresh start), inside the caller's
/// transaction (web `sign_out_all`). Every request not collected yet is
/// denied first (pending, or approved by this account or nobody): an
/// approval already past its checks either landed first and is denied
/// here, or finds the request gone. Then every live device and its refresh
/// tokens.
pub fn sign_out_all_in(
    conn: &Connection,
    username: Option<&str>,
    reason: &str,
    now: i64,
) -> Result<SignedOutAll> {
    let mut st = conn.prepare(
        "UPDATE device_authorizations
            SET status = 'denied', deny_reason = ?2, decided_at = COALESCE(decided_at, ?3)
          WHERE status IN ('pending', 'approved')
            AND (?1 IS NULL OR approved_by IS NULL OR approved_by = ?1)
          RETURNING id",
    )?;
    let requests = st
        .query_map(params![username, reason, now], |r| r.get(0))?
        .collect::<rusqlite::Result<Vec<i64>>>()?;
    let mut st = conn.prepare(
        "UPDATE device_grants SET revoked_at = ?2, revoke_reason = ?3
          WHERE (?1 IS NULL OR username = ?1) AND revoked_at IS NULL
          RETURNING id, public_id",
    )?;
    let ended = st
        .query_map(params![username, now, reason], |r| {
            Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let mut devices = Vec::with_capacity(ended.len());
    for (id, public_id) in ended {
        super::refresh_tokens::revoke_all_of(conn, id, now)?;
        devices.push(public_id);
    }
    Ok(SignedOutAll { requests, devices })
}

/// The public ids of the devices not signed out (lapsed ones included).
pub fn not_signed_out(conn: &Connection) -> Result<Vec<String>> {
    let mut st = conn.prepare("SELECT public_id FROM device_grants WHERE revoked_at IS NULL")?;
    let rows = st
        .query_map([], |r| r.get(0))?
        .collect::<rusqlite::Result<Vec<String>>>()?;
    Ok(rows)
}

/// After a refresh: the grant's scopes (possibly narrowed), its lapse time
/// (mirroring the new refresh token) and its last use.
pub struct Rotated<'a> {
    pub scopes: &'a str,
    pub expires_at: i64,
    pub now: i64,
    pub ip: &'a str,
}

pub fn record_rotation(conn: &Connection, id: i64, r: &Rotated<'_>) -> Result<()> {
    conn.execute(
        "UPDATE device_grants SET scopes = ?2, expires_at = ?3, last_refresh_at = ?4,
             last_used_at = ?4, last_used_ip = ?5, last_used_via = 'refresh'
          WHERE id = ?1",
        params![id, r.scopes, r.expires_at, r.now, r.ip],
    )?;
    Ok(())
}

/// Record a device's last use (`api`, `ws` or `refresh`).
pub fn touch(conn: &Connection, public_id: &str, now: i64, ip: &str, via: &str) -> Result<()> {
    conn.execute(
        "UPDATE device_grants SET last_used_at = ?2, last_used_ip = ?3, last_used_via = ?4
          WHERE public_id = ?1",
        params![public_id, now, ip, via],
    )?;
    Ok(())
}

/// The live devices of `username` at `now` (not signed out, not lapsed,
/// not past a Trading approval), with their scopes text.
pub fn live_scopes_of(conn: &Connection, username: &str, now: i64) -> Result<Vec<String>> {
    let mut st = conn.prepare(
        "SELECT scopes FROM device_grants
          WHERE username = ?1 AND revoked_at IS NULL AND expires_at > ?2
            AND (absolute_expires_at IS NULL OR absolute_expires_at > ?2)",
    )?;
    let rows = st
        .query_map(params![username, now], |r| r.get(0))?
        .collect::<rusqlite::Result<Vec<String>>>()?;
    Ok(rows)
}
