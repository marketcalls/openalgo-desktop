//! The chat service behind `/agent/api/chat/*` (the web's
//! `blueprints/agent.py` chat routes, which the desktop keeps thin).
//!
//! Everything that can fail as an HTTP error happens before the stream
//! opens: the stream slot, the setup gate, the request's fields, the
//! conversation, the model. Then the turn runs as a task the app owns,
//! which writes the answer's tape, and the route follows it. A chat answers
//! one question at a time; its answer goes on when the page is left, and
//! [`follow`] reads it again from any page (web openalgo#2604, #2749).
//!
//! - [`request`]: the request's fields; [`build`]: one run's tools, prompt
//!   and history; [`approval`]: what a paused run was asked, and its claim; [`operator_history`]: the trader's earlier messages the
//!   web tools may take words from; [`start`] and [`resume`]: a new turn
//!   and an approval.

pub mod approval;
pub mod build;
pub mod operator_history;
pub mod request;

use crate::agent::attachments;
use crate::agent::bots;
use crate::agent::chat_apps::store::Account;
use crate::agent::contract::frames::WireId;
use crate::agent::contract::tool::Surface;
use crate::agent::data::drawn::tables_drawn;
use crate::agent::long_chats;
use crate::agent::prompts::turn_context;
use crate::agent::run::output::FrameOut;
use crate::agent::run::registry::{Answering, Ask, NotBegun, SignedOut};
use crate::agent::run::tape::Follower;
use crate::agent::run::{self, PausedState, Resume, RunSpec, Start};
use crate::agent::stream::{Slot, STREAMS_BUSY_MESSAGE};
use crate::agent::unattended::{self, line, Opening, TurnEnd};
use crate::state::AppState;
use build::{RunParts, Turnkey};
use chrono::{DateTime, Utc};
use genai::chat::{Binary, ChatMessage, ContentPart, MessageContent};
use serde_json::{json, Map, Value};

pub use crate::agent::reply::{Refusal, NOT_FOUND};
use std::sync::Arc;

/// Who is asking: the signed-in user and the browser session, or the app's own
/// session ([`crate::session::of_the_app`]).
#[derive(Debug, Clone)]
pub struct Caller {
    pub user: String,
    pub session: String,
    /// The paired account they wrote from, where it was a chat app and no page.
    /// Only [`crate::agent::chat_apps`] sets it; no request names one.
    pub app: Option<Account>,
}

impl Caller {
    /// Whether they wrote where others read along: what is there is not taken
    /// for the trader's own word.
    fn among_others(&self) -> bool {
        self.app.as_ref().is_some_and(|there| !there.is_private())
    }
}

/// An answer the route streams: its frames, and the slot of a page that
/// follows it again.
pub struct Streaming {
    pub frames: Follower,
    pub slot: Option<Slot>,
}

/// What a chat that is still answering tells an approval, an edit and a
/// spoken question (409, kind `busy`). Any other message goes into the
/// answer or waits for its end ([`crate::agent::follow_ups`]).
pub const STILL_ANSWERING: &str = "A reply is still running in this conversation. Wait for it to finish, or stop it, then send this again.";

/// Whether a question was refused only because its chat answers, or waits
/// for an approval.
pub(crate) fn is_still_answering(r: &Refusal) -> bool {
    r.status == 409 && r.body["kind"] == "busy"
}

pub(crate) fn still_answering() -> Refusal {
    Refusal::new(409, STILL_ANSWERING, Some(json!({"kind": "busy"})))
}

/// A request whose session ended while it was being checked, answered as
/// every route answers a signed-out browser.
pub(crate) fn signed_out() -> Refusal {
    Refusal::new(401, "Not authenticated", None)
}

pub(crate) fn no_slot() -> Refusal {
    Refusal::new(429, STREAMS_BUSY_MESSAGE, Some(json!({"kind": "busy"})))
}

/// Hold a conversation for one answer (or an edit of its messages).
pub(crate) async fn hold(
    app: &AppState,
    caller: &Caller,
    conversation: i64,
    run_id: &str,
    surface: Surface,
) -> Result<Answering, Refusal> {
    let ask = Ask {
        conversation,
        run_id,
        session: &caller.session,
        signed_in: &|| crate::session::is_signed_in(app, &caller.session),
        goes_on: surface != Surface::Voice,
    };
    app.agent.runs().begin(ask).await.map_err(|e| match e {
        NotBegun::Busy => still_answering(),
        NotBegun::SignedOut => signed_out(),
    })
}

/// Hold the run's conversation, then build the run; a new question first
/// waits for a summary of its chat being written. Refused when the session
/// ended meanwhile, so its approval is not taken up: the card stays, for
/// whoever signs in next.
async fn hold_and_build(
    app: &Arc<AppState>,
    key: Turnkey,
) -> Result<(Answering, RunParts), Refusal> {
    let answering = hold(
        app,
        &key.caller,
        key.conversation.id,
        &key.run_id,
        key.surface,
    )
    .await?;
    let cancel = answering.turn().cancel_token();
    if !key.resuming {
        long_chats::wait(app, key.conversation.id, &cancel).await;
    }
    let parts = build::run_parts(app, key, cancel).await;
    if answering.turn().starter_signed_out() {
        return Err(signed_out());
    }
    Ok((answering, parts?))
}

/// Who asks a new turn of a conversation.
enum Asks<'a> {
    /// The trader: a question typed now, or the messages of its list with
    /// these ids, as one.
    Trader(&'a [i64]),
    /// OpenAlgo itself ([`crate::agent::unattended`]).
    Itself(&'a Opening),
}

/// What a turn holds its place among the answers with: dropping it makes
/// room for another.
type Room = Box<dyn Send>;

/// One turn of a conversation: a question typed now, or the messages
/// `waiting` of its list as one (`POST /agent/api/chat/stream` and
/// [`crate::agent::follow_ups`]).
pub async fn start(
    app: &Arc<AppState>,
    caller: &Caller,
    body: &Map<String, Value>,
    waiting: &[i64],
) -> Result<Streaming, Refusal> {
    let slot = app.agent.slots().admit().ok_or_else(no_slot)?;
    let asked = ask(app, caller, body, Asks::Trader(waiting), Box::new(slot));
    Ok(asked.await?.1)
}

/// One turn OpenAlgo starts itself, in its own `slot`; the run's id. Its
/// chat may have no page: nobody follows its frames until one opens.
pub(crate) async fn start_unattended(
    app: &Arc<AppState>,
    caller: &Caller,
    body: &Map<String, Value>,
    opening: &Opening,
    slot: line::Slot,
) -> Result<String, Refusal> {
    let asked = ask(app, caller, body, Asks::Itself(opening), Box::new(slot));
    Ok(asked.await?.0)
}

/// The trader's words a turn runs with: its message, or, where OpenAlgo asks
/// itself, what it was set with, else the last the trader typed in the chat.
async fn operator_words(
    app: &Arc<AppState>,
    asks: &Asks<'_>,
    message: &str,
) -> Result<String, Refusal> {
    match asks {
        Asks::Trader(_) => Ok(message.to_string()),
        Asks::Itself(Opening {
            search_words: Some(words),
            ..
        }) => Ok(words.clone()),
        Asks::Itself(opening) => build::last_typed(app, opening.conversation).await,
    }
}

/// Ask one turn: its run's id, and its frames.
async fn ask(
    app: &Arc<AppState>,
    caller: &Caller,
    body: &Map<String, Value>,
    asks: Asks<'_>,
    room: Room,
) -> Result<(String, Streaming), Refusal> {
    let asked_at = app.now();
    let api_key = build::preconditions(app).await?;
    let message = request::message_of(body)?;
    let surface = request::surface_of(body)?;
    let effort = request::effort_of(body)?;
    let files = request::files_of(app, body).await?;
    let web_search = request::web_search_of(body);
    let model_id = build::model_id_of(body)?;
    let (conversation, opened_here) =
        build::conversation_for(app, caller, body, &message, surface).await?;
    let run_id = uuid::Uuid::new_v4().to_string();
    let key = Turnkey {
        caller: caller.clone(),
        run_id: run_id.clone(),
        conversation: conversation.clone(),
        surface,
        api_key,
        operator_message: operator_words(app, &asks, &message).await?,
        question: message.clone(),
        started_for: match &asks {
            Asks::Trader(_) => None,
            Asks::Itself(opening) => Some(opening.started_for),
        },
        alone: match &asks {
            Asks::Trader(_) => None,
            Asks::Itself(opening) => opening.alone.clone(),
        },
        trading_asked: request::trading_asked(body),
        chat_app: caller.app.is_some(),
        among_others: caller.among_others(),
        web_search,
        chart_context: request::chart_context_of(body),
        model_id,
        effort: effort.clone(),
        files: attachments::Carried::by(&files),
        resuming: false,
        asked_at,
    };
    let (answering, parts) = match hold_and_build(app, key).await {
        Ok(held) => held,
        Err(r) => {
            if opened_here {
                build::discard_conversation(app, conversation.id, &caller.user).await;
            }
            return Err(r);
        }
    };
    let notices = request::run_options_notice(
        effort.as_deref(),
        web_search,
        attachments::stored_metadata(&files),
        caller.among_others(),
    );
    build::keep_first_model(app, conversation.id, model_id, parts.bot_model).await;
    let user_row = match &asks {
        Asks::Trader([]) => {
            build::store_user_message(app, conversation.id, &message, notices).await?
        }
        Asks::Trader(ids) => {
            Some(build::ask_waiting(app, conversation.id, ids, &message, notices).await?)
        }
        Asks::Itself(opening) => Some(build::store_opening(app, opening, notices).await?),
    };
    let chart = turn_context::chart_context_lines(body.get("chart_context"));
    let input = model_input(&message, &files, asked_at, &chart);
    let streaming = launch(
        app,
        caller,
        parts,
        user_row.map(WireId::Number).unwrap_or_default(),
        Start::Fresh(input),
        Held {
            _room: room,
            answering,
        },
    );
    Ok((run_id, streaming))
}

/// What the model reads for the turn: the message, the text files and
/// documents wrapped as attachments after it, when it was sent and the `chart`
/// it was sent beside, and the images and PDFs beside it. Only the run keeps
/// it: the trader's message is stored as it was typed.
fn model_input(
    message: &str,
    files: &[attachments::Attachment],
    sent_at: DateTime<Utc>,
    chart: &[String],
) -> ChatMessage {
    let block = attachments::prompt_block(files);
    let text = if block.is_empty() {
        message.to_string()
    } else {
        format!("{}\n\n{}", message, block)
    };
    let text = turn_context::with_turn_context(&text, Some(sent_at), chart);
    let mut parts = vec![ContentPart::Text(text)];
    for f in files.iter().filter(|f| f.kind.is_media()) {
        use base64::Engine;
        let b64 = base64::engine::general_purpose::STANDARD.encode(&f.data);
        parts.push(ContentPart::Binary(Binary::from_base64(
            f.mime.clone(),
            b64,
            Some(f.name.clone()),
        )));
    }
    ChatMessage::user(MessageContent::from_parts(parts))
}

/// What a turn holds until its answer is stored, and gives back when it is
/// dropped. The room goes first, so a page that sees the answer end finds
/// room for the next one.
struct Held {
    _room: Room,
    answering: Answering,
}

/// Spawn the turn as a task the app owns; the route follows its frames.
fn launch(
    app: &Arc<AppState>,
    caller: &Caller,
    parts: RunParts,
    user_message_id: WireId,
    start: Start,
    held: Held,
) -> Streaming {
    let RunParts {
        ctx,
        model,
        quick,
        effort,
        system_prompt,
        tools,
        history,
        client,
        bot_model: _,
        told_first,
        model_id,
        switches,
        asked_under,
    } = parts;
    let started = ctx.unattended.map(|s| (s, ctx.run_id.clone()));
    // Nothing is noticed after an answer nobody asked for: the trader said
    // nothing in it.
    let noticed = match started {
        None => bots::notice::Chat::of(&ctx, model_id),
        Some(_) => None,
    };
    let turn = held.answering.turn().clone();
    // Followed before it runs: a spoken answer nobody follows stops.
    let frames = turn.follow(0, &caller.session);
    let bot = ctx.scope.bot_id;
    let spec = RunSpec {
        ctx,
        model,
        quick,
        effort,
        system_prompt,
        tools,
        history,
        user_message_id,
        start,
        asked_under,
    };
    if let Some(switches) = switches {
        turn.steering().open(switches, bot);
    }
    held.answering.started();
    let conversation = turn.conversation;
    let mut out = FrameOut::new(app.clone(), turn);
    for frame in told_first {
        out.send(frame);
    }
    let (me, caller) = (app.clone(), caller.clone());
    app.spawn(async move {
        let came = run::drive(spec, client, out).await;
        if let Some((started_for, run_id)) = started {
            let drawn = came.drawn;
            let tables = me.blocking(move |_| Ok(tables_drawn(&drawn))).await;
            let end = TurnEnd {
                started_for,
                user: caller.user.clone(),
                conversation,
                run_id,
                ended: came.ended,
                answer: came.answer,
                tables: tables.unwrap_or_else(|e| {
                    tracing::error!("What an answer drew could not be told as text: {}", e);
                    Vec::new()
                }),
            };
            unattended::ended(&me, &end).await;
        }
        // Before the chat is free: what waits in it reads the summary.
        long_chats::after_turn(&me, &caller, conversation, model_id).await;
        let pass = noticed.and_then(|chat| bots::notice::begin(&me, &caller, chat));
        drop(held);
        // The chat is free: noticing holds up no question.
        if let Some(pass) = pass {
            pass.run().await;
        }
    });
    Streaming { frames, slot: None }
}

/// `POST /agent/api/conversations/{id}/live` `{after}`: follow the answer
/// being written in a conversation, from frame `after` on: for a page that
/// reloaded, or came back, while it ran. `None` when nothing is running
/// there and nothing has just ended, so the stored messages are the whole
/// conversation. It reads only: nothing is started, resumed or approved.
pub async fn follow(
    app: &Arc<AppState>,
    caller: &Caller,
    conversation_id: i64,
    body: &Map<String, Value>,
) -> Result<Option<Streaming>, Refusal> {
    build::owned_conversation(app, conversation_id, &caller.user)
        .await?
        .ok_or_else(|| Refusal::new(404, NOT_FOUND, None))?;
    let after = match body.get("after") {
        None => 0,
        Some(v) => v
            .as_u64()
            .and_then(|n| usize::try_from(n).ok())
            .ok_or_else(|| Refusal::bad_request("after must be a whole number"))?,
    };
    let runs = app.agent.runs();
    if !runs.is_readable(conversation_id) {
        return Ok(None);
    }
    let slot = app.agent.slots().admit_follower().ok_or_else(no_slot)?;
    let signed_in = || crate::session::is_signed_in(app, &caller.session);
    let frames = runs
        .follow(conversation_id, after, &caller.session, &signed_in)
        .map_err(|SignedOut| signed_out())?;
    Ok(frames.map(|frames| Streaming {
        frames,
        slot: Some(slot),
    }))
}

/// The run a request names.
fn run_id_of(named: &str) -> Result<String, Refusal> {
    let run_id = named.trim();
    if run_id.is_empty() {
        return Err(Refusal::bad_request("A run_id is required"));
    }
    Ok(run_id.to_string())
}

/// The session of the run to resume: the one named, else its chat's.
fn session_of(
    body: &Map<String, Value>,
    conversation: &crate::agent::conversations::store::Conversation,
) -> Result<String, Refusal> {
    Some(request::text_of(body, "session_id").trim().to_string())
        .filter(|s| !s.is_empty())
        .or_else(|| conversation.session_id.clone())
        .ok_or_else(|| Refusal::bad_request("A session_id is required to resume a paused run"))
}

/// `POST /agent/api/chat/confirm`, and an approval given in the Inbox or from
/// a chat app, which says what it is for (`only`): resume a paused run with
/// the trader's decisions.
pub async fn resume(
    app: &Arc<AppState>,
    caller: &Caller,
    body: Map<String, Value>,
    only: Option<approval::Only>,
) -> Result<Streaming, Refusal> {
    let asked_at = app.now();
    let slot = app.agent.slots().admit().ok_or_else(no_slot)?;
    let api_key = build::preconditions(app).await?;
    let run_id = run_id_of(&request::text_of(&body, "run_id"))?;
    let conversation_id = build::whole_number(body.get("conversation_id"))
        .ok_or_else(|| Refusal::bad_request("conversation_id must be a whole number"))?;
    let mut conversation = build::owned_conversation(app, conversation_id, &caller.user)
        .await?
        .ok_or_else(|| Refusal::new(404, NOT_FOUND, None))?;
    let session_id = session_of(&body, &conversation)?;
    let (decisions, names) = request::decisions_of(body.get("decisions"))?;
    if decisions.is_empty() {
        return Err(Refusal::bad_request("At least one decision is required"));
    }
    let note = request::note_of(&body);
    let here = request::surface_of(&body)?;
    if here == Surface::Chart {
        conversation.refuse_beside_chart()?;
    }
    let effort = request::effort_of(&body)?;
    let asked = approval::words_of_run(app, conversation.id, &run_id, &caller.user).await;
    let surface = asked.goes_on(here);
    let (stored_effort, stored_web) = request::run_options_of(&asked.options);
    let model_id = build::model_id_of(&body)?;
    conversation.session_id = Some(session_id);
    let key = Turnkey {
        caller: caller.clone(),
        run_id: run_id.clone(),
        conversation,
        surface,
        api_key,
        question: String::new(),
        operator_message: asked.words,
        // What its run was started for is kept with it.
        started_for: None,
        // The trader is here: every order from now on is theirs to approve.
        alone: None,
        trading_asked: request::trading_asked(&body),
        chat_app: caller.app.is_some(),
        among_others: caller.among_others(),
        // The narrower of the stored switch and this request's.
        web_search: stored_web && request::web_search_of(&body),
        chart_context: request::chart_context_of(&body),
        model_id,
        effort: effort.or(stored_effort),
        files: attachments::Carried::default(),
        resuming: true,
        asked_at,
    };
    // Before the pause is claimed: a chat that is still answering refuses
    // the approval, and the card can be approved again.
    let (answering, parts) = match hold_and_build(app, key).await {
        Ok(held) => held,
        Err(r) => return Err(approval::busy_or_over(app, &run_id, r).await),
    };
    let of = approval::ApprovalOf {
        run_id: run_id.clone(),
        user: caller.user.clone(),
        conversation_id,
        only,
    };
    let (paused, messages) = approval::claim(app, of, &decisions).await?;
    // Answered here, so a spoken yes can no longer approve it.
    app.agent.voice().windows.forget(&run_id);
    approval::record_decisions(
        app,
        caller,
        &parts.ctx,
        &paused,
        &decisions,
        &names,
        note.as_deref(),
    )
    .await;
    let user_message_id = paused.user_message_id.clone();
    let start = Start::Resume(Box::new(Resume {
        decisions,
        note,
        paused,
        messages,
    }));
    Ok(launch(
        app,
        caller,
        parts,
        user_message_id,
        start,
        Held {
            _room: Box::new(slot),
            answering,
        },
    ))
}

/// `POST /agent/api/chat/{run_id}/cancel`: stop a running turn. Best
/// effort; a run that already ended or is not this session's answers the
/// same (D-015: only a session that started or follows it stops it).
pub fn cancel(app: &AppState, caller: &Caller, run_id: &str) -> Result<Value, Refusal> {
    let run_id = run_id_of(run_id)?;
    app.agent.runs().cancel(&run_id, &caller.session);
    tracing::info!("Agent run {} cancelled by {}", run_id, caller.user);
    Ok(json!({"status": "success", "message": "Cancellation requested", "run_id": run_id}))
}

/// The paused state a resume claimed, ready for the run.
pub(crate) fn paused_state(pending: &str) -> Option<PausedState> {
    serde_json::from_str(pending).ok()
}

#[cfg(test)]
mod prompt_cache_tests;
#[cfg(test)]
pub(crate) mod tests;
