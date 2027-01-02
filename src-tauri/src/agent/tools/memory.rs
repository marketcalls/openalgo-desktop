//! The bot's own memory (the web's `services/agent/tools/memory.py`):
//! written when the trader asks it to remember or forget, and searched, with
//! its past chats, when the trader refers back to something; and its learned
//! skills ([`skill_manage`]).
//!
//! No argument names a bot, a trader or a chat: each tool works on those of
//! the run it serves (`BotScope::bot_id`), so a call reaches no other bot's
//! memory, skills or chats.
//!
//! In a chat that has read text from outside OpenAlgo every change waits for
//! the trader (`bots::lasting`).
//!
//! The web's fourth tool of this toolkit, `profile_update`, with which a bot
//! changes its own name and job, is not here: its job stands in the prompt as
//! the trader's instruction, and the trader changes it in the bot's settings.

mod skill_manage;

use super::specs::web_or_log;
use crate::agent::bots::lasting::{mark, Asker, Told};
use crate::agent::bots::memory::notes::{Action, Effect, Request};
use crate::agent::bots::memory::search::Recalled;
use crate::agent::bots::memory::service;
use crate::agent::bots::memory::text::quoted;
use crate::agent::bots::memory::{Refused, TOOLKIT};
use crate::agent::contract::frames::{Frame, NoticeLevel};
use crate::agent::contract::tool::{
    AgentTool, Asked, Card, Surfaces, ToolCtx, ToolGroup, ToolOutcome, ToolSpec,
};
use crate::agent::prompts::untrusted::{wrap_tool_result, THIRD_PARTY};
use crate::agent::reordering::visible;
use async_trait::async_trait;
use serde_json::{json, Map, Value};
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

fn build(ctx: &ToolCtx) -> Vec<Arc<dyn AgentTool>> {
    type Make = fn(ToolSpec) -> Arc<dyn AgentTool>;
    let all: [(&str, Make); 3] = [
        ("memory_update", |spec| {
            let kind = Kind::Update;
            Arc::new(MemoryTool { spec, kind })
        }),
        ("memory_search", |spec| {
            let kind = Kind::Search;
            Arc::new(MemoryTool { spec, kind })
        }),
        ("skill_manage", |spec| {
            Arc::new(skill_manage::SkillManage { spec })
        }),
    ];
    all.into_iter()
        .filter(|(name, _)| !(ctx.scope.no_skills && *name == "skill_manage"))
        .filter_map(|(name, make)| Some(make(web_or_log(GROUP.key, name)?)))
        .collect()
}

/// The entries a card lists; of more it says how many.
const ENTRIES_SHOWN: usize = 50;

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

/// The answer to a change, made or refused (`refused` starts the reason).
/// Each one made is said in the chat, so nothing is kept for later chats
/// without the trader seeing it.
fn changed(
    ctx: &ToolCtx,
    tool: &'static str,
    refused: &str,
    done: Result<Told, Refused>,
) -> ToolOutcome {
    match done {
        Ok(told) => {
            if let Some(message) = told.notice {
                let level = NoticeLevel::Info;
                ctx.viz.emit_frame(tool, Frame::Notice { level, message });
            }
            ToolOutcome::Ok(wrap_tool_result(tool, &told.reply, &[]))
        }
        Err(Refused(why)) => {
            let why = format!("{} {}", refused, why);
            ToolOutcome::Retry(wrap_tool_result(tool, &why, &[]))
        }
    }
}

/// What a call asks of the memory; an action there is none of is named back.
fn request(args: &Map<String, Value>) -> Result<Request, String> {
    let asked = text(args, "action").trim().to_lowercase();
    let action = Action::parse(&asked).ok_or(asked)?;
    Ok(Request {
        action,
        text: text(args, "text"),
        old_text: text(args, "old_text"),
        until: text(args, "until"),
        noticed: false,
    })
}

/// The approval card of a change: the fact or the phrase as it is stored,
/// and the entries that go as they stand.
fn card(effect: &Effect) -> Card {
    let mut shown = Map::new();
    let texts = [
        ("keeps", &effect.keeps),
        ("until", &effect.until),
        ("forgets", &effect.forgets),
    ];
    for (field, value) in texts {
        if let Some(value) = value {
            shown.insert(field.into(), json!(value));
        }
    }
    let listed = effect.goes.iter().take(ENTRIES_SHOWN);
    let goes: Vec<String> = listed.map(|line| visible(line)).collect();
    shown.insert("more".into(), json!(effect.goes.len() - goes.len()));
    shown.insert("goes".into(), json!(goes));
    Card {
        args: shown,
        unshown: Vec::new(),
    }
}

impl MemoryTool {
    /// Make one change, with the trader's approval of it where they gave one.
    async fn update(
        &self,
        ctx: &ToolCtx,
        args: &Map<String, Value>,
        approved: Option<&str>,
    ) -> ToolOutcome {
        let request = match request(args) {
            Ok(request) => request,
            Err(asked) => {
                return ToolOutcome::invalid_argument(
                    "action",
                    &format!("{} is not an action.", quoted(&asked)),
                    Some(&format!("Use one of {}.", Action::NAMES)),
                )
            }
        };
        let done = service::update(&ctx.app, Asker::of(ctx, approved), request).await;
        changed(ctx, self.spec.name, "Not saved.", done)
    }

    async fn search(&self, ctx: &ToolCtx, args: &Map<String, Value>) -> ToolOutcome {
        let found = service::recall(&ctx.app, Asker::of(ctx, None), text(args, "query")).await;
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
            Kind::Update => self.update(ctx, &args, None).await,
            Kind::Search => self.search(ctx, &args).await,
        }
    }

    fn may_ask(&self) -> bool {
        matches!(self.kind, Kind::Update)
    }

    fn changes(&self, _args: &Map<String, Value>) -> bool {
        matches!(self.kind, Kind::Update)
    }

    async fn asks(&self, ctx: &ToolCtx, args: &Map<String, Value>) -> Option<Asked> {
        let Kind::Update = self.kind else {
            return None;
        };
        let (effect, why) =
            service::asks(&ctx.app, Asker::of(ctx, None), request(args).ok()?).await?;
        Some(Asked {
            card: card(&effect),
            mark: mark(&effect),
            reason: why.reason(),
            on_record: None,
        })
    }

    async fn call_approved(
        &self,
        ctx: &ToolCtx,
        args: Map<String, Value>,
        mark: &str,
    ) -> ToolOutcome {
        match self.kind {
            Kind::Update => self.update(ctx, &args, Some(mark)).await,
            Kind::Search => self.search(ctx, &args).await,
        }
    }
}
