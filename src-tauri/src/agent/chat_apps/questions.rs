//! The question of a report that was sent to a chat app: the next message
//! the trader writes there answers it, in the chat the report is in (the
//! web's `channel_approvals.hold_question` and `chat_bridge._answering`).
//!
//! SECURITY: it is answered only from the account it was sent to, in its own
//! chat with the bot, in the pairing and the session it was sent in, and only
//! while that talks to the bot that asks. The answer is settled by the Inbox's
//! own one claim, as one given there is, and trades only where the pairing and
//! the answer that asked both may. While two reports wait there, a message
//! answers neither: nobody can tell which one it means (the web takes the
//! newer one's).

use super::pairing;
use super::store::{self, Account, Tie};
use crate::agent::also_send::deliver::{Asks, Keeper};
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
/// Questions held for one app. One too many takes the oldest's place, and is
/// still not the only one.
const MOST: usize = 10;

/// What a report that asks ends with.
pub(crate) const ANSWER_HERE: &str = "Your next message here in the next 30 minutes answers it, \
     in the chat in OpenAlgo this report is in.";

pub(super) const NOT_OPEN: &str = "That report is still waiting for its chat in OpenAlgo to \
     finish a reply, so its question is not open yet. Send your answer again in a minute.";

pub(super) const SEVERAL: &str = "More than one report here waits for your answer, so OpenAlgo \
     cannot tell which one this is for and did not use it. Answer each in the Inbox in OpenAlgo. \
     Your next message here goes to your bot.";

/// The question of a report.
#[derive(Clone)]
pub(crate) struct Question {
    pub asks: Arc<Asks>,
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

/// The questions that were sent to each app, the newest last.
#[derive(Default)]
pub(super) struct Questions(Mutex<HashMap<ChannelName, Vec<Held>>>);

impl Questions {
    /// The questions a message from `account`, as it is paired now, may answer.
    fn take(&self, account: &Account, tie: Tie, session: &str, now: DateTime<Utc>) -> Vec<Held> {
        if !account.is_private() {
            return Vec::new();
        }
        let mut all = self.0.lock();
        let held = all.remove(&account.app).into_iter().flatten();
        held.filter(|h| {
            let same = h.asked.account.is(account) && h.asked.tie == tie;
            same && h.asked.session == session && h.until > now
        })
        .collect()
    }

    /// They were not answered: the next message may, for as long as before.
    fn give_back(&self, held: impl IntoIterator<Item = Held>) {
        let mut all = self.0.lock();
        for held in held {
            keep(all.entry(held.asked.account.app).or_default(), held);
        }
    }

    pub(super) fn forget(&self) {
        self.0.lock().clear();
    }
}

fn keep(questions: &mut Vec<Held>, held: Held) {
    if questions.len() >= MOST {
        questions.remove(0);
    }
    questions.push(held);
}

/// Who is asked `question` by a report that goes to `channel`; none where it
/// reaches no paired account that is answered and talks to the bot that asks.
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
        .filter(|p| p.enabled && p.bot == question.asks.bot && reaches(app, &p.account))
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
    questions.give_back([Held { asked, until }]);
}

/// What a message did to the question that was held.
pub(super) enum Answered {
    /// It answers none: it is a message like any other.
    Nothing,
    /// The report that asks has not reached its chat yet.
    NotOpen,
    /// More than one waits, so it answers none of them.
    Several,
    Given(Given),
}

/// What became of a question since it was sent.
enum Stands {
    /// It waits in the Inbox, as this item.
    Waits(i64),
    /// It is on its way there.
    Comes,
    /// Another bot's, which the app talked to when it was sent.
    Others,
    /// It was answered there or passed over, or its chat is gone.
    Over,
}

async fn stands(
    app: &Arc<AppState>,
    question: &Question,
    user: &str,
    bot: Option<i64>,
) -> Result<Stands> {
    let (user, asks, now) = (user.to_string(), question.asks.clone(), app.now());
    let found =
        app.blocking(move |c| items::question_named(&*c.sqlite.conn()?, &user, &asks.item, now));
    Ok(match found.await? {
        Some(item) if !item.open => Stands::Over,
        Some(item) if item.bot_id != bot => Stands::Others,
        Some(item) => Stands::Waits(item.id),
        None if question.keeper.question_comes(app, question.row).await => Stands::Comes,
        None => Stands::Over,
    })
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
    let Some(account) = &caller.app else {
        return Ok(Answered::Nothing);
    };
    let mut held = questions.take(account, tie, &caller.session, app.now());
    let mut waiting: Vec<(Held, Option<i64>)> = Vec::new();
    while let Some(one) = held.pop() {
        match stands(app, &one.asked.question, &caller.user, bot).await {
            Ok(Stands::Waits(item)) => waiting.push((one, Some(item))),
            Ok(Stands::Comes) => waiting.push((one, None)),
            Ok(Stands::Others) => questions.give_back([one]),
            Ok(Stands::Over) => {}
            Err(e) => {
                let others = waiting.into_iter().map(|(held, _)| held);
                questions.give_back(held.into_iter().chain([one]).chain(others));
                return Err(super::bridge::failed(e));
            }
        }
    }
    let Some((held, item)) = waiting.pop() else {
        return Ok(Answered::Nothing);
    };
    if !waiting.is_empty() {
        return Ok(Answered::Several);
    }
    let Some(item) = item else {
        questions.give_back([held]);
        return Ok(Answered::NotOpen);
    };
    match answering::write(app, caller, item, words, trading).await {
        Ok(given) => Ok(Answered::Given(given)),
        Err(_) if !answering::waits(app, caller, item).await => Ok(Answered::Nothing),
        Err(refused) => {
            questions.give_back([held]);
            Err(refused)
        }
    }
}

#[cfg(test)]
mod tests;
