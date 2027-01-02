//! The address of an automation that a call starts (migration
//! `163_agent_routine_address`, the web's column).
//!
//! SECURITY: who has the address can start the automation, so it is a
//! secret, and only its digest is kept: a copy of the database opens no
//! automation.

use crate::db::sqlite::migrations::add_column;
use crate::error::Result;
use rusqlite::{Connection, OptionalExtension};
use subtle::ConstantTimeEq;

/// Migration `163_agent_routine_address`.
pub fn migrate(conn: &Connection) -> Result<()> {
    add_column(conn, "ag_routine", "webhook_hash", "TEXT")?;
    conn.execute_batch(
        "CREATE UNIQUE INDEX IF NOT EXISTS ux_ag_routine_webhook_hash
            ON ag_routine (webhook_hash) WHERE webhook_hash IS NOT NULL;",
    )?;
    Ok(())
}

/// Give an automation the address with this digest; the one before it opens
/// nothing from here on.
pub fn set(tx: &Connection, routine: i64, digest: &str) -> Result<()> {
    tx.execute(
        "UPDATE ag_routine SET webhook_hash = ?2 WHERE id = ?1",
        rusqlite::params![routine, digest],
    )?;
    Ok(())
}

/// Take every address away; the automations that had one, each with whose it
/// is.
pub fn take_all(tx: &Connection) -> Result<Vec<(i64, String)>> {
    let taken = tx
        .prepare(
            "UPDATE ag_routine SET webhook_hash = NULL WHERE webhook_hash IS NOT NULL
             RETURNING id, user_id",
        )?
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<rusqlite::Result<_>>()?;
    Ok(taken)
}

/// The automation whose address has this digest, and whose it is.
pub fn opens(conn: &Connection, digest: &str) -> Result<Option<(i64, String)>> {
    let sql = "SELECT id, user_id, webhook_hash FROM ag_routine WHERE webhook_hash = ?1";
    let found = conn.query_row(sql, [digest], |r| {
        Ok((r.get(0)?, r.get(1)?, r.get::<_, String>(2)?))
    });
    Ok(found
        .optional()?
        .filter(|(_, _, kept)| bool::from(kept.as_bytes().ct_eq(digest.as_bytes())))
        .map(|(routine, user, _)| (routine, user)))
}
