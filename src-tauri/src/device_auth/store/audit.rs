//! `device_auth_audit` in `logs.db`: the newest [`MAX_ROWS`] entries.

use crate::error::Result;
use rusqlite::{params, Connection};

/// Entries kept (the web's audit file keeps a bounded tail too).
pub const MAX_ROWS: i64 = 5_000;

/// Append one entry and drop what falls past the newest [`MAX_ROWS`].
pub fn insert(
    conn: &Connection,
    ts: &str,
    event: &str,
    ip: Option<&str>,
    fields: &str,
) -> Result<()> {
    conn.execute(
        "INSERT INTO device_auth_audit (ts, event, ip, fields) VALUES (?1, ?2, ?3, ?4)",
        params![ts, event, ip, fields],
    )?;
    let id = conn.last_insert_rowid();
    conn.execute(
        "DELETE FROM device_auth_audit WHERE id <= ?1",
        [id - MAX_ROWS],
    )?;
    Ok(())
}
