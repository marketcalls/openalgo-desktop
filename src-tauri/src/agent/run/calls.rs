//! One batch of tool calls the model asked for (agno's
//! `run_function_calls`), and the trader's decisions on a paused batch
//! (agno's `continue_run`).
//!
//! In order, each call is counted against the run's limit, found among
//! the run's tools, its arguments read, and then either run or set aside for
//! approval ([`Fate`]): every call of a tool that needs one, and one whose
//! tool asks for it just then (`AgentTool::asks`), which the run's earlier
//! calls can be the reason for. Only a call that does nothing but save may run
//! without one, where the chat is at Full access and nothing from outside may
//! have asked for it (`bots::levels`). A call over the limit, to
//! a tool the run was not given, or with arguments that are not an object
//! gets agno's own answer and no frames. A run that set calls aside pauses
//! once the batch is done. A call that goes through the tool directory is the
//! tool it names from here on ([`Directory::meant`]): that tool is what asks,
//! saves, is counted, and answers with text from outside.
//!
//! A question to the trader ends the answer with its batch
//! ([`AgentTool::ends_answer`]). Nothing that needs approval is asked for
//! beside one, nor saved there at Full access: the answer may change it. The
//! web shows the approval card all the same and then refuses what the trader
//! approved.

use super::failures::{self, Ended};
use super::output::FrameOut;
use super::repeats::Repeats;
use super::TOOL_CALL_LIMIT;
use crate::agent::bots::lasting::Why;
use crate::agent::bots::levels::{self, Verdict};
use crate::agent::contract::frames::{Frame, NoticeLevel, Requirement};
use crate::agent::contract::tool::{AgentTool, Asked, Card, ToolCtx, ToolOutcome};
use crate::agent::prompts::untrusted::is_from_outside;
use crate::agent::redact::{redact, redact_map};
use crate::agent::safety::approval;
use crate::agent::tool_guard::{self, read_arguments};
use crate::agent::tools::ask;
use crate::agent::tools::directory::{Directory, Meant};
use crate::agent::tools::orders::MUTATING_TOOLS;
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
    /// What the audit trail keeps of the decision then (`Asked::on_record`).
    #[serde(default)]
    pub on_record: Option<Map<String, Value>>,
}

impl PendingCall {
    /// Whether it is an order, by the tool that runs; what is not known for
    /// one is none.
    pub fn is_order(&self) -> bool {
        MUTATING_TOOLS.contains(&self.call.fn_name.as_str())
            && self.requirement.tool_name == self.call.fn_name
    }
}

/// What becomes of a call that has come up.
enum Fate {
    Runs,
    /// It saves, and the chat's approval level answers for its card.
    Saves,
    /// The trader is asked first, by the card the call asked for itself or by
    /// its tool's.
    Waits(Option<Asked>, Option<Why>),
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
            let ran = match self.fate_of(&tool, &args).await {
                Fate::Saves | Fate::Waits(..) if asks_trader => {
                    ToolOutcome::Retry(ask::alongside(tool.spec().name))
                }
                Fate::Waits(asked, why) => {
                    outcome
                        .pending
                        .push(pending(&call, &tool, args, asked, why));
                    continue;
                }
                Fate::Saves => self.save_by_level(&tool, &call.call_id, args, out).await,
                Fate::Runs => self.execute(&tool, &call.call_id, args, None, out).await,
            };
            outcome.ended |= tool.ends_answer() && ran.is_ok();
            outcome
                .responses
                .push(ToolResponse::new(&call.call_id, ran.into_text()));
        }
        outcome
    }

    /// What becomes of a call, as the chat stands at this moment. The level
    /// answers for a save alone.
    async fn fate_of(&self, tool: &Arc<dyn AgentTool>, args: &Map<String, Value>) -> Fate {
        if let Some(asked) = self.asked(tool, args).await {
            return Fate::Waits(Some(asked), None);
        }
        if !tool.spec().needs_approval || tool.draws_its_card() {
            return Fate::Runs;
        }
        if !tool.only_saves(args) {
            return Fate::Waits(None, None);
        }
        match levels::of_a_save(self.ctx).await {
            Verdict::Runs => Fate::Saves,
            Verdict::Asks(why) => Fate::Waits(None, why),
        }
    }

    /// What the trader is asked before this call. Arguments the schema
    /// refuses ask nothing: the call is answered with the correction.
    async fn asked(&self, tool: &Arc<dyn AgentTool>, args: &Map<String, Value>) -> Option<Asked> {
        let checked = tool_guard::validate(&tool.spec().parameters, args).ok()?;
        tool.asks(self.ctx, &checked).await
    }

    /// Run a save the chat's level answered for. What a card could not have
    /// shown whole is not run, and the level's decision is in the audit trail
    /// before the save is made.
    async fn save_by_level(
        &mut self,
        tool: &Arc<dyn AgentTool>,
        call_id: &str,
        args: Map<String, Value>,
        out: &mut FrameOut,
    ) -> ToolOutcome {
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
            writes: true,
        });
        out.send(Frame::ToolEnd {
            id: call_id.into(),
            name: name.into(),
            ok: false,
            result: Value::String(refusal.clone()),
            duration: None,
            loaded: false,
            failed: true,
            reason: Some(levels::NOT_SHOWN_WHOLE.into()),
            unclear: false,
        });
        ToolOutcome::Retry(refusal)
    }

    /// Run one tool with its frames: the arguments checked first, the
    /// result redacted for the screen, the run's renderings after a
    /// success. `mark` is the change the trader approved, where the call
    /// asked for that itself. What the model reads of it comes back.
    pub async fn execute(
        &mut self,
        tool: &Arc<dyn AgentTool>,
        call_id: &str,
        args: Map<String, Value>,
        mark: Option<&str>,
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
                writes: tool.changes(&args),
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
        let (outcome, loaded) = self.answer(tool, &args, mark).await;
        if is_from_outside(outcome.text()) {
            self.ctx.outside.note();
        }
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
            ToolOutcome::Ok(text) if !tool.changes(&args) => {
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
                out.send(frame.of_call(call_id));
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
        mark: Option<&str>,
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
        let running = match mark {
            Some(mark) => tool.call_approved(self.ctx, checked, mark),
            None => tool.call(self.ctx, checked),
        };
        let ran = std::panic::AssertUnwindSafe(running).catch_unwind().await;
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
                        Some(tool) => {
                            let mark = p.mark.as_deref();
                            self.execute(&tool, &p.call.call_id, p.args, mark, out)
                                .await
                                .into_text()
                        }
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
    let (card, mark, reason, on_record) = match asked {
        Some(asked) => (
            asked.card,
            Some(asked.mark),
            Some(asked.reason),
            asked.on_record,
        ),
        None => (tool.card(&args), None, why.map(Why::reason), None),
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
        on_record,
    }
}
