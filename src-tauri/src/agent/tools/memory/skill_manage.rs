//! `skill_manage`: a bot reads, writes, changes and deletes the skills it
//! learned from the trader.

use super::{changed, text};
use crate::agent::bots::lasting::{mark, Asker};
use crate::agent::bots::learned_skills::plan::{Action, Effect, Request};
use crate::agent::bots::learned_skills::{service, Rules};
use crate::agent::bots::memory::text::quoted;
use crate::agent::contract::tool::{AgentTool, Asked, Card, ToolCtx, ToolOutcome, ToolSpec};
use crate::agent::reordering::visible;
use async_trait::async_trait;
use serde_json::{json, Map, Value};

pub(super) struct SkillManage {
    pub spec: ToolSpec,
}

/// What a call asks of the skills; an action there is none of is named back.
fn request(args: &Map<String, Value>) -> Result<Request, String> {
    let asked = text(args, "action").trim().to_lowercase();
    let action = Action::parse(&asked).ok_or(asked)?;
    Ok(Request {
        action,
        name: text(args, "name"),
        description: text(args, "description"),
        body: text(args, "body"),
        old_text: text(args, "old_text"),
        new_text: text(args, "new_text"),
    })
}

/// The approval card of a change: the whole skill as it is stored, and as it
/// stands now.
fn card(effect: &Effect) -> Card {
    let shown = |rules: &Rules| {
        json!({
            "description": visible(&rules.description),
            "body": visible(&rules.body),
        })
    };
    let mut args = Map::new();
    args.insert("name".into(), json!(effect.name));
    for (field, rules) in [("before", &effect.before), ("after", &effect.after)] {
        if let Some(rules) = rules {
            args.insert(field.into(), shown(rules));
        }
    }
    Card {
        args,
        unshown: Vec::new(),
    }
}

impl SkillManage {
    /// Carry out one call, with the trader's approval of its change where
    /// they gave one.
    async fn run(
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
        let done = service::manage(&ctx.app, Asker::of(ctx, approved), request).await;
        changed(ctx, self.spec.name, "Not done.", done)
    }
}

#[async_trait]
impl AgentTool for SkillManage {
    fn spec(&self) -> &ToolSpec {
        &self.spec
    }

    async fn call(&self, ctx: &ToolCtx, args: Map<String, Value>) -> ToolOutcome {
        self.run(ctx, &args, None).await
    }

    fn may_ask(&self) -> bool {
        true
    }

    fn changes(&self, args: &Map<String, Value>) -> bool {
        !request(args).is_ok_and(|asked| asked.action == Action::Read)
    }

    async fn asks(&self, ctx: &ToolCtx, args: &Map<String, Value>) -> Option<Asked> {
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
        self.run(ctx, &args, Some(mark)).await
    }
}
