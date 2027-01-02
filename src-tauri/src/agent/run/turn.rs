//! The model loop of one turn (agno's run loop): ask the model, stream its
//! prose and reasoning, run the tools it asked for, and ask again until it
//! answers without a tool call, asks the trader something, a tool waits for
//! approval, or the turn is stopped.

use super::calls::{BatchOutcome, Calls, PendingCall};
use super::client::{ModelClient, StreamOpenError};
use super::errors::{cut_off_message, provider_message, read_genai_error};
use super::output::FrameOut;
use super::sent_key::{Cover, SentKey};
use super::usage::{Totals, UsageMeter};
use crate::agent::contract::frames::{ErrorKind, Frame};
use crate::agent::contract::model::ResolvedModel;
use crate::agent::contract::tool::ToolSpec;
use crate::agent::providers::prompt_cache;
use futures_util::StreamExt;
use genai::chat::{
    ChatMessage, ChatStreamEvent, MessageContent, StreamEnd, Tool, ToolCall, ToolResponse,
};

/// Finish reasons that say the provider broke off: what came before one is
/// as unfinished as in a stream that just stops (LiteLLM fails on `abort`).
const BROKEN_OFF: [&str; 3] = ["abort", "error", "insufficient_system_resource"];

/// How a turn's loop ended.
#[derive(Debug)]
pub enum LoopEnd {
    /// The model answered without asking for a tool, or asked the trader.
    Completed,
    /// Calls wait for the trader's approval.
    Paused(Vec<PendingCall>),
    /// The run failed; the frame says why.
    Failed(Frame),
    /// A resume whose decisions matched no pending call: it stays paused.
    Unmatched(Vec<PendingCall>),
}

/// What the loop needs besides its frames.
pub struct Turn<'a> {
    pub client: &'a ModelClient,
    pub model: &'a ResolvedModel,
    /// The key `model`'s last request was sent with.
    pub sent: &'a SentKey,
    pub effort: Option<&'static str>,
    pub system: &'a str,
    /// Earlier turns, replayed (`history::replay`).
    pub history: &'a [ChatMessage],
    /// The tools the model is offered, as genai declares them.
    pub declared: Vec<Tool>,
    pub calls: Calls<'a>,
    pub meter: UsageMeter,
    /// This run's own messages, saved with the run.
    pub messages: Vec<ChatMessage>,
}

impl Turn<'_> {
    /// Ask the model until the turn ends. What the trader sends meanwhile is
    /// taken in before each round, and once more when the model is done.
    pub async fn run(&mut self, out: &mut FrameOut) -> LoopEnd {
        loop {
            let sent_in = out.turn().steering().take();
            self.take_in(sent_in, out).await;
            let end = match self.ask(out).await {
                Ok(end) => end,
                Err(frame) => return LoopEnd::Failed(*frame),
            };
            if let Some(usage) = end.captured_usage.as_ref() {
                if let Some(f) = self.meter.record(Totals::from_genai(usage), self.model) {
                    out.send(f);
                }
            }
            if broke_off(&end) {
                return LoopEnd::Failed(self.cut_off("It broke off the answer."));
            }
            let content = end.captured_content.unwrap_or_default();
            let calls: Vec<ToolCall> = content.tool_calls().into_iter().cloned().collect();
            if !content.is_empty() {
                self.messages.push(ChatMessage::assistant(content));
            }
            if calls.is_empty() {
                let sent_in = out.turn().steering().settle();
                if !self.take_in(sent_in, out).await {
                    return LoopEnd::Completed;
                }
                // A question of its own, as far as its tool calls go.
                self.calls.made = 0;
                continue;
            }
            let batch = self.calls.batch(calls, out).await;
            if let Some(end) = self.settle(batch) {
                return end;
            }
        }
    }

    /// Continue a paused turn with the trader's decisions.
    pub async fn resume(
        &mut self,
        pending: Vec<PendingCall>,
        decisions: &std::collections::HashMap<String, bool>,
        note: Option<&str>,
        out: &mut FrameOut,
    ) -> LoopEnd {
        let batch = match self.calls.decide(pending, decisions, note, out).await {
            Ok(b) => b,
            Err(untouched) => return LoopEnd::Unmatched(untouched),
        };
        if let Some(end) = self.settle(batch) {
            return end;
        }
        self.run(out).await
    }

    /// Record a batch's answers; a batch that left calls pending or asked
    /// the trader something ends the loop there. What the trader sent in
    /// meanwhile was not written for the question, so it waits in the chat.
    pub(super) fn settle(&mut self, batch: BatchOutcome) -> Option<LoopEnd> {
        if !batch.responses.is_empty() {
            // A resumed batch answers the same assistant turn as the calls
            // that ran before the pause: one tool message holds them all,
            // which providers that want every result together require.
            match self.messages.last_mut() {
                Some(last) if last.role == genai::chat::ChatRole::Tool => {
                    for r in batch.responses {
                        last.content.push(r);
                    }
                }
                _ => self
                    .messages
                    .push(ChatMessage::tool(MessageContent::from_tool_responses(
                        batch.responses,
                    ))),
            }
        }
        if batch.pending.is_empty() {
            return batch.ended.then_some(LoopEnd::Completed);
        }
        Some(LoopEnd::Paused(batch.pending))
    }

    /// One model request, streamed: prose and reasoning go out as they
    /// arrive; the captured answer, tool calls and usage come back. An
    /// answer that was cut off comes back as a failure: what was shown
    /// stays, and no tool call is taken from it, since its arguments may be
    /// incomplete.
    async fn ask(&mut self, out: &mut FrameOut) -> Result<StreamEnd, Box<Frame>> {
        let mut messages = self.history.to_vec();
        messages.extend(self.messages.iter().cloned());
        // Marked on this request only: the stored run keeps no breakpoint.
        let request = prompt_cache::request(
            self.system,
            messages,
            self.declared.clone(),
            prompt_cache::prompt_cache_points(&self.model.catalog_id),
        );
        let opened = self.client.stream(self.model, request, self.effort).await;
        let mut stream = match opened {
            Ok(r) => r.stream,
            Err(StreamOpenError::Credentials(e)) => {
                return Err(Box::new(Frame::Error {
                    message: e.message().to_string(),
                    kind: e.kind(),
                }))
            }
            Err(StreamOpenError::Provider(e)) => return Err(Box::new(self.provider_error(&e))),
        };
        let mut words = Words::new(self.sent.cover());
        let mut end = None;
        let mut begun = false;
        while let Some(event) = stream.next().await {
            begun |= event.as_ref().is_ok_and(is_answer);
            match event {
                Ok(ChatStreamEvent::Chunk(c)) if !c.content.is_empty() => {
                    self.meter.first_output();
                    words.say(Kind::Prose, &c.content, out);
                }
                Ok(ChatStreamEvent::ReasoningChunk(c)) if !c.content.is_empty() => {
                    self.meter.first_output();
                    words.say(Kind::Reasoning, &c.content, out);
                }
                Ok(ChatStreamEvent::End(e)) => end = Some(e),
                Ok(_) => {}
                Err(e) => {
                    words.end(out);
                    return Err(Box::new(if begun && broken(&e) {
                        self.cut_off(&e.to_string())
                    } else {
                        self.provider_error(&e)
                    }));
                }
            }
        }
        words.end(out);
        // Only an answer the provider finished has an end
        // (vendor/genai-0.7.1/VENDORED.md, 5).
        let Some(mut end) = end else {
            let cut_off = self.cut_off("The stream ended before the answer did.");
            return Err(Box::new(cut_off));
        };
        end.captured_content = end
            .captured_content
            .map(|answer| self.sent.cover_answer(answer));
        Ok(end)
    }

    fn cut_off(&self, cause: &str) -> Frame {
        Frame::Error {
            message: cut_off_message(cause, &self.model.provider_kind, self.sent),
            kind: ErrorKind::Provider,
        }
    }

    fn provider_error(&self, error: &genai::Error) -> Frame {
        Frame::Error {
            message: provider_message(
                &read_genai_error(error),
                &self.model.provider_kind,
                self.sent,
            ),
            kind: ErrorKind::Provider,
        }
    }
}

/// Whether an event is part of the answer.
fn is_answer(event: &ChatStreamEvent) -> bool {
    !matches!(event, ChatStreamEvent::Start | ChatStreamEvent::Heartbeat)
}

/// Whether the stream itself broke: its connection dropped, or it closed in
/// the middle of an event. Anything else is a failure the provider reports.
fn broken(error: &genai::Error) -> bool {
    match error {
        genai::Error::WebStream { .. } => true,
        genai::Error::StreamParse { serde_error, .. } => serde_error.is_eof(),
        _ => false,
    }
}

/// Whether the provider itself says it did not finish.
pub(super) fn broke_off(end: &StreamEnd) -> bool {
    end.captured_stop_reason.as_ref().is_some_and(|reason| {
        BROKEN_OFF
            .iter()
            .any(|broken| reason.raw().eq_ignore_ascii_case(broken))
    })
}

/// Which of a model's two texts a piece belongs to.
#[derive(Clone, Copy, PartialEq)]
pub(super) enum Kind {
    Prose,
    Reasoning,
}

/// The model's words on their way to the page, the key taken out.
pub(super) struct Words {
    cover: Cover,
    kind: Kind,
}

impl Words {
    pub(super) fn new(cover: Cover) -> Words {
        Words {
            cover,
            kind: Kind::Prose,
        }
    }

    pub(super) fn say(&mut self, kind: Kind, piece: &str, out: &mut FrameOut) {
        if kind != self.kind {
            self.end(out);
            self.kind = kind;
        }
        let shown = self.cover.push(piece);
        self.send(shown, out);
    }

    /// The text has ended, or the other one goes on.
    pub(super) fn end(&mut self, out: &mut FrameOut) {
        let held = self.cover.finish();
        self.send(held, out);
    }

    fn send(&self, delta: String, out: &mut FrameOut) {
        if !delta.is_empty() {
            out.send(match self.kind {
                Kind::Prose => Frame::Token { delta },
                Kind::Reasoning => Frame::Reasoning { delta },
            });
        }
    }
}

/// The tools as genai declares them to the provider.
pub fn declare(specs: &[&ToolSpec]) -> Vec<Tool> {
    specs
        .iter()
        .map(|s| {
            Tool::new(s.name)
                .with_description(s.description.to_string())
                .with_schema(s.parameters.clone())
        })
        .collect()
}

const NOT_RUN: &str = "Tool call was not executed: the turn was stopped.";
/// What a model reads of a call that changes something and was cut off.
pub const NOT_KNOWN: &str =
    "This was cut off while it was being carried out, so what became of it \
is not known. Read the order book and the positions before anything else, and do not try it again \
unless the trader asks for it.";

/// The answers to calls that never ran because the run ended first (a
/// stop during a batch), so the stored run stays a valid conversation. What
/// became of the change `at_work`, a call that had begun, is not known.
pub fn unanswered(messages: &[ChatMessage], at_work: Option<&str>) -> Option<ChatMessage> {
    let asked: Vec<&ToolCall> = messages.last()?.content.tool_calls();
    if asked.is_empty() {
        return None;
    }
    Some(ChatMessage::tool(MessageContent::from_tool_responses(
        asked
            .iter()
            .map(|c| {
                let cut_off = at_work == Some(c.call_id.as_str());
                ToolResponse::new(&c.call_id, if cut_off { NOT_KNOWN } else { NOT_RUN })
            })
            .collect::<Vec<_>>(),
    )))
}
