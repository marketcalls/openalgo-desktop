//! The question of a report that was sent to a chat app: the next message
//! the trader writes there answers it, in the chat the report is in (the
//! web's `channel_approvals.hold_question` and `chat_bridge._answering`).
//!
//! SECURITY: it is answered only from the account it was sent to, in its own
//! chat with the bot, in the pairing and the session it was sent in, and only while that talks to the
//! bot that asks. The answer is settled by the Inbox's own one claim, as one
//! given there is, and trades only where the pairing and the answer that asked
//! both may.

use super::pairing;
use super::store::{self, Account, Tie};
use crate::agent::also_send::deliver::Keeper;
use crate::agent::chat::{Caller, Refusal};
use crate::agent::inbox::answering::{self, Given};
use crate::agent::inbox::store as items;
use crate::error::Result;
use crate::messaging::channels::ChannelName;
use crate::messaging::telegram::TelegramService;
use crate::session::of_the_app;
use crate::state::AppState;
use chrono::{DateTime, Duration, Utc};
use parking_lot::Mutex;
use std::collections::HashMap;
use std::sync::Arc;

/// How long the next message answers it (the web's `QUESTION_LIFE_SECONDS`).
const KEPT_MINUTES: i64 = 30;

/// What a report that asks ends with.
pub(crate) const ANSWER_HERE: &str = "Your next message here in the next 30 minutes answers it, \
     in the chat in OpenAlgo this report is in.";

pub(super) const NOT_OPEN: &str = "That report is still waiting for its chat in OpenAlgo to \
     finish a reply, so its question is not open yet. Send your answer again in a minute.";

/// The question of a report.
#[derive(Clone)]
pub(crate) struct Question {
    /// The name of its item in the Inbox.
    pub name: String,
    pub keeper: &'static dyn Keeper,
    /// The keeper's row of the report.
    pub row: i64,
}

/// A question, and who is asked it where.
#[derive(Clone)]
pub(crate) struct Asked {
    question: Question,
    account: Account,
    tie: Tie,
    session: String,
}

struct Held {
    asked: Asked,
    until: DateTime<Utc>,
}

/// The newest question of each app.
#[derive(Default)]
pub(super) struct Questions(Mutex<HashMap<ChannelName, Held>>);

impl Questions {
    /// The question a message from `account`, as it is paired now, answers.
    fn take(&self, account: &Account, tie: Tie, session: &str, now: DateTime<Utc>) -> Option<Held> {
        let mut held = self.0.lock();
        held.retain(|_, h| h.until > now);
        let asked = &held.get(&account.app)?.asked;
        let same = asked.account.is(account) && asked.tie == tie && asked.session == session;
        if !same || !account.is_private() {
            return None;
        }
        held.remove(&account.app)
    }

    /// It was not answered: the next message may, for as long as before.
    fn give_back(&self, held: Held) {
        let app = held.asked.account.app;
        self.0.lock().entry(app).or_insert(held);
    }

    pub(super) fn forget(&self) {
        self.0.lock().clear();
    }
}

/// Who is asked `question` by a report that goes to `channel`; none where it
/// reaches no paired account that is answered.
pub(crate) fn asked(
    app: &AppState,
    channel: ChannelName,
    question: &Question,
) -> Result<Option<Asked>> {
    let Some((session, user)) = of_the_app(app) else {
        return Ok(None);
    };
    let conn = app.sqlite.conn()?;
    let Some(theirs) = store::in_app(&conn, &user, channel)? else {
        return Ok(None);
    };
    let here = pairing::here(app, &conn, &theirs.account)?;
    Ok(here
        .filter(|p| p.enabled && reaches(app, &p.account))
        .map(|p| Asked {
            question: question.clone(),
            tie: p.tie(),
            account: p.account,
            session,
        }))
}

/// Whether an alert to the account's app arrives in its private chat.
fn reaches(app: &AppState, account: &Account) -> bool {
    match account.app {
        ChannelName::Telegram => {
            let to = TelegramService::alert_recipient(app);
            to.is_some_and(|id| id.to_string() == account.chat)
        }
        // An alert goes to the device itself: its owner's chat with themselves.
        ChannelName::WhatsApp => true,
        _ => false,
    }
}

/// The report arrived: the next message there answers it.
pub(crate) fn hold(app: &AppState, asked: Asked) {
    let until = app.now() + Duration::minutes(KEPT_MINUTES);
    let questions = &app.agent.chat_apps().questions;
    let app = asked.account.app;
    questions.0.lock().insert(app, Held { asked, until });
}

/// What a message did to the question that was held.
pub(super) enum Answered {
    /// It answers none: it is a message like any other.
    Nothing,
    /// The report that asks has not reached its chat yet.
    NotOpen,
    Given(Given),
}

/// Answer the question held for the `caller`'s app, if there is one, with
/// `words`. `bot` is the one it talks to, `trading` whether it may trade.
pub(super) async fn answer(
    app: &Arc<AppState>,
    caller: &Caller,
    (tie, bot, trading): (Tie, Option<i64>, bool),
    words: &str,
) -> std::result::Result<Answered, Refusal> {
    let questions = &app.agent.chat_apps().questions;
    let held = caller
        .app
        .as_ref()
        .and_then(|account| questions.take(account, tie, &caller.session, app.now()));
    let Some(held) = held else {
        return Ok(Answered::Nothing);
    };
    let question = held.asked.question.clone();
    let (user, name, now) = (caller.user.clone(), question.name.clone(), app.now());
    let found = app.blocking(move |c| items::question_named(&*c.sqlite.conn()?, &user, &name, now));
    let item = match found.await {
        Ok(Some(item)) => item,
        Ok(None) if question.keeper.question_comes(app, question.row).await => {
            questions.give_back(held);
            return Ok(Answered::NotOpen);
        }
        Ok(None) => return Ok(Answered::Nothing),
        Err(e) => {
            questions.give_back(held);
            return Err(super::bridge::failed(e));
        }
    };
    if item.bot_id != bot {
        questions.give_back(held);
        return Ok(Answered::Nothing);
    }
    if !item.open {
        return Ok(Answered::Nothing);
    }
    match answering::write(app, caller, item.id, words, trading).await {
        Ok(given) => Ok(Answered::Given(given)),
        Err(_) if !answering::waits(app, caller, item.id).await => Ok(Answered::Nothing),
        Err(refused) => {
            questions.give_back(held);
            Err(refused)
        }
    }
}

#[cfg(test)]
mod tests;
