//! The chart setup store (web `database/chart_sync_db.py`): what /trading
//! last saved, for the session's own read and for devices.
//!
//! Two tables in `openalgo.db`, migration `104_chart_sync`:
//!
//! - `chart_sync_state`, one row per account (the head): the on-screen
//!   workspace as canonical text with its fingerprint, the on-screen context
//!   and its panes, the preferences, the custom indicator ids, the revision
//!   and the store id, and the bookkeeping a save needs (which contexts were
//!   on screen when, which were pruned, the secrets rule the texts were
//!   scrubbed with).
//! - `chart_sync_drawings`, one row per drawings document, keyed by account,
//!   context, pane and instrument.
//!
//! **A save holds the write lock from its first read to its commit**: the
//! service opens it with `db::sqlite::write_transaction` (`BEGIN IMMEDIATE`)
//! before anything is read; the head's compare-and-set ([`write_save`])
//! stays as a guard. **A save costs what it names**: every reader selects
//! named columns, and those a save or a 304 needs never select a stored
//! text. Times are the wire text (`canonical::iso`), which sorts as it
//! reads.
//!
//! Nothing here is secret: private names and every credential the desktop
//! holds are removed before storage (`document`), so no column is
//! encrypted, `key_vault::drop_encrypted_values` does not touch these
//! tables, and a fresh start or an account reset keeps them (as it keeps the
//! watchlists).

mod writes;

pub(crate) use writes::{
    rescrub_rows, touch_context, write_save, EntryWrite, HeadRescrub, HeadWrite, RescrubWrite,
};

use super::document::PaneInstrument;
use super::{ChartSyncError, Key};
use crate::error::{AppError, Result};
use rusqlite::types::Value as Sql;
use rusqlite::{params, params_from_iter, Connection, OptionalExtension};
use std::collections::{BTreeMap, HashMap};

/// Keys per `IN` list, well under every SQLite build's variable limit.
const CHUNK: usize = 500;

/// Migration `104_chart_sync`. Idempotent; nothing to backfill (a browser
/// uploads its setup the next time /trading opens).
pub(crate) fn migrate(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS chart_sync_state (
            username          TEXT PRIMARY KEY,
            store_id          TEXT NOT NULL,
            revision          INTEGER NOT NULL,
            workspace         TEXT,
            workspace_sha     TEXT,
            workspace_context TEXT,
            workspace_panes   TEXT,
            preferences       TEXT,
            preferences_sha   TEXT,
            custom_ids        TEXT,
            custom_ids_sha    TEXT,
            scrub_version     INTEGER NOT NULL DEFAULT 2,
            contexts_seen     TEXT NOT NULL DEFAULT '{}',
            contexts_pruned   TEXT NOT NULL DEFAULT '{}',
            drawings_bytes    INTEGER NOT NULL DEFAULT 0,
            writer_id         TEXT,
            writer_library    TEXT,
            writer_openalgo   TEXT,
            saved_at          TEXT,
            created_at        TEXT
         );
         CREATE TABLE IF NOT EXISTS chart_sync_drawings (
            username      TEXT NOT NULL,
            context       TEXT NOT NULL,
            pane          TEXT NOT NULL,
            instrument    TEXT NOT NULL,
            document      TEXT NOT NULL,
            sha256        TEXT NOT NULL,
            bytes         INTEGER NOT NULL,
            empty         INTEGER NOT NULL,
            scrub_version INTEGER NOT NULL DEFAULT 2,
            changed_at    TEXT NOT NULL,
            PRIMARY KEY (username, context, pane, instrument)
         );
         CREATE INDEX IF NOT EXISTS ix_chart_sync_drawings_user_changed
            ON chart_sync_drawings(username, changed_at);
         CREATE INDEX IF NOT EXISTS ix_chart_sync_drawings_user_empty_bytes
            ON chart_sync_drawings(username, empty, bytes);",
    )?;
    Ok(())
}

/// A fresh store id: 16 random hex characters.
pub(crate) fn new_store_id() -> String {
    use rand::RngCore;
    let mut b = [0u8; 8];
    rand::rngs::OsRng.fill_bytes(&mut b);
    hex::encode(b)
}

/// Whether an error means the store's tables or columns are not there (an
/// update that did not finish its migration).
pub(crate) fn schema_missing(e: &AppError) -> bool {
    let AppError::Database(e) = e else {
        return false;
    };
    let text = e.to_string().to_lowercase();
    text.contains("chart_sync")
        && (text.contains("no such table")
            || text.contains("no such column")
            || text.contains("has no column"))
}

/// The 503 `unavailable`, logged once per process.
pub(crate) fn unavailable() -> ChartSyncError {
    static LOGGED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    if !LOGGED.swap(true, std::sync::atomic::Ordering::Relaxed) {
        tracing::warn!(
            "Chart setup cannot be saved or read: its tables are missing. Restart OpenAlgo to create them."
        );
    }
    ChartSyncError::Unavailable
}

/// The head row without its texts.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Head {
    pub(crate) store_id: String,
    pub(crate) revision: i64,
    pub(crate) workspace_sha: Option<String>,
    pub(crate) workspace_context: Option<String>,
    pub(crate) workspace_panes: Vec<PaneInstrument>,
    pub(crate) preferences_sha: Option<String>,
    pub(crate) custom_ids_sha: Option<String>,
    pub(crate) scrub_version: i64,
    pub(crate) contexts_seen: BTreeMap<String, String>,
    pub(crate) contexts_pruned: BTreeMap<String, String>,
    pub(crate) drawings_bytes: i64,
    pub(crate) writer_id: Option<String>,
    pub(crate) writer_library: Option<String>,
    pub(crate) writer_openalgo: Option<String>,
    pub(crate) saved_at: Option<String>,
}

/// The head's three texts, with what a rescrub compares before it writes.
#[derive(Debug, Clone, PartialEq, Default)]
pub(crate) struct HeadTexts {
    pub(crate) revision: i64,
    pub(crate) workspace_context: Option<String>,
    pub(crate) workspace: Option<String>,
    pub(crate) workspace_sha: Option<String>,
    pub(crate) preferences: Option<String>,
    pub(crate) preferences_sha: Option<String>,
    pub(crate) custom_ids: Option<String>,
    pub(crate) custom_ids_sha: Option<String>,
}

/// A drawings row without its document.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct EntryMeta {
    pub(crate) context: String,
    pub(crate) pane: String,
    pub(crate) instrument: String,
    pub(crate) sha256: String,
    pub(crate) bytes: i64,
    pub(crate) empty: bool,
    pub(crate) changed_at: String,
    pub(crate) scrub_version: i64,
}

impl EntryMeta {
    pub(crate) fn key(&self) -> Key {
        (
            self.context.clone(),
            self.pane.clone(),
            self.instrument.clone(),
        )
    }
}

/// A stored JSON column, or its default when it does not read (logged).
fn json_or<T: serde::de::DeserializeOwned + Default>(text: Option<String>) -> T {
    let Some(text) = text.filter(|t| !t.is_empty()) else {
        return T::default();
    };
    serde_json::from_str(&text).unwrap_or_else(|_| {
        tracing::warn!("A stored chart setup field could not be read and was treated as empty");
        T::default()
    })
}

/// The head row, or `None` before the first stored change. Names hash and
/// bookkeeping columns only.
pub(crate) fn read_head(conn: &Connection, user: &str) -> Result<Option<Head>> {
    let row = conn
        .prepare_cached(
            "SELECT store_id, revision, workspace_sha, workspace_context, workspace_panes,
                    preferences_sha, custom_ids_sha, scrub_version, contexts_seen,
                    contexts_pruned, drawings_bytes, writer_id, writer_library,
                    writer_openalgo, saved_at
             FROM chart_sync_state WHERE username = ?1",
        )?
        .query_row(params![user], |r| {
            Ok(Head {
                store_id: r.get(0)?,
                revision: r.get(1)?,
                workspace_sha: r.get(2)?,
                workspace_context: r.get(3)?,
                workspace_panes: json_or(r.get(4)?),
                preferences_sha: r.get(5)?,
                custom_ids_sha: r.get(6)?,
                scrub_version: r.get::<_, Option<i64>>(7)?.unwrap_or(1),
                contexts_seen: json_or(r.get(8)?),
                contexts_pruned: json_or(r.get(9)?),
                drawings_bytes: r.get::<_, Option<i64>>(10)?.unwrap_or(0),
                writer_id: r.get(11)?,
                writer_library: r.get(12)?,
                writer_openalgo: r.get(13)?,
                saved_at: r.get(14)?,
            })
        })
        .optional()?;
    Ok(row)
}

/// The head's texts, read only where a text is needed (a reply's 200, a
/// context change recomputing the fingerprint, a rescrub).
pub(crate) fn read_head_texts(conn: &Connection, user: &str) -> Result<Option<HeadTexts>> {
    let row = conn
        .prepare_cached(
            "SELECT revision, workspace_context, workspace, workspace_sha, preferences,
                    preferences_sha, custom_ids, custom_ids_sha
             FROM chart_sync_state WHERE username = ?1",
        )?
        .query_row(params![user], |r| {
            Ok(HeadTexts {
                revision: r.get(0)?,
                workspace_context: r.get(1)?,
                workspace: r.get(2)?,
                workspace_sha: r.get(3)?,
                preferences: r.get(4)?,
                preferences_sha: r.get(5)?,
                custom_ids: r.get(6)?,
                custom_ids_sha: r.get(7)?,
            })
        })
        .optional()?;
    Ok(row)
}

const META_COLUMNS: &str =
    "context, pane, instrument, sha256, bytes, empty, changed_at, scrub_version";

fn meta_row(r: &rusqlite::Row) -> rusqlite::Result<EntryMeta> {
    Ok(EntryMeta {
        context: r.get(0)?,
        pane: r.get(1)?,
        instrument: r.get(2)?,
        sha256: r.get(3)?,
        bytes: r.get(4)?,
        empty: r.get::<_, i64>(5)? != 0,
        changed_at: r.get(6)?,
        scrub_version: r.get::<_, Option<i64>>(7)?.unwrap_or(1),
    })
}

/// Which drawings rows [`read_entry_meta`] reads.
#[derive(Debug, Default, Clone)]
pub(crate) struct MetaQuery<'a> {
    pub(crate) contexts: Option<&'a [String]>,
    pub(crate) panes: Option<&'a [String]>,
    pub(crate) non_empty_only: bool,
    pub(crate) empty_only: bool,
    /// Only rows whose content last changed before this (wire text).
    pub(crate) changed_before: Option<String>,
    /// Oldest `changed_at` first (then key order), for eviction and
    /// pruning; otherwise key order.
    pub(crate) oldest_first: bool,
    pub(crate) limit: Option<i64>,
    pub(crate) offset: i64,
}

fn in_list(column: &str, values: &[String], params: &mut Vec<Sql>) -> String {
    let marks: Vec<String> = values
        .iter()
        .map(|v| {
            params.push(Sql::Text(v.clone()));
            format!("?{}", params.len())
        })
        .collect();
    format!(" AND {} IN ({})", column, marks.join(","))
}

/// Drawings rows without their documents.
pub(crate) fn read_entry_meta(
    conn: &Connection,
    user: &str,
    q: &MetaQuery,
) -> Result<Vec<EntryMeta>> {
    let mut params = vec![Sql::Text(user.to_string())];
    let mut sql = format!(
        "SELECT {} FROM chart_sync_drawings WHERE username = ?1",
        META_COLUMNS
    );
    if let Some(contexts) = q.contexts {
        sql.push_str(&in_list("context", contexts, &mut params));
    }
    if let Some(panes) = q.panes {
        sql.push_str(&in_list("pane", panes, &mut params));
    }
    if q.non_empty_only {
        sql.push_str(" AND empty = 0");
    }
    if q.empty_only {
        sql.push_str(" AND empty = 1");
    }
    if let Some(before) = &q.changed_before {
        params.push(Sql::Text(before.clone()));
        sql.push_str(&format!(" AND changed_at < ?{}", params.len()));
    }
    sql.push_str(if q.oldest_first {
        " ORDER BY changed_at, context, pane, instrument"
    } else {
        " ORDER BY context, pane, instrument"
    });
    if q.limit.is_some() || q.offset > 0 {
        sql.push_str(&format!(
            " LIMIT {} OFFSET {}",
            q.limit.unwrap_or(-1),
            q.offset
        ));
    }
    let mut stmt = conn.prepare(&sql)?;
    let rows = stmt.query_map(params_from_iter(params), meta_row)?;
    Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
}

/// Keys grouped per (context, pane), each group's instruments once, in the
/// order first named.
pub(crate) fn by_pane<'k>(
    keys: impl IntoIterator<Item = &'k Key>,
) -> Vec<((String, String), Vec<String>)> {
    let mut groups: Vec<((String, String), Vec<String>)> = Vec::new();
    let mut at: HashMap<(String, String), usize> = HashMap::new();
    let mut seen = std::collections::HashSet::new();
    for key in keys {
        if !seen.insert(key) {
            continue;
        }
        let pane = (key.0.clone(), key.1.clone());
        let i = *at.entry(pane.clone()).or_insert_with(|| {
            groups.push((pane, Vec::new()));
            groups.len() - 1
        });
        groups[i].1.push(key.2.clone());
    }
    groups
}

/// The rows of the named keys that exist, without their documents: one
/// `IN` query per (context, pane) and chunk.
pub(crate) fn read_entry_meta_keys(
    conn: &Connection,
    user: &str,
    keys: &[Key],
) -> Result<Vec<EntryMeta>> {
    let mut found = Vec::new();
    for ((context, pane), instruments) in by_pane(keys) {
        for chunk in instruments.chunks(CHUNK) {
            let mut params = vec![
                Sql::Text(user.into()),
                Sql::Text(context.clone()),
                Sql::Text(pane.clone()),
            ];
            let sql = format!(
                "SELECT {} FROM chart_sync_drawings
                 WHERE username = ?1 AND context = ?2 AND pane = ?3{}",
                META_COLUMNS,
                in_list("instrument", chunk, &mut params)
            );
            let mut stmt = conn.prepare(&sql)?;
            let rows = stmt.query_map(params_from_iter(params), meta_row)?;
            found.extend(rows.collect::<rusqlite::Result<Vec<_>>>()?);
        }
    }
    Ok(found)
}

/// The stored documents of the named entries that exist.
pub(crate) fn read_entry_texts(
    conn: &Connection,
    user: &str,
    keys: &[Key],
) -> Result<HashMap<Key, String>> {
    let mut texts = HashMap::new();
    for ((context, pane), instruments) in by_pane(keys) {
        for chunk in instruments.chunks(CHUNK) {
            let mut params = vec![
                Sql::Text(user.into()),
                Sql::Text(context.clone()),
                Sql::Text(pane.clone()),
            ];
            let sql = format!(
                "SELECT instrument, document FROM chart_sync_drawings
                 WHERE username = ?1 AND context = ?2 AND pane = ?3{}",
                in_list("instrument", chunk, &mut params)
            );
            let mut stmt = conn.prepare(&sql)?;
            let mut rows = stmt.query(params_from_iter(params))?;
            while let Some(r) = rows.next()? {
                let key = (context.clone(), pane.clone(), r.get::<_, String>(0)?);
                texts.insert(key, r.get(1)?);
            }
        }
    }
    Ok(texts)
}

/// `SUM(bytes)` of the account's non-empty documents. Inside a save's
/// transaction this is exact for the decision the save makes.
pub(crate) fn non_empty_bytes(conn: &Connection, user: &str) -> Result<i64> {
    Ok(conn
        .prepare_cached(
            "SELECT COALESCE(SUM(bytes), 0) FROM chart_sync_drawings
             WHERE username = ?1 AND empty = 0",
        )?
        .query_row(params![user], |r| r.get(0))?)
}

/// How many non-empty documents one (context, pane) holds.
pub(crate) fn count_non_empty(
    conn: &Connection,
    user: &str,
    context: &str,
    pane: &str,
) -> Result<i64> {
    Ok(conn
        .prepare_cached(
            "SELECT COUNT(*) FROM chart_sync_drawings
             WHERE username = ?1 AND context = ?2 AND pane = ?3 AND empty = 0",
        )?
        .query_row(params![user, context, pane], |r| r.get(0))?)
}

/// Per context that has rows: (rows, bytes of its non-empty documents).
pub(crate) fn context_totals(
    conn: &Connection,
    user: &str,
    contexts: &[String],
) -> Result<HashMap<String, (i64, i64)>> {
    if contexts.is_empty() {
        return Ok(HashMap::new());
    }
    let mut params = vec![Sql::Text(user.into())];
    let sql = format!(
        "SELECT context, COUNT(*), COALESCE(SUM(CASE WHEN empty = 0 THEN bytes ELSE 0 END), 0)
         FROM chart_sync_drawings WHERE username = ?1{} GROUP BY context",
        in_list("context", contexts, &mut params)
    );
    let mut stmt = conn.prepare(&sql)?;
    let rows = stmt.query_map(params_from_iter(params), |r| {
        Ok((r.get::<_, String>(0)?, (r.get(1)?, r.get(2)?)))
    })?;
    Ok(rows.collect::<rusqlite::Result<HashMap<_, _>>>()?)
}

#[cfg(test)]
mod tests;
