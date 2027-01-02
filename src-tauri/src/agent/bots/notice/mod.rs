//! Noticing (the web's `services/agent/memory_notice.py`): after every few
//! messages of the trader's in a chat, a model reads them and points at the
//! sentences in which they said something lasting about themselves, such as
//! how they trade, and the chat's bot keeps those sentences in its memory,
//! marked as noticed.
//!
//! It is off until the trader switches it on: it is a model call they did not
//! ask for. Like every other it is booked ([`ledger::MEMORY`]) and held to
//! the monthly spend limit.
//!
//! SECURITY: what a pass keeps is in every later chat with the bot, and no
//! trader is there to approve it. So
//!
//! - a note is the trader's own sentence, whole, never the model's wording of
//!   it ([`words::sentence_of`]); the web stores the wording. What the
//!   assistant said is not sent to the model of a pass;
//! - a message that reads as pasted is neither sent nor kept from
//!   ([`words::looks_pasted`]), nor is an answer to a question card, whose
//!   question and options are the model's wording;
//! - a chat that has read text from outside OpenAlgo is not read at all: a
//!   page repeated in an answer could tell the model what to list. The
//!   journal says so. Should it read one meanwhile, the write refuses
//!   ([`lasting`](super::lasting)). Nor is a chat of a bot with an uploaded
//!   skill on, whose words are in each of its prompts;
//! - a noticed note is information, as every note is, and the trader sees it
//!   in the bot's memory and in its journal, and can undo it.
//!
//! A pass begins once the answer is stored and the chat is free, so it holds
//! up no question. It is offered no tool. It belongs to the browser session
//! whose question it follows and ends with it
//! ([`folds`](crate::agent::long_chats::folds)): after that nothing is asked,
//! marked or kept, and a quit waits for what it is storing.

pub mod read;
pub mod store;
#[cfg(test)]
mod tests;
pub mod words;

use super::memory::TOOLKIT;
use super::store::Owner;
use crate::agent::chat::Caller;
use crate::agent::contract::model::ResolvedModel;
use crate::agent::contract::outside::OutsideText;
use crate::agent::contract::tool::ToolCtx;
use crate::agent::long_chats::folds::{Call, Folding};
use crate::agent::quick_model;
use crate::agent::run::once::ask_once;
use crate::agent::usage::ledger::{self, Booking, Origin};
use crate::agent::usage::spend_cap;
use crate::state::AppState;
use std::sync::Arc;
use std::time::Duration;
use store::{Found, Unread};
use tokio_util::sync::CancellationToken;

/// The longest a pass waits for its model.
const NOTICE_TIMEOUT: Duration = Duration::from_secs(60);

/// The chat an answer ended in, whose bot may keep what was said.
#[derive(Debug, Clone)]
pub struct Chat {
    pub id: i64,
    pub owner: Owner,
    /// The model the question or its chat names; none is the default one.
    model_id: Option<i64>,
    /// Whether the answer read text from outside.
    outside: OutsideText,
    /// Whether it was given a skill the trader uploaded.
    uploaded_skill: bool,
}

impl Chat {
    /// The chat of a run, none when its bot keeps no memory.
    pub fn of(ctx: &ToolCtx, model_id: Option<i64>) -> Option<Chat> {
        let id = ctx.conversation_id.filter(|_| ctx.scope.may_use(TOOLKIT))?;
        Some(Chat {
            id,
            owner: Owner {
                user: ctx.user_id.clone(),
                bot: ctx.scope.bot_id,
            },
            model_id,
            outside: ctx.outside.clone(),
            uploaded_skill: ctx.scope.skills.any_uploaded_on(),
        })
    }
}

/// The pass over one chat.
pub struct Pass {
    app: Arc<AppState>,
    chat: Chat,
    held: Folding,
}

/// Hold an answer's chat for its pass; none once the session has ended, and
/// while another pass reads the chat. Asked before the chat is free, so that
/// whoever waits for the Agent finds the answer or its pass, and no gap.
pub fn begin(app: &Arc<AppState>, caller: &Caller, chat: Chat) -> Option<Pass> {
    let signed_in = || crate::session::is_signed_in(app, &caller.session);
    let folds = app.agent.folds();
    let held = folds.claim(chat.id, Call::Noticing, &caller.session, &signed_in);
    Some(Pass {
        app: app.clone(),
        chat,
        held: held.ok()?,
    })
}

impl Pass {
    /// Read the chat once, when noticing is on and the trader has said enough
    /// there since the last pass. A stop cuts only its model call short: work
    /// on the database would go on without the pass, and nobody would know
    /// when it ends. That work looks for the stop itself and then writes
    /// nothing.
    pub async fn run(self) {
        if let Err(e) = notice(&self.app, &self.chat, self.held.stop()).await {
            failed(&self.chat, &e);
        }
    }
}

async fn notice(
    app: &Arc<AppState>,
    chat: &Chat,
    stop: &CancellationToken,
) -> crate::error::Result<()> {
    let (asked, ended) = (chat.clone(), stop.clone());
    let found = app
        .blocking(move |ctx| store::unread(ctx, &asked, &ended))
        .await?;
    let Found::Unread(unread) = found else {
        return Ok(());
    };
    let source = read::transcript(&unread.messages, read::MAX_SOURCE_CHARS);
    match ask(app, chat, source, stop).await {
        Some(answer) => keep(app, chat, unread, answer, stop.clone()).await,
        None => Ok(()),
    }
}

async fn keep(
    app: &Arc<AppState>,
    chat: &Chat,
    unread: Unread,
    answer: String,
    stop: CancellationToken,
) -> crate::error::Result<()> {
    let chat = chat.clone();
    let id = chat.id;
    let kept = app
        .blocking(move |ctx| store::keep(ctx, &chat, &unread, &read::parse(&answer), &stop))
        .await?;
    tracing::info!("Noticing kept {} sentence(s) of conversation {}", kept, id);
    Ok(())
}

fn failed(chat: &Chat, why: &dyn std::fmt::Display) {
    tracing::error!("Noticing in conversation {} failed: {}", chat.id, why);
}

/// The model of a pass: the chat's, else the default one where the chat's is
/// gone; none when there is none or the month's spend limit is reached.
async fn model_of(app: &Arc<AppState>, chat: &Chat) -> Option<ResolvedModel> {
    let resolver = app.agent.resolver();
    let model = match resolver.resolve(app, chat.model_id).await {
        Err(_) if chat.model_id.is_some() => resolver.resolve(app, None).await,
        found => found,
    };
    let model = model.map_err(|e| skipped(chat, e.message())).ok()?;
    spend_cap::allows(app, &model)
        .await
        .map_err(|refused| skipped(chat, refused.message()))
        .ok()?;
    Some(model)
}

fn skipped(chat: &Chat, why: &str) {
    tracing::info!("Noticing in conversation {} was skipped: {}", chat.id, why);
}

/// What the model answers, and its call booked. None when it could not be
/// asked, and the next answer asks again. One that took too long or gave no
/// words has answered with nothing: asking about the same messages after
/// every answer would cost the same each time. One that was stopped has not
/// answered, and its call is not booked.
async fn ask(
    app: &Arc<AppState>,
    chat: &Chat,
    source: String,
    stop: &CancellationToken,
) -> Option<String> {
    let model = stop.run_until_cancelled(model_of(app, chat)).await??;
    let client = app.agent.client().map_err(|e| failed(chat, &e)).ok()?;
    let chars = read::INSTRUCTIONS.chars().count() + source.chars().count();
    let model = quick_model::for_summary(app, &model, chars)
        .await
        .unwrap_or(model);
    let asked = ask_once(&client, model, read::INSTRUCTIONS, source);
    let asked = tokio::time::timeout(NOTICE_TIMEOUT, asked);
    let Ok(said) = stop.run_until_cancelled(asked).await? else {
        skipped(chat, "the model took too long");
        return Some(String::new());
    };
    let Some(usage) = said.usage else {
        return Some(said.text).filter(|words| !words.is_empty());
    };
    let booking = Booking {
        kind: ledger::MEMORY,
        conversation_id: Some(chat.id),
        run_id: None,
        user: chat.owner.user.clone(),
        origin: Origin::Follows,
        usage,
    };
    ledger::book_use(app, booking).await;
    Some(said.text)
}
