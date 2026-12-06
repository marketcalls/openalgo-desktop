//! `device_refresh_tokens`: every refresh token a device was given, as a
//! digest. A used one is kept (`rotated`), so presenting it again is caught
//! as reuse; `parent_id` chains each to the one it replaced.

use crate::error::Result;
use rusqlite::{params, Connection, OptionalExtension};

pub const TABLE: &str = "device_refresh_tokens";

/// One refresh token (no digest column).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TokenRow {
    pub id: i64,
    pub grant_id: i64,
    pub parent_id: Option<i64>,
    pub created_at: i64,
    pub expires_at: i64,
    pub used_at: Option<i64>,
    pub grace_used_at: Option<i64>,
    pub revoked_at: Option<i64>,
    pub revoke_reason: Option<String>,
}

const COLUMNS: &str = "id, grant_id, parent_id, created_at, expires_at, used_at, grace_used_at,
    revoked_at, revoke_reason";

fn row(r: &rusqlite::Row<'_>) -> rusqlite::Result<TokenRow> {
    Ok(TokenRow {
        id: r.get(0)?,
        grant_id: r.get(1)?,
        parent_id: r.get(2)?,
        created_at: r.get(3)?,
        expires_at: r.get(4)?,
        used_at: r.get(5)?,
        grace_used_at: r.get(6)?,
        revoked_at: r.get(7)?,
        revoke_reason: r.get(8)?,
    })
}

pub fn insert(
    conn: &Connection,
    grant_id: i64,
    digest: &str,
    parent_id: Option<i64>,
    now: i64,
    expires_at: i64,
) -> Result<i64> {
    conn.execute(
        "INSERT INTO device_refresh_tokens (grant_id, token_digest, parent_id, created_at,
             expires_at)
         VALUES (?1, ?2, ?3, ?4, ?5)",
        params![grant_id, digest, parent_id, now, expires_at],
    )?;
    Ok(conn.last_insert_rowid())
}

pub fn by_digest(conn: &Connection, digest: &str) -> Result<Option<TokenRow>> {
    Ok(conn
        .query_row(
            &format!(
                "SELECT {} FROM device_refresh_tokens WHERE token_digest = ?1",
                COLUMNS
            ),
            [digest],
            row,
        )
        .optional()?)
}

pub fn by_id(conn: &Connection, id: i64) -> Result<Option<TokenRow>> {
    Ok(conn
        .query_row(
            &format!(
                "SELECT {} FROM device_refresh_tokens WHERE id = ?1",
                COLUMNS
            ),
            [id],
            row,
        )
        .optional()?)
}

/// The newest token issued in place of `parent_id`.
pub fn newest_successor(conn: &Connection, parent_id: i64) -> Result<Option<TokenRow>> {
    Ok(conn
        .query_row(
            &format!(
                "SELECT {} FROM device_refresh_tokens WHERE parent_id = ?1
                  ORDER BY id DESC LIMIT 1",
                COLUMNS
            ),
            [parent_id],
            row,
        )
        .optional()?)
}

/// Revoke every live token of a grant (`grant_revoked`).
pub fn revoke_all_of(conn: &Connection, grant_id: i64, now: i64) -> Result<usize> {
    Ok(conn.execute(
        "UPDATE device_refresh_tokens SET revoked_at = ?2, revoke_reason = 'grant_revoked'
          WHERE grant_id = ?1 AND revoked_at IS NULL",
        params![grant_id, now],
    )?)
}

/// Live refresh tokens of a grant.
pub fn live_count(conn: &Connection, grant_id: i64) -> Result<i64> {
    Ok(conn.query_row(
        "SELECT COUNT(*) FROM device_refresh_tokens WHERE grant_id = ?1 AND revoked_at IS NULL",
        [grant_id],
        |r| r.get(0),
    )?)
}
