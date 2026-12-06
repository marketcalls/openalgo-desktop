//! `device_authorizations`: sign-in requests, from the device's code
//! request until it collects its tokens (or the request is denied or
//! expires). Codes are stored as digests only.

use crate::error::Result;
use rusqlite::{params, Connection, OptionalExtension};

pub const TABLE: &str = "device_authorizations";

pub const PENDING: &str = "pending";
pub const APPROVED: &str = "approved";
pub const DENIED: &str = "denied";
pub const CONSUMED: &str = "consumed";
pub const EXPIRED: &str = "expired";

/// One request, as the services read it (no digest column).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RequestRow {
    pub id: i64,
    pub client_id: String,
    pub device_name: String,
    pub requested_scopes: String,
    pub granted_scopes: Option<String>,
    pub status: String,
    pub interval_seconds: i64,
    pub last_poll_at: Option<i64>,
    pub request_ip: Option<String>,
    pub request_network: Option<String>,
    pub request_host: Option<String>,
    pub code_mismatches: i64,
    pub approved_by: Option<String>,
    pub approver_ip: Option<String>,
    pub approver_network: Option<String>,
    pub created_at: i64,
    pub expires_at: i64,
    pub grant_id: Option<i64>,
    pub deny_reason: Option<String>,
    pub decided_at: Option<i64>,
}

const COLUMNS: &str = "id, client_id, device_name, requested_scopes, granted_scopes, status,
    interval_seconds, last_poll_at, request_ip, request_network, request_host, code_mismatches,
    approved_by, approver_ip, approver_network, created_at, expires_at, grant_id, deny_reason,
    decided_at";

fn row(r: &rusqlite::Row<'_>) -> rusqlite::Result<RequestRow> {
    Ok(RequestRow {
        id: r.get(0)?,
        client_id: r.get(1)?,
        device_name: r.get(2)?,
        requested_scopes: r.get(3)?,
        granted_scopes: r.get(4)?,
        status: r.get(5)?,
        interval_seconds: r.get(6)?,
        last_poll_at: r.get(7)?,
        request_ip: r.get(8)?,
        request_network: r.get(9)?,
        request_host: r.get(10)?,
        code_mismatches: r.get(11)?,
        approved_by: r.get(12)?,
        approver_ip: r.get(13)?,
        approver_network: r.get(14)?,
        created_at: r.get(15)?,
        expires_at: r.get(16)?,
        grant_id: r.get(17)?,
        deny_reason: r.get(18)?,
        decided_at: r.get(19)?,
    })
}

/// A request to store.
pub struct NewRequest<'a> {
    pub device_code_digest: &'a str,
    pub user_code_digest: &'a str,
    pub client_id: &'a str,
    pub device_name: &'a str,
    pub requested_scopes: &'a str,
    pub interval_seconds: i64,
    pub request_ip: &'a str,
    pub request_network: &'a str,
    pub request_host: &'a str,
    pub user_agent: &'a str,
    pub created_at: i64,
    pub expires_at: i64,
}

/// Pending requests not yet expired: on the whole install, and from
/// `address`.
pub fn pending_counts(conn: &Connection, now: i64, address: &str) -> Result<(i64, i64)> {
    Ok(conn.query_row(
        "SELECT COUNT(*), COALESCE(SUM(request_ip = ?2), 0) FROM device_authorizations
          WHERE status = 'pending' AND expires_at > ?1",
        params![now, address],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?)
}

/// Store `r`; `None` when a pending request already has its user code
/// (the partial unique index): the caller draws again.
pub fn insert(conn: &Connection, r: &NewRequest<'_>) -> Result<Option<i64>> {
    let done = conn.execute(
        "INSERT INTO device_authorizations (device_code_digest, user_code_digest, client_id,
             device_name, requested_scopes, status, interval_seconds, request_ip,
             request_network, request_host, user_agent, code_mismatches, created_at, expires_at)
         VALUES (?1, ?2, ?3, ?4, ?5, 'pending', ?6, ?7, ?8, ?9, ?10, 0, ?11, ?12)",
        params![
            r.device_code_digest,
            r.user_code_digest,
            r.client_id,
            r.device_name,
            r.requested_scopes,
            r.interval_seconds,
            r.request_ip,
            r.request_network,
            r.request_host,
            r.user_agent,
            r.created_at,
            r.expires_at
        ],
    );
    match done {
        Ok(_) => Ok(Some(conn.last_insert_rowid())),
        Err(rusqlite::Error::SqliteFailure(e, _))
            if e.code == rusqlite::ErrorCode::ConstraintViolation =>
        {
            Ok(None)
        }
        Err(e) => Err(e.into()),
    }
}

/// The pending, unexpired request with this user code digest.
pub fn pending_by_user_code(
    conn: &Connection,
    digest: &str,
    now: i64,
) -> Result<Option<RequestRow>> {
    Ok(conn
        .query_row(
            &format!(
                "SELECT {} FROM device_authorizations
                  WHERE user_code_digest = ?1 AND status = 'pending' AND expires_at > ?2
                  LIMIT 1",
                COLUMNS
            ),
            params![digest, now],
            row,
        )
        .optional()?)
}

/// The request with this device code digest, whatever its state.
pub fn by_device_code(conn: &Connection, digest: &str) -> Result<Option<RequestRow>> {
    Ok(conn
        .query_row(
            &format!(
                "SELECT {} FROM device_authorizations WHERE device_code_digest = ?1",
                COLUMNS
            ),
            [digest],
            row,
        )
        .optional()?)
}

pub fn by_id(conn: &Connection, id: i64) -> Result<Option<RequestRow>> {
    Ok(conn
        .query_row(
            &format!(
                "SELECT {} FROM device_authorizations WHERE id = ?1",
                COLUMNS
            ),
            [id],
            row,
        )
        .optional()?)
}

/// Record a poll at `now`, with a new interval when it was too soon.
pub fn record_poll(conn: &Connection, id: i64, now: i64, interval: Option<i64>) -> Result<()> {
    conn.execute(
        "UPDATE device_authorizations
            SET last_poll_at = ?2, interval_seconds = COALESCE(?3, interval_seconds)
          WHERE id = ?1",
        params![id, now, interval],
    )?;
    Ok(())
}

/// Add one wrong typed code to a pending request; the new count, or 0 when
/// it is no longer pending. One transaction.
pub fn count_mismatch(conn: &Connection, id: i64) -> Result<i64> {
    let tx = crate::db::sqlite::write_transaction(conn)?;
    let changed = tx.execute(
        "UPDATE device_authorizations SET code_mismatches = code_mismatches + 1
          WHERE id = ?1 AND status = 'pending'",
        [id],
    )?;
    let count = if changed == 1 {
        tx.query_row(
            "SELECT code_mismatches FROM device_authorizations WHERE id = ?1",
            [id],
            |r| r.get(0),
        )?
    } else {
        0
    };
    tx.commit()?;
    Ok(count)
}

/// Point a consumed request at the device it created.
pub fn set_grant(conn: &Connection, id: i64, grant_id: i64) -> Result<()> {
    conn.execute(
        "UPDATE device_authorizations SET grant_id = ?2 WHERE id = ?1",
        params![id, grant_id],
    )?;
    Ok(())
}
