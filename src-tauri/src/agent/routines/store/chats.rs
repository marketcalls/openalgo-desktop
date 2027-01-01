//! What a chat is to an automation (`ag_conversation.kind` and `routine_id`,
//! the web's columns): `run`, the chat of one run, which the sidebar leaves
//! out.

use super::Routine;
use crate::agent::conversations::store::{delete_in, insert_conversation, NewConversation};
use crate::agent::routines::schedule::ist;
use crate::error::Result;
use chrono::{DateTime, Utc};
use rusqlite::{params, Connection};

/// The longest title of a chat.
const TITLE_CHARS: usize = 80;

/// Open the chat of a run that was due at `at`.
pub fn open_for_run(
    tx: &Connection,
    routine: &Routine,
    at: DateTime<Utc>,
    now: DateTime<Utc>,
) -> Result<i64> {
    let day = ist(at).format("%a %-d %b %H:%M");
    let title = format!("{}, {}", routine.fields.name, day);
    let chat = insert_conversation(
        tx,
        &NewConversation {
            user: routine.owner.user.clone(),
            title: Some(title.chars().take(TITLE_CHARS).collect()),
            surface: "chat".into(),
            bot_id: routine.owner.bot,
        },
        now,
    )?;
    tx.execute(
        "UPDATE ag_conversation SET kind = 'run', routine_id = ?2 WHERE id = ?1",
        params![chat.id, routine.id],
    )?;
    Ok(chat.id)
}

/// Delete the chat of a run that is kept no longer, unless the trader wrote
/// in it: then it is theirs.
pub fn drop_of_run(tx: &Connection, chat: i64) -> Result<()> {
    let unused: bool = tx.query_row(
        "SELECT EXISTS (SELECT 1 FROM ag_conversation WHERE id = ?1 AND kind = 'run')
             AND NOT EXISTS (SELECT 1 FROM ag_message
                             WHERE conversation_id = ?1 AND role = 'user' AND origin IS NULL)",
        [chat],
        |r| r.get(0),
    )?;
    if unused {
        delete_in(tx, chat)?;
    }
    Ok(())
}

/// Delete the chat of a run that never began.
pub fn drop_empty(tx: &Connection, chat: i64) -> Result<()> {
    let sql = "SELECT EXISTS (SELECT 1 FROM ag_message WHERE conversation_id = ?1)";
    let written: bool = tx.query_row(sql, [chat], |r| r.get(0))?;
    if !written {
        delete_in(tx, chat)?;
    }
    Ok(())
}

/// A chat is being deleted: no run and no report finds its way to a later
/// one that is given its id.
pub fn forget(tx: &Connection, chat: i64) -> Result<()> {
    tx.execute(
        "UPDATE ag_routine_run SET conversation_id = NULL WHERE conversation_id = ?1",
        [chat],
    )?;
    tx.execute(
        "UPDATE ag_routine SET options = json_set(options, '$.report_to', 'main')
         WHERE json_extract(options, '$.report_to') = ?1",
        [chat],
    )?;
    Ok(())
}

/// Whether a chat is the one a run answers in.
pub fn is_of_a_run(conn: &Connection, chat: i64) -> Result<bool> {
    let sql = "SELECT EXISTS (SELECT 1 FROM ag_conversation WHERE id = ?1 AND kind = 'run')";
    Ok(conn.query_row(sql, [chat], |r| r.get(0))?)
}
