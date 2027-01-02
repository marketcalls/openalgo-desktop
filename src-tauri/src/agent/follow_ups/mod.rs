//! Messages the trader sends while a chat answers (the web's
//! `services/agent/follow_ups.py` and the queue routes of its blueprint,
//! openalgo#2605, #2606, #2759).
//!
//! Each is kept first ([`store`]), then goes one of three ways
//! ([`admission`]): into the running answer ([`crate::agent::run::steering`]),
//! after it, or in its place. What waits is asked when the chat is free
//! ([`chat_is_free`]), through the same [`chat::start`] as a question typed
//! at that moment: the model, the spend limit, the trading and web switches
//! and every order rule are the ones of that moment.
//!
//! - **An approval is never given here and never passed.** Nothing waiting
//!   is asked while an approval is open in the chat or its last answer asks
//!   the trader something, whoever asks for it; that is checked before the
//!   start and again in the transaction that stores the question.
//! - **A message starts by itself only for the session that sent it**
//!   ([`owners`]), while that is signed in. After a sign-out, a lock, the
//!   daily boundary or a restart it stays in the list until the trader sends
//!   it. The web starts it whoever is signed in.
//! - **A start that was refused is not tried again by itself.** The list
//!   says why, and the trader sends or removes the message.
//! - **The chat's own bot answers**, read when the question starts: an
//!   archived one or one that cannot be read refuses it, and what was written
//!   to a bot that is deleted waits for the trader ([`bot_deleted`]). The web
//!   asks those as the built-in bot. Nothing goes into the answer of another
//!   bot than the chat's.

pub mod admission;
pub mod owners;
pub mod store;

use crate::agent::bots::store as bots;
use crate::agent::chat::{self, build, request, Caller, Refusal, Streaming, NOT_FOUND};
use crate::agent::chat_apps::{bridge, store::Account};
use crate::agent::contract::tool::Surface;
use crate::agent::conversations::store::{self as conversations, Conversation};
use crate::agent::events;
use crate::agent::prompts::turn_context::{chart_context_lines, with_turn_context};
use crate::agent::run::steering::Steered;
use crate::agent::settings::{schema, Snapshot};
use crate::error::Result as Stored;
use crate::state::AppState;
use admission::{admit, Admission, FollowUp, Hold, Situation};
use rusqlite::Connection;
use serde_json::{json, Map, Value};
use std::collections::HashMap;
use std::sync::Arc;
use store::{Kept, Left, NewWaiting, Waiting};

/// The web's `QUEUE_FULL`.
pub const QUEUE_FULL: &str = "At most 10 messages can wait in a chat. Send or remove one first.";

/// A message that was sent, removed or handed over meanwhile.
pub const NO_LONGER_WAITING: &str = "That message is no longer waiting";

/// The option that keeps the chat app a message came from.
const CHAT_APP: &str = "channel";

const NOT_SAVED: &str = "Could not save the message";
const NOT_READ: &str = "The waiting messages could not be read. Try again in a moment.";

/// What `POST /agent/api/chat/stream` answers.
pub enum Sent {
    /// The question started: its answer.
    Answer(Streaming),
    /// The chat was answering: what became of the message (202).
    FollowUp(Value),
}

/// What became of messages sent while a chat answers.
struct Outcome {
    steered: bool,
    held: Option<Hold>,
    started: bool,
    waiting: Vec<Value>,
}

impl Outcome {
    fn action(&self) -> &'static str {
        if self.steered {
            "steer"
        } else {
            "queue"
        }
    }
}

/// Run `work` on the blocking pool with a connection.
async fn db<T: Send + 'static>(
    app: &Arc<AppState>,
    sorry: &'static str,
    work: impl FnOnce(&Connection) -> Stored<T> + Send + 'static,
) -> Result<T, Refusal> {
    app.blocking(move |c| work(&*c.sqlite.conn()?))
        .await
        .map_err(|e| {
            tracing::error!("Agent waiting messages: {}: {}", sorry, e);
            Refusal::new(500, sorry, None)
        })
}

async fn owned(
    app: &Arc<AppState>,
    caller: &Caller,
    conversation: i64,
) -> Result<Conversation, Refusal> {
    build::owned_conversation(app, conversation, &caller.user)
        .await?
        .ok_or_else(|| Refusal::new(404, NOT_FOUND, None))
}

/// A chat's list as the page reads it.
async fn shown(app: &Arc<AppState>, conversation: i64) -> Result<Vec<Value>, Refusal> {
    let rows = db(app, NOT_READ, move |c| store::list(c, conversation)).await?;
    let senders = app.agent.follow_ups().of(conversation);
    Ok(rows
        .iter()
        .map(|m| m.to_json(!m.steering && !senders.contains_key(&m.id)))
        .collect())
}

/// `POST /agent/api/chat/stream`: a question, or a follow-up when its chat
/// is answering (a second tab, a page that missed the start). A spoken
/// question is never a follow-up: it is refused, as on the web.
pub async fn send(
    app: &Arc<AppState>,
    caller: &Caller,
    body: Map<String, Value>,
) -> Result<Sent, Refusal> {
    let spoken = request::surface_of(&body).is_ok_and(|s| s == Surface::Voice);
    let Some(conversation) = build::whole_number(body.get("conversation_id")).filter(|_| !spoken)
    else {
        return chat::start(app, caller, &body, &[]).await.map(Sent::Answer);
    };
    let answering = app
        .agent
        .runs()
        .running(conversation)
        .is_some_and(|t| !t.is_settling());
    if !answering {
        match chat::start(app, caller, &body, &[]).await {
            Err(r) if chat::is_still_answering(&r) => {}
            other => return other.map(Sent::Answer),
        }
    }
    let chat = owned(app, caller, conversation).await?;
    let choice = FollowUp::parse(body.get("follow_up"), usual_choice(app).await)?;
    let kept = keep(app, caller, &chat, &body).await?;
    let done = follow_up(app, caller, conversation, choice, vec![kept]).await?;
    Ok(Sent::FollowUp(json!({
        "status": "success",
        "follow_up": {
            "conversation_id": conversation,
            "action": done.action(),
            "held": done.held.map(Hold::as_str),
            "started": done.started,
        },
        "queue": done.waiting,
    })))
}

/// What the trader set Enter to do while a chat answers.
async fn usual_choice(app: &Arc<AppState>) -> FollowUp {
    app.blocking(|c| {
        Ok(FollowUp::named(
            Snapshot::read(c).text(schema::FOLLOW_UP_DEFAULT),
        ))
    })
    .await
    .ok()
    .flatten()
    .unwrap_or(FollowUp::Steer)
}

/// `GET /agent/api/conversations/{id}/queue`.
pub async fn list(
    app: &Arc<AppState>,
    caller: &Caller,
    conversation: i64,
) -> Result<Value, Refusal> {
    owned(app, caller, conversation).await?;
    Ok(json!({"status": "success", "data": shown(app, conversation).await?}))
}

/// `POST /agent/api/conversations/{id}/queue` (201): a message, and what the
/// trader chose for it (`follow_up`, `queue` when it is not named). In a
/// chat that is free it starts at once, which `started` says.
pub async fn add(
    app: &Arc<AppState>,
    caller: &Caller,
    conversation: i64,
    body: &Map<String, Value>,
) -> Result<Value, Refusal> {
    let chat = owned(app, caller, conversation).await?;
    let choice = FollowUp::parse(body.get("follow_up"), FollowUp::Queue)?;
    let kept = keep(app, caller, &chat, body).await?;
    let (id, itself) = (kept.id, kept.to_json(false));
    let done = follow_up(app, caller, conversation, choice, vec![kept]).await?;
    let data = done.waiting.iter().find(|m| m["id"] == id).cloned();
    Ok(json!({
        "status": "success",
        "data": data.unwrap_or(itself),
        "action": done.action(),
        "held": done.held.map(Hold::as_str),
        "started": done.started,
        "queue": done.waiting,
    }))
}

/// `DELETE /agent/api/conversations/{id}/queue/{message}`.
pub async fn remove(
    app: &Arc<AppState>,
    caller: &Caller,
    conversation: i64,
    id: i64,
) -> Result<Value, Refusal> {
    owned(app, caller, conversation).await?;
    let gone = db(app, "Could not remove the message", move |c| {
        store::remove(c, conversation, id)
    })
    .await?;
    if !gone {
        return Err(Refusal::new(404, NO_LONGER_WAITING, None));
    }
    app.agent.follow_ups().forget(conversation, &[id]);
    events::queue_changed(app, conversation);
    Ok(json!({"status": "success", "data": shown(app, conversation).await?}))
}

/// `POST .../queue/{message}/steer` `{all}`: a waiting message, or every one
/// from it on, into the running answer. In a chat that is free it is asked.
pub async fn steer(
    app: &Arc<AppState>,
    caller: &Caller,
    conversation: i64,
    id: i64,
    body: &Map<String, Value>,
) -> Result<Value, Refusal> {
    let messages = chosen(app, caller, conversation, id, body).await?;
    let done = follow_up(app, caller, conversation, FollowUp::Steer, messages).await?;
    Ok(json!({
        "status": "success",
        "steered": done.steered,
        "held": done.held.map(Hold::as_str),
        "started": done.started,
        "data": done.waiting,
    }))
}

/// `POST .../queue/{message}/restart` `{all}`: stop the running answer and
/// ask the message, or every one from it on, in its place.
pub async fn restart(
    app: &Arc<AppState>,
    caller: &Caller,
    conversation: i64,
    id: i64,
    body: &Map<String, Value>,
) -> Result<Value, Refusal> {
    let messages = chosen(app, caller, conversation, id, body).await?;
    let done = follow_up(app, caller, conversation, FollowUp::Restart, messages).await?;
    Ok(json!({"status": "success", "started": done.started, "data": done.waiting}))
}

/// The waiting message `id`, or with `all` every one from it on.
async fn chosen(
    app: &Arc<AppState>,
    caller: &Caller,
    conversation: i64,
    id: i64,
    body: &Map<String, Value>,
) -> Result<Vec<Waiting>, Refusal> {
    owned(app, caller, conversation).await?;
    let all = body.get("all") == Some(&Value::Bool(true));
    let mut from: Vec<Waiting> = db(app, NOT_READ, move |c| store::list(c, conversation))
        .await?
        .into_iter()
        .filter(|m| !m.steering)
        .skip_while(|m| m.id != id)
        .collect();
    if from.is_empty() {
        return Err(Refusal::new(404, NO_LONGER_WAITING, None));
    }
    if !all {
        from.truncate(1);
    }
    Ok(from)
}

/// Keep a message in the list, checked as a question is.
async fn keep(
    app: &Arc<AppState>,
    caller: &Caller,
    chat: &Conversation,
    body: &Map<String, Value>,
) -> Result<Waiting, Refusal> {
    let conversation = chat.id;
    if request::surface_of(body).is_ok_and(|s| s == Surface::Chart) {
        chat.refuse_beside_chart()?;
    }
    let message = request::message_of(body)?;
    let options = options_of(caller, body)?;
    let files: Vec<Value> = request::files_of(app, body)
        .await?
        .iter()
        .map(|f| json!({"name": f.name, "kind": f.kind.as_str()}))
        .collect();
    let attachments = body
        .get("attachments")
        .filter(|_| !files.is_empty())
        .cloned();
    let (user, now) = (caller.user.clone(), app.now());
    let kept = db(app, NOT_SAVED, move |c| {
        store::keep(
            c,
            &NewWaiting {
                conversation_id: conversation,
                user_id: &user,
                content: &message,
                options: &options,
                files: &files,
                attachments: attachments.as_ref(),
            },
            now,
        )
    })
    .await?;
    match kept {
        Kept::Waits(message) => Ok(message),
        Kept::Full => Err(Refusal::new(409, QUEUE_FULL, None)),
        Kept::NoChat => Err(Refusal::new(404, build::CONVERSATION_GONE, None)),
    }
}

/// The switches a message is sent with, kept as the chat request names them,
/// and the chat app its `caller` wrote from, which no request names. The model
/// is not one: the chat's own answers when the message is asked.
fn options_of(caller: &Caller, body: &Map<String, Value>) -> Result<Map<String, Value>, Refusal> {
    let surface = match request::surface_of(body) {
        Ok(Surface::Chart) => Surface::Chart,
        _ => Surface::Chat,
    };
    let mut options = Map::new();
    options.insert(
        "trading_enabled".into(),
        json!(request::trading_asked(body)),
    );
    options.insert("surface".into(), json!(surface.as_str()));
    options.insert("web_search".into(), json!(request::web_search_of(body)));
    if let Some(effort) = request::effort_of(body)? {
        options.insert("reasoning_effort".into(), json!(effort));
    }
    let chart = body.get(admission::CHART).filter(|c| c.is_object());
    if let Some(chart) = chart.filter(|_| surface == Surface::Chart) {
        options.insert(admission::CHART.into(), chart.clone());
    }
    if let Some(account) = &caller.app {
        options.insert(CHAT_APP.into(), account.to_json());
    }
    Ok(options)
}

/// Make `session` the sender of these messages; false when it has ended.
/// Asked after they are its own, so either this sees the end or the end
/// takes them away again.
fn own(app: &AppState, conversation: i64, ids: &[i64], session: &str) -> bool {
    let senders = app.agent.follow_ups();
    senders.own(conversation, ids, session);
    let signed_in = crate::session::is_signed_in(app, session);
    if !signed_in {
        senders.forget(conversation, ids);
    }
    signed_in
}

/// The one way every follow-up takes: into the answer, after it or in its
/// place. Messages that cannot go in keep their place, and are asked at once
/// when the chat is free by now.
async fn follow_up(
    app: &Arc<AppState>,
    caller: &Caller,
    conversation: i64,
    choice: FollowUp,
    messages: Vec<Waiting>,
) -> Result<Outcome, Refusal> {
    let senders = app.agent.follow_ups();
    // Not beside a start: one of these may be the question that is starting,
    // and its answer is not stopped for it.
    let starting = senders.one_start(conversation).await;
    let (steered, held) = send_on(app, caller, conversation, choice, &messages).await?;
    drop(starting);
    let started = !steered && start_next(app, conversation).await;
    events::queue_changed(app, conversation);
    Ok(Outcome {
        steered,
        held,
        started,
        waiting: shown(app, conversation).await?,
    })
}

/// Decide where messages go and send them there: whether the answer took
/// them, else why they wait.
async fn send_on(
    app: &Arc<AppState>,
    caller: &Caller,
    conversation: i64,
    choice: FollowUp,
    messages: &[Waiting],
) -> Result<(bool, Option<Hold>), Refusal> {
    let ids: Vec<i64> = messages.iter().map(|m| m.id).collect();
    if !own(app, conversation, &ids, &caller.session) {
        return Err(chat::signed_out());
    }
    let (now, user) = (app.now(), caller.user.clone());
    let (awaits_trader, bot) = db(app, NOT_READ, move |c| {
        Ok((
            conversations::awaits_trader(c, conversation, now)?,
            bot_of(c, conversation, &user)?,
        ))
    })
    .await?;
    let running = app.agent.runs().running(conversation);
    let now = match &running {
        Some(turn) => Situation::Answering(
            bot.and_then(|bot| turn.steering().takes(bot))
                .filter(|_| !turn.is_settling()),
        ),
        None if awaits_trader => Situation::WaitsForTrader,
        None => Situation::Free,
    };
    let (goes_in, held) = match admit(choice, now, messages) {
        Admission::Steer => (true, None),
        Admission::Wait(held) => (false, held),
    };
    let noted = ids.clone();
    let still_wait = db(app, NOT_SAVED, move |c| {
        store::hold(c, conversation, &noted, held.map(Hold::as_str))
    })
    .await?;
    if still_wait == 0 {
        app.agent.follow_ups().forget(conversation, &ids);
        return Err(Refusal::new(404, NO_LONGER_WAITING, None));
    }
    if goes_in {
        return Ok((hand_over(app, caller, conversation, messages).await?, None));
    }
    if let Some(turn) = running.filter(|_| held == Some(Hold::Restart)) {
        // Only a session that started or follows the answer stops it
        // (D-015); sent from another, the message goes first after it.
        app.agent.runs().cancel(turn.run_id(), &caller.session);
    }
    Ok((false, held))
}

/// The bot a chat belongs to now, for an answer that is to take a message in;
/// none when that one is archived or cannot be read, and the message waits for
/// the start that says so.
fn bot_of(conn: &Connection, conversation: i64, user: &str) -> Stored<Option<Option<i64>>> {
    let Some(chat) = conversations::get_conversation(conn, conversation, user)? else {
        return Ok(None);
    };
    Ok(match bots::get(conn, chat.bot_id, user) {
        Ok(Some(bot)) if !bot.archived => Some(bot.id),
        _ => None,
    })
}

/// Hand messages to the running answer as one; whether it takes them. They
/// stay in the list until it has.
async fn hand_over(
    app: &Arc<AppState>,
    caller: &Caller,
    conversation: i64,
    messages: &[Waiting],
) -> Result<bool, Refusal> {
    let ids: Vec<i64> = messages.iter().map(|m| m.id).collect();
    let marking = ids.clone();
    let marked = db(app, NOT_SAVED, move |c| {
        store::mark_steering(c, conversation, &marking)
    })
    .await?;
    if !marked {
        return Ok(false);
    }
    let words = admission::as_one(messages);
    let message = Steered {
        ids: ids.clone(),
        // The chart it was sent beside: the trader may have moved on since.
        told: with_turn_context(
            &words,
            None,
            &chart_context_lines(admission::newest_chart(messages)),
        ),
        words,
        session: caller.session.clone(),
    };
    let signed_in = || crate::session::is_signed_in(app, &caller.session);
    let taken = app.agent.runs().steer(conversation, message, &signed_in);
    if !taken {
        db(app, NOT_SAVED, move |c| {
            store::unmark_steering(c, conversation, Some(&ids))
        })
        .await?;
    }
    Ok(taken)
}

/// A chat is free for its next question ([`crate::agent::run::registry`]):
/// what its answer was handed and did not take in waits again, and the next
/// waiting question starts.
pub fn chat_is_free(app: &Arc<AppState>, conversation: i64) {
    if app.shutdown.is_cancelled() {
        return;
    }
    let me = app.clone();
    app.spawn(async move {
        let back = db(&me, NOT_SAVED, move |c| {
            store::unmark_steering(c, conversation, None)
        })
        .await;
        if back.is_ok_and(|n| n > 0) {
            events::queue_changed(&me, conversation);
        }
        start_waiting(&me, conversation).await;
    });
}

/// A bot was deleted: what it left waiting has no sender any more, and the
/// pages read why.
pub fn bot_deleted(app: &AppState, left: &[Left]) {
    for (i, m) in left.iter().enumerate() {
        app.agent.follow_ups().forget(m.conversation, &[m.message]);
        if left[..i].iter().all(|o| o.conversation != m.conversation) {
            events::queue_changed(app, m.conversation);
        }
    }
}

/// [`start_waiting`] as a task of the app: a page that leaves meanwhile does
/// not cut a start short.
async fn start_next(app: &Arc<AppState>, conversation: i64) -> bool {
    let (tell, told) = tokio::sync::oneshot::channel();
    let me = app.clone();
    app.spawn(async move {
        let _ = tell.send(start_waiting(&me, conversation).await);
    });
    told.await.unwrap_or(false)
}

/// Ask what waits in a chat next, if it is free; whether a question started.
/// Each message is tried once: starting takes its sender away, and only a
/// question that came first gives it back.
async fn start_waiting(app: &Arc<AppState>, conversation: i64) -> bool {
    let senders = app.agent.follow_ups();
    let _turn = senders.one_start(conversation).await;
    while let Some(mut next) = next(app, conversation).await {
        let started = match bridge::may_start(app, &next.caller, &mut next.body).await {
            Ok(()) => chat::start(app, &next.caller, &next.body, &next.ids).await,
            Err(refused) => Err(refused),
        };
        match started {
            Ok(Streaming { frames, .. }) => {
                bridge::waiting_started(app, &next.caller, frames).await;
                events::queue_changed(app, conversation);
                return true;
            }
            Err(r) if chat::is_still_answering(&r) => {
                own(app, conversation, &next.ids, &next.caller.session);
            }
            Err(r) => not_started(app, conversation, next.ids, &r).await,
        }
    }
    false
}

/// A question the waiting messages make.
struct Next {
    caller: Caller,
    ids: Vec<i64>,
    body: Map<String, Value>,
}

/// What a chat's list holds for its next question.
enum Found {
    Question(Box<Next>),
    Nothing,
    /// A card waits for the trader; whether the list says so only now.
    WaitsForTrader(bool),
}

/// The chat's next question, its sender taken; none while it answers, while
/// a card in it waits for the trader, and when nobody signed in has sent any.
async fn next(app: &Arc<AppState>, conversation: i64) -> Option<Next> {
    if app.agent.runs().is_running(conversation) {
        return None;
    }
    let senders = app.agent.follow_ups().of(conversation);
    if senders.is_empty() {
        return None;
    }
    let now = app.now();
    let found = db(app, NOT_READ, move |c| {
        if !conversations::awaits_trader(c, conversation, now)? {
            return question(c, conversation, &senders);
        }
        store::hold_for_trader(c, conversation).map(Found::WaitsForTrader)
    })
    .await
    .ok()?;
    match found {
        Found::Question(next) => app
            .agent
            .follow_ups()
            .take(conversation, &next.ids, &next.caller.session)
            .then_some(*next),
        Found::Nothing => None,
        Found::WaitsForTrader(news) => {
            if news {
                events::queue_changed(app, conversation);
            }
            None
        }
    }
}

/// The messages that are asked next, as the request that asks them.
fn question(conn: &Connection, conversation: i64, senders: &HashMap<i64, String>) -> Stored<Found> {
    let mut waiting = store::list(conn, conversation)?;
    waiting.retain(|m| !m.steering && m.reason.is_none() && senders.contains_key(&m.id));
    let mut group = admission::next_question(&waiting);
    let Some((first, session)) = group
        .first()
        .and_then(|m| Some((m.clone(), senders.get(&m.id)?.clone())))
    else {
        return Ok(Found::Nothing);
    };
    group.retain(|m| senders.get(&m.id) == Some(&session));
    let mut body = first.options;
    let app = body.remove(CHAT_APP).and_then(|v| Account::from_json(&v));
    if let Some(chart) = admission::newest_chart(&group) {
        body.insert(admission::CHART.into(), chart.clone());
    }
    if !first.files.is_empty() {
        // Asked alone, so these are all of its files.
        let files = store::attachments(conn, first.id)?;
        body.insert("attachments".into(), files.unwrap_or_default());
    }
    body.insert("message".into(), json!(admission::as_one(&group)));
    body.insert("conversation_id".into(), json!(conversation));
    Ok(Found::Question(Box::new(Next {
        caller: Caller {
            user: first.user_id,
            session,
            app,
        },
        ids: group.iter().map(|m| m.id).collect(),
        body,
    })))
}

/// A waiting question was refused: it stays, with the reason.
async fn not_started(app: &Arc<AppState>, conversation: i64, ids: Vec<i64>, why: &Refusal) {
    tracing::warn!(
        "A waiting question in conversation {} could not start ({})",
        conversation,
        why.status
    );
    // A session that ended has no reason to read: the list says that the
    // message waits for the trader.
    let reason = (why.status != 401).then(|| why.message().to_string());
    // The store's own failure is logged; the message waits either way.
    let _ = db(app, NOT_SAVED, move |c| {
        store::refused(c, conversation, &ids, reason.as_deref())
    })
    .await;
    events::queue_changed(app, conversation);
}

#[cfg(test)]
mod tests;
