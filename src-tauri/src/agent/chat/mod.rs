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
//!   and history; [`operator_history`]: the trader's earlier messages the
//!   web tools may take words from; [`start`] and [`resume`]: a new turn
//!   and an approval.

pub mod build;
pub mod operator_history;
pub mod request;

use crate::agent::attachments;
use crate::agent::contract::frames::{Frame, NoticeLevel, WireId};
use crate::agent::contract::tool::Surface;
use crate::agent::conversations::store;
use crate::agent::long_chats;
use crate::agent::run::output::FrameOut;
use crate::agent::run::registry::{Answering, Ask, NotBegun, SignedOut};
use crate::agent::run::tape::Follower;
use crate::agent::run::{self, PausedState, Resume, RunSpec, Start};
use crate::agent::stream::{Slot, STREAMS_BUSY_MESSAGE};
use crate::state::AppState;
use build::{RunParts, Turnkey};
use genai::chat::{Binary, ChatMessage, ContentPart, MessageContent};
use serde_json::{json, Map, Value};

pub use crate::agent::reply::{Refusal, NOT_FOUND};
use std::sync::Arc;

/// Who is asking: the signed-in user and the browser session.
#[derive(Debug, Clone)]
pub struct Caller {
    pub user: String,
    pub session: String,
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

/// One turn of a conversation: a question typed now, or the messages
/// `waiting` of its list as one (`POST /agent/api/chat/stream` and
/// [`crate::agent::follow_ups`]).
pub async fn start(
    app: &Arc<AppState>,
    caller: &Caller,
    body: &Map<String, Value>,
    waiting: &[i64],
) -> Result<Streaming, Refusal> {
    let asked_at = app.now();
    let slot = app.agent.slots().admit().ok_or_else(no_slot)?;
    let api_key = build::preconditions(app).await?;
    let message = request::message_of(body)?;
    let surface = request::surface_of(body)?;
    let effort = request::effort_of(body)?;
    let files = attachments::parse_attachments(body.get("attachments"))
        .map_err(|e| Refusal::new(400, e.0, Some(json!({"kind": "input"}))))?;
    let web_search = request::web_search_of(body);
    let model_id = build::model_id_of(body)?;
    let (conversation, opened_here) =
        build::conversation_for(app, caller, body, &message, surface).await?;
    let lines = request::runtime_lines(body.get("chart_context"));
    let key = Turnkey {
        caller: caller.clone(),
        run_id: uuid::Uuid::new_v4().to_string(),
        conversation: conversation.clone(),
        surface,
        api_key,
        operator_message: message.clone(),
        trading_asked: request::trading_asked(body),
        web_search,
        chart_context: body
            .get("chart_context")
            .and_then(Value::as_object)
            .cloned(),
        runtime_lines: lines.clone(),
        model_id: build::model_of_turn(&conversation, model_id),
        effort: effort.clone(),
        require_vision: attachments::has_image(&files),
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
        &lines,
        web_search,
        attachments::stored_metadata(&files),
    );
    build::keep_first_model(app, conversation.id, model_id).await;
    let user_row = match waiting {
        [] => build::store_user_message(app, conversation.id, &message, notices).await?,
        ids => Some(build::ask_waiting(app, conversation.id, ids, &message, notices).await?),
    };
    let input = model_input(&message, &files);
    Ok(launch(
        app,
        caller,
        parts,
        user_row.map(WireId::Number).unwrap_or_default(),
        Start::Fresh(input),
        Held {
            _slot: slot,
            answering,
        },
    ))
}

/// What the model reads for the turn: the message, the text files wrapped
/// as attachments after it, and the images beside it.
fn model_input(message: &str, files: &[attachments::Attachment]) -> ChatMessage {
    let block = attachments::prompt_block(files);
    let text = if block.is_empty() {
        message.to_string()
    } else {
        format!("{}\n\n{}", message, block)
    };
    let mut parts = vec![ContentPart::Text(text)];
    for f in files.iter().filter(|f| f.kind == attachments::Kind::Image) {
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
/// dropped. The slot goes first, so a page that sees the answer end finds
/// room for the next one.
struct Held {
    _slot: Slot,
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
        effort,
        system_prompt,
        tools,
        history,
        client,
        notice,
        summary,
        model_id,
        switches,
    } = parts;
    let surface = ctx.surface;
    let turn = held.answering.turn().clone();
    // Followed before it runs: a spoken answer nobody follows stops.
    let frames = turn.follow(0, &caller.session);
    let spec = RunSpec {
        ctx,
        model,
        effort,
        system_prompt,
        tools,
        history,
        user_message_id,
        start,
    };
    if surface != Surface::Voice {
        turn.steering().open(switches);
    }
    held.answering.started();
    if let Some(summary) = summary {
        turn.push(&Frame::Compaction {
            by: summary.by,
            message_id: WireId::Number(summary.id),
            summary: summary.text,
        });
    }
    if let Some(message) = notice {
        turn.push(&Frame::Notice {
            level: NoticeLevel::Warning,
            message,
        });
    }
    let (me, caller) = (app.clone(), caller.clone());
    app.spawn(async move {
        let conversation = turn.conversation;
        run::drive(spec, client, FrameOut::new(me.clone(), turn)).await;
        // Before the chat is free: what waits in it reads the summary.
        long_chats::after_turn(&me, &caller, conversation, model_id).await;
        drop(held);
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

/// `POST /agent/api/chat/confirm`: resume a paused run with the trader's
/// decisions.
pub async fn resume(
    app: &Arc<AppState>,
    caller: &Caller,
    body: Map<String, Value>,
) -> Result<Streaming, Refusal> {
    let asked_at = app.now();
    let slot = app.agent.slots().admit().ok_or_else(no_slot)?;
    let api_key = build::preconditions(app).await?;
    let run_id = request::text_of(&body, "run_id").trim().to_string();
    if run_id.is_empty() {
        return Err(Refusal::bad_request("A run_id is required"));
    }
    let conversation_id = build::whole_number(body.get("conversation_id"))
        .ok_or_else(|| Refusal::bad_request("conversation_id must be a whole number"))?;
    let conversation = build::owned_conversation(app, conversation_id, &caller.user)
        .await?
        .ok_or_else(|| Refusal::new(404, NOT_FOUND, None))?;
    let session_id = Some(request::text_of(&body, "session_id").trim().to_string())
        .filter(|s| !s.is_empty())
        .or_else(|| conversation.session_id.clone())
        .ok_or_else(|| Refusal::bad_request("A session_id is required to resume a paused run"))?;
    let (decisions, names) = request::decisions_of(body.get("decisions"))?;
    if decisions.is_empty() {
        return Err(Refusal::bad_request("At least one decision is required"));
    }
    let note: Option<String> = Some(
        request::text_of(&body, "note")
            .trim()
            .chars()
            .take(500)
            .collect::<String>(),
    )
    .filter(|n| !n.is_empty());
    let surface = request::surface_of(&body)?;
    let effort = request::effort_of(&body)?;
    let asked = build::words_of_run(app, conversation.id, &run_id).await;
    let (stored_effort, stored_lines, stored_web) = request::run_options_of(&asked.options);
    let lines = Some(request::runtime_lines(body.get("chart_context")))
        .filter(|l| !l.is_empty())
        .unwrap_or(stored_lines);
    let model_id = build::model_of_turn(&conversation, build::model_id_of(&body)?);
    let mut conversation = conversation;
    conversation.session_id = Some(session_id);
    let key = Turnkey {
        caller: caller.clone(),
        run_id: run_id.clone(),
        conversation,
        surface,
        api_key,
        operator_message: asked.words,
        trading_asked: request::trading_asked(&body),
        // The narrower of the stored switch and this request's.
        web_search: stored_web && request::web_search_of(&body),
        chart_context: body
            .get("chart_context")
            .and_then(Value::as_object)
            .cloned(),
        runtime_lines: lines,
        model_id,
        effort: effort.or(stored_effort),
        require_vision: false,
        resuming: true,
        asked_at,
    };
    // Before the pause is claimed: a chat that is still answering refuses
    // the approval, and the card can be approved again.
    let (answering, parts) = hold_and_build(app, key).await?;
    let (paused, messages) = build::claim(app, &run_id, &caller.user, conversation_id).await?;
    // Answered here, so a spoken yes can no longer approve it.
    app.agent.voice().windows.forget(&run_id);
    build::record_decisions(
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
    let start = Start::Resume(Resume {
        decisions,
        note,
        paused,
        messages,
    });
    Ok(launch(
        app,
        caller,
        parts,
        user_message_id,
        start,
        Held {
            _slot: slot,
            answering,
        },
    ))
}

/// `POST /agent/api/chat/{run_id}/cancel`: stop a running turn. Best
/// effort; a run that already ended or is not this session's answers the
/// same (D-015: only a session that started or follows it stops it).
pub fn cancel(app: &AppState, caller: &Caller, run_id: &str) -> Result<Value, Refusal> {
    let run_id = run_id.trim();
    if run_id.is_empty() {
        return Err(Refusal::bad_request("A run_id is required"));
    }
    app.agent.runs().cancel(run_id, &caller.session);
    tracing::info!("Agent run {} cancelled by {}", run_id, caller.user);
    Ok(json!({"status": "success", "message": "Cancellation requested", "run_id": run_id}))
}

/// The paused state a resume claimed, ready for the run.
pub(crate) fn paused_state(row: &store::PausedRow) -> Option<PausedState> {
    serde_json::from_str(&row.pending).ok()
}

#[cfg(test)]
mod prompt_cache_tests;
#[cfg(test)]
pub(crate) mod tests;
