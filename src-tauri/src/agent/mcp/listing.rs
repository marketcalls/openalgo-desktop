//! The tools a server lists, sorted by what each may be used for.

use super::apps;
use super::errors::{self, McpError};
use super::registry::{McpServerSpec, ToolUse, MAX_TOOLS};
use serde_json::{Map, Value};
use std::collections::HashSet;
use std::sync::Arc;

/// One tool as its server described it (`name`, `description`,
/// `inputSchema`, `annotations`).
pub type Tool = Map<String, Value>;

/// The tools the Agent may call.
pub type ToolList = Arc<Vec<Tool>>;

/// A server's tools, by what each may be used for
/// (`McpServerSpec::use_of`); a dropped one is in none of them.
#[derive(Debug, Default, PartialEq)]
pub struct Listed {
    pub offered: ToolList,
    /// Tools that run only after the trader approved the exact request.
    pub asking: ToolList,
    /// Tools the trader blocked.
    pub blocked: Vec<Tool>,
    /// Tools the server keeps for its own page in the chat: the Agent is not
    /// told of them and never calls one (`super::apps`).
    pub kept: Vec<Tool>,
    /// Tools named for an order or for moving money, never offered.
    pub withheld: Vec<Tool>,
}

impl Listed {
    /// The tools a `tools/list` result names, by their use: at most
    /// [`MAX_TOOLS`], and as many withheld.
    pub fn read(spec: &McpServerSpec, result: Value) -> Result<Listed, McpError> {
        let Some(Value::Array(items)) = result.get("tools").cloned() else {
            return Err(errors::protocol(
                spec,
                "listed its tools in a shape this platform cannot read",
                "",
                0,
            ));
        };
        let (mut offered, mut asking) = (Vec::new(), Vec::new());
        let (mut blocked, mut withheld, mut kept) = (Vec::new(), Vec::new(), Vec::new());
        let mut names = HashSet::new();
        for item in items {
            let Value::Object(tool) = item else { continue };
            // A name listed twice is its first tool: a call names no other.
            if !names.insert(tool_name(&tool).to_string()) {
                continue;
            }
            let full = offered.len() + asking.len() + blocked.len() + kept.len() >= MAX_TOOLS;
            match spec.use_of(&tool) {
                ToolUse::Offered if !full => offered.push(tool),
                ToolUse::Asks if !full => asking.push(tool),
                ToolUse::Blocked if !full => blocked.push(tool),
                ToolUse::Kept if !full => kept.push(tool),
                ToolUse::Withheld if withheld.len() < MAX_TOOLS => withheld.push(tool),
                _ => {}
            }
        }
        Ok(Listed {
            offered: Arc::new(offered),
            asking: Arc::new(asking),
            blocked,
            kept,
            withheld,
        })
    }

    /// Whether the Agent calls the tool on its own.
    pub fn offers(&self, name: &str) -> bool {
        self.offered.iter().any(|tool| tool_name(tool) == name)
    }

    /// The tool `name`, whoever may call it and whatever the trader set for
    /// it: never one named for an order or for moving money.
    pub fn named(&self, name: &str) -> Option<&Tool> {
        let mut settable = self.told().chain(&self.blocked).chain(&self.kept);
        settable.find(|tool| tool_name(tool) == name)
    }

    /// The tools the server lists for its own page, those the trader blocked
    /// among them.
    pub fn for_pages(&self) -> impl Iterator<Item = &Tool> {
        let listed = self.told().chain(&self.blocked).chain(&self.kept);
        listed.filter(|tool| apps::visibility(tool).app)
    }

    /// The tools the Agent is told of: those it calls on its own, then those
    /// it asks the trader for.
    pub fn told(&self) -> impl Iterator<Item = &Tool> {
        self.offered.iter().chain(self.asking.iter())
    }

    /// Whether the tool runs only after the trader approved the request.
    pub fn asks(&self, name: &str) -> bool {
        self.asking.iter().any(|tool| tool_name(tool) == name)
    }

    /// Whether the server keeps the tool for its own page.
    pub fn keeps(&self, name: &str) -> bool {
        self.kept.iter().any(|tool| tool_name(tool) == name)
    }

    /// How many tools there are that are not named for an order.
    pub fn count(&self) -> usize {
        self.offered.len() + self.asking.len() + self.blocked.len() + self.kept.len()
    }
}

/// A listed tool's name.
pub fn tool_name(tool: &Tool) -> &str {
    tool.get("name").and_then(Value::as_str).unwrap_or_default()
}
