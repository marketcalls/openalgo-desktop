//! Device sign-in's tables (web `database/device_auth_db.py` and
//! `upgrade/migrate_device_auth.py`).
//!
//! Five tables in `openalgo.db` (migration `103_device_auth`) and the
//! audit table in `logs.db`. Codes and tokens are stored only as keyed
//! digests (`codes::digest`); the signing key only encrypted with the data
//! key. Times are epoch seconds UTC. Every write that decides something is
//! a compare-and-set ([`claim`]) inside a `BEGIN IMMEDIATE` transaction,
//! so two callers polling, approving or refreshing at once cannot both win.
//!
//! - `requests`: `device_authorizations`, the sign-in requests;
//! - `grants`: `device_grants`, the signed-in devices;
//! - `refresh_tokens`: `device_refresh_tokens`;
//! - `settings`: `device_auth_settings`;
//! - `signing_keys`: `device_signing_keys`;
//! - `audit`: `device_auth_audit` in `logs.db`.

pub mod audit;
pub mod grants;
pub mod refresh_tokens;
pub mod requests;
pub mod settings;
pub mod signing_keys;

use crate::error::Result;
use rusqlite::{Connection, ToSql};

/// Migration `103_device_auth`: the five tables, idempotent. The settings
/// table is created empty (no row = the defaults = off), so an upgrade
/// leaves device sign-in off. Nothing to backfill.
pub fn migrate(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS device_auth_settings (
            id INTEGER PRIMARY KEY CHECK (id = 1),
            enabled INTEGER NOT NULL DEFAULT 0,
            write_enabled INTEGER NOT NULL DEFAULT 1,
            updated_at INTEGER,
            updated_by TEXT
        );
        CREATE TABLE IF NOT EXISTS device_grants (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            public_id TEXT NOT NULL UNIQUE,
            username TEXT NOT NULL,
            client_id TEXT NOT NULL,
            device_name TEXT NOT NULL,
            scopes TEXT NOT NULL,
            created_at INTEGER NOT NULL,
            approved_ip TEXT,
            approved_network TEXT,
            requested_ip TEXT,
            requested_network TEXT,
            absolute_expires_at INTEGER,
            last_used_at INTEGER,
            last_used_ip TEXT,
            last_used_via TEXT,
            last_refresh_at INTEGER,
            expires_at INTEGER NOT NULL,
            revoked_at INTEGER,
            revoke_reason TEXT
        );
        CREATE INDEX IF NOT EXISTS idx_device_grants_username ON device_grants(username);
        CREATE INDEX IF NOT EXISTS idx_device_grants_revoked ON device_grants(revoked_at);
        CREATE TABLE IF NOT EXISTS device_authorizations (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            device_code_digest TEXT NOT NULL UNIQUE,
            user_code_digest TEXT NOT NULL,
            client_id TEXT NOT NULL,
            device_name TEXT NOT NULL,
            requested_scopes TEXT NOT NULL,
            granted_scopes TEXT,
            status TEXT NOT NULL DEFAULT 'pending'
                CHECK (status IN ('pending', 'approved', 'denied', 'consumed', 'expired')),
            deny_reason TEXT,
            interval_seconds INTEGER NOT NULL DEFAULT 5,
            last_poll_at INTEGER,
            request_ip TEXT,
            request_network TEXT,
            request_host TEXT,
            user_agent TEXT,
            code_mismatches INTEGER NOT NULL DEFAULT 0,
            approved_by TEXT,
            approver_ip TEXT,
            approver_network TEXT,
            created_at INTEGER NOT NULL,
            expires_at INTEGER NOT NULL,
            decided_at INTEGER,
            consumed_at INTEGER,
            grant_id INTEGER REFERENCES device_grants(id)
        );
        CREATE UNIQUE INDEX IF NOT EXISTS uq_device_authorizations_pending_user_code
            ON device_authorizations(user_code_digest) WHERE status = 'pending';
        CREATE INDEX IF NOT EXISTS idx_device_authorizations_user_code
            ON device_authorizations(user_code_digest);
        CREATE INDEX IF NOT EXISTS idx_device_authorizations_status_ip
            ON device_authorizations(status, request_ip);
        CREATE INDEX IF NOT EXISTS idx_device_authorizations_created
            ON device_authorizations(created_at);
        CREATE TABLE IF NOT EXISTS device_refresh_tokens (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            grant_id INTEGER NOT NULL REFERENCES device_grants(id),
            token_digest TEXT NOT NULL UNIQUE,
            parent_id INTEGER REFERENCES device_refresh_tokens(id),
            created_at INTEGER NOT NULL,
            expires_at INTEGER NOT NULL,
            used_at INTEGER,
            grace_used_at INTEGER,
            revoked_at INTEGER,
            revoke_reason TEXT
        );
        CREATE INDEX IF NOT EXISTS idx_device_refresh_tokens_grant
            ON device_refresh_tokens(grant_id);
        CREATE INDEX IF NOT EXISTS idx_device_refresh_tokens_parent
            ON device_refresh_tokens(parent_id);
        CREATE TABLE IF NOT EXISTS device_signing_keys (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            kid TEXT NOT NULL UNIQUE,
            algorithm TEXT NOT NULL,
            private_key_encrypted TEXT NOT NULL,
            private_key_nonce TEXT NOT NULL,
            created_at INTEGER NOT NULL,
            is_active INTEGER NOT NULL DEFAULT 1
        );",
    )?;
    Ok(())
}

/// The `logs.db` audit table (beside `mcp::store::migrate_audit`).
pub fn migrate_audit(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS device_auth_audit (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            ts TEXT NOT NULL,
            event TEXT NOT NULL,
            ip TEXT,
            fields TEXT NOT NULL DEFAULT '{}'
        );
        CREATE INDEX IF NOT EXISTS idx_device_auth_audit_event ON device_auth_audit(event);",
    )?;
    Ok(())
}

/// One expectation of a [`claim`]: the column equals the value, or is NULL
/// for `None`.
pub type Expect<'a> = (&'static str, Option<&'a dyn ToSql>);

/// Compare-and-set one row (web `claim_in`): `UPDATE table SET values
/// WHERE id = ? AND <expected>`, inside the caller's transaction. True when
/// exactly this row changed, so only one of two racing callers wins.
/// Table and column names are this module's constants, never input.
pub fn claim(
    conn: &Connection,
    table: &'static str,
    id: i64,
    expected: &[Expect<'_>],
    values: &[(&'static str, &dyn ToSql)],
) -> Result<bool> {
    let mut params: Vec<&dyn ToSql> = Vec::with_capacity(values.len() + expected.len() + 1);
    let sets: Vec<String> = values
        .iter()
        .map(|(col, v)| {
            params.push(*v);
            format!("{} = ?{}", col, params.len())
        })
        .collect();
    params.push(&id);
    let mut wheres = vec![format!("id = ?{}", params.len())];
    for (col, v) in expected {
        match v {
            Some(v) => {
                params.push(*v);
                wheres.push(format!("{} = ?{}", col, params.len()));
            }
            None => wheres.push(format!("{} IS NULL", col)),
        }
    }
    let sql = format!(
        "UPDATE {} SET {} WHERE {}",
        table,
        sets.join(", "),
        wheres.join(" AND ")
    );
    Ok(conn.execute(&sql, params.as_slice())? == 1)
}

/// A fresh start's part (`key_vault::drop_encrypted_values`, inside its
/// transaction; account setup runs it too): the old pepper and data key go,
/// so every digest and the signing key are dead anyway, and the rows say
/// so. Every device is signed out `password_changed` with its refresh
/// tokens, every request not yet collected is denied, and the signing keys
/// (the one encrypted column) are deleted (design revision R4 M3). The
/// vault holds no clock, so the time is the wall clock's.
pub fn drop_secrets(conn: &Connection) -> Result<()> {
    let now = chrono::Utc::now().timestamp();
    grants::sign_out_all_in(conn, None, "password_changed", now)?;
    conn.execute("DELETE FROM device_signing_keys", [])?;
    Ok(())
}

/// An account reset's part (inside its transaction): every row of the five
/// tables, in foreign-key order; the switch goes back to off.
pub fn wipe(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "UPDATE device_refresh_tokens SET parent_id = NULL;
         DELETE FROM device_refresh_tokens;
         DELETE FROM device_authorizations;
         DELETE FROM device_grants;
         DELETE FROM device_signing_keys;
         DELETE FROM device_auth_settings;",
    )?;
    Ok(())
}

/// What [`purge_expired`] removed.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Purged {
    pub requests: usize,
    pub tokens: usize,
    pub grants: usize,
}

/// Retention (web `purge_expired`), in one transaction and foreign-key
/// order (design revision M9): requests older than `request_before`;
/// devices signed out, lapsed or past their Trading period before
/// `gone_before`, with their refresh tokens (their requests' `grant_id`
/// and their tokens' `parent_id` cleared first); rotated or superseded
/// tokens used before `rotated_before` (their successors' `parent_id`
/// cleared first).
pub fn purge_expired(
    conn: &Connection,
    request_before: i64,
    gone_before: i64,
    rotated_before: i64,
) -> Result<Purged> {
    const DOOMED: &str = "SELECT id FROM device_grants
          WHERE revoked_at < ?1
             OR (revoked_at IS NULL AND expires_at < ?1)
             OR (revoked_at IS NULL AND absolute_expires_at < ?1)";
    const OLD_ROTATED: &str = "SELECT id FROM device_refresh_tokens
          WHERE revoke_reason IN ('rotated', 'superseded') AND revoked_at < ?1";
    let tx = crate::db::sqlite::write_transaction(conn)?;
    let requests = tx.execute(
        "DELETE FROM device_authorizations WHERE created_at < ?1",
        [request_before],
    )?;
    tx.execute(
        &format!("UPDATE device_authorizations SET grant_id = NULL WHERE grant_id IN ({DOOMED})"),
        [gone_before],
    )?;
    tx.execute(
        &format!("UPDATE device_refresh_tokens SET parent_id = NULL WHERE grant_id IN ({DOOMED})"),
        [gone_before],
    )?;
    let mut tokens = tx.execute(
        &format!("DELETE FROM device_refresh_tokens WHERE grant_id IN ({DOOMED})"),
        [gone_before],
    )?;
    let grants = tx.execute(
        &format!("DELETE FROM device_grants WHERE id IN ({DOOMED})"),
        [gone_before],
    )?;
    tx.execute(
        &format!(
            "UPDATE device_refresh_tokens SET parent_id = NULL WHERE parent_id IN ({OLD_ROTATED})"
        ),
        [rotated_before],
    )?;
    tokens += tx.execute(
        &format!("DELETE FROM device_refresh_tokens WHERE id IN ({OLD_ROTATED})"),
        [rotated_before],
    )?;
    tx.commit()?;
    Ok(Purged {
        requests,
        tokens,
        grants,
    })
}

#[cfg(test)]
mod tests;
