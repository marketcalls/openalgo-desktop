//! One Agent turn, from the trader's message (or approval) to its last
//! frame (the web's `builder.build_agent` run, `stream.py`'s producer and
//! the blueprint's turn recorder).
//!
//! - [`client`]: the provider connection (genai over the Agent's own
//!   reqwest client).
//! - [`turn`]: the model loop; [`calls`]: a batch of tool calls and the
//!   trader's decisions on a paused one.
//! - `engine`: the turn of an AI engine instead of a model.
//! - [`history`]: earlier turns replayed; [`usage`]: tokens and cost;
//!   [`errors`]: a failure in the trader's words; [`once`]: one call outside
//!   an answer.
//! - [`output`]: frames to the tape, the recorder and the live line
//!   ([`status`]); [`failures`]: what became of a call; [`repeats`]: a model
//!   that runs in a circle; [`tape`]: the frames
//!   pages follow; [`recorder`]: the stored answer; [`registry`]: the
//!   answers being written now; [`steering`]: messages sent into one;
//!   [`sent_key`]: the key kept out of all of them and of the log.
//!
//! [`drive`] runs one turn as a task the app owns. A turn ends one way:
//! `done` (stop, cancelled, incomplete), or a `confirm` with no `done` when
//! it pauses for approval. It is cut off after [`MAX_TURN`] (always on the
//! desktop, D-016), stopped by the trader, by deleting its chat, or by a
//! sign-out, lock, reset, quit or the daily boundary. It does not need a
//! page: an answer goes on when the page is left (openalgo#2604), except a
//! spoken one, which stops with its last listener.
//!
//! A turn that needs an approval never waits for it: it ends, and the
//! approval starts a new turn from the stored pause. So nothing is placed
//! while nobody is there to approve it.

pub mod calls;
pub mod client;
#[cfg(feature = "desktop")]
mod engine;
pub mod errors;
pub mod failures;
pub mod history;
pub mod once;
pub mod output;
pub mod recorder;
pub mod registry;
pub mod repeats;
pub mod sent_key;
pub mod status;
pub mod steering;
pub mod tape;
pub mod turn;
pub mod usage;

use crate::agent::bots::levels;
use crate::agent::contract::frames::{DoneReason, ErrorKind, Frame, Requirement, WireId};
use crate::agent::contract::model::ResolvedModel;
use crate::agent::contract::tool::{AgentTool, ToolCtx};
use crate::agent::conversations::store;
use crate::agent::engines::turn::EngineTurn;
use crate::agent::inbox::{self, After, AskedBy, Left};
use crate::agent::tools::directory::Directory;
use crate::agent::unattended::ties::AskedUnder;
use crate::agent::unattended::{Ended, StartedFor};
use crate::agent::usage::ledger::{self, Origin, Source};
use calls::{Calls, PendingCall};
use genai::chat::ChatMessage;
use output::FrameOut;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;
use turn::{LoopEnd, Turn};

/// Tool calls one run may make (the web's `DEFAULT_TOOL_CALL_LIMIT`).
pub const TOOL_CALL_LIMIT: usize = 25;

/// The longest one turn may run (the web's `MAX_TURN_SECONDS`).
pub const MAX_TURN: Duration = Duration::from_secs(900);

/// How long a paused run waits for the trader (maintainer, 2026-10-27).
pub const PAUSE_EXPIRY_MINUTES: i64 = 10;

/// What a turn cut off by [`MAX_TURN`] ends with.
pub const TURN_TOO_LONG_MESSAGE: &str = "This answer ran longer than OpenAlgo allows for one reply, so it was stopped. Send a follow-up to continue from here.";

/// What a turn cut off because the app is closing ends with.
pub const CLOSING_MESSAGE: &str =
    "OpenAlgo is closing, so this answer was stopped. Send it again after OpenAlgo starts.";

/// What a resume that matched no pending call ends with (kind input).
pub fn no_decision_matched(run_id: &str) -> String {
    format!(
        "No decision in the request matched a pending call on run {}",
        run_id
    )
}

/// The trader's answers to a paused run: call id to approved.
pub type Decisions = HashMap<String, bool>;

/// What a resumed turn settles first: the paused calls, the answers and
/// the trader's note.
type Answered = (Vec<PendingCall>, Decisions, Option<String>);

/// How a turn starts.
pub enum Start {
    /// A new message: its input as the model reads it.
    Fresh(ChatMessage),
    /// The trader answered a paused run.
    Resume(Box<Resume>),
}

/// A paused run being answered.
pub struct Resume {
    pub decisions: Decisions,
    pub note: Option<String>,
    pub paused: PausedState,
    /// The run's own messages up to the pause.
    pub messages: Vec<ChatMessage>,
}

/// What a paused run keeps (the `pending` column of `ag_paused_run`).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PausedState {
    pub calls: Vec<PendingCall>,
    pub calls_made: usize,
    /// The question that opened the run, for the resumed start frame
    /// (D-036: the web sent `""`).
    pub user_message_id: WireId,
    /// The run was bound to the sandbox: an approval given later goes
    /// there too, whatever its bot was changed to meanwhile.
    #[serde(default)]
    pub sandbox_only: bool,
    /// The bot that asks, none for the built-in one: what waits is not
    /// approved in another's chat.
    #[serde(default)]
    pub bot_id: Option<i64>,
    /// The quick model, when it asks: the approval goes on with it.
    #[serde(default)]
    pub quick_model: Option<i64>,
    /// What OpenAlgo started the run for, where no trader asked.
    #[serde(default)]
    pub started_for: Option<StartedFor>,
    /// The trader's words such a run may search with: the message it was
    /// started with is not theirs.
    #[serde(default)]
    pub words: Option<String>,
    /// What the approval holds under; none when an earlier version asked.
    #[serde(default)]
    pub asked_under: Option<AskedUnder>,
    /// Whether the run had the order tools, and where it was asked: what an
    /// approval given in the Inbox goes on with.
    #[serde(default)]
    pub trading: bool,
    #[serde(default)]
    pub surface: String,
}

impl PausedState {
    /// What a run keeps of its question, before it is known which calls wait.
    fn of(ctx: &ToolCtx, question: WireId, asked_under: AskedUnder) -> Self {
        Self {
            calls: Vec::new(),
            calls_made: 0,
            user_message_id: question,
            sandbox_only: ctx.scope.sandbox_only,
            bot_id: ctx.scope.bot_id,
            quick_model: None,
            started_for: ctx.unattended,
            words: ctx.unattended.map(|_| ctx.operator_message.text()),
            asked_under: Some(asked_under),
            trading: ctx.caps.trading_enabled,
            surface: ctx.surface.as_str().to_string(),
        }
    }

    /// Whether an order of it goes to the sandbox. The mode it was asked in
    /// is the mode it is placed in, or the approval has ended.
    pub fn goes_to_the_sandbox(&self) -> bool {
        self.sandbox_only || self.asked_under.as_ref().is_some_and(|a| a.analyzer())
    }
}

/// Everything one turn needs, built by the chat service before the stream
/// opens (every failure that can answer as an HTTP error happens there).
pub struct RunSpec {
    pub ctx: ToolCtx,
    pub model: ResolvedModel,
    /// That model is the quick one, for this message alone.
    pub quick: bool,
    pub effort: Option<&'static str>,
    pub system_prompt: String,
    pub tools: Vec<Arc<dyn AgentTool>>,
    pub history: Vec<ChatMessage>,
    pub user_message_id: WireId,
    pub start: Start,
    /// The AI engine that answers in the model's place.
    pub engine: Option<EngineTurn>,
    /// What an approval this run asks for holds under.
    pub asked_under: AskedUnder,
}

/// How the turn ended, for the run's stored status.
enum Ending {
    Done(DoneReason),
    /// Paused: the confirm frame goes out once the pause is stored.
    Paused(PausedState, Vec<Requirement>),
    /// Still paused after a resume that matched nothing (already told).
    StillPaused(PausedState),
}

/// What one turn came to.
pub struct Came {
    pub ended: Ended,
    /// What the bot said, as the chat keeps it.
    pub answer: String,
    /// What it drew, for an answer OpenAlgo started itself: such a one is also
    /// told as text.
    pub drawn: Vec<Value>,
}

/// Run one turn to its end, sending frames into `out`, then store the run
/// and the answer. What it came to.
pub async fn drive(spec: RunSpec, client: Arc<client::ModelClient>, mut out: FrameOut) -> Came {
    let app = spec.ctx.app.clone();
    let turn_limit = app.agent.turn_limit();
    let origin = match &spec.start {
        Start::Fresh(_) => Origin::Asked(match spec.ctx.unattended {
            Some(started) => started.origin.used_by(),
            None if spec.ctx.chat_app => Source::ChatApp,
            None => Source::You,
        }),
        Start::Resume(_) => Origin::Follows,
    };
    if matches!(spec.start, Start::Fresh(_)) {
        open_run(&spec.ctx).await;
    }
    out.send(start_frame(&spec.ctx, &spec.user_message_id));
    let (start_messages, resume, calls_made) = match spec.start {
        Start::Fresh(input) => (vec![input], None, 0),
        Start::Resume(r) => {
            let r = *r;
            let made = r.paused.calls_made;
            (
                r.messages,
                Some((r.paused.calls, r.decisions, r.note)),
                made,
            )
        }
    };
    let quick_model = spec.quick.then_some(spec.model.id);
    let (model, sent) = sent_key::SentKey::watch(spec.model);
    let directory = Directory::of(spec.ctx.surface, &spec.tools);
    let mut turn = Turn {
        client: &client,
        model: &model,
        sent: &sent,
        effort: spec.effort,
        system: &spec.system_prompt,
        history: &spec.history,
        declared: turn::declare(&directory.offered(&spec.tools)),
        calls: Calls {
            ctx: &spec.ctx,
            tools: &spec.tools,
            directory: &directory,
            made: calls_made,
            repeats: repeats::Repeats::default(),
            at_work: None,
        },
        meter: usage::UsageMeter::new(&model),
        messages: start_messages,
    };
    let cancel = spec.ctx.cancel.clone();
    let live = out.live();
    let outcome = tokio::select! {
        // The stop is read first: an answer stopped before it began, or
        // whose chat was deleted meanwhile, asks no model and places
        // nothing the trader approved.
        biased;
        _ = cancel.cancelled() => None,
        end = live.kept_current(go(&mut turn, spec.engine, resume, &mut out)) => Some(end),
        _ = tokio::time::sleep(turn_limit) => {
            cancel.cancel();
            Some(LoopEnd::Failed(Frame::Error { message: TURN_TOO_LONG_MESSAGE.into(), kind: ErrorKind::Internal }))
        }
    };
    out.turn().ending();
    let calls_made = turn.calls.made;
    let at_work = turn.calls.at_work.take();
    let mut messages = std::mem::take(&mut turn.messages);
    drop(turn);
    let unfinished = PausedState {
        calls_made,
        quick_model,
        ..PausedState::of(&spec.ctx, spec.user_message_id.clone(), spec.asked_under)
    };
    let ending = finish(outcome, &spec.ctx, unfinished, &mut out).await;
    if let Some(answer) = turn::unanswered(&messages, at_work.as_deref()) {
        if matches!(ending, Ending::Done(_)) {
            messages.push(answer);
        }
    }
    let asked = AskedBy {
        user: spec.ctx.user_id.clone(),
        started_for: spec.ctx.unattended,
        question: spec.user_message_id,
        trading: spec.ctx.caps.trading_enabled,
        web_search: spec.ctx.caps.web_search_enabled,
        surface: spec.ctx.surface.as_str(),
    };
    persist(
        &spec.ctx,
        &messages,
        ending,
        Asked { origin, by: asked },
        out,
    )
    .await
}

fn start_frame(ctx: &ToolCtx, question: &WireId) -> Frame {
    Frame::Start {
        run_id: ctx.run_id.clone(),
        session_id: ctx.session_id.clone(),
        conversation_id: ctx.conversation_id.map(WireId::Number).unwrap_or_default(),
        user_message_id: question.clone(),
    }
}

async fn go(
    turn: &mut Turn<'_>,
    engine: Option<EngineTurn>,
    resume: Option<Answered>,
    out: &mut FrameOut,
) -> LoopEnd {
    match engine {
        #[cfg(feature = "desktop")]
        Some(engine) => return turn.run_engine(engine, resume, out).await,
        #[cfg(not(feature = "desktop"))]
        Some(engine) => match engine {},
        None => {}
    }
    match resume {
        None => turn.run(out).await,
        Some((pending, decisions, note)) => {
            turn.resume(pending, &decisions, note.as_deref(), out).await
        }
    }
}

/// Record a new run before it starts (`running`), so a crash leaves a run
/// that is closed at the next start and never replayed.
async fn open_run(ctx: &ToolCtx) {
    let Some(conversation_id) = ctx.conversation_id else {
        return;
    };
    let (run_id, session_id, now) = (ctx.run_id.clone(), ctx.session_id.clone(), ctx.app.now());
    if let Err(e) = ctx
        .app
        .blocking(move |c| {
            store::insert_run(
                &*c.sqlite.conn()?,
                &run_id,
                conversation_id,
                &session_id,
                now,
            )
        })
        .await
    {
        tracing::error!("The Agent run could not be recorded: {}", e);
    }
}

/// Send the turn's last frames and say how it ended. `unfinished` is what the
/// run keeps besides its calls when it pauses.
async fn finish(
    outcome: Option<LoopEnd>,
    ctx: &ToolCtx,
    unfinished: PausedState,
    out: &mut FrameOut,
) -> Ending {
    let paused = |calls| PausedState {
        calls,
        ..unfinished
    };
    match outcome {
        Some(LoopEnd::Completed) => {
            out.send(Frame::Done {
                reason: DoneReason::Stop,
            });
            Ending::Done(DoneReason::Stop)
        }
        Some(LoopEnd::Paused(calls)) => {
            let requirements: Vec<Requirement> =
                calls.iter().map(|c| c.requirement.clone()).collect();
            Ending::Paused(paused(calls), requirements)
        }
        Some(LoopEnd::Unmatched(calls)) => {
            out.send(Frame::Error {
                message: no_decision_matched(&ctx.run_id),
                kind: ErrorKind::Input,
            });
            out.send(Frame::Done {
                reason: DoneReason::Incomplete,
            });
            Ending::StillPaused(paused(calls))
        }
        Some(LoopEnd::Failed(frame)) => {
            out.send(frame);
            out.send(Frame::Done {
                reason: DoneReason::Incomplete,
            });
            Ending::Done(DoneReason::Incomplete)
        }
        None if ctx.app.shutdown.is_cancelled() => {
            out.send(Frame::Error {
                message: CLOSING_MESSAGE.into(),
                kind: ErrorKind::Internal,
            });
            out.send(Frame::Done {
                reason: DoneReason::Incomplete,
            });
            Ending::Done(DoneReason::Cancelled)
        }
        None => {
            tracing::info!("Agent run was cancelled");
            out.send(Frame::Done {
                reason: DoneReason::Cancelled,
            });
            Ending::Done(DoneReason::Cancelled)
        }
    }
}

/// The run's messages as they are stored. One that waits for an approval
/// keeps its PDFs, because it goes on with the same turn.
fn stored_as(messages: &[ChatMessage], ending: &Ending) -> String {
    match ending {
        Ending::Done(_) => serde_json::to_string(&history::kept(messages)),
        _ => serde_json::to_string(messages),
    }
    .unwrap_or_else(|_| "[]".into())
}

/// How the run is stored to have ended.
fn status_of(ending: &Ending) -> &'static str {
    match ending {
        Ending::Paused(..) | Ending::StillPaused(_) => "paused",
        Ending::Done(DoneReason::Stop) => "completed",
        Ending::Done(DoneReason::Cancelled) => "cancelled",
        Ending::Done(DoneReason::Incomplete) => "error",
    }
}

/// How a turn ended, for whoever started it without a page. `waits`: its card
/// is stored.
fn ended_as(ending: &Ending, waits: bool, recorder: &recorder::TurnRecorder) -> Ended {
    match ending {
        Ending::Done(DoneReason::Stop) => Ended::Answered,
        Ending::Done(DoneReason::Cancelled) => Ended::Stopped,
        Ending::Paused(..) if waits => Ended::Waits,
        Ending::StillPaused(_) => Ended::Waits,
        Ending::Done(DoneReason::Incomplete) | Ending::Paused(..) => {
            Ended::Failed(recorder.failure().unwrap_or_default().to_string())
        }
    }
}

/// Whose use an answer is booked as, and who asked it.
struct Asked {
    origin: Origin,
    by: AskedBy,
}

/// Store the run's messages and status, a pause, and the answer; never
/// fails the turn (a lost transcript is logged). What waits on the trader by
/// then is in the Inbox with it.
async fn persist(
    ctx: &ToolCtx,
    messages: &[ChatMessage],
    ending: Ending,
    asked: Asked,
    mut out: FrameOut,
) -> Came {
    let app = ctx.app.clone();
    let now = app.now();
    let run_id = ctx.run_id.clone();
    let conversation = ctx.conversation_id;
    let user = ctx.user_id.clone();
    let json = stored_as(messages, &ending);
    let paused = match &ending {
        Ending::Paused(state, requirements) => Some((state.clone(), requirements.clone())),
        Ending::StillPaused(state) => Some((state.clone(), Vec::new())),
        Ending::Done(_) => None,
    };
    let confirm = matches!(ending, Ending::Paused(..));
    if matches!(ending, Ending::Done(_)) {
        // A run that ended is no longer approvable by voice.
        app.agent.voice().windows.forget(&run_id);
    }
    // The confirm frame goes out only once the pause is stored, so an
    // approval can never find it missing.
    let saved = save(
        &app,
        SaveRun {
            conversation,
            run_id: run_id.clone(),
            session_id: ctx.session_id.clone(),
            user: user.clone(),
            status: status_of(&ending),
            messages: json,
            paused: paused.clone().map(|(state, _)| state),
            asks: confirm,
            now,
        },
    )
    .await;
    let (saved, waits) = (saved.is_some(), saved.unwrap_or_default());
    let last = match paused.filter(|_| confirm) {
        Some((_, requirements)) => card_or_why_not(ctx, requirements, saved).await,
        None => Vec::new(),
    };
    for frame in &last {
        out.recorder.observe(frame);
    }
    let came = Came {
        ended: ended_as(&ending, saved, &out.recorder),
        answer: out.recorder.content().to_string(),
        drawn: match ctx.unattended {
            Some(_) => out.recorder.drawn().to_vec(),
            None => Vec::new(),
        },
    };
    let used = out.recorder.usage().cloned();
    let recorder = std::mem::take(&mut out.recorder);
    let waits = waits.and(store_answer(&app, conversation, asked.by, recorder).await);
    if let (Some(conversation_id), Some(usage)) = (conversation, used) {
        ledger::book_use(
            &app,
            ledger::Booking {
                kind: ledger::TURN,
                conversation_id: Some(conversation_id),
                run_id: Some(run_id),
                user,
                origin: asked.origin,
                usage,
            },
        )
        .await;
    }
    // The answer is in the chat before its card is on screen: an approval
    // given at once finds the chat free (web openalgo#2604). So does one
    // given in the Inbox.
    app.agent.runs().stored(out.turn());
    inbox::tell(&app, waits);
    for frame in &last {
        out.turn().push(frame);
    }
    came
}

/// The last frames of a turn that paused: its card once it is `saved`, else
/// that there is none.
async fn card_or_why_not(ctx: &ToolCtx, requirements: Vec<Requirement>, saved: bool) -> Vec<Frame> {
    if !saved {
        let message =
            "The approval could not be saved, so nothing was placed, sent or saved. Ask again.";
        return vec![
            Frame::Error {
                message: message.into(),
                kind: ErrorKind::Internal,
            },
            Frame::Done {
                reason: DoneReason::Incomplete,
            },
        ];
    }
    // D-017: only a run started on the voice surface can be approved by
    // voice; opened before the card reaches the page.
    let spoken = ctx.surface == crate::agent::contract::tool::Surface::Voice;
    if spoken && requirements.iter().all(may_be_spoken) {
        let windows = &ctx.app.agent.voice().windows;
        windows.note_pause(&ctx.run_id, std::time::Instant::now());
    }
    vec![Frame::Confirm {
        run_id: ctx.run_id.clone(),
        session_id: ctx.session_id.clone(),
        requirements,
        level: Some(levels::of_run(ctx).await.label().into()),
        paper: ctx.scope.sandbox_only,
    }]
}

/// Whether a spoken yes may approve a call. A request to a connector is
/// approved by reading the arguments it sends, which nobody reads out.
fn may_be_spoken(asked: &Requirement) -> bool {
    !crate::agent::tools::mcp::is_request(&asked.tool_name)
}

/// One run's stored state.
struct SaveRun {
    conversation: Option<i64>,
    run_id: String,
    session_id: String,
    user: String,
    status: &'static str,
    messages: String,
    paused: Option<PausedState>,
    /// It asks for an approval now, and not still for one it was given no
    /// answer to.
    asks: bool,
    now: chrono::DateTime<chrono::Utc>,
}

/// Store the run and, when it paused, its pending calls with their expiry
/// and the approval they wait for (else release a resume's claim), all or
/// nothing. None when nothing could be stored.
async fn save(app: &Arc<crate::state::AppState>, run: SaveRun) -> Option<After> {
    let Some(conversation_id) = run.conversation else {
        return run.paused.is_none().then(After::default);
    };
    let r = app
        .blocking(move |ctx| {
            let conn = ctx.sqlite.conn()?;
            let tx = crate::db::sqlite::write_transaction(&conn)?;
            store::save_run(&tx, &run.run_id, run.status, &run.messages, run.now)?;
            let after = match run.paused {
                Some(state) => {
                    let until = run.now + chrono::Duration::minutes(PAUSE_EXPIRY_MINUTES);
                    let row = store::PausedRow {
                        run_id: run.run_id,
                        conversation_id,
                        session_id: run.session_id,
                        user_id: run.user,
                        pending: serde_json::to_string(&state)?,
                        paused_at: store::stamp(run.now),
                        expires_at: store::stamp(until),
                    };
                    store::save_paused(&tx, &row)?;
                    if run.asks {
                        inbox::approval_asked(&tx, &row, &state, run.now)?
                    } else {
                        inbox::store::reopen_run(&tx, &row.run_id)?;
                        After::changed(true)
                    }
                }
                None => {
                    store::release_paused(&tx, &run.run_id)?;
                    After::default()
                }
            };
            tx.commit()?;
            Ok(after)
        })
        .await;
    r.map_err(|e| tracing::error!("The Agent run could not be saved: {}", e))
        .ok()
}

/// The web's `_persist_turn`: bind the conversation to its session and
/// store the answer when there is anything to store, with what it asks the
/// trader.
async fn store_answer(
    app: &Arc<crate::state::AppState>,
    conversation: Option<i64>,
    by: AskedBy,
    recorder: recorder::TurnRecorder,
) -> After {
    let Some(conversation_id) = conversation else {
        return After::default();
    };
    let now = app.now();
    let r = app
        .blocking(move |ctx| {
            let conn = ctx.sqlite.conn()?;
            if !recorder.session_id.is_empty() {
                store::update_conversation(
                    &conn,
                    conversation_id,
                    &by.user,
                    None,
                    Some(&recorder.session_id),
                    now,
                )?;
            }
            if !recorder.has_content() {
                return Ok(After::default());
            }
            let (tools, notices) = (recorder.tools(), recorder.sidecar());
            let answer = store::NewMessage {
                role: "assistant",
                content: recorder.content(),
                tools: tools.as_ref(),
                notices: notices.as_ref(),
                sent_mid_turn: false,
                origin: None,
            };
            let tx = crate::db::sqlite::write_transaction(&conn)?;
            if store::insert_message(&tx, conversation_id, &answer, now)?.is_none() {
                tracing::info!(
                    "Conversation {} was deleted while it answered; its answer is not kept",
                    conversation_id
                );
                return Ok(After::default());
            }
            let left = Left {
                questions: recorder.questions(),
                sign_in: recorder.sign_in_page(),
            };
            let after = inbox::answer_left(&tx, conversation_id, &by, &left, now)?;
            tx.commit()?;
            Ok(after)
        })
        .await;
    r.unwrap_or_else(|e| {
        tracing::error!(
            "Could not persist the agent turn for conversation {}: {}",
            conversation_id,
            e
        );
        After::default()
    })
}

#[cfg(test)]
mod tests;
