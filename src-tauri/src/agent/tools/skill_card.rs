//! A card with a button to a bot's Skills settings, for a skill that is off
//! (the web's `services/agent/tools/skill_card.py`, toolkit `skill_card`).
//!
//! SECURITY: nothing here turns a skill on. Only the trader does, on the page
//! the button opens.

use super::specs::web_or_log;
use crate::agent::bots;
use crate::agent::contract::tool::{
    AgentTool, Surfaces, ToolCtx, ToolGroup, ToolOutcome, ToolSpec,
};
use crate::agent::contract::viz::no_sink_message;
use crate::agent::prompts::untrusted::wrap_tool_result;
use crate::agent::skills::run::{Named, Off};
use async_trait::async_trait;
use serde_json::{json, Map, Value};
use std::sync::Arc;

/// The tool, as the SKILLS OFF section names it to the model.
pub const SHOW_SKILL_SETTING: &str = "show_skill_setting";

/// The card a run shows for a switch that is off, whichever it is.
const SETTING_OFF_VIZ: &str = "setting_off";

/// The toolkit (web `ToolkitSpec` `skill_card`). Offered only where a skill of
/// the run's surface is off for its bot.
pub const GROUP: ToolGroup = ToolGroup {
    key: "skill_card",
    surfaces: Surfaces::CHAT_AND_CHART,
    requires: &[],
    order: 59,
    description: "Show a button to a bot's Skills settings when a skill it needs is off.",
    build,
};

fn build(ctx: &ToolCtx) -> Vec<Arc<dyn AgentTool>> {
    if ctx.scope.skills.off().is_empty() {
        return Vec::new();
    }
    web_or_log(GROUP.key, SHOW_SKILL_SETTING)
        .map(|spec| Arc::new(SkillCard { spec }) as Arc<dyn AgentTool>)
        .into_iter()
        .collect()
}

struct SkillCard {
    spec: ToolSpec,
}

/// The address of a bot's Skills settings; the built-in bot's for none.
fn skills_path(bot: Option<i64>) -> String {
    match bot {
        None => "/agent?settings=skills".into(),
        Some(id) => format!("/agent?bot={}&settings=skills", id),
    }
}

/// What the run's bot is called now.
async fn bot_name(ctx: &ToolCtx) -> String {
    let (bot, user) = (ctx.scope.bot_id, ctx.user_id.clone());
    let found = ctx
        .app
        .blocking(move |app| bots::store::get(&*app.sqlite.conn()?, bot, &user))
        .await;
    match found {
        Ok(Some(bot)) => bot.name,
        Ok(None) => "This bot".into(),
        Err(e) => {
            tracing::warn!("The name of an agent bot could not be read: {}", e);
            "This bot".into()
        }
    }
}

impl SkillCard {
    async fn show(&self, ctx: &ToolCtx, off: &Off) -> String {
        let bot = bot_name(ctx).await;
        let ability = format!("The {} skill", off.title);
        let place = format!("{}'s Skills settings", bot);
        let spec = json!({
            "switch": "skill",
            "skill": off.name,
            "bot": bot,
            "ability": ability,
            "name": off.title,
            "where": place,
            "path": skills_path(ctx.scope.bot_id),
        });
        let spec = spec.as_object().cloned().unwrap_or_default();
        let (tool, kind) = (self.spec.name, SETTING_OFF_VIZ);
        if !ctx.viz.emit(tool, kind, spec, &ability, "") {
            return no_sink_message("settings card");
        }
        format!(
            "The card is shown: the {} skill is off for {} until the trader turns it on in {}. Nothing was changed.",
            off.title, bot, place
        )
    }
}

#[async_trait]
impl AgentTool for SkillCard {
    fn spec(&self) -> &ToolSpec {
        &self.spec
    }

    async fn call(&self, ctx: &ToolCtx, args: Map<String, Value>) -> ToolOutcome {
        let asked = args.get("skill_name").and_then(Value::as_str);
        let skills = &ctx.scope.skills;
        let told = match skills.named(asked.unwrap_or_default()) {
            Named::Off(off) => self.show(ctx, off).await,
            _ => {
                let mut off: Vec<&str> = skills.off().iter().map(|s| s.name.as_str()).collect();
                off.sort_unstable();
                format!(
                    "No card shown. The skills off here are: {}.",
                    off.join(", ")
                )
            }
        };
        ToolOutcome::Ok(wrap_tool_result(self.spec.name, &told, &[]))
    }
}
