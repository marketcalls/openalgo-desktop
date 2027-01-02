//! The guide to writing Python against OpenAlgo, read when the model is about
//! to write code for the trader (the web's
//! `services/agent/tools/sdk_guide.py`, openalgo#2591).
//!
//! It is not sent with every message: the prompt says in a few lines to read
//! it first. Every bot has it, as every bot is told to.
//!
//! SECURITY: the guide is a text of OpenAlgo's own, built from nothing a
//! person, a page or a tool sent, so the model is given it as it is, not
//! marked as data.

use super::specs;
use crate::agent::contract::tool::{
    AgentTool, Surfaces, ToolCtx, ToolGroup, ToolOutcome, ToolSpec,
};
use crate::agent::prompts;
use async_trait::async_trait;
use serde_json::{Map, Value};
use std::sync::Arc;

const TOOL: &str = "read_sdk_guide";

const NOT_READ: &str = "The guide could not be read. Say so, and write no script from memory.";

/// The toolkit (web `ToolkitSpec` `sdk_guide`): chat and chart; a spoken
/// answer writes no code.
pub const GROUP: ToolGroup = ToolGroup {
    key: "sdk_guide",
    surfaces: Surfaces::CHAT_AND_CHART,
    requires: &[],
    order: 57,
    description: "Read the guide to writing Python against OpenAlgo with the SDK.",
    build,
};

fn build(_ctx: &ToolCtx) -> Vec<Arc<dyn AgentTool>> {
    specs::web_or_log(GROUP.key, TOOL)
        .map(|spec| Arc::new(ReadGuide(spec)) as Arc<dyn AgentTool>)
        .into_iter()
        .collect()
}

/// `read_sdk_guide()`.
struct ReadGuide(ToolSpec);

#[async_trait]
impl AgentTool for ReadGuide {
    fn spec(&self) -> &ToolSpec {
        &self.0
    }

    /// The guide with this app's own addresses on this computer, which the
    /// trader may have moved.
    async fn call(&self, ctx: &ToolCtx, _args: Map<String, Value>) -> ToolOutcome {
        let http = format!("http://127.0.0.1:{}", ctx.app.listening_port());
        let ws = format!("ws://127.0.0.1:{}", ctx.app.server_config().ws_port);
        match prompts::sdk_guide(&http, &ws) {
            Some(guide) => ToolOutcome::Ok(guide),
            None => ToolOutcome::Retry(NOT_READ.into()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agent::bots::Bot;
    use crate::agent::contract::tool::Surface;
    use crate::agent::tools::testkit::Kit;
    use crate::agent::tools::{build_tools, TOOLKITS};
    use serde_json::json;

    /// The web's `test_the_tool_returns_the_whole_guide_as_written`, with this
    /// app's own facts: its ports, and that the trader runs the script.
    #[tokio::test]
    async fn the_guide_is_whole_and_says_what_is_true_here() {
        let kit = Kit::new();
        let out = kit.call(&GROUP, TOOL, json!({})).await;
        assert!(out.is_ok(), "{out:?}");
        let guide = out.text();
        assert!(guide.starts_with("WRITING PYTHON AGAINST OPENALGO: THE SDK GUIDE\n\n"));
        assert!(guide.contains("from openalgo import ta"));
        assert!(guide.ends_with("report the `message` when it is not."));
        let http = format!("\"http://127.0.0.1:{}\"", kit.app().listening_port());
        let ws = format!("\"ws://127.0.0.1:{}\"", kit.app().server_config().ws_port);
        assert!(guide.contains(&http) && guide.contains(&ws), "{guide}");
        assert!(guide.contains("(from the API Key page)"));
        for not_here in [
            "strategy host",
            "routine",
            "already installed",
            "<tool_result",
        ] {
            assert!(!guide.contains(not_here), "{not_here}");
        }
    }

    /// The prompt tells every typed answer to read it, so every bot can; a
    /// spoken answer is told nothing of it.
    #[tokio::test]
    async fn every_bot_has_it_where_its_prompt_names_it() {
        let kit = Kit::new();
        let bot = Bot {
            id: Some(7),
            name: "Scanner".into(),
            toolkits: Some(vec!["market".into()]),
            ..Default::default()
        };
        for surface in [Surface::Chat, Surface::Chart, Surface::Voice] {
            let mut ctx = kit.ctx(surface);
            ctx.scope = bot.scope(TOOLKITS, false);
            let offered = build_tools(TOOLKITS, &ctx)
                .iter()
                .any(|tool| tool.spec().name == TOOL);
            assert_eq!(offered, surface != Surface::Voice, "{surface:?}");
        }
    }
}
