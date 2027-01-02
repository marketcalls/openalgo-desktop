//! What a noticing pass reads of a chat, and the one write it ends with
//! (migration `131_agent_noticed_through`).

use super::read::Item;
use super::{words, Chat};
use crate::agent::bots::lasting::{Asker, Why};
use crate::agent::bots::memory::notes::{Action, Request};
use crate::agent::bots::memory::text::mask;
use crate::agent::bots::memory::{self, service};
use crate::agent::conversations::store::get_conversation;
use crate::agent::safety::audit::{self, Entry, Phase};
use crate::agent::settings::{schema::MEMORY_NOTICE, Snapshot};
use crate::agent::words::answers_a_card;
use crate::db::sqlite::migrations::add_column;
use crate::db::sqlite::write_transaction;
use crate::error::Result;
use crate::state::AppState;
use rusqlite::{params, Connection};
use serde_json::json;
use tokio_util::sync::CancellationToken;

/// The trader's messages a pass waits for.
pub const NOTICE_EVERY: usize = 6;
/// The messages one pass looks at, the newest.
const NOTICE_ROWS: i64 = 200;

/// What a bot's journal calls a pass.
pub const NOTICING: &str = "noticing";
/// How the journal's row of a pass ended that kept nothing for
/// [`Why::OutsideText`], for [`Why::UploadedSkill`] and for
/// [`Why::FromFile`] and [`Why::Unattended`].
pub const OUTSIDE_TEXT: &str = "outside_text";
pub const UPLOADED_SKILL: &str = "uploaded_skill";
pub const FROM_FILE: &str = "from_file";
const UNATTENDED: &str = "unattended";

/// Migration `131_agent_noticed_through`: the last message of a chat a pass
/// has read; none when it has read none.
pub fn migrate(conn: &Connection) -> Result<()> {
    add_column(conn, "ag_conversation", "noticed_through", "INTEGER")
}

/// What one pass reads.
#[derive(Debug)]
pub struct Unread {
    /// What the trader wrote since the last pass, oldest first, keys masked,
    /// without what they pasted ([`words::looks_pasted`]) and what they
    /// answered on a question card ([`answers_a_card`]).
    pub messages: Vec<String>,
    /// The last message looked at.
    through: i64,
}

/// What there is for a pass.
#[derive(Debug)]
pub enum Found {
    Nothing,
    Unread(Unread),
}

/// The messages a pass is due on. A chat in which the trader would be asked
/// about each note is passed over, and its bot's journal says why.
pub fn unread(app: &AppState, chat: &Chat, stop: &CancellationToken) -> Result<Found> {
    if stop.is_cancelled() || !switched_on(app) {
        return Ok(Found::Nothing);
    }
    let conn = app.sqlite.conn()?;
    if !is_there(&conn, chat)? {
        return Ok(Found::Nothing);
    }
    let Some(unread) = since_last(&conn, chat.id)?.filter(|u| u.messages.len() >= NOTICE_EVERY)
    else {
        return Ok(Found::Nothing);
    };
    let Some(why) = asker(chat).why(&conn) else {
        return Ok(Found::Unread(unread));
    };
    set_noticed_through(&conn, chat.id, unread.through)?;
    drop(conn);
    passed_over(app, chat, &unread, why);
    Ok(Found::Nothing)
}

/// Keep the sentences `items` point at and mark the chat read, both or
/// neither. The number of sentences kept: none once the pass was stopped,
/// noticing switched off or the chat deleted, or when the chat has read
/// outside text meanwhile.
pub fn keep(
    app: &AppState,
    chat: &Chat,
    unread: &Unread,
    items: &[Item],
    stop: &CancellationToken,
) -> Result<usize> {
    if !switched_on(app) {
        return Ok(0);
    }
    let conn = app.sqlite.conn()?;
    let tx = write_transaction(&conn)?;
    if !is_there(&tx, chat)? {
        return Ok(0);
    }
    let asker = asker(chat);
    let why = asker.why(&tx);
    let mut kept = 0;
    for item in items {
        let Some(sentence) = words::sentence_of(&item.quote, &unread.messages) else {
            continue;
        };
        let memory = memory::store::read(&tx, &chat.owner)?;
        if !words::is_new(&sentence, &memory, service::today(app)) {
            continue;
        }
        let request = Request {
            action: Action::Append,
            text: words::note(&sentence),
            old_text: String::new(),
            until: item.until.clone(),
            noticed: true,
        };
        // One the memory refuses is left out.
        let told = service::update_in(app, &tx, &asker, &request)?;
        kept += usize::from(told.is_ok_and(|told| told.notice.is_some()));
    }
    set_noticed_through(&tx, chat.id, unread.through)?;
    if stop.is_cancelled() {
        return Ok(0);
    }
    tx.commit()?;
    drop(conn);
    if let Some(why) = why {
        passed_over(app, chat, unread, why);
    } else if kept > 0 {
        let kept = json!({ "kept": kept });
        in_journal(app, chat, kept, true, "success");
    }
    Ok(kept)
}

/// A pass asks as a model's call does: what it may not store without the
/// trader's approval it does not store, since nobody is asked.
fn asker(chat: &Chat) -> Asker {
    Asker {
        owner: chat.owner.clone(),
        conversation: Some(chat.id),
        outside: chat.outside.was_read(),
        uploaded_skill: chat.uploaded_skill,
        unattended: false,
        approved: None,
    }
}

fn switched_on(app: &AppState) -> bool {
    Snapshot::read(app).flag(MEMORY_NOTICE)
}

/// Whether the chat is a page's, still there and still its bot's.
fn is_there(conn: &Connection, chat: &Chat) -> Result<bool> {
    let found = get_conversation(conn, chat.id, &chat.owner.user)?;
    Ok(found.is_some_and(|c| c.surface == "chat" && c.bot_id == chat.owner.bot))
}

fn passed_over(app: &AppState, chat: &Chat, unread: &Unread, why: Why) {
    let messages = json!({"messages": unread.messages.len()});
    let status = match why {
        Why::OutsideText => OUTSIDE_TEXT,
        Why::UploadedSkill => UPLOADED_SKILL,
        Why::FromFile => FROM_FILE,
        Why::Unattended => UNATTENDED,
    };
    in_journal(app, chat, messages, false, status);
}

fn in_journal(app: &AppState, chat: &Chat, args: serde_json::Value, ok: bool, status: &str) {
    let row = Entry {
        conversation_id: Some(chat.id),
        args: Some(args),
        ok: Some(ok),
        response: Some(json!({ "status": status })),
        ..Entry::new(Phase::Result, NOTICING)
    };
    audit::write(app, row);
}

/// What the trader wrote in a chat after the last pass.
fn since_last(conn: &Connection, chat: i64) -> Result<Option<Unread>> {
    let mut rows = conn.prepare(
        "SELECT m.id, m.content
         FROM ag_message m JOIN ag_conversation c ON c.id = m.conversation_id
         WHERE c.id = ?1 AND m.role = 'user' AND m.origin IS NULL
           AND m.id > COALESCE(c.noticed_through, 0)
         ORDER BY m.id DESC LIMIT ?2",
    )?;
    let mut newest_first = rows
        .query_map(params![chat, NOTICE_ROWS], |r| {
            Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let Some((through, _)) = newest_first.first() else {
        return Ok(None);
    };
    let through = *through;
    newest_first.reverse();
    let typed = newest_first
        .iter()
        .filter(|(_, message)| !words::looks_pasted(message) && !answers_a_card(message));
    Ok(Some(Unread {
        messages: typed.map(|(_, message)| mask(message)).collect(),
        through,
    }))
}

/// The chat keeps its place in the list: nothing was said in it.
fn set_noticed_through(conn: &Connection, chat: i64, message: i64) -> Result<()> {
    conn.execute(
        "UPDATE ag_conversation SET noticed_through = ?2 WHERE id = ?1",
        params![chat, message],
    )?;
    Ok(())
}

/// The messages of a chat from `message` on are about to be removed. The
/// next one may be given the id of one of them, and would read as noticed.
pub fn unread_from(conn: &Connection, chat: i64, message: i64) -> Result<()> {
    conn.execute(
        "UPDATE ag_conversation SET noticed_through =
             (SELECT MAX(id) FROM ag_message WHERE conversation_id = ?1 AND id < ?2)
         WHERE id = ?1 AND noticed_through >= ?2",
        params![chat, message],
    )?;
    Ok(())
}
