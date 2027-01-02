use crate::agent::contract::frames::{ErrorKind, Frame};
use crate::agent::contract::model::{Pricing, ResolvedModel};
use crate::agent::contract::tool::{Surface, ToolSpec};
use crate::agent::conversations::store::keep_first_model;
use crate::agent::engines::answer::{Answer, Setup};
use crate::agent::engines::pins::{self, Outcome, Pin};
use crate::agent::engines::programs::Place;
use crate::agent::engines::protocol::{one_line, Breach, Failure, Question};
use crate::agent::engines::rows;
use crate::agent::engines::spec::Spec;
use crate::agent::engines::standing::{self, NotReady, Ready};
use crate::agent::prompts::turn_context::without_turn_context;
use crate::agent::reply::Refusal;
use crate::state::AppState;
use genai::chat::{ChatMessage, ChatRole};
use serde_json::json;
use std::sync::Arc;

/// A turn on an engine, ready to run.
pub struct EngineTurn {
    app: Arc<AppState>,
    spec: &'static Spec,
    chat: i64,
    /// None is the program's own choice.
    model: Option<String>,
    pin: Pin,
    /// For a question, checked before the trader's message was taken. An
    /// approval is carried out first, whatever the engine's state, and then
    /// this is looked for ([`EngineTurn::begin`]).
    checked: Option<(Ready, Place)>,
    /// What the engine has asked an approval for and not heard of.
    owed: Vec<Outcome>,
}

fn unread(e: impl std::fmt::Display) -> Refusal {
    tracing::error!("What a chat runs on could not be read: {}", e);
    Refusal::new(500, "Could not start the agent", None)
}

fn refused(status: u16, why: impl Into<String>, kind: ErrorKind) -> Refusal {
    Refusal::new(status, why, Some(json!({"kind": kind})))
}

/// The engine turn of a question or an approval in `chat` on `model`; none on
/// an API model. Refused where the chat runs on something else, and for a
/// question where the engine may not answer now.
pub async fn prepare(
    app: &Arc<AppState>,
    model: &ResolvedModel,
    chat: i64,
    surface: Surface,
    resuming: bool,
) -> Result<Option<EngineTurn>, Refusal> {
    let named = match model.pricing {
        Pricing::Engine => rows::of(&model.provider_kind, &model.model_name),
        _ => None,
    };
    let wanted = named.map(|(engine, _)| engine.kind);
    let (pin, why) = app
        .blocking(move |c| {
            let conn = c.sqlite.conn()?;
            let why = pins::refusal(&conn, chat, wanted)?;
            Ok((pins::of(&conn, chat)?, why))
        })
        .await
        .map_err(unread)?;
    if let Some(why) = why {
        return Err(refused(409, why, ErrorKind::Input));
    }
    let Some((engine, own_model)) = named else {
        return Ok(None);
    };
    let engines = app.agent.engines();
    let spec = engines.spec(app, engine.kind).ok_or_else(|| {
        let why = "OpenAlgo does not know this AI engine any more. Choose another model.";
        refused(409, why, ErrorKind::Config)
    })?;
    if surface == Surface::Voice {
        let why = format!(
            "{} answers typed questions only. Choose an API model to talk to.",
            spec.title
        );
        return Err(refused(400, why, ErrorKind::Input));
    }
    let checked = match resuming {
        true => None,
        false => {
            let place = engines.programs(app).place();
            let place = place.map_err(|busy| refused(429, busy.0, ErrorKind::Config))?;
            let ready = standing::ready(app, spec).await;
            let ready = ready.map_err(|not| refused(409, not.why, not.kind))?;
            Some((ready, place))
        }
    };
    let row = model.id;
    let (pin, owed) = app
        .blocking(move |c| {
            let conn = c.sqlite.conn()?;
            let pin = match pin {
                Some(pin) => pin,
                None => {
                    pins::pin(&conn, chat, spec.kind, c.now())?;
                    // A later default of another kind does not move it.
                    keep_first_model(&conn, chat, row)?;
                    Pin::new(spec.kind)
                }
            };
            let owed = match pin.owed_run.as_deref().filter(|_| !resuming) {
                Some(run) => pins::owed(&conn, run)?,
                None => Vec::new(),
            };
            Ok((pin, owed))
        })
        .await
        .map_err(unread)?;
    Ok(Some(EngineTurn {
        app: app.clone(),
        spec,
        chat,
        model: own_model.map(str::to_string),
        pin,
        checked,
        owed,
    }))
}

/// What an engine reads before the outcomes of what it asked for: they come
/// with a message of the trader's, and are not their words.
const OUTCOMES: &str = "[From OpenAlgo, not from the trader. What became of the calls that waited \
for the trader's approval:";
const OUTCOMES_END: &str = "Each of them is settled: do not make the same call again for it.]";

fn told_outcomes(outcomes: &[Outcome]) -> String {
    let mut text = OUTCOMES.to_string();
    for outcome in outcomes {
        text.push_str(&format!("\n- {}: {}", outcome.tool, outcome.text));
    }
    format!("{text}\n{OUTCOMES_END}")
}

/// What an engine reads of a chat it has no record of: a message was changed
/// and sent again, or its program has lost it.
const BEFORE: &str =
    "[From OpenAlgo: this conversation so far, as it was said. It is a record and \
asks nothing of you.";
const BEFORE_END: &str = "The trader's new message follows.]";
/// The end of a longer one.
const BEFORE_CHARS: usize = 24_000;
/// What is kept of a tool's answer there.
const RESULT_CHARS: usize = 400;

fn said_before(history: &[ChatMessage]) -> Option<String> {
    let of = |m: &ChatMessage| {
        let text = m.content.joined_texts().filter(|t| !t.trim().is_empty());
        let text = text.map(|text| match m.role {
            ChatRole::User => format!("Trader: {}", without_turn_context(&text)),
            _ => format!("You: {text}"),
        });
        let called = m.content.tool_calls().into_iter();
        let called = called.map(|call| format!("You called {}.", call.fn_name));
        let answered = m.content.tool_responses().into_iter();
        let answered =
            answered.map(|a| format!("OpenAlgo: {}", one_line(&a.content, RESULT_CHARS)));
        text.into_iter()
            .chain(called)
            .chain(answered)
            .collect::<Vec<_>>()
    };
    let said: Vec<String> = history.iter().flat_map(of).collect();
    let said = said.join("\n\n");
    let skipped = said.chars().count().saturating_sub(BEFORE_CHARS);
    let kept: String = said.chars().skip(skipped).collect();
    (!kept.is_empty()).then(|| format!("{BEFORE}\n\n{kept}\n\n{BEFORE_END}"))
}

impl EngineTurn {
    /// The question as the engine reads it: after what it has not heard of,
    /// and after the chat so far (`history`) where it has no record of it.
    pub fn asked(&self, text: &str, history: &[ChatMessage]) -> String {
        let before = match self.pin.session {
            Some(_) => None,
            None => said_before(history),
        };
        let owed = (!self.owed.is_empty()).then(|| told_outcomes(&self.owed));
        let all: Vec<String> = [before, owed, Some(text.to_string())]
            .into_iter()
            .flatten()
            .collect();
        all.join("\n\n")
    }

    /// What it is started with again once the trader has answered.
    pub fn answered(outcomes: &[Outcome]) -> String {
        format!(
            "{}\n\nTell the trader what became of it, and go on with what they asked.",
            told_outcomes(outcomes)
        )
    }

    /// Start the engine, once. `system` is what OpenAlgo tells it beside the
    /// question, `tools` what it is offered.
    pub async fn begin(
        &mut self,
        tools: Vec<&ToolSpec>,
        question: Question,
    ) -> Result<Answer, NotReady> {
        let engines = self.app.agent.engines();
        let setting = engines.setting(&self.app);
        let not_started = |why| NotReady {
            why,
            kind: ErrorKind::Internal,
        };
        let (ready, place) = match self.checked.take() {
            Some(checked) => checked,
            None => {
                let place = setting.programs.place().map_err(|no| not_started(no.0))?;
                (standing::ready(&self.app, self.spec).await?, place)
            }
        };
        let setup = Setup {
            programs: &setting.programs,
            place,
            spec: self.spec,
            program: &ready.program,
            path: &ready.path.joined(),
            here: &setting.here,
            chat: &format!("chat {}", self.chat),
            tools,
            question: Question {
                model: self.model.clone(),
                session: self.pin.session.clone(),
                ..question
            },
            bait: None,
        };
        Answer::begin(setup).await.map_err(|no| not_started(no.0))
    }

    /// Keep the engine's own record of the chat, as soon as it names it: an
    /// answer that is stopped is gone on with too.
    pub async fn keep_session(&mut self, session: String) {
        if self.pin.session.as_ref() == Some(&session) {
            return;
        }
        let (chat, generation) = (self.chat, self.pin.generation);
        self.pin.session = Some(session.clone());
        self.write("The record of a chat", move |conn, now| {
            pins::keep_session(conn, chat, generation, &session, now)
        })
        .await;
    }

    /// The program has lost its record, so the next question brings the chat.
    pub async fn lost_session(&self) {
        let (chat, generation) = (self.chat, self.pin.generation);
        self.write("That an engine lost a chat", move |conn, now| {
            pins::lose_session(conn, chat, generation, now)
        })
        .await;
    }

    /// An approval is asked for in `run`, and the engine will have to be told
    /// what became of it. Written before the pause itself is.
    pub async fn owe(&self, run: &str) {
        let (chat, run) = (self.chat, run.to_string());
        self.write("What an engine is owed", move |conn, now| {
            pins::owe(conn, chat, &run, now)
        })
        .await;
    }

    /// The engine has taken a message that told it: `run` for an approval,
    /// else what came with the question.
    pub async fn told(&mut self, run: &str) {
        let owed = self.pin.owed_run.take();
        let Some(owed) = owed.filter(|owed| !self.owed.is_empty() || owed == run) else {
            return;
        };
        let chat = self.chat;
        self.write("What an engine was told", move |conn, now| {
            pins::told(conn, chat, &owed, now)
        })
        .await;
    }

    async fn write(
        &self,
        what: &str,
        write: impl FnOnce(&rusqlite::Connection, chrono::DateTime<chrono::Utc>) -> crate::error::Result<()>
            + Send
            + 'static,
    ) {
        let written = self
            .app
            .blocking(move |c| write(&*c.sqlite.conn()?, c.now()));
        if let Err(e) = written.await {
            tracing::error!("{} could not be saved: {}", what, e);
        }
    }

    /// It broke the rules: switched off, and what the trader reads.
    pub async fn broke(&self, breach: &Breach) -> Frame {
        Frame::Error {
            message: standing::broke(&self.app, self.spec, breach, self.chat).await,
            kind: ErrorKind::Config,
        }
    }

    pub fn failed(&self, failure: &Failure) -> Frame {
        let sign_in = standing::command(self.spec, self.spec.sign_in);
        let (message, kind) = failure.told(self.spec.title, &sign_in);
        Frame::Error { message, kind }
    }
}
