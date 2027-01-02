//! A bot coming back to a chat at a time it set, to look at something again
//! (the web's `services/agent/check_backs.py`).
//!
//! - The bot sets one with `check_back` ([`set`]) while the trader is in the
//!   chat; the trader sees it above the message box, and cancels it there
//!   ([`page`]). [`store`] keeps them, [`times`] reads and says when.
//! - When one comes due, [`source`] starts an answer in that chat through the
//!   waiting line ([`crate::agent::unattended`]), once, and says so in the
//!   Inbox when it could not.
//! - A watch that fires becomes one that is due at once, so a price or an
//!   order brings its bot back the same way.
//!
//! **A reminder is no permission.** The answer it starts is offered the order
//! tools only where the chat it was set in had them on, and every order in it
//! waits for the trader. What it was set with is stored with it; nothing the
//! bot says later adds to that. A note made after text from outside keeps its
//! chat marked as one that has read it
//! ([`note_outside`](crate::agent::bots::lasting::note_outside)).

pub mod page;
pub mod source;
pub mod store;
pub mod times;

#[cfg(test)]
mod tests;

use crate::agent::also_send::{Chooser, SendTo, SetWith};
use crate::agent::contract::tool::ToolCtx;
use crate::agent::events;
use crate::agent::prompts::PromptSection;
use crate::error::{AppError, Result};
use crate::state::AppState;
use rusqlite::Connection;
use serde_json::Value;
use std::sync::Arc;
use store::{NewCheckBack, TO_COME};

/// The toolkit, and its one tool.
pub const TOOLKIT: &str = "check_back";

pub const NOT_FOUND: &str = "Check-back not found";
pub const ENDED: &str = "This check-back has already started, failed or been cancelled.";

const PAUSED_MARK: &str = " (paused by the trader: it does not start until they resume it)";
const NOTHING_TO_CHECK: &str = "Say what to check then, in a few words.";
const NO_SEND_TO: &str = "Give send_to: the channels to also send its answer to, or [] for none.";

/// What a call came to: the line the bot reads, for what was done or for why
/// it was not.
pub type Told = std::result::Result<String, String>;

/// Whose chat a call is made in, and with what.
#[derive(Debug, Clone)]
pub struct Setter {
    pub user: String,
    pub bot: Option<i64>,
    pub chat: i64,
    pub trading: bool,
    pub web_search: bool,
    pub chooser: Chooser,
}

impl Setter {
    /// None where the answer has no chat to come back to.
    pub fn of(ctx: &ToolCtx) -> Option<Setter> {
        Some(Setter {
            user: ctx.user_id.clone(),
            bot: ctx.scope.bot_id,
            chat: ctx.conversation_id?,
            trading: ctx.caps.trading_enabled,
            web_search: ctx.caps.web_search_enabled,
            chooser: Chooser::of(ctx),
        })
    }

    /// What is set now starts its answer with: this answer's own switches.
    pub fn set_with(&self, to: SendTo) -> SetWith {
        SetWith {
            trading_enabled: self.trading,
            web_search: self.web_search,
            to,
        }
    }
}

/// When to come back and what for, as a call says it.
#[derive(Debug, Clone, Default)]
pub struct Wanted {
    pub note: String,
    pub at: String,
    pub in_minutes: i64,
    /// None where the call names no channels.
    pub send_to: Option<Value>,
}

/// Do one piece of work of a call on the database; a failure is `failed`, and
/// why goes to the log.
pub(super) async fn stored(
    app: &Arc<AppState>,
    failed: &str,
    work: impl FnOnce(&AppState, &Connection) -> Result<Told> + Send + 'static,
) -> Told {
    let done = app.blocking(move |ctx| work(ctx, &*ctx.sqlite.conn()?));
    done.await.unwrap_or_else(|e: AppError| {
        tracing::error!("{}: {}", failed, e);
        Err(format!("{}. Try again.", failed))
    })
}

/// [`stored`] work on a chat's check-backs, which its page is told of.
async fn change(
    app: &Arc<AppState>,
    chat: i64,
    failed: &str,
    work: impl FnOnce(&AppState, &Connection) -> Result<Told> + Send + 'static,
) -> Told {
    let told = stored(app, failed, work).await;
    if told.is_ok() {
        events::check_backs_changed(app, chat);
    }
    told
}

/// Set a check-back in the chat of `by`.
pub async fn set(app: &Arc<AppState>, by: Setter, wanted: Wanted) -> Told {
    let chat = by.chat;
    change(app, chat, "Could not store the check-back", move |ctx, conn| {
        let now = ctx.now();
        let checked = times::due_time(&wanted.at, wanted.in_minutes, now)
            .and_then(|due| Ok((due, times::checked_note(&wanted.note, NOTHING_TO_CHECK)?)));
        let (due_at, note) = match checked {
            Ok(checked) => checked,
            Err(why) => return Ok(Err(why)),
        };
        let named = wanted.send_to.unwrap_or_default();
        let chosen = match by.chooser.choose(ctx, conn, &named, &SendTo::default())? {
            Ok(chosen) => chosen,
            Err(why) => return Ok(Err(why)),
        };
        let new = NewCheckBack {
            user: &by.user,
            bot: by.bot,
            conversation: by.chat,
            note: &note,
            due_at,
            set_with: &by.set_with(chosen.to.clone()),
            outside: by.chooser.has_read_outside(),
        };
        Ok(store::add(conn, &new, now)?.map(|id| {
            format!(
                "Check-back #{} is set for {}. You come back to this chat then; the trader can cancel it.{}",
                id,
                times::label(due_at),
                chosen.line()
            )
        }))
    })
    .await
}

/// Drop one of the chat's.
pub async fn cancel(app: &Arc<AppState>, user: &str, chat: i64, id: i64) -> Told {
    let user = user.to_string();
    change(
        app,
        chat,
        "Could not cancel the check-back",
        move |ctx, conn| {
            Ok(if store::cancel(conn, id, chat, &user, ctx.now())? {
                Ok(format!("Check-back #{} is cancelled.", id))
            } else {
                Err(NOT_FOUND.into())
            })
        },
    )
    .await
}

/// Change only where the answer of one of the chat's also goes.
pub async fn change_send_to(
    app: &Arc<AppState>,
    by: Setter,
    id: i64,
    send_to: Option<Value>,
) -> Told {
    let Some(named) = send_to else {
        return Err(NO_SEND_TO.into());
    };
    let chat = by.chat;
    change(
        app,
        chat,
        "Could not change the check-back",
        move |ctx, conn| {
            let Some(row) = store::get(conn, id, &by.user)?.filter(|row| row.conversation == chat)
            else {
                return Ok(Err(NOT_FOUND.into()));
            };
            let chosen = match by.chooser.choose(ctx, conn, &named, &row.set_with.to)? {
                Ok(chosen) => chosen,
                Err(why) => return Ok(Err(why)),
            };
            if !store::change_send_to(conn, id, chat, &by.user, &chosen.to)? {
                return Ok(Err(ENDED.into()));
            }
            let mut said = chosen.line();
            if chosen.to.is_empty() {
                said = format!(" Its answer stays in this chat.{}", said);
            }
            Ok(Ok(format!("Check-back #{} is changed.{}", id, said)))
        },
    )
    .await
}

/// What the question at quit says of them; none while none waits.
pub fn at_quit(conn: &Connection) -> Result<Option<String>> {
    let times = match store::waiting(conn)? {
        0 => return Ok(None),
        1 => "1 time".to_string(),
        several => format!("{} times", several),
    };
    Ok(Some(format!(
        "The Agent is to come back to your chats at {} its bots set, and does so only once you open OpenAlgo and sign in again.",
        times
    )))
}

/// The chat's check-backs still to come, so the bot knows what it set.
pub fn section(conn: &Connection, chat: i64, user: &str) -> Result<Option<PromptSection>> {
    let rows = store::of_chat(conn, chat, user)?;
    let mut lines: Vec<String> = rows
        .iter()
        .filter(|row| TO_COME.contains(&row.status.as_str()))
        .map(|row| {
            let paused = if row.is_paused() { PAUSED_MARK } else { "" };
            let when = times::label(row.due_at);
            format!("- #{} at {}{}: {}", row.id, when, paused, row.note)
        })
        .collect();
    if lines.is_empty() {
        return Ok(None);
    }
    lines.push(
        "These are reminders to look again, not permission to act. To drop one, call check_back with its number as cancel."
            .into(),
    );
    Ok(Some(PromptSection::new(
        "check_backs",
        "CHECK-BACKS YOU SET IN THIS CHAT",
        &lines.join("\n"),
        995,
    )))
}
