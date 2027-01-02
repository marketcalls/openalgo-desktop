//! Long chats (the web's `services/agent/compaction.py`, openalgo#2586,
//! #2610 and #2783). A turn replays at most the last
//! [`HISTORY_RUNS`](crate::agent::run::history::HISTORY_RUNS) runs of its
//! chat. Instead of forgetting what came before without a word, the chat's
//! own model writes a summary of it, which every later turn carries in its
//! system prompt; and the trader can start fresh in the same chat.
//!
//! - **After an answer** ([`after_turn`]), when the turns since the last
//!   summary fill that window or the model's context is nearly full, in the
//!   background. Never while an approval is open or the model's own question
//!   waits: the next answer makes it due again. A new question waits for it
//!   ([`wait`]), so no turn is both replayed and summarised.
//! - **When the trader asks** ([`compact`]): all but the last exchange.
//! - **Start fresh** ([`start_fresh`]) draws a line the model reads nothing
//!   above, and [`undo_fresh_start`] takes it back while nothing follows it.
//!   Every message stays in the chat.
//!
//! [`store`]: the dividers and what a turn reads; [`summary`]: the texts and
//! when one is due; [`folds`]: the model calls made beside the answers now.
//!
//! What holds on these paths:
//!
//! - **None of them approves, places or changes an order.** The call that
//!   writes a summary is offered no tool. An approval is a paused run
//!   ([`crate::agent::run`]); all three are refused while one is open.
//! - **The chat keeps its session** when it starts fresh, and with it the
//!   count of its orders ([`crate::agent::safety::guard`]). The web starts a
//!   new session, and the count of orders a session may place with it.
//! - **A summary costs what it costs.** It is not written past the monthly
//!   spend limit, and it is booked ([`crate::agent::usage::ledger`]). With the
//!   quick model switched on that one writes it, when it has the room
//!   ([`crate::agent::quick_model`]).
//! - **It ends with the session it is written for**, as an answer does.
//! - **It is the chat's own bot's**: that bot's model writes it, and a chat
//!   whose bot cannot be read is not summarised.

pub mod folds;
pub mod store;
pub mod summary;

use crate::agent::bots::service as bots;
use crate::agent::chat::{self, build, Caller};
use crate::agent::contract::frames::CompactedBy;
use crate::agent::contract::model::ResolvedModel;
use crate::agent::contract::tool::Surface;
use crate::agent::conversations::store::{awaits_trader, Conversation, Message};
use crate::agent::engines::{pins, title};
use crate::agent::follow_ups;
use crate::agent::quick_model;
use crate::agent::reply::{Refusal, NOT_FOUND};
use crate::agent::run::once::ask_once;
use crate::agent::usage::ledger::{self, Booking, Origin, Source};
use crate::agent::usage::spend_cap;
use crate::error::Result as Stored;
use crate::state::AppState;
use folds::{Call, Folding, NotClaimed};
use rusqlite::Connection;
use serde_json::{json, Map, Value};
use std::sync::Arc;
use store::{Fresh, NotNow};
use tokio_util::sync::CancellationToken;

const COMPACT_BUSY: &str =
    "A summary of this chat is already being written. Try again in a moment.";
const COMPACT_FAILED: &str =
    "OpenAlgo could not summarize this chat. Try again, or start a new chat.";
const FRESH_FAILED: &str = "Could not start fresh. Try again.";
const UNDO_FAILED: &str = "Could not undo the fresh start. Try again.";

fn busy(why: &str) -> Refusal {
    Refusal::new(409, why, Some(json!({"kind": "busy"})))
}

fn not_now(why: &str) -> Refusal {
    Refusal::new(409, why, Some(json!({"kind": "input"})))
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

fn claim(app: &AppState, caller: &Caller, conversation: i64) -> Result<Folding, NotClaimed> {
    let signed_in = || crate::session::is_signed_in(app, &caller.session);
    app.agent
        .folds()
        .claim(conversation, Call::Summary, &caller.session, &signed_in)
}

/// The refusal of a chat that could not be claimed.
fn unclaimed(why: NotClaimed, writing: &str) -> Refusal {
    match why {
        NotClaimed::Busy => busy(writing),
        NotClaimed::SignedOut => chat::signed_out(),
    }
}

/// A summary to write.
struct Job {
    conversation: i64,
    user: String,
    /// How many turns it leaves word for word.
    keep: usize,
    by: CompactedBy,
}

/// The model a summary is written by, the chat's own or else its bot's, once
/// the spend limit lets it be asked.
async fn writer(app: &Arc<AppState>, model_id: Option<i64>) -> Result<ResolvedModel, Refusal> {
    let model = app
        .agent
        .resolver()
        .resolve(app, model_id)
        .await
        .map_err(build::model_refusal)?;
    spend_cap::allows(app, &model).await?;
    Ok(model)
}

/// After an answer: summarise the chat's earlier turns in the background when
/// they no longer fit. One that cannot be written is tried after the next
/// answer.
pub async fn after_turn(
    app: &Arc<AppState>,
    caller: &Caller,
    conversation: i64,
    model_id: Option<i64>,
) {
    let now = app.now();
    let due = app
        .blocking(move |c| {
            let conn = c.sqlite.conn()?;
            if awaits_trader(&conn, conversation, now)? {
                return Ok(None);
            }
            store::due(&conn, conversation)
        })
        .await;
    let keep = match due {
        Ok(Some(keep)) => keep,
        Ok(None) => return,
        Err(e) => {
            tracing::error!(
                "Could not tell whether conversation {} needs a summary: {}",
                conversation,
                e
            );
            return;
        }
    };
    let Ok(folding) = claim(app, caller, conversation) else {
        return;
    };
    let job = Job {
        conversation,
        user: caller.user.clone(),
        keep,
        by: CompactedBy::Auto,
    };
    let me = app.clone();
    app.spawn(async move {
        match writer(&me, model_id).await {
            Ok(model) => {
                write(&me, &folding, &job, model).await;
            }
            Err(why) => tracing::warn!(
                "The earlier turns of conversation {} were not summarised: {}",
                conversation,
                why.message()
            ),
        }
    });
}

/// Write a summary and keep it: the stored row, or none when there is
/// nothing to summarise, it failed (which is logged) or it was stopped.
async fn write(
    app: &Arc<AppState>,
    folding: &Folding,
    job: &Job,
    model: ResolvedModel,
) -> Option<Message> {
    let (conversation, keep) = (job.conversation, job.keep);
    let work = app
        .blocking(move |c| store::work(&*c.sqlite.conn()?, conversation, keep))
        .await
        .map_err(|e| unwritten(conversation, &e))
        .ok()??;
    let words = ask(app, folding, job, model, &work).await?;
    let (now, by, stop) = (app.now(), job.by, folding.stop().clone());
    let row = app
        .blocking(move |c| {
            let conn = c.sqlite.conn()?;
            store::add_summary(&conn, conversation, &work, &words, by, &stop, now)
        })
        .await
        .map_err(|e| unwritten(conversation, &e))
        .ok()??;
    tracing::info!(
        "The earlier turns of conversation {} were summarised ({:?})",
        conversation,
        by
    );
    Some(row)
}

fn unwritten(conversation: i64, why: &dyn std::fmt::Display) {
    tracing::error!(
        "The summary of conversation {} could not be written: {}",
        conversation,
        why
    );
}

/// Ask the model for the summary and book what it used; none when it gave
/// none in time.
async fn ask(
    app: &Arc<AppState>,
    folding: &Folding,
    job: &Job,
    model: ResolvedModel,
    work: &store::Work,
) -> Option<String> {
    let client = app
        .agent
        .client()
        .map_err(|e| unwritten(job.conversation, &e))
        .ok()?;
    let request = summary::request(&work.previous, &work.turns);
    let chars = summary::INSTRUCTIONS.chars().count() + request.chars().count();
    let model = quick_model::for_summary(app, &model, chars)
        .await
        .unwrap_or(model);
    let said = tokio::select! {
        biased;
        _ = folding.stop().cancelled() => return None,
        said = tokio::time::timeout(
            summary::SUMMARY_TIMEOUT,
            ask_once(&client, model, summary::INSTRUCTIONS, request),
        ) => said,
    };
    let Ok(said) = said else {
        unwritten(job.conversation, &"the model took too long");
        return None;
    };
    if let Some(usage) = said.usage {
        let booking = Booking {
            kind: ledger::COMPACTION,
            conversation_id: Some(job.conversation),
            run_id: None,
            user: job.user.clone(),
            origin: match job.by {
                CompactedBy::Manual => Origin::Asked(Source::You),
                _ => Origin::Follows,
            },
            usage,
        };
        ledger::book_use(app, booking).await;
    }
    if said.text.is_empty() {
        unwritten(job.conversation, &"the model gave no words");
        return None;
    }
    Some(summary::cut(&said.text))
}

/// Wait for the summary a chat is writing now, so that the turn about to
/// start reads it: at most [`summary::WAIT_FOR_SUMMARY`], and not past
/// `stop`.
pub async fn wait(app: &AppState, conversation: i64, stop: &CancellationToken) {
    let Some(written) = app.agent.folds().writing(conversation) else {
        return;
    };
    tokio::select! {
        _ = written.cancelled() => {}
        _ = stop.cancelled() => {}
        _ = tokio::time::sleep(summary::WAIT_FOR_SUMMARY) => tracing::warn!(
            "The summary of conversation {} was still being written; the turn goes on",
            conversation
        ),
    }
}

/// Refused in a chat of an AI engine, which keeps its own record of it.
async fn shortens_itself(app: &Arc<AppState>, conversation: i64) -> Result<(), Refusal> {
    let pinned = app.blocking(move |c| pins::of(&*c.sqlite.conn()?, conversation));
    let pinned = pinned.await.map_err(|e| {
        unwritten(conversation, &e);
        Refusal::new(500, COMPACT_FAILED, None)
    })?;
    let Some(pin) = pinned else {
        return Ok(());
    };
    Err(not_now(&format!(
        "{} keeps its own record of this chat and shortens it by itself.",
        title(&pin.kind)
    )))
}

/// `POST /agent/api/conversations/{id}/compact` `{model_id}`: summarise all
/// but the last exchange now, and answer the stored row. It waits for one
/// model call, which goes on and is kept when the page is left.
pub async fn compact(
    app: &Arc<AppState>,
    caller: &Caller,
    conversation: i64,
    body: &Map<String, Value>,
) -> Result<Value, Refusal> {
    let chat = owned(app, caller, conversation).await?;
    let asked = build::model_id_of(body)?;
    shortens_itself(app, conversation).await?;
    let bot = bots::of_chat(app, &chat).await?;
    let model_id = build::model_of_turn(&chat, &bot, asked);
    if app.agent.runs().is_running(conversation) {
        return Err(busy("Stop the answer first, then compact the chat."));
    }
    let slot = app.agent.slots().admit().ok_or_else(chat::no_slot)?;
    let model = writer(app, model_id).await?;
    let now = app.now();
    let refused = app
        .blocking(move |c| store::refused_by_hand(&*c.sqlite.conn()?, conversation, now))
        .await
        .map_err(|e| {
            unwritten(conversation, &e);
            Refusal::new(500, COMPACT_FAILED, None)
        })?;
    match refused {
        None => {}
        Some(NotNow::AwaitsApproval) => {
            return Err(not_now(
                "Answer the order waiting for your approval first, then summarize.",
            ))
        }
        Some(NotNow::TooShort) => {
            return Err(not_now(
                "There is nothing to summarize yet: this chat is still short.",
            ))
        }
    }
    let folding = claim(app, caller, conversation).map_err(|e| unclaimed(e, COMPACT_BUSY))?;
    let job = Job {
        conversation,
        user: caller.user.clone(),
        keep: summary::KEEP_BY_HAND,
        by: CompactedBy::Manual,
    };
    let (tell, told) = tokio::sync::oneshot::channel();
    let me = app.clone();
    app.spawn(async move {
        let row = write(&me, &folding, &job, model).await;
        drop((folding, slot));
        // Nobody listens when the page was left: the summary is kept.
        let _ = tell.send(row);
    });
    match told.await {
        Ok(Some(row)) => Ok(json!({"status": "success", "data": row.to_json()})),
        _ => Err(Refusal::new(
            502,
            COMPACT_FAILED,
            Some(json!({"kind": "provider"})),
        )),
    }
}

/// Why a divider cannot be drawn or taken back just now.
struct Occupied {
    /// The chat is answering.
    answering: &'static str,
    /// An answer that was stopped is not in the chat yet.
    saving: &'static str,
    /// A summary is being written.
    writing: &'static str,
    /// It could not be stored.
    failed: &'static str,
}

/// Change a chat's dividers while it neither answers nor is summarised. What
/// waits in it is asked afterwards, in case it could not start meanwhile.
async fn change<T: Send + 'static>(
    app: &Arc<AppState>,
    caller: &Caller,
    conversation: i64,
    occupied: Occupied,
    work: impl FnOnce(&Connection) -> Stored<T> + Send + 'static,
) -> Result<T, Refusal> {
    owned(app, caller, conversation).await?;
    let held = chat::hold(app, caller, conversation, "", Surface::Chat)
        .await
        .map_err(|r| {
            if !chat::is_still_answering(&r) {
                return r;
            }
            let before = app.agent.runs().running(conversation);
            busy(if before.is_some_and(|t| t.is_settling()) {
                occupied.saving
            } else {
                occupied.answering
            })
        })?;
    let done = match claim(app, caller, conversation) {
        Ok(_folding) => app
            .blocking(move |c| work(&*c.sqlite.conn()?))
            .await
            .map_err(|e| {
                tracing::error!(
                    "The dividers of conversation {} could not be changed: {}",
                    conversation,
                    e
                );
                Refusal::new(500, occupied.failed, None)
            }),
        Err(e) => Err(unclaimed(e, occupied.writing)),
    };
    drop(held);
    follow_ups::chat_is_free(app, conversation);
    done
}

/// `POST /agent/api/conversations/{id}/fresh-start`: from here on the model
/// reads nothing above this line. Answers the divider's row.
pub async fn start_fresh(
    app: &Arc<AppState>,
    caller: &Caller,
    conversation: i64,
) -> Result<Value, Refusal> {
    let occupied = Occupied {
        answering: "Stop the answer first, then start fresh.",
        saving: "The answer you stopped is still being saved. Start fresh in a moment.",
        writing: "A summary of this chat is being written. Start fresh once it is done.",
        failed: FRESH_FAILED,
    };
    let now = app.now();
    let done = change(app, caller, conversation, occupied, move |c| {
        store::start_fresh(c, conversation, now)
    })
    .await?;
    match done {
        Fresh::Started(row) => Ok(json!({"status": "success", "data": row.to_json()})),
        Fresh::Empty => Err(not_now(
            "There is nothing to start fresh from: this chat is still empty.",
        )),
        Fresh::Already => Err(not_now("This chat already starts fresh here.")),
        Fresh::AwaitsApproval => Err(not_now(
            "Answer the order waiting for your approval first, then start fresh.",
        )),
        Fresh::NoChat => Err(Refusal::new(404, NOT_FOUND, None)),
    }
}

/// `POST /agent/api/conversations/{id}/fresh-start/undo` `{message_id}`: take
/// the line back while nothing follows it; also after OpenAlgo was restarted,
/// which the web does not do.
pub async fn undo_fresh_start(
    app: &Arc<AppState>,
    caller: &Caller,
    conversation: i64,
    body: &Map<String, Value>,
) -> Result<Value, Refusal> {
    owned(app, caller, conversation).await?;
    let divider = body
        .get("message_id")
        .and_then(Value::as_i64)
        .ok_or_else(|| Refusal::bad_request("message_id must be a message id"))?;
    let occupied = Occupied {
        answering: "Stop the answer first, then undo the fresh start.",
        saving: "Stop the answer first, then undo the fresh start.",
        writing: "A summary of this chat is being written. Undo once it is done.",
        failed: UNDO_FAILED,
    };
    let now = app.now();
    let undone = change(app, caller, conversation, occupied, move |c| {
        store::undo_fresh_start(c, conversation, divider, now)
    })
    .await?;
    if !undone {
        return Err(not_now(
            "This fresh start can no longer be undone: a message came after it.",
        ));
    }
    Ok(json!({"status": "success", "data": {"message_id": divider}}))
}
