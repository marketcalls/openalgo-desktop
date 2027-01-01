//! Where the approval levels are kept (migration `132_agent_approval_level`):
//! a column on the bot's row and one on the chat's. Null on a bot asks, which
//! is what every bot did before there were levels; null on a chat follows its
//! bot.

use super::Level;
use crate::agent::bots::store::Owner;
use crate::db::sqlite::migrations::add_column;
use crate::error::Result;
use rusqlite::{params, Connection, OptionalExtension};

/// Migration `132_agent_approval_level`.
pub fn migrate(conn: &Connection) -> Result<()> {
    for table in ["ag_bot", "ag_builtin_bot", "ag_conversation"] {
        add_column(conn, table, "approval_level", "TEXT")?;
    }
    Ok(())
}

/// A level as stored. One that names none asks.
fn read(stored: Option<String>) -> Option<Level> {
    stored.map(|name| Level::parse(&name).unwrap_or(Level::Ask))
}

/// The bot's level; none when the trader has no such bot.
pub fn of_bot(conn: &Connection, owner: &Owner) -> Result<Option<Level>> {
    let stored: Option<Option<String>> = match owner.bot {
        None => conn.query_row(
            "SELECT approval_level FROM ag_builtin_bot WHERE id = 1",
            [],
            |r| r.get(0),
        ),
        Some(id) => conn.query_row(
            "SELECT approval_level FROM ag_bot WHERE id = ?1 AND user_id = ?2",
            params![id, owner.user],
            |r| r.get(0),
        ),
    }
    .optional()?;
    Ok(stored.map(|level| read(level).unwrap_or(Level::Ask)))
}

pub fn set_bot(conn: &Connection, owner: &Owner, level: Level) -> Result<()> {
    match owner.bot {
        None => conn.execute(
            "UPDATE ag_builtin_bot SET approval_level = ?1 WHERE id = 1",
            [level.as_str()],
        )?,
        Some(id) => conn.execute(
            "UPDATE ag_bot SET approval_level = ?1 WHERE id = ?2 AND user_id = ?3",
            params![level.as_str(), id, owner.user],
        )?,
    };
    Ok(())
}

/// One chat's own level.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OfChat {
    /// The bot it belongs to; none is the built-in one.
    pub bot: Option<i64>,
    /// None follows the bot.
    pub own: Option<Level>,
}

/// None when the trader has no such chat.
pub fn of_chat(conn: &Connection, user: &str, chat: i64) -> Result<Option<OfChat>> {
    Ok(conn
        .query_row(
            "SELECT bot_id, approval_level FROM ag_conversation WHERE id = ?1 AND user_id = ?2",
            params![chat, user],
            |r| {
                Ok(OfChat {
                    bot: r.get(0)?,
                    own: read(r.get(1)?),
                })
            },
        )
        .optional()?)
}

/// False when the trader has no such chat.
pub fn set_chat(conn: &Connection, user: &str, chat: i64, level: Option<Level>) -> Result<bool> {
    let set = conn.execute(
        "UPDATE ag_conversation SET approval_level = ?1 WHERE id = ?2 AND user_id = ?3",
        params![level.map(Level::as_str), chat, user],
    )?;
    Ok(set > 0)
}
