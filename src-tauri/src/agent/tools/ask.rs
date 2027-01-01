//! Questions the model puts to the trader, answered with buttons (the web's
//! `services/agent/tools/ask.py`, openalgo#2608).
//!
//! `ask_trader` shows one to six questions as a card, each with its likely
//! answers as buttons and room for the trader's own words, and the answer
//! ends with the call ([`AgentTool::ends_answer`]). Nothing waits for the
//! trader: what they pick is their next message, a `Q:` and an `A:` line for
//! each question, stored and read like any other.
//!
//! **An answer is never an approval.** It is text for the model. An order the
//! model then asks for waits on its own card, and one it asks for beside the
//! question is not asked for at all ([`alongside`]).
//!
//! The questions are the model's text, so they are read leniently and cut,
//! not trusted: an option given as plain text is a label, a label that looks
//! like one before it is dropped (neither the trader nor the answer could say
//! which row was picked), and text past a limit is cut. A label becomes the
//! trader's word once it is picked, so nothing on the card is there that they
//! cannot see ([`reordering::seen`]). Only a call with no question in it is
//! refused.

use super::specs;
use crate::agent::contract::frames::{AnswerOption, CardQuestion, Frame};
use crate::agent::contract::tool::{
    AgentTool, Surfaces, ToolCtx, ToolGroup, ToolOutcome, ToolSpec,
};
use crate::agent::prompts::untrusted::wrap_tool_result;
use crate::agent::reordering;
use crate::agent::words;
use async_trait::async_trait;
use serde_json::{Map, Value};
use std::sync::Arc;

const TOOL: &str = "ask_trader";

const MAX_QUESTIONS: usize = 6;
const MAX_OPTIONS: usize = 12;
const MAX_QUESTION_CHARS: usize = 2000;
const MAX_HEADER_CHARS: usize = 40;
const MAX_LABEL_CHARS: usize = 120;
const MAX_DESCRIPTION_CHARS: usize = 400;

/// What the model reads once the card is shown.
const ASKED: &str = "The trader sees your questions as a card with the options as buttons. End your turn now, without writing anything more: their answer arrives as their next message, a 'Q:' and 'A:' pair per question.";
/// What the model reads where no card can be shown; its answer goes on.
const NOT_SHOWN: &str =
    "The questions could not be shown as a card here. Ask them in the words of your answer.";
const NO_QUESTION: &str = "it holds no question to show";
const NO_QUESTION_FIX: &str = "Send a list of one to six objects, each with a question and up to twelve options that each have a label.";

/// The `ask` toolkit: the typed chats. A spoken answer has no card.
pub const GROUP: ToolGroup = ToolGroup {
    key: "ask",
    surfaces: Surfaces::CHAT_AND_CHART,
    requires: &[],
    order: 48,
    description: "Ask the trader questions with their likely answers as buttons. The turn ends with the questions and their answer is their next message.",
    build,
};

fn build(_ctx: &ToolCtx) -> Vec<Arc<dyn AgentTool>> {
    specs::web_or_log(GROUP.key, TOOL)
        .map(|spec| Arc::new(AskTrader(spec)) as Arc<dyn AgentTool>)
        .into_iter()
        .collect()
}

/// What the model reads for a call that needs approval and came beside the
/// question (the web's `ASKED_ALONGSIDE`).
pub fn alongside(tool: &str) -> String {
    format!(
        "You asked the trader in the same message, so {} was not run: their answer may change it. End your turn now; act on their answer when it arrives as their next message.",
        tool.chars().take(80).collect::<String>()
    )
}

/// One line of at most `limit` characters that can be seen.
fn line(value: Option<&Value>, limit: usize) -> Option<String> {
    let text = reordering::seen(value?.as_str()?);
    cut(&words::split(&text).collect::<Vec<_>>().join(" "), limit)
}

/// At most `limit` characters of a text, all of them seen; none when nothing
/// is left. Read again after the cut, which can leave a joiner with nothing
/// to join.
fn cut(text: &str, limit: usize) -> Option<String> {
    let text = reordering::seen(text);
    let kept: String = text.trim().chars().take(limit).collect();
    let kept = reordering::seen(&kept);
    let kept = kept.trim();
    (!kept.is_empty()).then(|| kept.to_string())
}

fn option(value: &Value) -> Option<AnswerOption> {
    let label = match value {
        Value::String(_) => Some(value),
        _ => value.get("label"),
    };
    Some(AnswerOption {
        label: line(label, MAX_LABEL_CHARS)?,
        description: line(value.get("description"), MAX_DESCRIPTION_CHARS),
    })
}

fn question(value: &Value) -> Option<CardQuestion> {
    let text = cut(value.get("question")?.as_str()?, MAX_QUESTION_CHARS)?;
    let mut options: Vec<AnswerOption> = Vec::new();
    let offered = value.get("options").and_then(Value::as_array);
    for next in offered.into_iter().flatten().filter_map(option) {
        if options.len() == MAX_OPTIONS {
            break;
        }
        let look = reordering::look(&next.label);
        if options.iter().all(|o| reordering::look(&o.label) != look) {
            options.push(next);
        }
    }
    let several = |name: &str| value.get(name) == Some(&Value::Bool(true));
    Some(CardQuestion {
        question: text,
        header: line(value.get("header"), MAX_HEADER_CHARS),
        multi_select: several("multiSelect") || several("multi_select"),
        options,
    })
}

/// The questions a call asks, cut to the limits; empty when it asks none.
fn parse(raw: Option<&Value>) -> Vec<CardQuestion> {
    raw.and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(question)
        .take(MAX_QUESTIONS)
        .collect()
}

/// `ask_trader(questions)`.
struct AskTrader(ToolSpec);

#[async_trait]
impl AgentTool for AskTrader {
    fn spec(&self) -> &ToolSpec {
        &self.0
    }

    fn ends_answer(&self) -> bool {
        true
    }

    async fn call(&self, ctx: &ToolCtx, args: Map<String, Value>) -> ToolOutcome {
        let questions = parse(args.get("questions"));
        if questions.is_empty() {
            return ToolOutcome::invalid_argument("questions", NO_QUESTION, Some(NO_QUESTION_FIX));
        }
        let card = Frame::Question {
            id: format!("q_{}", uuid::Uuid::new_v4().simple()),
            questions,
        };
        if !ctx.viz.emit_frame(TOOL, card) {
            return ToolOutcome::Retry(NOT_SHOWN.into());
        }
        ToolOutcome::Ok(wrap_tool_result(TOOL, ASKED, &[]))
    }
}

#[cfg(test)]
mod tests;
