//! One batch of tool calls the model asked for (agno's
//! `run_function_calls`), and the trader's decisions on a paused batch
//! (agno's `continue_run`).
//!
//! In order, each call is counted against the run's limit, found among
//! the run's tools, its arguments read, and then either run (a tool that
//! needs no approval) or set aside for approval. A call over the limit, to
//! a tool the run was not given, or with arguments that are not an object
//! gets agno's own answer and no frames. A run that set calls aside pauses
//! once the batch is done. A call that goes through the tool directory is the
//! tool it names from here on ([`Directory::meant`]).
//!
//! A question to the trader ends the answer with its batch
//! ([`AgentTool::ends_answer`]). Nothing that needs approval is asked for
//! beside one: the answer may change it. The web shows the approval card all
//! the same and then refuses what the trader approved.

use super::failures::{self, Ended};
use super::output::FrameOut;
use super::repeats::Repeats;
use super::TOOL_CALL_LIMIT;
use crate::agent::contract::frames::{Frame, NoticeLevel, Requirement};
use crate::agent::contract::tool::{AgentTool, ToolCtx, ToolOutcome};
use crate::agent::redact::{redact, redact_map};
use crate::agent::tool_guard::{self, read_arguments};
use crate::agent::tools::ask;
use crate::agent::tools::directory::{Directory, Meant};
use futures_util::FutureExt;
use genai::chat::{ToolCall, ToolResponse};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::collections::HashMap;
use std::sync::Arc;
use std::time::Instant;

/// A call set aside for the trader's approval.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PendingCall {
    pub call: ToolCall,
    pub args: Map<String, Value>,
    pub requirement: Requirement,
}

/// What a batch left behind.
#[derive(Debug, Default)]
pub struct BatchOutcome {
    pub responses: Vec<ToolResponse>,
    pub pending: Vec<PendingCall>,
    /// The trader was asked something, and the answer ends here.
    pub ended: bool,
}

/// The rest of the run's tool-calling state.
pub struct Calls<'a> {
    pub ctx: &'a ToolCtx,
    pub tools: &'a [Arc<dyn AgentTool>],
    /// Which of them the model reaches by name only.
    pub directory: &'a Directory,
    /// Calls counted so far in this run (paused ones included).
    pub made: usize,
    /// Calls made again and again since the trader last said something.
    pub repeats: Repeats,
}

fn limit_reached(name: &str) -> String {
    format!(
        "Tool call limit reached. Tool call {} not executed. Don't try to execute it again.",
        name
    )
}

impl Calls<'_> {
    fn find(&self, name: &str) -> Option<&Arc<dyn AgentTool>> {
        self.tools.iter().find(|t| t.spec().name == name)
    }

    /// The tool a call is for, with its arguments; else what the model is
    /// told of a call that runs nothing.
    fn meant(&self, call: &ToolCall) -> Result<Meant, String> {
        if let Some(meant) = self.directory.meant(call) {
            return meant;
        }
        let tool = self.find(&call.fn_name).ok_or(tool_guard::UNKNOWN_TOOL)?;
        Ok((tool.clone(), read_arguments(&call.fn_arguments)?))
    }

    /// Run or set aside every call of one model turn.
    pub async fn batch(&mut self, calls: Vec<ToolCall>, out: &mut FrameOut) -> BatchOutcome {
        let mut outcome = BatchOutcome::default();
        let asks_trader = calls
            .iter()
            .any(|c| self.find(&c.fn_name).is_some_and(|t| t.ends_answer()));
        for (i, mut call) in calls.into_iter().enumerate() {
            if call.call_id.is_empty() {
                call.call_id = format!("{}#{}", call.fn_name, self.made + i + 1);
            }
            self.made += 1;
            if self.made > TOOL_CALL_LIMIT {
                outcome.responses.push(ToolResponse::new(
                    &call.call_id,
                    limit_reached(&call.fn_name),
                ));
                continue;
            }
            let (tool, args) = match self.meant(&call) {
                Ok(meant) => meant,
                Err(message) => {
                    outcome
                        .responses
                        .push(ToolResponse::new(&call.call_id, message));
                    continue;
                }
            };
            if tool.spec().needs_approval {
                if asks_trader {
                    let text = ask::alongside(&call.fn_name);
                    outcome
                        .responses
                        .push(ToolResponse::new(&call.call_id, text));
                } else {
                    outcome.pending.push(pending(&call, &tool, args));
                }
                continue;
            }
            let ran = self.execute(&tool, &call.call_id, args, out).await;
            outcome.ended |= tool.ends_answer() && ran.is_ok();
            outcome
                .responses
                .push(ToolResponse::new(&call.call_id, ran.into_text()));
        }
        outcome
    }

    /// Run one tool with its frames: the arguments checked first, the
    /// result redacted for the screen, the run's renderings after a
    /// success. What the model reads of it comes back.
    pub async fn execute(
        &mut self,
        tool: &Arc<dyn AgentTool>,
        call_id: &str,
        args: Map<String, Value>,
        out: &mut FrameOut,
    ) -> ToolOutcome {
        let spec = tool.spec();
        let doing = tool.at_work(&args);
        let repeated = self.repeats.saw(spec.name, &args, &doing.phrase);
        out.send_start(
            Frame::ToolStart {
                id: call_id.into(),
                name: spec.name.into(),
                args: tool.listed_args(&args),
                writes: spec.needs_approval,
            },
            doing,
        );
        if let Some(message) = repeated {
            out.send(Frame::Notice {
                level: NoticeLevel::Warning,
                message,
            });
        }
        let started = Instant::now();
        let (outcome, loaded) = self.answer(tool, &args).await;
        let Ended {
            failed,
            reason,
            unclear,
        } = if loaded {
            Ended::default()
        } else {
            failures::ended(&outcome)
        };
        // A read is labelled for `show_data`; what changes something is not one.
        let outcome = match outcome {
            ToolOutcome::Ok(text) if !spec.needs_approval => {
                ToolOutcome::Ok(self.ctx.results.stamp(spec.name, text, &args))
            }
            other => other,
        };
        out.send(Frame::ToolEnd {
            id: call_id.into(),
            name: spec.name.into(),
            ok: outcome.is_ok(),
            result: redact(&Value::String(outcome.text().to_string())),
            duration: Some(started.elapsed().as_secs_f64()),
            loaded,
            failed,
            reason,
            unclear,
        });
        if outcome.is_ok() {
            for frame in self.ctx.viz.drain() {
                out.send(frame);
            }
        }
        if loaded {
            return outcome;
        }
        self.directory.answered(spec, outcome)
    }

    /// The call itself, its arguments checked first. True with it when it
    /// answered only the schema the model had not read, so nothing ran.
    async fn answer(
        &self,
        tool: &Arc<dyn AgentTool>,
        args: &Map<String, Value>,
    ) -> (ToolOutcome, bool) {
        let spec = tool.spec();
        let checked = match tool_guard::validate(&spec.parameters, args) {
            Ok(checked) => checked,
            Err(refusals) => {
                let why = tool_guard::correction(spec.name, &refusals, args);
                if let Some(details) = self.directory.details(spec, &refusals, &why) {
                    return (ToolOutcome::Retry(details), true);
                }
                tracing::warn!(
                    "Agent tool {} refused its arguments ({} errors, {} argument keys)",
                    spec.name,
                    refusals.len(),
                    args.len()
                );
                return (ToolOutcome::Retry(why), false);
            }
        };
        let ran = std::panic::AssertUnwindSafe(tool.call(self.ctx, checked))
            .catch_unwind()
            .await;
        let outcome = ran.unwrap_or_else(|_| {
            tracing::error!("Agent tool {} failed unexpectedly", spec.name);
            ToolOutcome::Retry(format!(
                "{} failed inside OpenAlgo. This is a platform failure: report it to the user rather than calling the tool again.",
                spec.name
            ))
        });
        (outcome, false)
    }

    /// Apply the trader's decisions to a paused batch (keyed by tool call
    /// id or requirement id): approved calls run, rejected ones answer the
    /// trader's note, undecided ones stay pending. When no decision matched
    /// any pending call the batch comes back untouched (it stays paused).
    pub async fn decide(
        &mut self,
        pending: Vec<PendingCall>,
        decisions: &HashMap<String, bool>,
        note: Option<&str>,
        out: &mut FrameOut,
    ) -> Result<BatchOutcome, Vec<PendingCall>> {
        let decision = |p: &PendingCall| {
            decisions
                .get(&p.call.call_id)
                .or_else(|| decisions.get(&p.requirement.id))
                .copied()
        };
        if !pending.iter().any(|p| decision(p).is_some()) {
            return Err(pending);
        }
        let mut outcome = BatchOutcome::default();
        for p in pending {
            match decision(&p) {
                None => outcome.pending.push(p),
                Some(false) => outcome.responses.push(ToolResponse::new(
                    &p.call.call_id,
                    note.filter(|n| !n.is_empty())
                        .unwrap_or("Function call was rejected by the user"),
                )),
                Some(true) => {
                    // The run's tools are rebuilt for the resume: a tool the
                    // run no longer has (trading switched off meanwhile) is
                    // not run, and the trader who approved it is told so.
                    let text = match self.find(&p.call.fn_name).cloned() {
                        Some(tool) => self
                            .execute(&tool, &p.call.call_id, p.args, out)
                            .await
                            .into_text(),
                        None => not_run(&p, out),
                    };
                    outcome
                        .responses
                        .push(ToolResponse::new(&p.call.call_id, text));
                }
            }
        }
        Ok(outcome)
    }
}

/// An approved call whose tool is gone: its step says it did not happen.
/// What the model reads of it comes back.
fn not_run(p: &PendingCall, out: &mut FrameOut) -> String {
    let (id, name) = (p.call.call_id.clone(), p.call.fn_name.clone());
    out.send(Frame::ToolStart {
        id: id.clone(),
        name: name.clone(),
        args: redact_map(&p.args),
        writes: true,
    });
    out.send(Frame::ToolEnd {
        id,
        name,
        ok: false,
        result: tool_guard::UNKNOWN_TOOL.into(),
        duration: None,
        loaded: false,
        failed: true,
        reason: Some(failures::SWITCHED_OFF.into()),
        unclear: false,
    });
    tool_guard::UNKNOWN_TOOL.to_string()
}

fn pending(call: &ToolCall, tool: &Arc<dyn AgentTool>, args: Map<String, Value>) -> PendingCall {
    let spec = tool.spec();
    let card = tool.card(&args);
    // Approve stays off for what did not arrive and for what the card could
    // not show as it is.
    let mut missing = tool_guard::missing_arguments(&spec.parameters, &args);
    for field in card.unshown {
        if !missing.contains(&field) {
            missing.push(field);
        }
    }
    PendingCall {
        requirement: Requirement {
            id: format!("req-{}", uuid::Uuid::new_v4()),
            tool_call_id: call.call_id.clone(),
            tool_name: spec.name.into(),
            args: card.args,
            missing,
            kind: "confirmation".into(),
        },
        call: call.clone(),
        args,
    }
}
