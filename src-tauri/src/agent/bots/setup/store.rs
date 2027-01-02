//! What a chat keeps of a bot setting itself up in it: that it was opened for
//! that, and the newest proposal made there. Both go with the chat.

use super::proposal::Proposal;
use crate::db::sqlite::migrations::add_column;
use crate::error::Result;
use rusqlite::{params, Connection, OptionalExtension};

/// Migration `180_agent_bot_setup`.
pub fn migrate(conn: &Connection) -> Result<()> {
    add_column(
        conn,
        "ag_conversation",
        "setting_up",
        "INTEGER NOT NULL DEFAULT 0",
    )?;
    add_column(conn, "ag_conversation", "setup_proposal", "TEXT")
}

/// Mark a chat that was just opened as the one its bot sets itself up in.
pub fn open_for(tx: &Connection, conversation: i64) -> Result<()> {
    tx.execute(
        "UPDATE ag_conversation SET setting_up = 1 WHERE id = ?1",
        [conversation],
    )?;
    Ok(())
}

/// The bot has instructions: its chats are ordinary ones from here on, also
/// when the trader takes the instructions away again.
pub fn is_over(tx: &Connection, bot: i64) -> Result<()> {
    tx.execute(
        "UPDATE ag_conversation SET setting_up = 0 WHERE bot_id = ?1 AND setting_up = 1",
        [bot],
    )?;
    Ok(())
}

/// Keep a proposal, in the place of an earlier one of the chat.
pub fn keep(tx: &Connection, conversation: i64, proposal: &Proposal) -> Result<()> {
    let text = serde_json::to_string(proposal)?;
    tx.execute(
        "UPDATE ag_conversation SET setup_proposal = ?2 WHERE id = ?1",
        params![conversation, text],
    )?;
    Ok(())
}

/// The newest proposal of one of the trader's chats, with the bot it is for.
/// None where there is none, or its bot is gone.
pub fn newest(conn: &Connection, conversation: i64, user: &str) -> Result<Option<(i64, Proposal)>> {
    let found: Option<(Option<i64>, Option<String>)> = conn
        .query_row(
            "SELECT bot_id, setup_proposal FROM ag_conversation WHERE id = ?1 AND user_id = ?2",
            params![conversation, user],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?;
    let Some((Some(bot), Some(text))) = found else {
        return Ok(None);
    };
    Ok(Some((bot, serde_json::from_str(&text)?)))
}
