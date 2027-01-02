//! A message from a paired account on its way to the trader's bot, and the
//! answer on its way back (the web's `services/agent/chat_bridge.py`): the
//! part every app shares.
//!
//! - **A message waits its turn.** Those of one app are taken one after
//!   another, so messages sent at once all go to the chat the first of them
//!   opened. One sent while that chat answers waits in the chat's own list
//!   ([`crate::agent::follow_ups`]), like one sent from the page, and its
//!   answer goes back to the app ([`waiting_started`]).
//! - **A message after a report that asks** answers that question, in the chat
//!   the report is in ([`super::questions`]).
//! - **The words are the account's own**, stored as if typed on the page. What
//!   they quote or forward never gets here (each app's own reading).
//! - **A request for the trader's approval** is sent with its buttons, and a
//!   press of one answers it, in `deciding`.
//! - **Where others read along** ([`Account::reply_to`]), a message is answered
//!   and no more: nothing trades, nothing is approved and no report is answered
//!   from there.
//! - **Who reaches a bot is asked again before everything**: when a message is
//!   taken, when one that waited starts, and before each message of an answer
//!   goes out ([`Turn::goes_on`]). Unpaired, paused or signed out, nothing
//!   more is sent.
//! - **What a connector made for the answer** follows its words, as the file
//!   the chat keeps (`files`).

mod deciding;
mod files;
mod reading;

pub(crate) use deciding::press;
pub(super) use deciding::ENDED;

use super::commands::slash;
use super::messenger::{self, leaves, tell, Delivery, Out};
use super::pairing;
use super::questions::{self, Answered};
use super::store::{self, Account, Pairing};
use crate::agent::bots::{self, lasting};
use crate::agent::chat::{Caller, Refusal};
use crate::agent::conversations::store as conversations;
use crate::agent::conversations::store::NewConversation;
use crate::agent::follow_ups::admission::Hold;
use crate::agent::follow_ups::{self, Sent};
use crate::agent::run::tape::Follower;
use crate::db::sqlite::write_transaction;
use crate::error::Result as Stored;
use crate::messaging::ReplyClass;
use crate::session::of_the_app;
use crate::state::AppState;
use futures_util::FutureExt;
use reading::{Reading, Said};
use serde_json::{json, Map, Value};
use std::sync::Arc;
use std::time::Duration;
use tokio::time::MissedTickBehavior;

/// The longest title of a chat a message opens.
const TITLE_CHARS: usize = 80;
/// How often an app is told that the bot is still at work.
const WORKING_EVERY: Duration = Duration::from_secs(4);

const BUSY: &str = "Too many of your messages are waiting. Send this again in a moment.";
const AFTER_YOUR_ANSWER: &str =
    "Your bot waits for your answer to its request. It reads this after that.";
const FAILED: &str = "OpenAlgo could not answer this message. Try again in a moment.";
/// Nothing here can be told from it but that OpenAlgo runs.
const SIGNED_OUT: &str =
    "Nobody is signed in to OpenAlgo, so no bot answers. Sign in to OpenAlgo and send it again.";
const NOT_HERE_ANY_MORE: &str =
    "This came from a chat app that is paused or no longer paired. Send it again from here.";

/// What an account that wrote or sent a command reaches.
pub(super) enum Reached {
    /// It is not paired: it is told nothing.
    Nobody,
    SignedOut,
    Paused(Pairing),
    /// The pairing, and the app's own session its bots answer in.
    Bots(Pairing, String),
}

/// What `account` reaches now.
///
/// SECURITY: every message, command and press asks this first. Nothing is
/// answered while nobody is signed in to OpenAlgo, and nothing but a word that
/// it is paused while the trader has paused the app.
pub(super) async fn reached(app: &Arc<AppState>, account: &Account) -> Stored<Reached> {
    let Some(pairing) = pairing::of(app, account).await? else {
        return Ok(Reached::Nobody);
    };
    let session = of_the_app(app).filter(|(_, user)| *user == pairing.user);
    Ok(match session {
        None => Reached::SignedOut,
        Some(_) if !pairing.enabled => Reached::Paused(pairing),
        Some((session, _)) => Reached::Bots(pairing, session),
    })
}

/// That nobody is signed in, said to an account at most once an hour.
pub(super) fn signed_out(app: &AppState, account: &Account) -> Option<&'static str> {
    let who = format!("{}:{}:signed out", account.app.name(), account.id);
    let replies = app.agent.chat_apps().replies();
    replies
        .allow(&who, ReplyClass::Stranger, app.now())
        .then_some(SIGNED_OUT)
}

/// The one line a paused app answers with (the web's `paused_here`).
pub(super) async fn paused_here(app: &Arc<AppState>, pairing: &Pairing) -> String {
    format!(
        "{} is paused here. Turn it back on in OpenAlgo, Agent settings, Chat apps.",
        bot_name(app, pairing.bot).await
    )
}

pub(super) async fn bot_name(app: &Arc<AppState>, bot: Option<i64>) -> String {
    let names = app.blocking(|c| bots::store::bot_names(&*c.sqlite.conn()?));
    let found = names.await.ok().and_then(|mut names| names.remove(&bot));
    found.unwrap_or_else(|| "Your bot".into())
}

/// A message of `account`, in its own words, from its private chat with the
/// bot. It waits for its turn here, never for the network.
pub(crate) async fn take(app: &Arc<AppState>, account: Account, words: String) {
    // Before it takes a place: a stranger's messages cannot fill the line.
    match pairing::of(app, &account).await {
        Ok(Some(_)) => {}
        Ok(None) => return,
        Err(e) => {
            tracing::error!("A pairing could not be read: {}", e);
            return;
        }
    }
    let who = format!("{}:{}", account.app.name(), account.id);
    let chats = app.agent.chat_apps();
    if !chats.replies().allow(&who, ReplyClass::Member, app.now()) {
        return;
    }
    let (kind, sender) = (account.app, account.clone());
    let job = move |app: Arc<AppState>| async move { answer(&app, &sender, &words).await }.boxed();
    if !chats.arrived().of(app, kind).submit(Box::new(job)) {
        let me = app.clone();
        app.spawn(async move { tell(&me, &account, BUSY).await });
    }
}

async fn answer(app: &Arc<AppState>, account: &Account, words: &str) {
    match ask(app, account, words).await {
        Ok(None) => {}
        Ok(Some(line)) => tell(app, account, &line).await,
        Err(refused) => tell(app, account, refused.message()).await,
    }
}

/// Ask the trader's bot, and follow its answer; else the line that says what
/// became of the message.
async fn ask(
    app: &Arc<AppState>,
    account: &Account,
    words: &str,
) -> Result<Option<String>, Refusal> {
    let (pairing, session) = match reached(app, account).await.map_err(failed)? {
        Reached::Nobody => return Ok(None),
        Reached::SignedOut => return Ok(signed_out(app, account).map(String::from)),
        Reached::Paused(pairing) => return Ok(Some(paused_here(app, &pairing).await)),
        Reached::Bots(pairing, session) => (pairing, session),
    };
    let turn = Turn {
        account: account.clone(),
        pairing: pairing.id,
        user: pairing.user.clone(),
        session,
    };
    let answers = (pairing.tie(), pairing.bot, pairing.trading);
    match questions::answer(app, &turn.caller(), answers, words).await? {
        Answered::Nothing => {}
        Answered::NotOpen => return Ok(Some(questions::NOT_OPEN.into())),
        Answered::Several => return Ok(Some(questions::SEVERAL.into())),
        Answered::Given(given) => {
            let Some(frames) = given.frames else {
                return Ok(Some(queued(account)));
            };
            turn.follow(app, frames);
            return Ok(None);
        }
    }
    let (sender, title, now) = (account.clone(), title_of(words), app.now());
    let opened = app.blocking(move |c| chat_for(c, &sender, &title, now));
    let Some(conversation) = opened.await.map_err(failed)?.transpose()? else {
        return Ok(None);
    };
    let body = json!({
        "message": words,
        "conversation_id": conversation,
        "surface": "chat",
        "trading_enabled": pairing.trading && account.is_private(),
        "follow_up": "queue",
    });
    let body = body.as_object().cloned().unwrap_or_default();
    match follow_ups::send(app, &turn.caller(), body).await? {
        Sent::Answer(streaming) => {
            turn.follow(app, streaming.frames);
            Ok(None)
        }
        Sent::FollowUp(became) => Ok(still_waits(&became, words, account)),
    }
}

pub(super) fn failed(e: crate::error::AppError) -> Refusal {
    tracing::error!("A message from a chat app was not answered: {}", e);
    Refusal::new(500, FAILED, None)
}

fn title_of(words: &str) -> String {
    let words: Vec<&str> = words.split_whitespace().collect();
    words.join(" ").chars().take(TITLE_CHARS).collect()
}

/// The chat an account's message goes to: the one it points at while that is
/// its bot's, else a new one (the web's `chat_for`); none when it is not
/// paired any more.
///
/// SECURITY: where others write too, a message is not taken for the trader's
/// own word, so its chat counts as one that has read text from outside
/// ([`lasting`]).
fn chat_for(
    ctx: &AppState,
    account: &Account,
    title: &str,
    now: chrono::DateTime<chrono::Utc>,
) -> Stored<Option<Result<i64, Refusal>>> {
    let conn = ctx.sqlite.conn()?;
    let tx = write_transaction(&conn)?;
    let Some(pairing) = pairing::here(ctx, &tx, account)? else {
        return Ok(None);
    };
    if let Some(pointed) = pairing.conversation {
        let chat = conversations::get_conversation(&tx, pointed, &pairing.user)?;
        if chat.is_some_and(|chat| chat.bot_id == pairing.bot) {
            if !account.is_private() {
                lasting::remember_outside(&tx, pointed)?;
                tx.commit()?;
            }
            return Ok(Some(Ok(pointed)));
        }
    }
    if let Err(refused) = bots::service::for_new_chat(&tx, pairing.bot, &pairing.user)? {
        return Ok(Some(Err(refused)));
    }
    let new = NewConversation {
        user: pairing.user,
        title: Some(title.to_string()),
        surface: "chat".into(),
        bot_id: pairing.bot,
    };
    let opened = conversations::insert_conversation(&tx, &new, now)?.id;
    store::point(&tx, pairing.id, pairing.bot, Some(opened))?;
    if !account.is_private() {
        lasting::remember_outside(&tx, opened)?;
    }
    tx.commit()?;
    Ok(Some(Ok(opened)))
}

/// What the trader is told of a message that waits for an answer to end.
fn queued(account: &Account) -> String {
    format!(
        "Your bot is still answering. It reads this next. Send {}stop to stop it and read this \
         now.",
        slash(account.app)
    )
}

/// What the trader is told of a message their chat did not take at once; none
/// when its answer has started.
fn still_waits(became: &Value, words: &str, account: &Account) -> Option<String> {
    let waits = became["queue"].as_array()?;
    if !waits.iter().any(|m| m["content"] == words) {
        return None;
    }
    if became["follow_up"]["held"] == Hold::Person.as_str() {
        return Some(AFTER_YOUR_ANSWER.into());
    }
    Some(queued(account))
}

/// A message that waited is about to start: whether its app may still ask, and
/// trade. Nothing is changed for one from a page.
pub(crate) async fn may_start(
    app: &Arc<AppState>,
    caller: &Caller,
    body: &mut Map<String, Value>,
) -> Result<(), Refusal> {
    let Some(account) = &caller.app else {
        return Ok(());
    };
    match reached(app, account).await.map_err(failed)? {
        Reached::Bots(pairing, _) if pairing.user == caller.user => {
            if !pairing.trading {
                body.insert("trading_enabled".into(), json!(false));
            }
            Ok(())
        }
        _ => Err(Refusal::new(409, NOT_HERE_ANY_MORE, None)),
    }
}

/// A message that waited has started: its answer goes to the app it came from.
pub(crate) async fn waiting_started(app: &Arc<AppState>, caller: &Caller, frames: Follower) {
    let Some(account) = &caller.app else {
        return;
    };
    match pairing::of(app, account).await {
        Ok(Some(pairing)) => Turn {
            account: account.clone(),
            pairing: pairing.id,
            user: caller.user.clone(),
            session: caller.session.clone(),
        }
        .follow(app, frames),
        Ok(None) => {}
        Err(e) => tracing::error!("An agent's answer could not go to its chat app: {}", e),
    }
}

/// Stop the answer being written in the chat a pairing points at; whether one
/// was.
pub(super) fn stop(app: &AppState, pairing: &Pairing) -> bool {
    let runs = app.agent.runs();
    let Some(turn) = pairing.conversation.and_then(|chat| runs.running(chat)) else {
        return false;
    };
    turn.stop();
    true
}

/// Whose answer is followed, and the app it goes to.
#[derive(Clone)]
pub(super) struct Turn {
    account: Account,
    pairing: i64,
    user: String,
    session: String,
}

/// Where the trader opens the app: from outside where it has an address there,
/// else on this computer.
fn app_address(app: &AppState) -> String {
    let mut config = app.server_config();
    config.http_port = app.listening_port();
    config.public_base_url()
}

impl Turn {
    fn caller(&self) -> Caller {
        Caller {
            user: self.user.clone(),
            session: self.session.clone(),
            app: Some(self.account.clone()),
        }
    }

    /// Follow the answer to its end, in a task of the app's. It lasts as long
    /// as the answer, which the limit of a turn ends.
    pub(super) fn follow(self, app: &Arc<AppState>, frames: Follower) {
        let me = app.clone();
        app.spawn(async move { self.hand_on(&me, frames).await });
    }

    async fn hand_on(&self, app: &Arc<AppState>, mut frames: Follower) {
        let mut reading = Reading::of_app_at(app_address(app));
        let mut work = tokio::time::interval(WORKING_EVERY);
        work.set_missed_tick_behavior(MissedTickBehavior::Delay);
        loop {
            tokio::select! {
                chunk = frames.next() => {
                    let Some(chunk) = chunk else { break };
                    for said in reading.take(&chunk) {
                        self.say(app, said).await;
                    }
                }
                _ = work.tick() => self.working(app).await,
            }
        }
        let files = reading.files();
        if let Some(text) = reading.rest() {
            self.send(app, &text).await;
        }
        self.send_files(app, &files).await;
    }

    async fn say(&self, app: &Arc<AppState>, said: Said) {
        match said {
            Said::Words(text) => self.send(app, &text).await,
            Said::Asks { run_id, level } => self.offer(app, &run_id, level.as_deref()).await,
        };
    }

    /// The pairing the answer goes to, as it is now; none when it may go to the
    /// app no more: another pairing, a paused one, or the trader it was written
    /// for signed out.
    async fn pairing_now(&self, app: &Arc<AppState>) -> Option<Pairing> {
        let Ok(Reached::Bots(pairing, session)) = reached(app, &self.account).await else {
            return None;
        };
        (pairing.id == self.pairing && session == self.session).then_some(pairing)
    }

    async fn goes_on(&self, app: &Arc<AppState>) -> bool {
        self.pairing_now(app).await.is_some()
    }

    async fn working(&self, app: &Arc<AppState>) {
        if !self.goes_on(app).await {
            return;
        }
        if let Some(way) = messenger::to(app, &self.account).await {
            way.working().await;
        }
    }

    /// Send `text`, masked and laid out; whether all of it went.
    async fn send(&self, app: &Arc<AppState>, text: &str) -> bool {
        let Some(text) = leaves(app, text).await else {
            return false;
        };
        for message in messenger::laid_out(self.account.app, &text) {
            if !self.deliver(app, &Out::Words(&message)).await {
                return false;
            }
        }
        true
    }

    /// Send one message, after a pause where the app asks for one; whether the
    /// app took it.
    async fn deliver(&self, app: &Arc<AppState>, what: &Out<'_>) -> bool {
        let mut sent = self.deliver_once(app, what).await;
        if let Delivery::NotYet(pause) = sent {
            tokio::time::sleep(pause).await;
            sent = self.deliver_once(app, what).await;
        }
        sent == Delivery::Taken
    }

    async fn deliver_once(&self, app: &Arc<AppState>, what: &Out<'_>) -> Delivery {
        if !self.goes_on(app).await {
            return Delivery::Not;
        }
        messenger::send_once(app, &self.account, what).await
    }
}
