//! The prompt section that teaches the model what each connector is for
//! (the web's `services/agent/mcp/prompt.py`): generated from the ones that
//! are on, and added only to a run offered the external data tools, so a
//! surface is never taught a tool it does not have.

use super::manage::needs_sign_in;
use super::registry::McpServerSpec;
use crate::agent::contract::policy::SectionSource;
use crate::agent::contract::tool::{BotScope, Capabilities, Surface};
use crate::agent::prompts::PromptSection;
use crate::state::AppState;
use std::collections::BTreeSet;
use std::sync::Arc;

pub const MCP_SECTION_KEY: &str = "mcp";

/// Straight after USING TOOLS (20) and before the domain sections: at the
/// end of a long prompt the model answered exchange statistics from web
/// search instead.
pub const MCP_SECTION_ORDER: i64 = 22;

const RULES: &str = "- The broker tools come first for live quotes, intraday candles, depth, option
  chains, funds, positions and orders. Use these servers for what the broker
  does not give.
- Each server below is the publisher's own data, not a website about it. When
  the operator asks for data its line names, call the server. Never answer
  those from web search or web research, which restate the same numbers second
  hand; keep web search for news, commentary and events.
- A server holds only what its line names, not everything its publisher puts
  out. For anything else, do not call it or list its tools to look: answer from
  the broker tools, or from web search when you have it.
- Pass the server key exactly. When unsure of a tool's name or arguments, call
  list_mcp_tools first, with tool set for one tool's full arguments. Cached.
- A long list answer comes page by page as columns and rows. To find, sort,
  rank or count rows in it, call call_mcp_tool again with the same arguments
  and sql, one SELECT over the table result, instead of reading every page.
- If a server fails, say the source is unavailable right now and answer from
  the broker tools where you can. Do not retry it more than once.
- Media a server returns as media (an image or audio block, a media link)
  shows in the chat by itself, and the answer's note says so. An address in
  an answer's text shows nothing: when it is the output the operator asked
  for, call show_media with it. Never show an example, a sample or a
  thumbnail. Say something is on screen only when the note or show_media
  says it is.";

/// How a tool that needs the trader is run (the web's `_APPROVAL_RULE`).
const APPROVAL_RULE: &str = "- A tool list_mcp_tools marks approval_required runs only through request_mcp_action, with the same server, tool and arguments: the operator sees the exact arguments and approves or declines. call_mcp_tool refuses it. Say what the call will do before asking.";

const NEEDS_SIGN_IN: &str = " It needs the operator to sign in first and answers nothing until then; a call shows them the sign-in.";

/// A connector offered here, and whether it waits for the trader's sign-in.
pub type Offered = (Arc<McpServerSpec>, bool);

fn server_line((spec, needs_sign_in): &Offered) -> String {
    let mut line = format!("- {} ({})", spec.key, spec.title);
    let (use_for, description) = (sentence(&spec.use_for), sentence(&spec.description));
    if !use_for.is_empty() {
        line.push_str(&format!(": use for {}", use_for));
    } else if !description.is_empty() {
        line.push_str(&format!(": {}", description));
    }
    if !spec.caveats.is_empty() {
        line.push(' ');
        line.push_str(&sentence(&spec.caveats));
    }
    if *needs_sign_in {
        line.push_str(NEEDS_SIGN_IN);
    }
    line
}

/// `text` on one line, ending in exactly one full stop; empty stays empty.
fn sentence(text: &str) -> String {
    let line = text.split_whitespace().collect::<Vec<_>>().join(" ");
    match line.trim_end_matches([' ', '.']) {
        "" => String::new(),
        text => format!("{}.", text),
    }
}

/// The section for the servers offered on a surface, or `None` when there
/// are none.
pub fn mcp_prompt_section(servers: &[Offered]) -> Option<PromptSection> {
    if servers.is_empty() {
        return None;
    }
    let asks = servers.iter().any(|(s, _)| s.may_ask());
    let intro = if asks {
        "External data services, reached with list_mcp_tools, call_mcp_tool and request_mcp_action."
    } else {
        "Read-only data services, reached with list_mcp_tools and call_mcp_tool."
    };
    let mut lines = vec![intro.to_string()];
    lines.extend(servers.iter().map(server_line));
    lines.push(RULES.to_string());
    if asks {
        lines.push(APPROVAL_RULE.to_string());
    }
    let providers: BTreeSet<&str> = servers
        .iter()
        .map(|(s, _)| s.provider.as_str())
        .filter(|p| !p.is_empty())
        .collect();
    if !providers.is_empty() {
        lines.push(format!(
            "- Name {} as the source. The data is published for information and education.",
            providers.into_iter().collect::<Vec<_>>().join(" and ")
        ));
    }
    Some(PromptSection::new(
        MCP_SECTION_KEY,
        "EXTERNAL DATA (MCP)",
        &lines.join("\n"),
        MCP_SECTION_ORDER,
    ))
}

/// The EXTERNAL DATA section, on a run whose external data switch is on
/// (the run's capability: the trader's setting and a connector on for the
/// surface).
pub struct ExternalDataSection;

impl SectionSource for ExternalDataSection {
    fn sections(
        &self,
        app: &AppState,
        surface: Surface,
        caps: &Capabilities,
        scope: &BotScope,
    ) -> Vec<PromptSection> {
        if !caps.mcp_enabled {
            return Vec::new();
        }
        let offered = app.agent.mcp().offered(app, surface, scope).into_iter();
        let offered: Vec<Offered> = offered
            .map(|spec| {
                let waits = needs_sign_in(app, &spec);
                (spec, waits)
            })
            .collect();
        mcp_prompt_section(&offered).into_iter().collect()
    }
}
