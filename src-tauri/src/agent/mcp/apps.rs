//! What a connector says about its own page in the chat: MCP Apps (SEP-1865,
//! `io.modelcontextprotocol/ui`, stable version `2026-01-26`; the web's
//! `services/agent/mcp/apps.py`).
//!
//! - A tool names its page in `_meta.ui.resourceUri`, or, from before the
//!   stable version, in the flat `_meta["ui/resourceUri"]`: a `ui://` address
//!   ([`resource_uri`]). The page is what `resources/read` of it answers
//!   ([`page`]).
//! - `_meta.ui.visibility` lists who may call a tool: `model`, `app` (the
//!   page) or both. Without it, or where it is no list, both may; what it
//!   names beside those two is ignored, so a list of nothing known means
//!   nobody.
//! - A client that shows pages says so as it starts a session
//!   ([`extensions`]).
//!
//! SECURITY: a tool a connector keeps for its page is one it does not expect
//! a model to call, such as the one that saves what the trader draws there.
//! It is sorted out where the list of tools is read
//! (`McpServerSpec::use_of`), so no path that lets the model call a tool has
//! it: not the two tools of the Agent, nor a view the Agent draws.

pub mod page;

use super::listing::Tool;
use serde_json::{json, Map, Value};

/// The mime type of a page.
pub const APP_MIME: &str = "text/html;profile=mcp-app";
const EXTENSION: &str = "io.modelcontextprotocol/ui";
/// The longest address of a page, or of something a page reads.
pub const MAX_URI_CHARS: usize = 2048;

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

/// The `capabilities.extensions` of a client that shows pages.
pub fn extensions() -> Value {
    json!({ EXTENSION: {"mimeTypes": [APP_MIME]} })
}

/// The `_meta.ui` of a tool, a page or an entry of a list.
fn ui(item: &Map<String, Value>) -> Option<&Map<String, Value>> {
    item.get("_meta")?.get("ui")?.as_object()
}

/// Who a listed tool says may call it.
pub fn visibility(tool: &Tool) -> Visibility {
    let Some(Value::Array(who)) = ui(tool).and_then(|ui| ui.get("visibility")) else {
        return BOTH;
    };
    let has = |name: &str| who.iter().any(|one| one == name);
    Visibility {
        model: has("model"),
        app: has("app"),
    }
}

/// The address of a listed tool's page; none for a tool without one.
pub fn resource_uri(tool: &Tool) -> Option<&str> {
    let named = ui(tool).and_then(|ui| ui.get("resourceUri")?.as_str());
    let flat = || tool.get("_meta")?.get("ui/resourceUri")?.as_str();
    let uri = named.or_else(flat)?;
    (uri.starts_with("ui://") && uri.chars().count() <= MAX_URI_CHARS).then_some(uri)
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
