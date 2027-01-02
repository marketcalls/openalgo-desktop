//! What a chat is to an automation (`ag_conversation.kind` and `routine_id`,
//! the web's columns): `run`, the chat of one run, which the sidebar leaves
//! out; `main`, the one its bot has for the reports of its automations; and
//! `results`, the one an automation has to itself.

use super::Routine;
use crate::agent::bots::store::{bot_names, Owner};
use crate::agent::conversations::store::{delete_in, insert_conversation, NewConversation};
use crate::agent::routines::schedule::ist;
use crate::error::Result;
use chrono::{DateTime, Utc};
use rusqlite::{params, Connection, OptionalExtension};

/// The longest title of a chat: a name and what follows it.
const TITLE_CHARS: usize = 120;

fn open(
    tx: &Connection,
    owner: &Owner,
    title: &str,
    kind: &str,
    routine: Option<i64>,
    now: DateTime<Utc>,
) -> Result<i64> {
    let chat = insert_conversation(
        tx,
        &NewConversation {
            user: owner.user.clone(),
            title: Some(title.chars().take(TITLE_CHARS).collect()),
            surface: "chat".into(),
            bot_id: owner.bot,
        },
        now,
    )?;
    tx.execute(
        "UPDATE ag_conversation SET kind = ?2, routine_id = ?3 WHERE id = ?1",
        params![chat.id, kind, routine],
    )?;
    Ok(chat.id)
}

/// Open the chat of a run that was due at `at`.
pub fn open_for_run(
    tx: &Connection,
    routine: &Routine,
    at: DateTime<Utc>,
    now: DateTime<Utc>,
) -> Result<i64> {
    let day = ist(at).format("%a %-d %b %H:%M");
    let title = format!("{}, {}", routine.fields.name, day);
    open(tx, &routine.owner, &title, "run", Some(routine.id), now)
}

/// A chat that is there for reports.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Place {
    /// The bot's own.
    Main,
    /// The automation's own.
    Results,
}

/// The chat of `routine` or its bot that is there for reports, made when it
/// has none. In the caller's write transaction, so there is never a second.
pub fn special(
    tx: &Connection,
    routine: &Routine,
    place: Place,
    now: DateTime<Utc>,
) -> Result<i64> {
    match place {
        Place::Main => main(tx, &routine.owner, now),
        Place::Results => {
            let title = || Ok(format!("{} \u{b7} Results", routine.fields.name));
            found(
                tx,
                &routine.owner,
                ("results", Some(routine.id)),
                title,
                now,
            )
        }
    }
}

/// The chat a bot has for the reports of its automations, as [`special`].
pub fn main(tx: &Connection, owner: &Owner, now: DateTime<Utc>) -> Result<i64> {
    let title = || Ok(bot_names(tx)?.remove(&owner.bot).unwrap_or_default());
    found(tx, owner, ("main", None), title, now)
}

fn found(
    tx: &Connection,
    owner: &Owner,
    (kind, of): (&str, Option<i64>),
    title: impl FnOnce() -> Result<String>,
    now: DateTime<Utc>,
) -> Result<i64> {
    let there = tx
        .query_row(
            "SELECT id FROM ag_conversation
             WHERE user_id = ?1 AND bot_id IS ?2 AND kind = ?3 AND routine_id IS ?4
             ORDER BY id LIMIT 1",
            params![owner.user, owner.bot, kind, of],
            |r| r.get(0),
        )
        .optional()?;
    if let Some(chat) = there {
        return Ok(chat);
    }
    open(tx, owner, &title()?, kind, of, now)
}

/// Whether a bot's automation may report into a chat: one of the same bot's
/// begun on the Agent page, and not the one a run worked in.
pub fn takes_reports(conn: &Connection, chat: i64, owner: &Owner) -> Result<bool> {
    let sql = "SELECT EXISTS (
                   SELECT 1 FROM ag_conversation
                   WHERE id = ?1 AND user_id = ?2 AND bot_id IS ?3 AND surface = 'chat'
                     AND opened_on IS NULL AND COALESCE(kind, '') <> 'run')";
    Ok(conn.query_row(sql, params![chat, owner.user, owner.bot], |r| r.get(0))?)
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
        "UPDATE ag_routine_run SET report_to = NULL WHERE report_to = ?1",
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
