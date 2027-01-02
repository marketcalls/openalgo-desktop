//! `read_ui_guide`: the guide to what `render_ui` takes (the web's
//! `guide_toolkit` in `engines/bridge_tools.py`).
//!
//! It is offered whenever `render_ui` is, after every other tool, and
//! belongs to no toolkit a bot's owner could leave out while keeping the
//! other. A guide is text compiled into the app, built from nothing a
//! person, a page or a tool sent, so it goes to the model as it is, not
//! wrapped as data.

use crate::agent::contract::tool::{AgentTool, ToolCtx, ToolOutcome, ToolSpec};
use crate::agent::openui::UI_GUIDE_TOOL;
use crate::agent::prompts::openui::{guide, guide_topics};
use crate::agent::settings::pyrepr::repr_str;
use crate::agent::tools::specs;
use async_trait::async_trait;
use serde_json::{Map, Value};
use std::sync::Arc;

/// Longest part of an unknown topic a refusal repeats.
const SHOWN_TOPIC_CHARS: usize = 40;

/// The guide, when `tools` can draw a view.
pub(in crate::agent::tools) fn beside(tools: &[Arc<dyn AgentTool>]) -> Option<Arc<dyn AgentTool>> {
    if !tools.iter().any(|tool| tool.spec().name == super::TOOL) {
        return None;
    }
    let spec = specs::web_or_log("ui_guide", UI_GUIDE_TOOL)?;
    Some(Arc::new(ReadUiGuide(spec)))
}

/// `read_ui_guide(topic)`.
struct ReadUiGuide(ToolSpec);

#[async_trait]
impl AgentTool for ReadUiGuide {
    fn spec(&self) -> &ToolSpec {
        &self.0
    }

    async fn call(&self, _ctx: &ToolCtx, args: Map<String, Value>) -> ToolOutcome {
        let topic = args.get("topic").and_then(Value::as_str).unwrap_or("");
        match guide(topic) {
            Some(text) => ToolOutcome::Ok(text),
            None => {
                let asked: String = topic.chars().take(SHOWN_TOPIC_CHARS).collect();
                ToolOutcome::Retry(format!(
                    "There is no guide named {} here. The guides are: {}.",
                    repr_str(&asked),
                    guide_topics().join(", ")
                ))
            }
        }
    }
}
