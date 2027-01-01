//! The approval level of a bot and of a chat (the web's
//! `services/agent/approval_levels.py`): whether a save asks the trader
//! first.
//!
//! | What a call does | Ask for approval | Full access |
//! | --- | --- | --- |
//! | reads, or keeps the bot's own notes | runs | runs |
//! | saves an OpenScript or a flow | a card | runs, approved by the level |
//! | keeps something after the chat read text from outside | a card | a card |
//! | places, changes, cancels or closes an order | the order rules | the order rules |
//!
//! SECURITY: no level loosens an order. The level is asked about a tool that
//! says it only saves (`AgentTool::only_saves`), and no order tool does; an
//! order keeps the bot's switch, the kill switch, the limits and the
//! trader's approval of each one. Nor does it answer for a card a call asks
//! for itself ([`super::lasting`]).
//!
//! SECURITY: only the trader sets a level, through [`service`]. It is in no
//! tool's arguments and not among a bot's fields ([`super::Bot`]), so nothing
//! the model read, and no request that changes a bot, can carry one.
//!
//! What runs at Full access is a save and nothing else. `save_flow` adds a new
//! workflow, inactive and with its webhook off, and never writes to one there
//! is. `save_openscript` writes a source with no compiled program, which
//! nothing can run, and refuses to replace one that has a program, which is
//! what a deployed strategy starts from.
//!
//! A chat's own level wins over its bot's; with none it follows the bot. The
//! level is read when a save gets its turn ([`of_run`]), so one lowered while
//! the bot works holds from its next save on. What cannot be read, or names
//! no level, asks.
//!
//! The web has a third level between the two, "Approve for me", which leaves
//! an engine's commands to that engine's own reviewer and asks about
//! everything else. The desktop has neither, so it does not offer it.

pub mod service;
pub mod store;
#[cfg(test)]
mod tests;

use super::store::Owner;
use crate::agent::contract::tool::ToolCtx;
use crate::error::Result;
use rusqlite::Connection;

/// Whether a save asks the trader first.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Level {
    Ask,
    Full,
}

impl Level {
    pub const ALL: [Level; 2] = [Level::Ask, Level::Full];

    /// The level named `name`; none for anything else.
    pub fn parse(name: &str) -> Option<Level> {
        Level::ALL.into_iter().find(|level| level.as_str() == name)
    }

    /// As it is stored and sent.
    pub fn as_str(self) -> &'static str {
        match self {
            Level::Ask => "ask",
            Level::Full => "full",
        }
    }

    /// In words, as a card and the composer show it.
    pub fn label(self) -> &'static str {
        match self {
            Level::Ask => "Ask for approval",
            Level::Full => "Full access",
        }
    }

    fn hint(self) -> &'static str {
        match self {
            Level::Ask => "Asks you before it saves an OpenScript or a flow. Reading runs without asking.",
            Level::Full => "Saves an OpenScript or a flow without asking you. A saved script does not run until you compile and deploy it, and a saved flow is inactive until you activate it. Orders still ask, and so does what it wants to remember after it has read text from outside OpenAlgo.",
        }
    }
}

/// What the page says beside the levels.
const ORDERS_KEPT: &str = "Orders keep their own approval at every level: May place orders, the order limits and your approval of each one.";

/// The level a chat with a bot is at now; none of a bot or a chat that is
/// gone, or of a chat that is another bot's by now.
pub fn current(conn: &Connection, owner: &Owner, chat: Option<i64>) -> Result<Option<Level>> {
    let Some(bot) = store::of_bot(conn, owner)? else {
        return Ok(None);
    };
    let Some(chat) = chat else {
        return Ok(Some(bot));
    };
    let chat = store::of_chat(conn, &owner.user, chat)?.filter(|chat| chat.bot == owner.bot);
    Ok(chat.map(|chat| chat.own.unwrap_or(bot)))
}

/// The level the run of `ctx` is at now. Where it cannot be told, it asks.
pub async fn of_run(ctx: &ToolCtx) -> Level {
    let owner = Owner {
        user: ctx.user_id.clone(),
        bot: ctx.scope.bot_id,
    };
    let chat = ctx.conversation_id;
    ctx.app
        .blocking(move |app| current(&*app.sqlite.conn()?, &owner, chat))
        .await
        .unwrap_or_else(|e| {
            tracing::error!(
                "The approval level of an agent chat could not be read: {}",
                e
            );
            None
        })
        .unwrap_or(Level::Ask)
}

/// What the model is told of a save Full access did not run, because a card
/// could not have shown the trader all of it.
pub fn unshown(tool: &str, fields: &[String]) -> String {
    format!(
        "{} was not run: its {} cannot be shown whole (missing, too long, of the wrong type, holding a character that reorders how it reads, or writing out a credential), and Full access runs only what a card could show. Call it again with that fixed.",
        tool,
        fields.join(", ")
    )
}
