//! Chats begun in the Assistant panel beside the chart (migration
//! `179_agent_chat_opened_on`, web openalgo#2750).
//!
//! Such a chat is the built-in bot's like any other: it is stored on the
//! `chat` surface, so the Agent page lists it, finds it and goes on with it,
//! and keeps where it was begun in `opened_on`. What a turn in it may do hangs
//! on where that turn is asked, never on this mark
//! ([`crate::agent::chat::build`]); only the panel asks beside the chart, and
//! only in a chat begun there.

use super::Conversation;
use crate::agent::conversations::{NOT_A_PANEL_CHAT, TRADING_PANEL_BOT};
use crate::agent::reply::Refusal;
use crate::error::Result;
use rusqlite::Connection;

/// `ag_conversation.opened_on` of a chat begun beside the chart (the web's
/// `OPENED_ON_TRADING`).
pub const OPENED_BESIDE_CHART: &str = "trading";

/// What a new conversation is stored as: its surface, and where it was begun.
pub(super) fn stored_as(surface: &str) -> (&str, Option<&'static str>) {
    match surface {
        "chart" => ("chat", Some(OPENED_BESIDE_CHART)),
        other => (other, None),
    }
}

/// Migration `179_agent_chat_opened_on`. The chats begun beside the chart so
/// far were kept on a surface of their own, which the Agent page does not
/// list.
pub fn migrate(conn: &Connection) -> Result<()> {
    crate::db::sqlite::migrations::add_column(conn, "ag_conversation", "opened_on", "TEXT")?;
    conn.execute(
        "UPDATE ag_conversation SET surface = 'chat', opened_on = ?1 WHERE surface = 'chart'",
        [OPENED_BESIDE_CHART],
    )?;
    Ok(())
}

impl Conversation {
    pub fn begun_beside_chart(&self) -> bool {
        self.opened_on.as_deref() == Some(OPENED_BESIDE_CHART)
    }

    /// Refused to the panel beside the chart, unless the chat was begun
    /// there: it asks, approves and leaves messages in no other.
    pub fn refuse_beside_chart(&self) -> std::result::Result<(), Refusal> {
        if self.bot_id.is_some() {
            return Err(Refusal::bad_request(TRADING_PANEL_BOT));
        }
        if !self.begun_beside_chart() {
            return Err(Refusal::bad_request(NOT_A_PANEL_CHAT));
        }
        Ok(())
    }
}

/// Where a chat's page is: beside the chart when it was begun there.
pub(crate) fn answered_on<'a>(surface: &'a str, opened_on: Option<&str>) -> &'a str {
    match opened_on {
        Some(OPENED_BESIDE_CHART) => "chart",
        _ => surface,
    }
}
