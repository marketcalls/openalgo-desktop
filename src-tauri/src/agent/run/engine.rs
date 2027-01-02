//! The turn of an AI engine (`agent::engines`): its program has the model and
//! asks it on by itself, so there is no loop over requests here. This reads
//! what the program does and runs the tools it calls, by the same rules and
//! in the same place as for any model ([`super::calls`]).
//!
//! - A call that needs the trader's approval ends the answer. The engine is
//!   told that nothing was done, and what it still writes is not shown. The
//!   trader's answer is carried out before the engine is started again, which
//!   happens at most once and only tells it what became of the call.
//! - What the trader sends meanwhile is taken in when the engine is done. The
//!   web puts it into the running answer.
//! - An engine that used something of its own loses its program at once; the
//!   turn fails, and nothing it asked for waits for an approval.

use super::calls::PendingCall;
use super::output::FrameOut;
use super::turn::{Kind, LoopEnd, Turn, Words};
use super::Answered;
use crate::agent::contract::frames::{ErrorKind, Frame};
use crate::agent::engines::answer::{Answer, Event, Over};
use crate::agent::engines::bridge::{Answer as Reply, Asked};
use crate::agent::engines::pins::{outcomes, Outcome};
use crate::agent::engines::protocol::{Attached, Breach, Failure, Question};
use crate::agent::engines::turn::EngineTurn;
use genai::chat::{BinarySource, ChatMessage, ChatRole, ContentPart, MessageContent, ToolCall};
use serde_json::Value;
use std::time::Duration;
use tokio::time::timeout;

/// How long an engine may go on once the trader is asked: it ends its answer
/// and saves its record of the chat.
const TO_WIND_UP: Duration = Duration::from_secs(20);

/// What an engine is told beside the prompt every model has.
const TOLD: &str = "\
ON THIS COMPUTER
- You reach OpenAlgo, the market and the account only through OpenAlgo's tools. You have no other \
tool: no files, no shell, no web pages of your own. Never try to use one.
- A call that the trader must approve, such as an order, does not wait for them: it answers that \
they are being asked, and nothing has been done by then. End your answer there. OpenAlgo carries \
out what they decide and then sends you what became of it.
- Make one such call at a time. Say that an order was placed only where OpenAlgo has told you so, \
and never ask for the same one again unless the trader wants it.";

/// What an engine reads for a call that waits for the trader.
fn asking(tool: &str) -> String {
    format!(
        "OpenAlgo is asking the trader to approve {tool} now. It has not run and nothing was done. \
         End your answer now and call no other tool: what the trader decides comes with the next \
         message."
    )
}
const ASKED: &str = "End your answer now and call no other tool: the trader's answer comes with \
the next message.";
const ENDING: &str = "This was not run: the trader is being asked something, and this answer ends \
here. Ask for it again afterwards if it is still needed.";
/// The trader's decision stands whatever becomes of the engine.
const CARRIED_OUT: &str = "Your decision was carried out, as the steps above show.";
/// What became of an approved call whose answer is missing, which cannot be.
const NO_ANSWER: &str = "OpenAlgo has no answer to this. Read the order book before anything else.";

/// The text of the answer since its last tool call.
struct Said {
    words: Words,
    text: String,
}

impl Turn<'_> {
    /// Ask the engine the trader's question, or tell it what they decided.
    pub(super) async fn run_engine(
        &mut self,
        mut engine: EngineTurn,
        resume: Option<Answered>,
        out: &mut FrameOut,
    ) -> LoopEnd {
        let (question, decided) = match resume {
            None => (self.asked(&engine), false),
            Some((pending, decisions, note)) => {
                let waited = pending.clone();
                let decided = self.calls.decide(pending, &decisions, note.as_deref(), out);
                let batch = match decided.await {
                    Ok(batch) => batch,
                    Err(untouched) => return LoopEnd::Unmatched(untouched),
                };
                if let Some(end) = self.settle(batch) {
                    return end;
                }
                let question = Question {
                    text: EngineTurn::answered(&self.outcomes(&waited)),
                    ..Question::default()
                };
                (question, true)
            }
        };
        let question = Question {
            system: format!("{}\n\n{TOLD}", self.system),
            effort: self.effort,
            ..question
        };
        let tools = self.calls.directory.offered(self.calls.tools);
        match engine.begin(tools, question).await {
            Ok(answer) => self.listen(answer, engine, out).await,
            Err(not) => LoopEnd::Failed(Frame::Error {
                message: match decided {
                    true => format!("{CARRIED_OUT} {}", not.why),
                    false => not.why,
                },
                kind: not.kind,
            }),
        }
    }

    fn outcomes(&self, waited: &[PendingCall]) -> Vec<Outcome> {
        outcomes(waited, &self.messages, NO_ANSWER)
    }

    /// The trader's message with what rides with it, as the run keeps it.
    fn asked(&self, engine: &EngineTurn) -> Question {
        let mut question = Question::default();
        let parts = self.messages.iter().flat_map(|m| m.content.iter());
        for part in parts {
            match part {
                ContentPart::Text(text) => question.text.push_str(text),
                ContentPart::Binary(file) => {
                    let BinarySource::Base64(data) = &file.source else {
                        continue;
                    };
                    let attached = Attached {
                        name: file.name.clone().unwrap_or_default(),
                        mime: file.content_type.clone(),
                        base64: data.to_string(),
                    };
                    match file.content_type.starts_with("image/") {
                        true => question.images.push(attached),
                        false => question.documents.push(attached),
                    }
                }
                _ => {}
            }
        }
        question.text = engine.asked(&question.text, self.history);
        question
    }

    async fn listen(
        &mut self,
        mut answer: Answer,
        mut engine: EngineTurn,
        out: &mut FrameOut,
    ) -> LoopEnd {
        let mut said = Said {
            words: Words::new(self.sent.cover()),
            text: String::new(),
        };
        let over = loop {
            match answer.next().await {
                Event::Session(session) => engine.keep_session(session).await,
                Event::Prose(text) => {
                    self.meter.first_output();
                    said.text.push_str(&text);
                    said.words.say(Kind::Prose, &text, out);
                }
                Event::Thinking(text) => {
                    self.meter.first_output();
                    said.words.say(Kind::Reasoning, &text, out);
                }
                Event::Used(used) => {
                    let frame = self.meter.record_engine(used, self.model);
                    frame.into_iter().for_each(|frame| out.send(frame));
                }
                Event::Called(asked) => {
                    said.words.end(out);
                    let ended = self.call(asked, &mut said, &mut answer, out).await;
                    if let Some(end) = ended {
                        return self.wind_up(answer, engine, end, out).await;
                    }
                }
                Event::Finished => {
                    said.words.end(out);
                    self.keep(&mut said, None);
                    let sent_in = out.turn().steering().settle();
                    if !self.take_in(sent_in, out).await {
                        break None;
                    }
                    // A question of its own, as far as its tool calls go.
                    self.calls.made = 0;
                    answer.go_on(&self.last_text());
                }
                Event::Over(over) => break Some(over),
            }
        };
        said.words.end(out);
        self.keep(&mut said, None);
        let breach = match over {
            Some(Over::Failed(failure)) => {
                if failure == Failure::SessionGone {
                    engine.lost_session().await;
                }
                return LoopEnd::Failed(engine.failed(&failure));
            }
            Some(Over::Broke(breach)) => Some(breach),
            None => {
                engine.told(&self.calls.ctx.run_id).await;
                answer.finish().await
            }
        };
        match breach {
            Some(breach) => LoopEnd::Failed(engine.broke(&breach).await),
            None => LoopEnd::Completed,
        }
    }

    /// Run one call, and answer it. How the turn ends, where it ends with it:
    /// the trader is asked something.
    async fn call(
        &mut self,
        asked: Asked,
        said: &mut Said,
        answer: &mut Answer,
        out: &mut FrameOut,
    ) -> Option<LoopEnd> {
        // An engine that has given up on a call may make it again.
        if asked.is_withdrawn() {
            return None;
        }
        let name = asked.name.clone();
        let call = ToolCall {
            call_id: format!("engine-{}", uuid::Uuid::new_v4().simple()),
            fn_name: name.clone(),
            fn_arguments: Value::Object(asked.args.clone()),
            thought_signatures: None,
        };
        self.keep(said, Some(call.clone()));
        let batch = self.calls.batch(vec![call], out);
        let batch = answer.meanwhile(batch).await;
        let text = batch.responses.first().map(|r| r.content.clone());
        let end = self.settle(batch);
        asked.answer(Reply {
            text: match (&end, text) {
                (None, text) => text.unwrap_or_default(),
                (Some(_), Some(text)) => format!("{text}\n{ASKED}"),
                (Some(_), None) => asking(&name),
            },
            failed: false,
        });
        end
    }

    /// The trader is asked something, so the answer is over. The engine ends
    /// its own; what it says is not shown, and nothing it calls is run. One
    /// that just stops changes nothing of what the trader is asked. One that
    /// breaks the rules has asked for nothing.
    async fn wind_up(
        &mut self,
        mut answer: Answer,
        mut engine: EngineTurn,
        end: LoopEnd,
        out: &mut FrameOut,
    ) -> LoopEnd {
        if matches!(end, LoopEnd::Paused(_)) {
            engine.owe(&self.calls.ctx.run_id).await;
        }
        let heard = timeout(TO_WIND_UP, self.hear_out(&mut answer, &mut engine, out)).await;
        let breach = match heard {
            Ok(Some(breach)) => Some(breach),
            Ok(None) => answer.finish().await,
            Err(_) => None,
        };
        match breach {
            Some(breach) => LoopEnd::Failed(engine.broke(&breach).await),
            None => end,
        }
    }

    async fn hear_out(
        &mut self,
        answer: &mut Answer,
        engine: &mut EngineTurn,
        out: &mut FrameOut,
    ) -> Option<Breach> {
        loop {
            match answer.next().await {
                Event::Called(asked) => asked.answer(Reply {
                    text: ENDING.into(),
                    failed: true,
                }),
                Event::Used(used) => {
                    let frame = self.meter.record_engine(used, self.model);
                    frame.into_iter().for_each(|frame| out.send(frame));
                }
                Event::Session(session) => engine.keep_session(session).await,
                Event::Prose(_) | Event::Thinking(_) => {}
                Event::Finished | Event::Over(Over::Failed(_)) => return None,
                Event::Over(Over::Broke(breach)) => return Some(breach),
            }
        }
    }

    /// Put what was said, and a call, among the run's messages.
    fn keep(&mut self, said: &mut Said, call: Option<ToolCall>) {
        let text = std::mem::take(&mut said.text);
        let text = (!text.is_empty()).then_some(ContentPart::Text(text));
        let parts: Vec<ContentPart> = text
            .into_iter()
            .chain(call.map(ContentPart::ToolCall))
            .collect();
        if !parts.is_empty() {
            let content = MessageContent::from_parts(parts);
            self.messages.push(ChatMessage::assistant(content));
        }
    }

    /// The message that was taken in last.
    fn last_text(&self) -> String {
        let last = self.messages.last().filter(|m| m.role == ChatRole::User);
        last.and_then(|m| m.content.joined_texts())
            .unwrap_or_default()
    }
}
