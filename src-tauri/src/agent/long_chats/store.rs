//! The dividers of a chat in `ag_message`: a row of role `compaction` is a
//! summary of what stands above it, or with no words a fresh start (the web's
//! `compaction` rows and their SQL, openalgo#2586 and #2783). Nothing above a
//! divider is deleted; it says from which row on the model reads the chat.

use super::summary::{self, Transcript, KEEP_BY_HAND};
use crate::agent::contract::frames::CompactedBy;
use crate::agent::conversations::store::{insert_message, open_approvals, Message, NewMessage};
use crate::agent::engines::pins;
use crate::agent::run::history::HISTORY_RUNS;
use crate::error::Result;
use chrono::{DateTime, Utc};
use rusqlite::{params, Connection, OptionalExtension};
use serde_json::{json, Value};
use tokio_util::sync::CancellationToken;

/// The role of a divider's row.
pub const ROLE: &str = "compaction";

/// A chat's newest divider.
struct Divider {
    id: i64,
    by: CompactedBy,
    summary: String,
    first_kept: Option<i64>,
}

impl Divider {
    /// The first row the model reads word for word.
    fn reads_from(&self) -> i64 {
        self.first_kept.unwrap_or(self.id + 1)
    }
}

fn newest_divider(conn: &Connection, conversation: i64) -> Result<Option<Divider>> {
    let row = conn
        .query_row(
            "SELECT id, content, notices FROM ag_message
             WHERE conversation_id = ?1 AND role = ?2 ORDER BY id DESC LIMIT 1",
            params![conversation, ROLE],
            |r| {
                Ok((
                    r.get(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, Option<String>>(2)?,
                ))
            },
        )
        .optional()?;
    let Some((id, summary, notices)) = row else {
        return Ok(None);
    };
    let notices: Value = serde_json::from_str(notices.as_deref().unwrap_or("[]"))?;
    let meta = &notices[0];
    Ok(Some(Divider {
        id,
        by: serde_json::from_value(meta["by"].clone())?,
        summary,
        first_kept: meta["first_kept_message_id"].as_i64(),
    }))
}

/// The first row of a chat the model reads word for word.
fn reads_from(divider: Option<&Divider>) -> i64 {
    divider.map_or(0, Divider::reads_from)
}

/// The runs the chat's answers from row `?2` on belong to.
const RUNS_FROM: &str = "SELECT json_extract(n.value, '$.run_id')
     FROM ag_message m, json_each(m.notices) n
     WHERE m.conversation_id = ?1 AND m.id >= ?2 AND m.role = 'assistant'
       AND json_extract(n.value, '$.type') = 'run'";

/// The summary a turn carries.
#[derive(Debug, Clone, PartialEq)]
pub struct Summary {
    pub id: i64,
    pub by: CompactedBy,
    pub text: String,
    /// Newer than the chat's last question: no page has been told of it.
    pub unseen: bool,
}

/// What a turn reads of its chat.
#[derive(Debug, Default, PartialEq)]
pub struct Past {
    /// The messages of the runs it replays, oldest first.
    pub runs: Vec<String>,
    pub summary: Option<Summary>,
}

/// What a new turn of `conversation` reads of it, before its question is
/// stored: the newest completed runs of its session, and after a divider only
/// those below it, with the summary.
pub fn past(conn: &Connection, conversation: i64, session: Option<&str>) -> Result<Past> {
    let divider = newest_divider(conn, conversation)?;
    let sql = format!(
        "SELECT messages FROM ag_run
         WHERE session_id = ?3 AND status = 'completed' AND (?2 = 0 OR run_id IN ({}))
         ORDER BY created_at DESC, rowid DESC LIMIT ?4",
        RUNS_FROM
    );
    let mut st = conn.prepare(&sql)?;
    let from = reads_from(divider.as_ref());
    let mut runs = st
        .query_map(params![conversation, from, session, HISTORY_RUNS], |r| {
            r.get::<_, String>(0)
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    runs.reverse();
    let summary = match divider {
        Some(d) if !d.summary.is_empty() => Some(Summary {
            unseen: conn.query_row(
                "SELECT NOT EXISTS (SELECT 1 FROM ag_message
                 WHERE conversation_id = ?1 AND role = 'user' AND id > ?2)",
                params![conversation, d.id],
                |r| r.get(0),
            )?,
            id: d.id,
            by: d.by,
            text: d.summary,
        }),
        _ => None,
    };
    Ok(Past { runs, summary })
}

/// How many turns a summary written now leaves word for word, or none when
/// none is due ([`summary::keep_after`]).
pub fn due(conn: &Connection, conversation: i64) -> Result<Option<usize>> {
    // An AI engine shortens its own record of a chat.
    if pins::of(conn, conversation)?.is_some() {
        return Ok(None);
    }
    let from = reads_from(newest_divider(conn, conversation)?.as_ref());
    let turns: i64 = conn.query_row(
        &format!("SELECT COUNT(*) FROM ({} GROUP BY 1)", RUNS_FROM),
        params![conversation, from],
        |r| r.get(0),
    )?;
    let used = |field: &str| -> Result<Option<i64>> {
        Ok(conn
            .query_row(
                "SELECT (SELECT json_extract(n.value, ?3) FROM json_each(m.notices) n
                         WHERE json_extract(n.value, '$.type') = 'usage')
                 FROM ag_message m
                 WHERE m.conversation_id = ?1 AND m.id >= ?2 AND m.role = 'assistant'
                 ORDER BY m.id DESC LIMIT 1",
                params![conversation, from, field],
                |r| r.get(0),
            )
            .optional()?
            .flatten())
    };
    let turns = usize::try_from(turns).unwrap_or_default();
    Ok(summary::keep_after(
        turns,
        used("$.context_tokens")?,
        used("$.context_window")?,
    ))
}

/// Why the trader's own request for a summary is refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NotNow {
    AwaitsApproval,
    TooShort,
}

/// Whether the trader may ask for a summary now.
pub fn refused_by_hand(
    conn: &Connection,
    conversation: i64,
    now: DateTime<Utc>,
) -> Result<Option<NotNow>> {
    if !open_approvals(conn, conversation, now)?.is_empty() {
        return Ok(Some(NotNow::AwaitsApproval));
    }
    let from = reads_from(newest_divider(conn, conversation)?.as_ref());
    let questions = newest_questions(conn, conversation, from, KEEP_BY_HAND + 1)?;
    Ok((questions.len() <= KEEP_BY_HAND).then_some(NotNow::TooShort))
}

/// The newest `most` questions from row `from` on, newest first. A message
/// sent into an answer is no question of its own: cutting there would leave
/// half a turn above the divider (the web counts it as one).
fn newest_questions(
    conn: &Connection,
    conversation: i64,
    from: i64,
    most: usize,
) -> Result<Vec<i64>> {
    let mut st = conn.prepare(
        "SELECT id FROM ag_message
         WHERE conversation_id = ?1 AND id >= ?2 AND role = 'user' AND sent_mid_turn = 0
         ORDER BY id DESC LIMIT ?3",
    )?;
    let ids = st
        .query_map(params![conversation, from, most as i64], |r| r.get(0))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(ids)
}

/// The turns a summary is written from.
#[derive(Debug, PartialEq)]
pub struct Work {
    /// The summary of what came before them; empty for none.
    pub previous: String,
    pub turns: String,
    first_kept: i64,
    folded: usize,
}

/// What a summary that leaves `keep` turns word for word is written from, or
/// none when the chat has no more than those.
pub fn work(conn: &Connection, conversation: i64, keep: usize) -> Result<Option<Work>> {
    let divider = newest_divider(conn, conversation)?;
    let from = reads_from(divider.as_ref());
    let questions = newest_questions(conn, conversation, from, keep + 1)?;
    let Some(&first_kept) = questions.get(keep - 1).filter(|_| questions.len() > keep) else {
        return Ok(None);
    };
    let mut st = conn.prepare(
        "SELECT CASE WHEN origin IS NULL THEN role ELSE 'origin' END, content, tools,
             (SELECT COALESCE(json_extract(n.value, '$.routine'), '')
              FROM json_each(COALESCE(notices, '[]')) n
              WHERE json_extract(n.value, '$.type') = 'report')
         FROM ag_message
         WHERE conversation_id = ?1 AND id >= ?2 AND id < ?3
           AND role IN ('user', 'assistant') ORDER BY id",
    )?;
    let mut rows = st.query(params![conversation, from, first_kept])?;
    let (mut turns, mut folded) = (Transcript::default(), 0);
    while let Some(row) = rows.next()? {
        let content: String = row.get(1)?;
        folded += 1;
        if let Some(routine) = row.get::<_, Option<String>>(3)? {
            turns.report(&routine, &content);
            continue;
        }
        match row.get::<_, String>(0)?.as_str() {
            "user" => turns.question(&content),
            "origin" => turns.started_itself(&content),
            _ => {
                let tools: Option<String> = row.get(2)?;
                turns.answer(
                    &content,
                    &serde_json::from_str(tools.as_deref().unwrap_or("[]"))?,
                );
            }
        }
    }
    Ok(Some(Work {
        previous: divider.map(|d| d.summary).unwrap_or_default(),
        turns: turns.into_text(),
        first_kept,
        folded,
    }))
}

fn insert_divider(
    tx: &Connection,
    conversation: i64,
    words: &str,
    meta: Value,
    now: DateTime<Utc>,
) -> Result<Option<Message>> {
    let notices = json!([meta]);
    let row = NewMessage {
        role: ROLE,
        content: words,
        tools: None,
        notices: Some(&notices),
        sent_mid_turn: false,
        origin: None,
    };
    insert_message(tx, conversation, &row, now)
}

/// Keep a summary as the chat's newest row; none when the chat is gone or
/// `stopped` says that it is no longer wanted. That is asked under the lock
/// an edit needs, so a question the trader edited away never comes back in a
/// summary that was being written meanwhile.
pub fn add_summary(
    conn: &Connection,
    conversation: i64,
    work: &Work,
    words: &str,
    by: CompactedBy,
    stopped: &CancellationToken,
    now: DateTime<Utc>,
) -> Result<Option<Message>> {
    let tx = crate::db::sqlite::write_transaction(conn)?;
    if stopped.is_cancelled() {
        return Ok(None);
    }
    let meta = json!({
        "type": ROLE,
        "by": by,
        "first_kept_message_id": work.first_kept,
        "folded_messages": work.folded,
    });
    let row = insert_divider(&tx, conversation, words, meta, now)?;
    tx.commit()?;
    Ok(row)
}

/// What became of a fresh start.
#[derive(Debug, PartialEq)]
pub enum Fresh {
    Started(Message),
    /// Nothing was asked in this chat yet.
    Empty,
    /// Nothing was asked since its last fresh start.
    Already,
    AwaitsApproval,
    /// The chat was deleted.
    NoChat,
}

/// The chat's newest fresh start; 0 for none.
pub fn fresh_start(conn: &Connection, conversation: i64) -> Result<i64> {
    Ok(conn.query_row(
        "SELECT COALESCE(MAX(m.id), 0) FROM ag_message m, json_each(m.notices) n
         WHERE m.conversation_id = ?1 AND m.role = ?2
           AND json_extract(n.value, '$.by') = 'fresh'",
        params![conversation, ROLE],
        |r| r.get(0),
    )?)
}

/// Draw the line under which the model reads the chat from now on.
pub fn start_fresh(conn: &Connection, conversation: i64, now: DateTime<Utc>) -> Result<Fresh> {
    let tx = crate::db::sqlite::write_transaction(conn)?;
    let last = fresh_start(&tx, conversation)?;
    let said: bool = tx.query_row(
        "SELECT EXISTS (SELECT 1 FROM ag_message WHERE conversation_id = ?1 AND id > ?2
                        AND role IN ('user', 'assistant'))",
        params![conversation, last],
        |r| r.get(0),
    )?;
    if !said {
        return Ok(if last > 0 {
            Fresh::Already
        } else {
            Fresh::Empty
        });
    }
    if !open_approvals(&tx, conversation, now)?.is_empty() {
        return Ok(Fresh::AwaitsApproval);
    }
    let meta = json!({"type": ROLE, "by": CompactedBy::Fresh});
    let row = insert_divider(&tx, conversation, "", meta, now)?;
    pins::messages_removed(&tx, conversation, now)?;
    tx.commit()?;
    Ok(row.map_or(Fresh::NoChat, Fresh::Started))
}

/// Take a fresh start back, while nothing follows it; false otherwise.
pub fn undo_fresh_start(
    conn: &Connection,
    conversation: i64,
    divider: i64,
    now: DateTime<Utc>,
) -> Result<bool> {
    let tx = crate::db::sqlite::write_transaction(conn)?;
    let undone = tx.execute(
        "DELETE FROM ag_message
         WHERE id = ?2 AND conversation_id = ?1 AND role = ?3 AND content = ''
           AND id = (SELECT MAX(id) FROM ag_message WHERE conversation_id = ?1)",
        params![conversation, divider, ROLE],
    )? == 1;
    if undone {
        pins::messages_removed(&tx, conversation, now)?;
    }
    tx.commit()?;
    Ok(undone)
}

#[cfg(test)]
mod tests;
