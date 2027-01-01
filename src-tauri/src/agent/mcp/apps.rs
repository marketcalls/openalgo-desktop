//! What a connector says about its own page in the chat: MCP Apps (SEP-1865,
//! `io.modelcontextprotocol/ui`, stable version `2026-01-26`; the web's
//! `services/agent/mcp/apps.py`).
//!
//! `_meta.ui.visibility` lists who may call a tool: `model`, `app` (the page)
//! or both. Without it, or where it is no list, both may; what it names
//! beside those two is ignored, so a list of nothing known means nobody.
//!
//! SECURITY: a tool a connector keeps for its page is one it does not expect
//! a model to call, such as the one that saves what the trader draws there.
//! It is sorted out where the list of tools is read
//! (`McpServerSpec::use_of`), so no path that lets the model call a tool has
//! it: not the two tools of the Agent, nor a view the Agent draws.

use super::listing::Tool;
use serde_json::{json, Value};

/// Who may call a tool.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Visibility {
    pub model: bool,
    pub app: bool,
}

const BOTH: Visibility = Visibility {
    model: true,
    app: true,
};

/// Who a listed tool says may call it.
pub fn visibility(tool: &Tool) -> Visibility {
    let ui = tool.get("_meta").and_then(|meta| meta.get("ui"));
    let Some(Value::Array(who)) = ui.and_then(|ui| ui.get("visibility")) else {
        return BOTH;
    };
    let has = |name: &str| who.iter().any(|one| one == name);
    Visibility {
        model: has("model"),
        app: has("app"),
    }
}

/// Who may call a tool, as its fingerprint holds it: nothing for the default,
/// so that a tool that says nothing keeps the one it has.
pub fn stated(tool: &Tool) -> Option<Value> {
    let Visibility { model, app } = visibility(tool);
    (!(model && app)).then(|| json!({"model": model, "app": app}))
}

/// What a call of such a tool is answered, in the web's words.
pub fn kept_for_its_page(tool: &str, server: &str) -> String {
    format!(
        "{tool} on {server} belongs to that connector's own view in the chat: only the view calls it, never the bot."
    )
}
