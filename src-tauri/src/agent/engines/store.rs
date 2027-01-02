//! What is kept of each engine (`ag_engine`): the path the trader gave, its
//! last safety test, and whether that one holds.

use crate::agent::conversations::store::stamp;
use crate::error::Result;
use chrono::{DateTime, Utc};
use rusqlite::{params, Connection, OptionalExtension};

/// What the safety tests say of an engine.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Confinement {
    #[default]
    Untested,
    /// It passed, as the thing its fingerprint is of.
    Confined,
    /// It has used, or has, something of its own.
    CannotConfine,
}

impl Confinement {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Untested => "untested",
            Self::Confined => "confined",
            Self::CannotConfine => "cannot_confine",
        }
    }

    fn read(text: &str) -> Self {
        [Self::Confined, Self::CannotConfine]
            .into_iter()
            .find(|c| c.as_str() == text)
            .unwrap_or_default()
    }
}

/// How a safety test ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Tested {
    /// In seconds since 1970.
    pub at: i64,
    /// `pass`, `fail` or `inconclusive`.
    pub result: String,
    pub message: String,
    pub version: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Kept {
    /// On for chats. Passing the safety test turns it on.
    pub enabled: bool,
    pub by_hand: Option<String>,
    pub confinement: Confinement,
    /// Why it cannot be confined, as the trader reads it.
    pub reason: Option<String>,
    pub fingerprint: Option<String>,
    pub tested: Option<Tested>,
}

/// An engine nothing is kept of is off and untested.
pub fn read(conn: &Connection, kind: &str) -> Result<Kept> {
    let sql = "SELECT enabled, cli_path, confinement, confinement_reason, confined_fingerprint,
                  tested_at, test_result, test_message, test_version
               FROM ag_engine WHERE kind = ?1";
    let of = |r: &rusqlite::Row<'_>| {
        let (at, result): (Option<i64>, Option<String>) = (r.get(5)?, r.get(6)?);
        let tested = match at.zip(result) {
            None => None,
            Some((at, result)) => Some(Tested {
                at,
                result,
                message: r.get::<_, Option<String>>(7)?.unwrap_or_default(),
                version: r.get(8)?,
            }),
        };
        Ok(Kept {
            enabled: r.get(0)?,
            by_hand: r.get(1)?,
            confinement: Confinement::read(&r.get::<_, String>(2)?),
            reason: r.get(3)?,
            fingerprint: r.get(4)?,
            tested,
        })
    };
    Ok(conn
        .query_row(sql, [kind], of)
        .optional()?
        .unwrap_or_default())
}

fn begun(conn: &Connection, kind: &str, now: DateTime<Utc>) -> Result<()> {
    conn.execute(
        "INSERT INTO ag_engine (kind, created_at, updated_at) VALUES (?1, ?2, ?2)
         ON CONFLICT (kind) DO NOTHING",
        params![kind, stamp(now)],
    )?;
    Ok(())
}

/// Use the program at this path; none is the one OpenAlgo finds.
pub fn give_path(
    conn: &Connection,
    kind: &str,
    path: Option<&str>,
    now: DateTime<Utc>,
) -> Result<()> {
    begun(conn, kind, now)?;
    conn.execute(
        "UPDATE ag_engine SET cli_path = ?2, updated_at = ?3 WHERE kind = ?1",
        params![kind, path, stamp(now)],
    )?;
    Ok(())
}

/// It passed as this. That turns it on, unless it was switched off while the
/// test ran.
pub fn confined(
    conn: &Connection,
    kind: &str,
    fingerprint: &str,
    on: bool,
    now: DateTime<Utc>,
) -> Result<()> {
    begun(conn, kind, now)?;
    conn.execute(
        "UPDATE ag_engine SET enabled = ?3, confinement = 'confined', confinement_reason = NULL,
            confined_fingerprint = ?2, confined_at = ?4, updated_at = ?4 WHERE kind = ?1",
        params![kind, fingerprint, on, stamp(now)],
    )?;
    Ok(())
}

/// It has shown something of its own: off until it passes again.
pub fn not_confined(conn: &Connection, kind: &str, reason: &str, now: DateTime<Utc>) -> Result<()> {
    begun(conn, kind, now)?;
    conn.execute(
        "UPDATE ag_engine SET enabled = 0, confinement = 'cannot_confine', confinement_reason = ?2,
            confined_fingerprint = NULL, confined_at = NULL, updated_at = ?3 WHERE kind = ?1",
        params![kind, reason, stamp(now)],
    )?;
    Ok(())
}

/// Switch it on or off for chats; whether it is so now. Only one that has
/// passed is switched on, which the write itself asks for.
pub fn switch(conn: &Connection, kind: &str, on: bool, now: DateTime<Utc>) -> Result<bool> {
    begun(conn, kind, now)?;
    let changed = conn.execute(
        "UPDATE ag_engine SET enabled = ?2, updated_at = ?3
         WHERE kind = ?1 AND (?2 = 0 OR confinement = 'confined')",
        params![kind, on, stamp(now)],
    )?;
    Ok(changed == 1)
}

/// Keep how its last test ended.
pub fn tested(conn: &Connection, kind: &str, test: &Tested, now: DateTime<Utc>) -> Result<()> {
    begun(conn, kind, now)?;
    conn.execute(
        "UPDATE ag_engine SET tested_at = ?2, test_result = ?3, test_message = ?4,
            test_version = ?5, updated_at = ?6 WHERE kind = ?1",
        params![
            kind,
            test.at,
            test.result,
            test.message,
            test.version,
            stamp(now)
        ],
    )?;
    Ok(())
}

#[cfg(test)]
mod tests;
