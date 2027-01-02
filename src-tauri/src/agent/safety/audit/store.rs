//! `ag_audit` in `logs.db` (logs migrations `014_agent_audit` and
//! `015_agent_audit_owner`): the web's `AgAudit` table
//! (`database/agent_db.py`), append-only.
//!
//! No foreign key: a trade record outlives the conversation it was typed
//! into, so deleting a conversation leaves these rows where they are. A row
//! therefore keeps whose chat it was and which bot's, for that bot's journal.
//! Desktop addition (D-009): `attempt_id`, the attempt row a result row
//! answers, so two calls of one tool in one run can be told apart.

use crate::agent::bots::store::Owner;
use crate::agent::conversations::store::{iso, maybe_moment, moment, stamp};
use crate::db::sqlite::migrations::add_column;
use crate::db::sqlite::write_transaction;
use crate::error::Result;
use chrono::{DateTime, Utc};
use rusqlite::{params, Connection, OptionalExtension, Row};
use serde_json::{json, Value};

/// The migration's name in `logs.db`'s `migrations` table.
pub const MIGRATION: &str = "014_agent_audit";
const OWNER_MIGRATION: &str = "015_agent_audit_owner";

/// Rows a read returns when it names no limit (the web's `list_audit`).
pub const DEFAULT_LIMIT: i64 = 200;
/// The most rows one read returns.
pub const MAX_LIMIT: i64 = 1000;

/// The logs migrations of the trail (idempotent; run on every open).
pub fn migrate(conn: &Connection) -> Result<()> {
    if !applied(conn, MIGRATION)? {
        create(conn)?;
    }
    if !applied(conn, OWNER_MIGRATION)? {
        keep_owner(conn)?;
    }
    Ok(())
}

fn applied(conn: &Connection, migration: &str) -> Result<bool> {
    Ok(conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM migrations WHERE name = ?1)",
        [migration],
        |r| r.get(0),
    )?)
}

/// Whose chat a row was written in, its bot (none is the built-in one), and
/// whether the call ran in the sandbox.
fn keep_owner(conn: &Connection) -> Result<()> {
    let tx = write_transaction(conn)?;
    for (column, kind) in [
        ("user_id", "TEXT"),
        ("bot_id", "INTEGER"),
        ("paper", "INTEGER"),
    ] {
        add_column(&tx, "ag_audit", column, kind)?;
    }
    tx.execute(
        "CREATE INDEX IF NOT EXISTS ix_ag_audit_owner_ts ON ag_audit (user_id, ts)",
        [],
    )?;
    tx.execute(
        "INSERT OR IGNORE INTO migrations (name) VALUES (?1)",
        [OWNER_MIGRATION],
    )?;
    tx.commit()?;
    Ok(())
}

fn create(conn: &Connection) -> Result<()> {
    let tx = write_transaction(conn)?;
    tx.execute_batch(
        "CREATE TABLE IF NOT EXISTS ag_audit (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            ts TEXT NOT NULL,
            phase TEXT NOT NULL,
            tool TEXT NOT NULL,
            conversation_id INTEGER,
            run_id TEXT,
            attempt_id INTEGER,
            args TEXT,
            risk_verdict TEXT,
            ok INTEGER,
            response TEXT,
            order_ids TEXT
        );
        CREATE INDEX IF NOT EXISTS ix_ag_audit_conversation_ts ON ag_audit (conversation_id, ts);
        CREATE INDEX IF NOT EXISTS ix_ag_audit_run_ts ON ag_audit (run_id, ts);",
    )?;
    tx.execute(
        "INSERT OR IGNORE INTO migrations (name) VALUES (?1)",
        [MIGRATION],
    )?;
    tx.commit()?;
    Ok(())
}

/// One row as written (already redacted and bounded by the caller).
#[derive(Debug, Clone, PartialEq)]
pub struct NewRow {
    pub ts: String,
    pub phase: &'static str,
    pub tool: String,
    pub conversation_id: Option<i64>,
    pub run_id: Option<String>,
    pub attempt_id: Option<i64>,
    pub args: Option<Value>,
    pub risk_verdict: Option<String>,
    pub ok: Option<bool>,
    pub response: Option<Value>,
    pub order_ids: Option<Vec<String>>,
    /// Whose chat it was written in; none when that is not known.
    pub owner: Option<Owner>,
    /// Whether the call ran in the sandbox; none when it reached no account,
    /// or when that is not known.
    pub paper: Option<bool>,
}

/// Append one row; its id.
pub fn insert(conn: &Connection, row: &NewRow) -> Result<i64> {
    let text = |v: &Option<Value>| v.as_ref().map(Value::to_string);
    conn.execute(
        "INSERT INTO ag_audit (ts, phase, tool, conversation_id, run_id, attempt_id, args,
                               risk_verdict, ok, response, order_ids, user_id, bot_id, paper)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14)",
        params![
            row.ts,
            row.phase,
            row.tool,
            row.conversation_id,
            row.run_id,
            row.attempt_id,
            text(&row.args),
            row.risk_verdict,
            row.ok,
            text(&row.response),
            row.order_ids.as_ref().map(|ids| json!(ids).to_string()),
            row.owner.as_ref().map(|o| &o.user),
            row.owner.as_ref().and_then(|o| o.bot),
            row.paper,
        ],
    )?;
    Ok(conn.last_insert_rowid())
}

/// The highest conversation id a row names, 0 for none.
pub fn highest_conversation(conn: &Connection) -> Result<i64> {
    Ok(conn.query_row(
        "SELECT COALESCE(MAX(conversation_id), 0) FROM ag_audit",
        [],
        |r| r.get(0),
    )?)
}

/// Whether the row `id` is of a call that ran in the sandbox.
pub fn paper(conn: &Connection, id: i64) -> Result<Option<bool>> {
    Ok(conn
        .query_row("SELECT paper FROM ag_audit WHERE id = ?1", [id], |r| {
            r.get(0)
        })
        .optional()?
        .flatten())
}

/// The chats of the rows that do not say whose they are.
pub fn chats_without_owner(conn: &Connection) -> Result<Vec<i64>> {
    let mut st = conn.prepare(
        "SELECT DISTINCT conversation_id FROM ag_audit
         WHERE user_id IS NULL AND conversation_id IS NOT NULL",
    )?;
    let chats = st
        .query_map([], |r| r.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    Ok(chats)
}

/// Give each such row of these chats the chat's owner and bot.
pub fn own(conn: &Connection, chats: &[(i64, Owner)]) -> Result<()> {
    let tx = write_transaction(conn)?;
    for (chat, owner) in chats {
        tx.execute(
            "UPDATE ag_audit SET user_id = ?2, bot_id = ?3
             WHERE conversation_id = ?1 AND user_id IS NULL",
            params![chat, owner.user, owner.bot],
        )?;
    }
    tx.commit()?;
    Ok(())
}

/// One call of a tool that changes something, as its rows say it.
#[derive(Debug, Clone, PartialEq)]
pub struct Call {
    pub tool: String,
    pub at: DateTime<Utc>,
    /// When its result was written; none for a call that was cut off.
    pub answered_at: Option<DateTime<Utc>>,
    /// Whether the result says what became of it.
    pub known: bool,
}

/// The calls since `since`, the earliest first.
pub fn calls_since(conn: &Connection, since: DateTime<Utc>) -> Result<Vec<Call>> {
    let mut st = conn.prepare(
        "SELECT a.tool, a.ts, r.ts, r.response FROM ag_audit a
         LEFT JOIN ag_audit r ON r.attempt_id = a.id AND r.phase = 'result'
         WHERE a.phase = 'attempt' AND a.ts >= ?1 ORDER BY a.id",
    )?;
    let calls = st
        .query_map([stamp(since)], |r| {
            let response: Option<String> = r.get(3)?;
            let response = response.and_then(|text| serde_json::from_str::<Value>(&text).ok());
            Ok(Call {
                tool: r.get(0)?,
                at: moment(r, 1)?,
                answered_at: maybe_moment(r, 2)?,
                known: response.is_some_and(|answer| answer["status"] != "unknown"),
            })
        })?
        .collect::<rusqlite::Result<_>>()?;
    Ok(calls)
}

/// Whether a row since `since` names an order: a call that placed it, or one
/// that was about it.
pub fn names_order(conn: &Connection, orderid: &str, since: DateTime<Utc>) -> Result<bool> {
    let quoted = json!(orderid).to_string();
    let bare = format!("\"orderid\":{}", orderid);
    Ok(conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM ag_audit
             WHERE ts >= ?1 AND (instr(COALESCE(order_ids, ''), ?2) > 0
                OR instr(COALESCE(args, ''), ?2) > 0 OR instr(COALESCE(args, ''), ?3) > 0))",
        params![stamp(since), quoted, bare],
        |r| r.get(0),
    )?)
}

/// What a read narrows to (the web's `list_audit` filters).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Filter {
    pub conversation_id: Option<i64>,
    pub run_id: Option<String>,
    pub tool: Option<String>,
    pub limit: i64,
}

/// The trail, newest first, as the web's `audit_to_dict` renders a row
/// (plus `attempt_id`).
pub fn list(conn: &Connection, f: &Filter) -> Result<Vec<Value>> {
    let mut st = conn.prepare(
        "SELECT id, ts, phase, tool, conversation_id, run_id, attempt_id, args, risk_verdict,
                ok, response, order_ids
         FROM ag_audit
         WHERE (?1 IS NULL OR conversation_id = ?1)
           AND (?2 IS NULL OR run_id = ?2)
           AND (?3 IS NULL OR tool = ?3)
         ORDER BY ts DESC, id DESC
         LIMIT ?4",
    )?;
    let rows = st
        .query_map(
            params![
                f.conversation_id,
                f.run_id,
                f.tool,
                f.limit.clamp(1, MAX_LIMIT)
            ],
            to_dict,
        )?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(rows)
}

fn to_dict(r: &Row<'_>) -> rusqlite::Result<Value> {
    let parsed = |i: usize| -> rusqlite::Result<Value> {
        Ok(r.get::<_, Option<String>>(i)?
            .and_then(|t| serde_json::from_str(&t).ok())
            .unwrap_or(Value::Null))
    };
    let ts: String = r.get(1)?;
    let order_ids = match parsed(11)? {
        Value::Null => json!([]),
        ids => ids,
    };
    Ok(json!({
        "id": r.get::<_, i64>(0)?,
        "ts": iso(&ts),
        "phase": r.get::<_, String>(2)?,
        "tool": r.get::<_, String>(3)?,
        "conversation_id": r.get::<_, Option<i64>>(4)?,
        "run_id": r.get::<_, Option<String>>(5)?,
        "attempt_id": r.get::<_, Option<i64>>(6)?,
        "args": parsed(7)?,
        "risk_verdict": r.get::<_, Option<String>>(8)?,
        "ok": r.get::<_, Option<bool>>(9)?,
        "response": parsed(10)?,
        "order_ids": order_ids,
    }))
}
