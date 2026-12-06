//! Every write to the chart setup store: a save (inside the transaction the
//! service opened), the touch of a save that changed nothing, and a rescrub.

use super::super::document::PartText;
use super::super::{Key, SCRUB_VERSION};
use super::{by_pane, in_list, new_store_id, CHUNK};
use crate::error::Result;
use rusqlite::types::Value as Sql;
use rusqlite::{params, params_from_iter, Connection, ErrorCode};

/// A drawings row to insert or replace.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct EntryWrite {
    pub(crate) context: String,
    pub(crate) pane: String,
    pub(crate) instrument: String,
    pub(crate) document: String,
    pub(crate) sha256: String,
    pub(crate) bytes: i64,
    pub(crate) empty: bool,
    pub(crate) changed_at: String,
}

/// What a stored change writes to the head. A field left `None` keeps what
/// is stored; `store_id` is used only when the head is inserted.
#[derive(Debug, Clone, Default)]
pub(crate) struct HeadWrite {
    pub(crate) saved_at: String,
    pub(crate) contexts_seen: String,
    pub(crate) contexts_pruned: String,
    pub(crate) writer_id: Option<String>,
    pub(crate) writer_library: Option<String>,
    pub(crate) writer_openalgo: Option<String>,
    pub(crate) store_id: Option<String>,
    /// The workspace's text and fingerprint, with its panes' canonical text.
    pub(crate) workspace: Option<(PartText, String)>,
    /// The fingerprint alone: a context change over the stored workspace.
    pub(crate) workspace_sha: Option<String>,
    pub(crate) workspace_context: Option<String>,
    pub(crate) preferences: Option<PartText>,
    pub(crate) custom_ids: Option<PartText>,
}

/// A drawings row scrubbed again, written only if it still holds `old_sha256`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct RescrubWrite {
    pub(crate) key: Key,
    pub(crate) old_sha256: String,
    pub(crate) document: String,
    pub(crate) sha256: String,
    pub(crate) bytes: i64,
    pub(crate) empty: bool,
}

/// The head's texts scrubbed again, written only if nothing saved since.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(crate) struct HeadRescrub {
    pub(crate) revision: i64,
    pub(crate) old_workspace_sha: Option<String>,
    pub(crate) old_preferences_sha: Option<String>,
    pub(crate) old_custom_ids_sha: Option<String>,
    pub(crate) workspace: Option<String>,
    pub(crate) workspace_sha: Option<String>,
    pub(crate) workspace_panes: Option<String>,
    pub(crate) preferences: Option<String>,
    pub(crate) preferences_sha: Option<String>,
    pub(crate) custom_ids: Option<String>,
    pub(crate) custom_ids_sha: Option<String>,
}

/// The head columns a stored change sets, as (column, value).
fn head_values(head: &HeadWrite) -> Vec<(&'static str, Sql)> {
    let text = |v: &str| Sql::Text(v.to_string());
    let opt = |v: &Option<String>| v.as_deref().map_or(Sql::Null, text);
    let mut values = vec![
        ("contexts_seen", text(&head.contexts_seen)),
        ("contexts_pruned", text(&head.contexts_pruned)),
        ("writer_id", opt(&head.writer_id)),
        ("writer_library", opt(&head.writer_library)),
        ("writer_openalgo", opt(&head.writer_openalgo)),
        ("saved_at", text(&head.saved_at)),
    ];
    if let Some((ws, panes)) = &head.workspace {
        values.push(("workspace", text(&ws.text)));
        values.push(("workspace_panes", text(panes)));
        values.push(("workspace_sha", text(&ws.sha)));
    } else if let Some(sha) = &head.workspace_sha {
        values.push(("workspace_sha", text(sha)));
    }
    if let Some(context) = &head.workspace_context {
        values.push(("workspace_context", text(context)));
    }
    if let Some(p) = &head.preferences {
        values.push(("preferences", text(&p.text)));
        values.push(("preferences_sha", text(&p.sha)));
    }
    if let Some(c) = &head.custom_ids {
        values.push(("custom_ids", text(&c.text)));
        values.push(("custom_ids_sha", text(&c.sha)));
    }
    values
}

/// The head's compare-and-set: an `INSERT` when `expected` is 0 (a
/// constraint error is a lost race), else `UPDATE ... SET revision =
/// revision + 1 WHERE revision = expected`.
fn write_head(tx: &Connection, user: &str, expected: i64, head: &HeadWrite) -> Result<bool> {
    let values = head_values(head);
    let mut params: Vec<Sql> = values.iter().map(|(_, v)| v.clone()).collect();
    if expected == 0 {
        let columns: Vec<&str> = values.iter().map(|(c, _)| *c).collect();
        let store_id = head.store_id.clone().unwrap_or_else(new_store_id);
        params.extend([
            Sql::Text(user.into()),
            Sql::Text(store_id),
            Sql::Integer(SCRUB_VERSION),
            Sql::Text(head.saved_at.clone()),
        ]);
        let marks: Vec<String> = (1..=params.len()).map(|i| format!("?{}", i)).collect();
        let sql = format!(
            "INSERT INTO chart_sync_state ({}, username, store_id, scrub_version, created_at,
                 revision, drawings_bytes) VALUES ({}, 1, 0)",
            columns.join(", "),
            marks.join(", ")
        );
        return match tx.execute(&sql, params_from_iter(params)) {
            Ok(_) => Ok(true),
            Err(rusqlite::Error::SqliteFailure(e, _))
                if e.code == ErrorCode::ConstraintViolation =>
            {
                Ok(false)
            }
            Err(e) => Err(e.into()),
        };
    }
    let sets: Vec<String> = values
        .iter()
        .enumerate()
        .map(|(i, (c, _))| format!("{} = ?{}", c, i + 1))
        .collect();
    params.extend([Sql::Text(user.into()), Sql::Integer(expected)]);
    let sql = format!(
        "UPDATE chart_sync_state SET revision = revision + 1, {}
         WHERE username = ?{} AND revision = ?{}",
        sets.join(", "),
        params.len() - 1,
        params.len()
    );
    Ok(tx.execute(&sql, params_from_iter(params))? == 1)
}

fn delete_keys(tx: &Connection, user: &str, keys: &[Key]) -> Result<()> {
    for ((context, pane), instruments) in by_pane(keys) {
        for chunk in instruments.chunks(CHUNK) {
            let mut params = vec![
                Sql::Text(user.into()),
                Sql::Text(context.clone()),
                Sql::Text(pane.clone()),
            ];
            let sql = format!(
                "DELETE FROM chart_sync_drawings WHERE username = ?1 AND context = ?2 AND pane = ?3{}",
                in_list("instrument", chunk, &mut params)
            );
            tx.execute(&sql, params_from_iter(params))?;
        }
    }
    Ok(())
}

/// `drawings_bytes` from a `SUM` taken after the writes (diagnostics only).
fn refresh_drawings_bytes(tx: &Connection, user: &str) -> Result<()> {
    tx.prepare_cached(
        "UPDATE chart_sync_state SET drawings_bytes = (
             SELECT COALESCE(SUM(bytes), 0) FROM chart_sync_drawings
             WHERE username = ?1 AND empty = 0)
         WHERE username = ?1",
    )?
    .execute(params![user])?;
    Ok(())
}

/// One save's rows, written inside the caller's `BEGIN IMMEDIATE`
/// transaction if the head is still at `expected`. The head's
/// compare-and-set first; then the context deletes, the key deletes, the
/// upserts through one cached prepared statement (rusqlite has no
/// executemany; one statement prepared once is its equivalent), and
/// `drawings_bytes`. Nothing is committed here.
///
/// Returns false when the compare-and-set found another revision; nothing
/// was written and the caller rolls back.
pub(crate) fn write_save(
    tx: &Connection,
    user: &str,
    expected: i64,
    head: &HeadWrite,
    upserts: &[EntryWrite],
    deletes: &[Key],
    delete_contexts: &[String],
) -> Result<bool> {
    if !write_head(tx, user, expected, head)? {
        return Ok(false);
    }
    if !delete_contexts.is_empty() {
        let mut params = vec![Sql::Text(user.into())];
        let sql = format!(
            "DELETE FROM chart_sync_drawings WHERE username = ?1{}",
            in_list("context", delete_contexts, &mut params)
        );
        tx.execute(&sql, params_from_iter(params))?;
    }
    delete_keys(tx, user, deletes)?;
    let mut upsert = tx.prepare_cached(
        "INSERT INTO chart_sync_drawings (username, context, pane, instrument, document,
             sha256, bytes, empty, scrub_version, changed_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)
         ON CONFLICT(username, context, pane, instrument) DO UPDATE SET
             document = excluded.document, sha256 = excluded.sha256, bytes = excluded.bytes,
             empty = excluded.empty, scrub_version = excluded.scrub_version,
             changed_at = excluded.changed_at",
    )?;
    for e in upserts {
        upsert.execute(params![
            user,
            e.context,
            e.pane,
            e.instrument,
            e.document,
            e.sha256,
            e.bytes,
            e.empty,
            SCRUB_VERSION,
            e.changed_at
        ])?;
    }
    refresh_drawings_bytes(tx, user)?;
    Ok(true)
}

/// Record when contexts were on screen, keeping the revision, in a short
/// transaction of its own. False when the head moved on (or does not exist).
pub(crate) fn touch_context(
    conn: &Connection,
    user: &str,
    revision: i64,
    seen: &str,
) -> Result<bool> {
    let tx = crate::db::sqlite::write_transaction(conn)?;
    let n = tx.execute(
        "UPDATE chart_sync_state SET contexts_seen = ?1 WHERE username = ?2 AND revision = ?3",
        params![seen, user, revision],
    )?;
    tx.commit()?;
    Ok(n == 1)
}

/// Write texts scrubbed with the current rule, keeping the revision, in one
/// short transaction under the write lock. Each row is written only if it
/// still holds the text that was scrubbed, and the head only if no save
/// landed since, so a rescrub never overwrites a newer save. Every written
/// row and the head record [`SCRUB_VERSION`]; `changed_at` is unchanged.
///
/// Returns true when every row and the head were written.
pub(crate) fn rescrub_rows(
    conn: &Connection,
    user: &str,
    rows: &[RescrubWrite],
    head: Option<&HeadRescrub>,
) -> Result<bool> {
    let tx = crate::db::sqlite::write_transaction(conn)?;
    let mut complete = true;
    for row in rows {
        let n = tx.execute(
            "UPDATE chart_sync_drawings SET document = ?1, sha256 = ?2, bytes = ?3, empty = ?4,
                 scrub_version = ?5
             WHERE username = ?6 AND context = ?7 AND pane = ?8 AND instrument = ?9
               AND sha256 = ?10",
            params![
                row.document,
                row.sha256,
                row.bytes,
                row.empty,
                SCRUB_VERSION,
                user,
                row.key.0,
                row.key.1,
                row.key.2,
                row.old_sha256
            ],
        )?;
        complete &= n == 1;
    }
    if let Some(h) = head {
        let n = tx.execute(
            "UPDATE chart_sync_state SET workspace = ?1, workspace_sha = ?2, workspace_panes = ?3,
                 preferences = ?4, preferences_sha = ?5, custom_ids = ?6, custom_ids_sha = ?7,
                 scrub_version = ?8
             WHERE username = ?9 AND revision = ?10 AND workspace_sha IS ?11
               AND preferences_sha IS ?12 AND custom_ids_sha IS ?13",
            params![
                h.workspace,
                h.workspace_sha,
                h.workspace_panes,
                h.preferences,
                h.preferences_sha,
                h.custom_ids,
                h.custom_ids_sha,
                SCRUB_VERSION,
                user,
                h.revision,
                h.old_workspace_sha,
                h.old_preferences_sha,
                h.old_custom_ids_sha
            ],
        )?;
        complete &= n == 1;
    }
    refresh_drawings_bytes(&tx, user)?;
    tx.commit()?;
    Ok(complete)
}
