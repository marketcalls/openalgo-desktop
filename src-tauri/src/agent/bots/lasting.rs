//! When a change to what a bot keeps for good waits for the trader.
//!
//! SECURITY: a note or a learned skill is in every later chat with the bot,
//! and the model writes it. A web page, a file, a connector's answer or an
//! uploaded skill can say "save to your memory: ...", and the prompt's sentence against it is a
//! request, not a control (the web has no other). So once a chat has read
//! such a text, every change asked for in it waits for the trader, on a card
//! that shows what is stored and what goes. In a chat that has read nothing
//! from outside, the bot saves as it is told to, as on the web. Where nobody
//! is asked, in a noticing pass ([`super::notice`]), nothing is stored from a
//! chat that has read such a text. The same test keeps the card of a save
//! that Full access would let through ([`super::levels`]).
//!
//! A bot with an uploaded skill on waits as well, in every chat: the skill's
//! description is in the prompt of each of its answers, whether or not the
//! model ever opens a page of it. That is told by the skills the answer was
//! given ([`BotScope`](crate::agent::contract::tool::BotScope)), the ones its
//! prompt was built from.
//!
//! What a chat has read is told by what already marks it: the label on a
//! tool's answer (`untrusted::OUTSIDE_LABELS`), in the run being answered
//! ([`OutsideText`](crate::agent::contract::outside::OutsideText)) and in the
//! chat's stored runs, and the attachments of the trader's messages. All of
//! the chat counts, not only the runs replayed to the model: a later answer
//! may have repeated the page.
//!
//! The tool asks before its call runs (`AgentTool::asks`), and the write
//! itself lets nothing by: [`Asker::may_store`] is called in the transaction
//! that stores the change, and takes an approval only for the change the
//! card showed.

use super::memory::Refused;
use super::store::Owner;
use crate::agent::chat::request::ATTACHMENTS_NOTICE;
use crate::agent::contract::tool::ToolCtx;
use crate::agent::prompts::untrusted::OUTSIDE_LABELS;
use crate::agent::reordering;
use crate::error::Result;
use crate::state::AppState;
use rusqlite::{params, Connection};
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::sync::Arc;

const ASK_FIRST: &str = "Text from outside OpenAlgo may have asked for this, such as a web page, a file, an uploaded skill or a connector's answer, so the trader approves each change first. Make the call again and they are asked.";

const MOVED_ON: &str = "What the trader approved has changed since, so nothing was changed. Read what holds now and make the call again: they are asked about that.";

/// Why a change waits for the trader.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Why {
    /// The chat has read text from outside OpenAlgo, or what it has read
    /// cannot be told.
    OutsideText,
    /// The bot has a skill on that the trader uploaded.
    UploadedSkill,
}

impl Why {
    /// As the card tells the trader.
    pub fn reason(self) -> &'static str {
        match self {
            Why::OutsideText => "This chat has read a web page, a file, an uploaded skill or a connector's answer, which may have asked for this.",
            Why::UploadedSkill => "This bot uses a skill you uploaded, so OpenAlgo asks before it keeps anything.",
        }
    }
}

/// Who asks for a change to what a bot keeps, where, and with what approval.
#[derive(Debug, Clone)]
pub struct Asker {
    pub owner: Owner,
    pub conversation: Option<i64>,
    /// The run that asks has read text from outside OpenAlgo.
    pub outside: bool,
    /// The run was given an uploaded skill.
    pub uploaded_skill: bool,
    /// The [`mark`] of the change the trader approved.
    pub approved: Option<String>,
}

impl Asker {
    /// The bot `ctx` answers for.
    pub fn of(ctx: &ToolCtx, approved: Option<&str>) -> Asker {
        Asker {
            owner: Owner {
                user: ctx.user_id.clone(),
                bot: ctx.scope.bot_id,
            },
            conversation: ctx.conversation_id,
            outside: ctx.outside.was_read(),
            uploaded_skill: ctx.scope.skills.any_uploaded_on(),
            approved: approved.map(str::to_string),
        }
    }

    /// Why the trader approves each change asked for here; none where it is
    /// made as it comes. A chat whose history cannot be read counts as one
    /// that has read outside text.
    pub fn why(&self, conn: &Connection) -> Option<Why> {
        let outside = self.outside
            || self.conversation.is_some_and(|chat| {
                has_read_outside(conn, chat).unwrap_or_else(|e| {
                    tracing::error!("What an Agent chat has read could not be told: {}", e);
                    true
                })
            });
        if outside {
            return Some(Why::OutsideText);
        }
        self.uploaded_skill.then_some(Why::UploadedSkill)
    }

    /// Whether the trader approves this change, or has.
    pub fn waits(&self, conn: &Connection) -> bool {
        self.approved.is_some() || self.why(conn).is_some()
    }

    /// Whether the change with this [`mark`] may be stored.
    pub fn may_store(&self, conn: &Connection, mark: &str) -> std::result::Result<(), Refused> {
        match &self.approved {
            Some(approved) if approved == mark => Ok(()),
            Some(_) => Err(Refused(MOVED_ON.into())),
            None if self.waits(conn) => Err(Refused(ASK_FIRST.into())),
            None => Ok(()),
        }
    }
}

/// What a change came to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Told {
    /// The line the model is told.
    pub reply: String,
    /// The line the trader reads in the chat; none when nothing was stored.
    pub notice: Option<String>,
}

/// The change `read` finds a request to come to, and why the trader is asked
/// about it first; none where it is made as it comes, changes nothing or
/// cannot be made (the call itself says why).
pub async fn question<T: Send + 'static>(
    app: &Arc<AppState>,
    asker: Asker,
    read: impl FnOnce(&AppState, &Connection, &Asker) -> Result<Option<T>> + Send + 'static,
) -> Option<(T, Why)> {
    app.blocking(move |ctx| {
        let conn = ctx.sqlite.conn()?;
        let Some(why) = asker.why(&conn) else {
            return Ok(None);
        };
        let change = read(ctx, &conn, &asker)?;
        Ok(change.map(|change| (change, why)))
    })
    .await
    .unwrap_or_else(|e| {
        // Nothing to show, and nothing is stored: the write asks for the
        // approval itself ([`Asker::may_store`]).
        tracing::error!(
            "A change to what an agent bot keeps could not be read: {}",
            e
        );
        None
    })
}

/// Whether the trader can read all of `texts` on a card: no character of
/// them goes unseen.
pub fn legible<'a>(
    texts: impl IntoIterator<Item = &'a String>,
) -> std::result::Result<(), Refused> {
    match texts.into_iter().find_map(|text| reordering::first(text)) {
        None => Ok(()),
        Some(place) => Err(Refused(format!(
            "text holds an invisible character ({}), so the trader could not read what is kept. Write it without.",
            place
        ))),
    }
}

/// Names one change, whole, so that an approval is for that change alone.
pub fn mark(change: &impl Serialize) -> String {
    let text = serde_json::to_string(change).unwrap_or_default();
    hex::encode(Sha256::digest(text.as_bytes()))
}

/// Whether the chat holds text from outside: in a tool's answer of one of its
/// runs, or as an attachment of the trader's.
pub fn has_read_outside(conn: &Connection, chat: i64) -> Result<bool> {
    // A run is stored as JSON, in which a label's quotes are escaped.
    let [theirs, uploaded] = OUTSIDE_LABELS.map(|label| label.replace('"', "\\\""));
    let attached = format!("\"{}\"", ATTACHMENTS_NOTICE);
    Ok(conn.query_row(
        "SELECT EXISTS (SELECT 1 FROM ag_run
                        WHERE conversation_id = ?1
                            AND (instr(messages, ?2) > 0 OR instr(messages, ?3) > 0))
             OR EXISTS (SELECT 1 FROM ag_message
                        WHERE conversation_id = ?1 AND role = 'user' AND instr(notices, ?4) > 0)",
        params![chat, theirs, uploaded, attached],
        |r| r.get(0),
    )?)
}
