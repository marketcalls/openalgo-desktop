//! Drawing a view the model composes: cards, charts, tables and live market
//! components (the web's `services/agent/tools/openui.py`), and the guide it
//! writes one from ([`guide`]).
//!
//! The model writes a program in OpenUI Lang. What OpenAlgo can read is bound
//! with `Query` and answered by `agent::views` when the page asks, so a
//! price, a position or a P&L on a view never passes through the model. What
//! is left in the program as a number was typed: the card says so, or names
//! the page it cites, and [`openui::check`] refuses one that is a market or
//! account figure.
//!
//! Everything a program may hold is checked before it is drawn, each refusal
//! a correction the model can act on; so is every connector's tool it reads
//! ([`crate::agent::views::connector`]). The program does not go back to the
//! model: it goes on the run's sink and reaches the browser as a `ui` frame,
//! and the model gets one line.

pub(super) mod guide;

use super::specs;
use crate::agent::contract::frames::Frame;
use crate::agent::contract::json::strip_code_fence;
use crate::agent::contract::tool::{
    AgentTool, Surfaces, ToolCtx, ToolGroup, ToolOutcome, ToolSpec,
};
use crate::agent::openui::{self, Checked, ConnectorRead};
use crate::agent::prompts::untrusted::wrap_tool_result;
use crate::agent::views::connector::{allowed, ConnectorTool, Words};
use async_trait::async_trait;
use serde_json::{Map, Value};
use std::sync::Arc;

/// Longest program one call may draw, in characters. It crosses the wire and
/// is stored with the answer.
pub const MAX_MARKUP_CHARS: usize = 20_000;

/// The registered tool name.
pub(super) const TOOL: &str = "render_ui";

/// Said when the surface has no sink.
const NO_SINK: &str = "This surface cannot render UI, so nothing was drawn. Answer in markdown instead, and do not tell the operator a card was rendered.";

/// Said when the view went out.
const RENDERED: &str = "Rendered the view in the conversation. The operator can see it, so describe what it shows rather than repeating its contents, and do not restate its numbers as a markdown table underneath it.";

/// The `openui` toolkit, on every surface.
pub const GROUP: ToolGroup = ToolGroup {
    key: "openui",
    surfaces: Surfaces::ALL,
    requires: &[],
    order: 46,
    description: "Render a card of general data: bar, line, area and pie charts, tables, metric callouts. The model composes the markup, so never prices.",
    build,
};

fn build(_ctx: &ToolCtx) -> Vec<Arc<dyn AgentTool>> {
    specs::web_or_log(GROUP.key, TOOL)
        .map(|spec| Arc::new(RenderUi(spec)) as Arc<dyn AgentTool>)
        .into_iter()
        .collect()
}

/// `render_ui(markup)`.
struct RenderUi(ToolSpec);

#[async_trait]
impl AgentTool for RenderUi {
    fn spec(&self) -> &ToolSpec {
        &self.0
    }

    async fn call(&self, ctx: &ToolCtx, args: Map<String, Value>) -> ToolOutcome {
        render(ctx, args.get("markup")).await
    }
}

fn refuse(reason: &str, fix: &str) -> ToolOutcome {
    ToolOutcome::invalid_argument("markup", reason, Some(fix))
}

/// The program to draw, or the refusal of something that is none.
fn program(markup: Option<&Value>) -> Result<String, ToolOutcome> {
    let raw = match markup {
        Some(Value::String(raw)) if !raw.trim().is_empty() => raw,
        _ => {
            return Err(refuse(
                "it is empty",
                "Send the whole OpenUI Lang program, starting with root = Dashboard([...]) or root = Col([...]).",
            ))
        }
    };
    let text = strip_code_fence(raw);
    if text.is_empty() {
        return Err(refuse(
            "it holds nothing but a code fence",
            "Send the program itself, unfenced.",
        ));
    }
    let length = text.chars().count();
    if length > MAX_MARKUP_CHARS {
        return Err(refuse(
            &format!(
                "it is {length} characters, more than the {MAX_MARKUP_CHARS} one rendering may carry"
            ),
            "Render fewer rows or fewer series, or answer in markdown instead.",
        ));
    }
    Ok(text)
}

/// The correction for the first connector's tool that a view of this chat may
/// not read. Each of the page's reads is checked again when it asks.
async fn unreadable(ctx: &ToolCtx, reads: &[ConnectorRead]) -> Option<ToolOutcome> {
    for read in reads {
        let ConnectorTool { connector, tool } = &read.tool;
        let correct = |why: &str, fix: &str| {
            let why = why.trim_end_matches('.');
            let reason = format!("{} cannot read {tool} of {connector}: {why}", read.place);
            Some(refuse(&reason, fix))
        };
        if !ctx.caps.mcp_enabled {
            return correct("connectors are off for this answer", "Leave it out.");
        }
        // The page's reads take none of these words either.
        let said = match ctx.among_others {
            true => String::new(),
            false => ctx.operator_message.text(),
        };
        let words = Words::Turn(said);
        let (app, scope) = (&ctx.app, &ctx.scope);
        let found = allowed(app, ctx.surface, scope, &read.tool, &read.args, words).await;
        if let Err(not) = found {
            let (why, fix) = not.correction();
            return correct(&why, fix);
        }
    }
    None
}

async fn render(ctx: &ToolCtx, markup: Option<&Value>) -> ToolOutcome {
    let text = match program(markup) {
        Ok(text) => text,
        Err(refusal) => return refusal,
    };
    let Checked {
        pages,
        orphans,
        connectors,
    } = match openui::check(&text, &ctx.pages) {
        Ok(checked) => checked,
        Err(refusal) => return refuse(&refusal.reason, &refusal.fix),
    };
    if let Some(refusal) = unreadable(ctx, &connectors).await {
        return refusal;
    }
    let length = text.chars().count();
    let frame = Frame::Ui {
        delta: text,
        view: view_id(),
        pages,
    };
    if !ctx.viz.emit_frame(TOOL, frame) {
        return ToolOutcome::Ok(wrap_tool_result(TOOL, NO_SINK, &[]));
    }
    tracing::debug!("Agent rendered {length} characters of OpenUI markup");
    let mut said = RENDERED.to_string();
    if !orphans.is_empty() {
        let shown: Vec<&str> = orphans.iter().take(6).map(String::as_str).collect();
        said.push_str(&format!(
            " {} were defined but not reachable from root, so they are not shown.",
            shown.join(", ")
        ));
    }
    ToolOutcome::Ok(wrap_tool_result(TOOL, &said, &[]))
}

/// A view's own id, twelve hex digits: what the trader picks in the view is
/// stored under it.
fn view_id() -> String {
    let random = uuid::Uuid::new_v4().simple().to_string();
    random.chars().take(12).collect()
}

#[cfg(test)]
mod tests;
