//! The bot's own memory (the web's `services/agent/tools/memory.py`):
//! written when the trader asks it to remember or forget, and searched, with
//! its past chats, when the trader refers back to something.
//!
//! No argument names a bot, a trader or a chat: each tool works on those of
//! the run it serves (`BotScope::bot_id`), so a call reaches no other bot's
//! memory or chats.
//!
//! The web's fourth tool of this toolkit, `profile_update`, with which a bot
//! changes its own name and job, is not here: its job stands in the prompt as
//! the trader's instruction, and the trader changes it in the bot's settings.

use super::specs::web_or_log;
use crate::agent::bots::memory::notes::{Action, Request};
use crate::agent::bots::memory::search::Recalled;
use crate::agent::bots::memory::service::{self, Asker};
use crate::agent::bots::memory::text::quoted;
use crate::agent::bots::memory::{Refused, TOOLKIT};
use crate::agent::bots::store::Owner;
use crate::agent::contract::frames::{Frame, NoticeLevel};
use crate::agent::contract::tool::{
    AgentTool, Surfaces, ToolCtx, ToolGroup, ToolOutcome, ToolSpec,
};
use crate::agent::prompts::untrusted::{wrap_tool_result, THIRD_PARTY};
use async_trait::async_trait;
use serde_json::{Map, Value};
use std::sync::Arc;

/// The toolkit (web `ToolkitSpec` `memory`).
pub const GROUP: ToolGroup = ToolGroup {
    key: TOOLKIT,
    surfaces: Surfaces::CHAT_AND_CHART,
    requires: &[],
    order: 75,
    description: "Remember what the trader asks it to keep across chats, and forget it on request.",
    build,
};

fn build(_ctx: &ToolCtx) -> Vec<Arc<dyn AgentTool>> {
    [
        ("memory_update", Kind::Update),
        ("memory_search", Kind::Search),
    ]
    .into_iter()
    .filter_map(|(name, kind)| {
        let spec = web_or_log(GROUP.key, name)?;
        Some(Arc::new(MemoryTool { spec, kind }) as Arc<dyn AgentTool>)
    })
    .collect()
}

#[derive(Clone, Copy)]
enum Kind {
    Update,
    Search,
}

struct MemoryTool {
    spec: ToolSpec,
    kind: Kind,
}

/// An argument as text; one left out is empty.
fn text(args: &Map<String, Value>, name: &str) -> String {
    let given = args.get(name).and_then(Value::as_str);
    given.unwrap_or_default().to_string()
}

fn asker(ctx: &ToolCtx) -> Asker {
    Asker {
        owner: Owner {
            user: ctx.user_id.clone(),
            bot: ctx.scope.bot_id,
        },
        conversation: ctx.conversation_id,
        outside: ctx.outside.was_read(),
    }
}

impl MemoryTool {
    async fn update(&self, ctx: &ToolCtx, args: &Map<String, Value>) -> ToolOutcome {
        let asked = text(args, "action").trim().to_lowercase();
        let Some(action) = Action::parse(&asked) else {
            return ToolOutcome::invalid_argument(
                "action",
                &format!("{} is not an action.", quoted(&asked)),
                Some(&format!("Use one of {}.", Action::NAMES)),
            );
        };
        let request = Request {
            action,
            text: text(args, "text"),
            old_text: text(args, "old_text"),
            until: text(args, "until"),
            noticed: false,
        };
        match service::update(&ctx.app, asker(ctx), request).await {
            Ok(told) => {
                // Said in the chat each time, so nothing is kept for later
                // chats without the trader seeing it.
                if let Some(message) = told.notice {
                    let level = NoticeLevel::Info;
                    let line = Frame::Notice { level, message };
                    ctx.viz.emit_frame(self.spec.name, line);
                }
                ToolOutcome::Ok(wrap_tool_result(self.spec.name, &told.reply, &[]))
            }
            Err(Refused(why)) => ToolOutcome::Retry(wrap_tool_result(
                self.spec.name,
                &format!("Not saved. {}", why),
                &[],
            )),
        }
    }

    async fn search(&self, ctx: &ToolCtx, args: &Map<String, Value>) -> ToolOutcome {
        let found = service::recall(&ctx.app, asker(ctx), text(args, "query")).await;
        let found = found.unwrap_or_else(|Refused(why)| Recalled {
            text: format!("Not searched. {}", why),
            outside: false,
        });
        let trust = found.outside.then_some(THIRD_PARTY);
        ToolOutcome::Ok(wrap_tool_result(
            self.spec.name,
            &found.text,
            &[("trust", trust)],
        ))
    }
}

#[async_trait]
impl AgentTool for MemoryTool {
    fn spec(&self) -> &ToolSpec {
        &self.spec
    }

    async fn call(&self, ctx: &ToolCtx, args: Map<String, Value>) -> ToolOutcome {
        match self.kind {
            Kind::Update => self.update(ctx, &args).await,
            Kind::Search => self.search(ctx, &args).await,
        }
    }
}
