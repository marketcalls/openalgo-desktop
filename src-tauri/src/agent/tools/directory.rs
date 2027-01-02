//! Fewer words with every question (the web's
//! `services/agent/tool_directory.py`, openalgo#2598).
//!
//! A provider reads every tool's description with every request of an answer.
//! A typed chat therefore sends whole only the tools most questions start
//! with, those its prompt names ([`SENT_WHOLE`]), and **every tool that asks
//! the trader first**. The rest are a line each in the description of
//! `describe_tools`, which answers their full schemas, and `call_tool` runs
//! one of them. A spoken answer keeps every tool: a lookup would hold it up.
//!
//! Nothing that needs an approval is ever behind the directory, whatever its
//! toolkit, so `call_tool` cannot reach an order: it finds only the tools kept
//! here, and the chat shows, counts and checks the one it ran
//! (`run::calls`). Nor is a tool that asks only sometimes
//! ([`AgentTool::may_ask`]), such as the one that changes a bot's memory: the
//! model reads all of what it does before it calls it, as the trader may have
//! to answer for the call. A model that calls one of them by its own name reaches it
//! too, as an older answer in the chat shows it; the web says there is no
//! such tool.
//!
//! The directory is made of the tools the run was built with, so what its
//! bot may not use is neither named in it nor found through it.

use crate::agent::contract::tool::{AgentTool, Surface, ToolCtx, ToolOutcome, ToolSpec};
use crate::agent::tool_guard::{self, read_arguments, Refusal};
use async_trait::async_trait;
use genai::chat::ToolCall;
use parking_lot::Mutex;
use serde::Serialize;
use serde_json::{json, Map, Value};
use std::collections::HashSet;
use std::sync::Arc;

pub const DESCRIBE_TOOL: &str = "describe_tools";
pub const CALL_TOOL: &str = "call_tool";

/// Schemas one `describe_tools` answers.
const MAX_DESCRIBED: usize = 8;
/// The longest line of a tool in the list.
const LINE_CHARS: usize = 140;

/// Sent whole: the web's `CORE_TOOLS` and `NAMED_BY_PROMPT`, those this
/// version does not have included.
const SENT_WHOLE: &[&str] = &[
    "analyse_chart",
    "ask_trader",
    "call_mcp_tool",
    "clear_drawings",
    "compute_indicator",
    "compute_indicators_batch",
    "describe_indicator",
    "draw_levels",
    "draw_trendline",
    "draw_zone",
    "find_patterns",
    "get_funds",
    "get_history",
    "get_holdings",
    "get_orderbook",
    "get_positions",
    "get_quote",
    "get_quotes",
    "get_skill_instructions",
    "get_skill_reference",
    "indicator_help",
    "list_indicators",
    "list_mcp_tools",
    "memory_search",
    "memory_update",
    "place_order",
    "plot_gamma_exposure",
    "plot_open_interest",
    "plot_price_chart",
    "plot_volatility_surface",
    "profile_update",
    "read_chart",
    "read_sdk_guide",
    "read_ui_guide",
    "render_ui",
    "run_backtest",
    "scan_symbols",
    "search_symbols",
    "show_data",
    "show_instrument",
    "show_media",
    "show_setting",
    "show_skill_setting",
    "skill_manage",
    "stream_combo",
    "stream_quotes",
    "web_fetch",
    "web_research",
    "web_search",
];

/// Sent whole as well: the desktop's note on the `flow-builder` skill, which
/// every chat's prompt carries, says to call it. The web's skills are off
/// until they are turned on, and its own list leaves it out.
const NAMED_BY_SKILLS: &[&str] = &["validate_flow"];

/// Sent whole as well: the section a new bot is told to set itself up by
/// names it (the desktop's own, [`super::bot_setup`]).
const NAMED_BY_SETUP: &[&str] = &[super::bot_setup::TOOL];

/// A call's tool, with the arguments meant for it.
pub type Meant = (Arc<dyn AgentTool>, Map<String, Value>);

/// The tools one run reaches by name, and which of their schemas its model
/// has read.
struct Behind {
    tools: Vec<Arc<dyn AgentTool>>,
    read: Mutex<HashSet<&'static str>>,
}

impl Behind {
    fn find(&self, name: &str) -> Option<&Arc<dyn AgentTool>> {
        self.tools.iter().find(|t| t.spec().name == name)
    }

    /// Mark a schema as read; whether it had not been.
    fn first_read(&self, name: &'static str) -> bool {
        self.read.lock().insert(name)
    }

    fn unknown(&self, name: &str) -> String {
        let names: Vec<&str> = self.tools.iter().map(|t| t.spec().name).collect();
        format!(
            "There is no tool named {} behind {}. The ones there are: {}.",
            name,
            CALL_TOOL,
            names.join(", ")
        )
    }
}

/// One run's directory. It holds nothing, and its two tools are not offered,
/// where every tool is sent whole.
pub struct Directory {
    behind: Arc<Behind>,
    describe: Arc<dyn AgentTool>,
    call: ToolSpec,
}

impl Directory {
    /// The directory of a run on `surface` that was built with `tools`.
    pub fn of(surface: Surface, tools: &[Arc<dyn AgentTool>]) -> Directory {
        let waits = |t: &&Arc<dyn AgentTool>| {
            let name = t.spec().name;
            surface != Surface::Voice
                && !t.spec().needs_approval
                && !t.may_ask()
                && !t.ends_answer()
                && !SENT_WHOLE.contains(&name)
                && !NAMED_BY_SKILLS.contains(&name)
                && !NAMED_BY_SETUP.contains(&name)
        };
        let behind = Arc::new(Behind {
            tools: tools.iter().filter(waits).cloned().collect(),
            read: Mutex::default(),
        });
        Directory {
            describe: Arc::new(Describe {
                spec: describe_spec(&behind.tools),
                behind: behind.clone(),
            }),
            behind,
            call: call_spec(),
        }
    }

    /// What the model is offered of `tools`, the run's own.
    pub fn offered<'a>(&'a self, tools: &'a [Arc<dyn AgentTool>]) -> Vec<&'a ToolSpec> {
        let whole = tools
            .iter()
            .map(|t| t.spec())
            .filter(|s| self.behind.find(s.name).is_none());
        if self.behind.tools.is_empty() {
            return whole.collect();
        }
        whole.chain([self.describe.spec(), &self.call]).collect()
    }

    /// What a call to one of the directory's two tools is for: none when the
    /// call is for another tool. A call it cannot place runs nothing, and the
    /// model is told why.
    pub fn meant(&self, call: &ToolCall) -> Option<Result<Meant, String>> {
        if self.behind.tools.is_empty() {
            return None;
        }
        match call.fn_name.as_str() {
            DESCRIBE_TOOL => {
                Some(read_arguments(&call.fn_arguments).map(|args| (self.describe.clone(), args)))
            }
            CALL_TOOL => Some(self.target(&call.fn_arguments)),
            _ => None,
        }
    }

    /// The tool a `call_tool` names, with its arguments.
    fn target(&self, raw: &Value) -> Result<Meant, String> {
        let sent = read_arguments(raw)?;
        let mut args = tool_guard::validate(&self.call.parameters, &sent)
            .map_err(|refused| tool_guard::correction(CALL_TOOL, &refused, &sent))?;
        let name = args.get("name").and_then(Value::as_str).unwrap_or_default();
        let Some(tool) = self.behind.find(name) else {
            let named: String = name.chars().take(80).collect();
            return Err(self.behind.unknown(&named));
        };
        let inner = args.remove("arguments").unwrap_or(Value::Null);
        Ok((tool.clone(), read_arguments(&inner)?))
    }

    /// The answer to a call whose arguments a tool kept here refused before
    /// the model had read its schema: the schema, and to call again. None when
    /// it was sent already, or when only a value was wrong, which a schema does
    /// not mend.
    pub fn details(&self, tool: &ToolSpec, refused: &[Refusal], why: &str) -> Option<String> {
        let guessed = !refused.iter().any(|r| matches!(r, Refusal::Wrong { .. }));
        if !guessed || self.behind.find(tool.name).is_none() || !self.behind.first_read(tool.name) {
            return None;
        }
        Some(as_json(&Details {
            tool_details_loaded: tool.name,
            refused: why,
            description: &tool.description,
            parameters: &tool.parameters,
            next_step: format!(
                "Nothing ran. Call {} again now, with name {}, with arguments that match these parameters. This is not a failure to report.",
                CALL_TOOL, tool.name
            ),
        }))
    }

    /// What the model reads of a call that failed: for a tool kept here, also
    /// how to reach it again.
    pub fn answered(&self, tool: &ToolSpec, outcome: ToolOutcome) -> ToolOutcome {
        match outcome {
            ToolOutcome::Retry(why) if self.behind.find(tool.name).is_some() => {
                ToolOutcome::Retry(format!(
                    "{} {} is reached only through {}.",
                    why, tool.name, CALL_TOOL
                ))
            }
            other => other,
        }
    }
}

/// The web's `details_answer`.
#[derive(Serialize)]
struct Details<'a> {
    tool_details_loaded: &'a str,
    refused: &'a str,
    description: &'a str,
    parameters: &'a Value,
    next_step: String,
}

#[derive(Serialize)]
struct Schema<'a> {
    name: &'a str,
    description: &'a str,
    parameters: &'a Value,
}

#[derive(Serialize)]
struct Described<'a> {
    tools: Vec<Schema<'a>>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    unknown: Vec<&'a str>,
}

/// Our own schemas as text. They are not cut: half a schema is none, and at
/// most [`MAX_DESCRIBED`] go out at once.
fn as_json<T: Serialize>(answer: &T) -> String {
    serde_json::to_string(answer).unwrap_or_default()
}

/// The first sentence of a description, or as much of it as a line takes (the
/// web's `_summary`).
fn line(description: &str) -> String {
    let text = description.split_whitespace().collect::<Vec<_>>().join(" ");
    let end = text
        .find(". ")
        .filter(|at| text[..*at].chars().count() < LINE_CHARS);
    let first = end.map_or(text.as_str(), |at| &text[..=at]);
    if first.chars().count() <= LINE_CHARS {
        return first.to_string();
    }
    let head: String = first.chars().take(LINE_CHARS - 3).collect();
    format!("{}...", head.trim_end())
}

fn describe_spec(behind: &[Arc<dyn AgentTool>]) -> ToolSpec {
    let lines: Vec<String> = behind
        .iter()
        .map(|t| format!("- {}: {}", t.spec().name, line(&t.spec().description)))
        .collect();
    ToolSpec {
        name: DESCRIBE_TOOL,
        description: format!(
            "Answers the full description and JSON Schema of up to {} of OpenAlgo's other tools. Call it before your first {} to one of them. The other tools:\n{}",
            MAX_DESCRIBED,
            CALL_TOOL,
            lines.join("\n")
        )
        .into(),
        parameters: json!({
            "type": "object",
            "properties": {
                "names": {
                    "type": "array",
                    "items": {"type": "string"},
                    "minItems": 1,
                    "maxItems": MAX_DESCRIBED,
                    "description": "The tool names, as the list in this description gives them.",
                }
            },
            "required": ["names"],
            "additionalProperties": false,
        }),
        needs_approval: false,
    }
}

fn call_spec() -> ToolSpec {
    ToolSpec {
        name: CALL_TOOL,
        description: "Run one of the tools describe_tools lists, by name, with arguments that match the schema describe_tools gave for it. Its answer is that tool's own.".into(),
        parameters: json!({
            "type": "object",
            "properties": {
                "name": {"type": "string", "description": "The tool's name."},
                "arguments": {
                    "type": "object",
                    "description": "The tool's arguments, matching the schema describe_tools gave.",
                },
            },
            "required": ["name"],
            "additionalProperties": false,
        }),
        needs_approval: false,
    }
}

/// `describe_tools`.
struct Describe {
    spec: ToolSpec,
    behind: Arc<Behind>,
}

#[async_trait]
impl AgentTool for Describe {
    fn spec(&self) -> &ToolSpec {
        &self.spec
    }

    /// The schemas asked for, in order; an unknown name is listed as one.
    async fn call(&self, _ctx: &ToolCtx, args: Map<String, Value>) -> ToolOutcome {
        let asked: Vec<&str> = args
            .get("names")
            .and_then(Value::as_array)
            .map(|names| names.iter().filter_map(Value::as_str).collect())
            .unwrap_or_default();
        let (mut tools, mut unknown) = (Vec::new(), Vec::new());
        for name in asked.into_iter().take(MAX_DESCRIBED) {
            let Some(tool) = self.behind.find(name) else {
                unknown.push(name);
                continue;
            };
            let spec = tool.spec();
            self.behind.first_read(spec.name);
            tools.push(Schema {
                name: spec.name,
                description: &spec.description,
                parameters: &spec.parameters,
            });
        }
        if tools.is_empty() {
            let named = if unknown.is_empty() {
                "(none)".to_string()
            } else {
                unknown.join(", ")
            };
            return ToolOutcome::Retry(self.behind.unknown(&named));
        }
        ToolOutcome::Ok(as_json(&Described { tools, unknown }))
    }
}

#[cfg(test)]
mod tests;
