//! One batch of tool calls the model asked for (agno's
//! `run_function_calls`), and the trader's decisions on a paused batch
//! (agno's `continue_run`).
//!
//! In order, each call is counted against the run's limit, found among
//! the run's tools, its arguments read, and then either run or set aside for
//! approval: every call of a tool that needs one, and one whose tool asks
//! for it just then (`AgentTool::asks`), which the run's earlier calls can
//! be the reason for. Only a call that does nothing but save may run without
//! one, where the chat is at Full access and nothing from outside may have
//! asked for it (`bots::levels`). A call over the limit, to
//! a tool the run was not given, or with arguments that are not an object
//! gets agno's own answer and no frames. A run that set calls aside pauses
//! once the batch is done.

use super::output::FrameOut;
use super::TOOL_CALL_LIMIT;
use crate::agent::bots::lasting::Why;
use crate::agent::bots::levels::{self, Verdict};
use crate::agent::contract::frames::{Frame, Requirement};
use crate::agent::contract::tool::{AgentTool, Asked, Card, ToolCtx, ToolOutcome};
use crate::agent::prompts::untrusted::is_from_outside;
use crate::agent::redact::redact;
use crate::agent::safety::approval;
use crate::agent::tool_guard::{self, read_arguments};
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
    /// The change the card shows, where the call asked for the approval
    /// itself (`Asked::mark`).
    #[serde(default)]
    pub mark: Option<String>,
}

/// What a batch left behind.
#[derive(Debug, Default)]
pub struct BatchOutcome {
    pub responses: Vec<ToolResponse>,
    pub pending: Vec<PendingCall>,
}

/// The rest of the run's tool-calling state.
pub struct Calls<'a> {
    pub ctx: &'a ToolCtx,
    pub tools: &'a [Arc<dyn AgentTool>],
    /// Calls counted so far in this run (paused ones included).
    pub made: usize,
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

    /// Run or set aside every call of one model turn.
    pub async fn batch(&mut self, calls: Vec<ToolCall>, out: &mut FrameOut) -> BatchOutcome {
        let mut outcome = BatchOutcome::default();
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
            let Some(tool) = self.find(&call.fn_name).cloned() else {
                outcome
                    .responses
                    .push(ToolResponse::new(&call.call_id, tool_guard::UNKNOWN_TOOL));
                continue;
            };
            let args = match read_arguments(&call.fn_arguments) {
                Ok(a) => a,
                Err(message) => {
                    outcome
                        .responses
                        .push(ToolResponse::new(&call.call_id, message));
                    continue;
                }
            };
            let asked = self.asked(&tool, &args).await;
            let verdict = match asked {
                None => self.by_level(&tool, &args).await,
                Some(_) => Verdict::Asks(None),
            };
            let text = match verdict {
                Verdict::Runs => self.save_by_level(&tool, &call.call_id, args, out).await,
                Verdict::Asks(why) if asked.is_some() || tool.spec().needs_approval => {
                    outcome
                        .pending
                        .push(pending(&call, &tool, args, asked, why));
                    continue;
                }
                Verdict::Asks(_) => self.execute(&tool, &call.call_id, args, None, out).await,
            };
            outcome
                .responses
                .push(ToolResponse::new(&call.call_id, text));
        }
        outcome
    }

    /// What the trader is asked before this call. Arguments the schema
    /// refuses ask nothing: the call is answered with the correction.
    async fn asked(&self, tool: &Arc<dyn AgentTool>, args: &Map<String, Value>) -> Option<Asked> {
        let checked = tool_guard::validate(&tool.spec().parameters, args).ok()?;
        tool.asks(self.ctx, &checked).await
    }

    /// What the chat's approval level makes of a call the trader would be
    /// asked about. It answers for a save alone, as the chat stands at this
    /// moment.
    async fn by_level(&self, tool: &Arc<dyn AgentTool>, args: &Map<String, Value>) -> Verdict {
        if tool.spec().needs_approval && tool.only_saves(args) {
            return levels::of_a_save(self.ctx).await;
        }
        Verdict::Asks(None)
    }

    /// Run a save the chat's level answered for. What a card could not have
    /// shown whole is not run, and the level's decision is in the audit trail
    /// before the save is made.
    async fn save_by_level(
        &self,
        tool: &Arc<dyn AgentTool>,
        call_id: &str,
        args: Map<String, Value>,
        out: &mut FrameOut,
    ) -> String {
        let name = tool.spec().name;
        let card = tool.card(&args);
        let missing = missing(tool, &args, &card);
        if missing.is_empty() {
            approval::by_level(self.ctx, call_id, name, &card.args).await;
            return self.execute(tool, call_id, args, None, out).await;
        }
        let refusal = levels::unshown(name, &missing);
        out.send(Frame::ToolStart {
            id: call_id.into(),
            name: name.into(),
            args: tool.listed_args(&args),
        });
        out.send(Frame::ToolEnd {
            id: call_id.into(),
            name: name.into(),
            ok: false,
            result: Value::String(refusal.clone()),
            duration: None,
        });
        refusal
    }

    /// Run one tool with its frames: the arguments checked first, the
    /// result redacted for the screen, the run's renderings after a
    /// success. `mark` is the change the trader approved, where the call
    /// asked for that itself. Answers what the model reads.
    pub async fn execute(
        &self,
        tool: &Arc<dyn AgentTool>,
        call_id: &str,
        args: Map<String, Value>,
        mark: Option<&str>,
        out: &mut FrameOut,
    ) -> String {
        let spec = tool.spec();
        out.send(Frame::ToolStart {
            id: call_id.into(),
            name: spec.name.into(),
            args: tool.listed_args(&args),
        });
        let started = Instant::now();
        let outcome = match tool_guard::validate(&spec.parameters, &args) {
            Ok(checked) => {
                let running = match mark {
                    Some(mark) => tool.call_approved(self.ctx, checked, mark),
                    None => tool.call(self.ctx, checked),
                };
                match std::panic::AssertUnwindSafe(running).catch_unwind().await {
                    Ok(o) => o,
                    Err(_) => {
                        tracing::error!("Agent tool {} failed unexpectedly", spec.name);
                        ToolOutcome::Retry(format!(
                            "{} failed inside OpenAlgo. This is a platform failure: report it to the user rather than calling the tool again.",
                            spec.name
                        ))
                    }
                }
            }
            Err(refusals) => {
                tracing::warn!(
                    "Agent tool {} refused its arguments ({} errors, {} argument keys)",
                    spec.name,
                    refusals.len(),
                    args.len()
                );
                ToolOutcome::Retry(tool_guard::correction(spec.name, &refusals, &args))
            }
        };
        out.send(Frame::ToolEnd {
            id: call_id.into(),
            name: spec.name.into(),
            ok: outcome.is_ok(),
            result: redact(&Value::String(outcome.text().to_string())),
            duration: Some(started.elapsed().as_secs_f64()),
        });
        if outcome.is_ok() {
            for frame in self.ctx.viz.drain() {
                out.send(frame);
            }
        }
        let (ToolOutcome::Ok(answer) | ToolOutcome::Retry(answer)) = outcome;
        if is_from_outside(&answer) {
            self.ctx.outside.note();
        }
        answer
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
                    // not run.
                    let text = match self.find(&p.call.fn_name).cloned() {
                        Some(tool) => {
                            let mark = p.mark.as_deref();
                            self.execute(&tool, &p.call.call_id, p.args, mark, out)
                                .await
                        }
                        None => tool_guard::UNKNOWN_TOOL.to_string(),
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

/// What of a call keeps Approve off: what did not arrive, and what the card
/// could not show as it is.
fn missing(tool: &Arc<dyn AgentTool>, args: &Map<String, Value>, card: &Card) -> Vec<String> {
    let mut missing = tool_guard::missing_arguments(&tool.spec().parameters, args);
    for field in &card.unshown {
        if !missing.contains(field) {
            missing.push(field.clone());
        }
    }
    missing
}

fn pending(
    call: &ToolCall,
    tool: &Arc<dyn AgentTool>,
    args: Map<String, Value>,
    asked: Option<Asked>,
    why: Option<Why>,
) -> PendingCall {
    let spec = tool.spec();
    let (card, mark, reason) = match asked {
        Some(asked) => (asked.card, Some(asked.mark), Some(asked.reason)),
        None => (tool.card(&args), None, why.map(Why::reason)),
    };
    let missing = missing(tool, &args, &card);
    PendingCall {
        requirement: Requirement {
            id: format!("req-{}", uuid::Uuid::new_v4()),
            tool_call_id: call.call_id.clone(),
            tool_name: spec.name.into(),
            args: card.args,
            missing,
            kind: "confirmation".into(),
            reason: reason.map(str::to_string),
        },
        call: call.clone(),
        args,
        mark,
    }
}
