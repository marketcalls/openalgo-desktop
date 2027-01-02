//! `propose_setup`: a new bot says what it would be, and the trader saves it
//! or not (the desktop's own; the web's bot writes its profile itself).
//!
//! Offered only in an answer in which the bot sets itself up
//! (`BotScope::setting_up`, decided when the run is built). It draws a card and
//! stores the proposal the card is answered by; it changes nothing of the bot.
//! What may be proposed, and why, is [`crate::agent::bots::setup`]'s.

use crate::agent::bots;
use crate::agent::bots::lasting::Asker;
use crate::agent::bots::setup::proposal::{Chat, Draft, Proposal};
use crate::agent::bots::setup::service::propose;
use crate::agent::contract::tool::{
    AgentTool, Surfaces, ToolCtx, ToolGroup, ToolOutcome, ToolSpec,
};
use crate::agent::prompts::untrusted::{wrap_tool_outcome, wrap_tool_result, Outcome};
use crate::agent::routines::by_bot::typed_in;
use async_trait::async_trait;
use serde_json::{json, Map, Value};
use std::sync::Arc;

pub const TOOL: &str = "propose_setup";

/// The card's name on the page.
pub const CARD: &str = "bot_setup";

const DESCRIPTION: &str = "Show the trader a card with what you would be: your name, your job, your standing instructions, your tools and a first automation.\nNothing is saved by this call. The trader saves, changes or leaves each part on the card. Give only the parts you propose; a later call replaces the card. Orders, trading, the sandbox, a model and connectors cannot be proposed.";

/// The toolkit: the typed chat on the Agent page that was opened for it.
pub const GROUP: ToolGroup = ToolGroup {
    key: "bot_setup",
    surfaces: Surfaces::CHAT_ONLY,
    requires: &[],
    order: 92,
    description: "Propose what a new bot is to be, for the trader to save.",
    build,
};

/// SECURITY: an answer OpenAlgo started itself has none: nobody there asked a
/// bot to set itself up.
fn build(ctx: &ToolCtx) -> Vec<Arc<dyn AgentTool>> {
    if !ctx.scope.setting_up || ctx.unattended.is_some() {
        return Vec::new();
    }
    vec![Arc::new(ProposeSetup(spec(ctx)))]
}

/// The tools the bot has and can do without, each with what it is for.
fn spec(ctx: &ToolCtx) -> ToolSpec {
    let has: Vec<_> = bots::choices(super::TOOLKITS)
        .filter(|group| ctx.scope.may_use(group.key))
        .collect();
    let listed: Vec<String> = has
        .iter()
        .map(|group| format!("{}: {}", group.key, group.description))
        .collect();
    let keys: Vec<&str> = has.iter().map(|group| group.key).collect();
    ToolSpec {
        name: TOOL,
        description: DESCRIPTION.into(),
        parameters: json!({
            "type": "object",
            "properties": {
                "name": {
                    "type": "string",
                    "description": "Your name, if the trader gave you one. At most 80 characters."
                },
                "description": {
                    "type": "string",
                    "description": "Your job in one line, at most 300 characters."
                },
                "instructions": {
                    "type": "string",
                    "description": "Your standing instructions: a few short rules for this job, in the trader's words. At most 6000 characters, and never a price, a position, a balance, a key or an account number."
                },
                "tools": {
                    "type": "array",
                    "items": {"type": "string", "enum": keys},
                    "description": format!(
                        "The tools the job needs, when it needs fewer than you have; you have all of these. Leave it out to keep them all.\n{}",
                        listed.join("\n")
                    )
                },
                "automation": {
                    "type": "object",
                    "properties": {
                        "name": {"type": "string", "description": "A short name for it."},
                        "task": {"type": "string", "description": "What to do at each run, as the trader would ask it."},
                        "when": {"type": "string", "description": "When it runs, in words and in Indian time, for example \"weekdays at 15:20\"."}
                    },
                    "required": ["name", "task", "when"],
                    "description": "One task to do at a set time, only when the trader asked for that. It is offered no orders."
                }
            },
            "required": []
        }),
        needs_approval: false,
    }
}

/// `propose_setup(name, description, instructions, tools, automation)`.
struct ProposeSetup(ToolSpec);

fn text(args: &Map<String, Value>, name: &str) -> String {
    let given = args.get(name).and_then(Value::as_str);
    given.unwrap_or_default().trim().to_string()
}

fn draft(args: &Map<String, Value>) -> Draft {
    let tools = args.get("tools").and_then(Value::as_array);
    let automation = args.get("automation").and_then(Value::as_object);
    Draft {
        name: text(args, "name"),
        description: text(args, "description"),
        instructions: text(args, "instructions"),
        tools: tools
            .into_iter()
            .flatten()
            .filter_map(|tool| tool.as_str().map(str::to_string))
            .collect(),
        automation: automation.map(|asked| {
            (
                text(asked, "name"),
                text(asked, "task"),
                text(asked, "when"),
            )
        }),
    }
}

/// Draw the card, and what the model is told of it.
fn show(ctx: &ToolCtx, proposal: &Proposal) -> String {
    let parts: Vec<&str> = proposal.parts().map(|(part, _)| part.as_str()).collect();
    let mut card = Map::new();
    card.insert("conversation".into(), json!(ctx.conversation_id));
    card.insert("proposal".into(), proposal.to_json());
    if !ctx.viz.emit(TOOL, CARD, card, "Setup", "") {
        return ctx.viz.not_drawn("setup card", "the bot's setup");
    }
    format!(
        "The card is shown with: {}. Nothing is saved until the trader saves it there. Say in one short line that the card waits for them.",
        parts.join(", ")
    )
}

#[async_trait]
impl AgentTool for ProposeSetup {
    fn spec(&self) -> &ToolSpec {
        &self.0
    }

    async fn call(&self, ctx: &ToolCtx, args: Map<String, Value>) -> ToolOutcome {
        let chat = Chat {
            typed: typed_in(ctx),
            web_search: ctx.caps.web_search_enabled,
        };
        match propose(&ctx.app, Asker::of(ctx, None), draft(&args), chat).await {
            Ok(proposal) => ToolOutcome::Ok(wrap_tool_result(TOOL, &show(ctx, &proposal), &[])),
            Err(why) => {
                let why = format!("No card shown. {}", why);
                ToolOutcome::Retry(wrap_tool_outcome(TOOL, Outcome::Failed, &why, &[]))
            }
        }
    }
}
