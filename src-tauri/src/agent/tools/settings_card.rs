//! A card with a button to the page of a switch that keeps an ability off
//! (the web's `services/agent/tools/settings_card.py`).
//!
//! Offered only to a run that has a switch off. It reads nothing and changes
//! no setting.

use super::specs;
use crate::agent::contract::tool::{
    AgentTool, Surfaces, ToolCtx, ToolGroup, ToolOutcome, ToolSpec,
};
use crate::agent::prompts::untrusted::wrap_tool_result;
use crate::agent::switches::{self, Switch, SETTING_CARD, SETTING_TOOL};
use async_trait::async_trait;
use serde_json::{Map, Value};
use std::sync::Arc;

pub const GROUP: ToolGroup = ToolGroup {
    key: "settings_card",
    surfaces: Surfaces::CHAT_AND_CHART,
    requires: &[],
    order: 90,
    description:
        "Name a switch that keeps an ability off, with a button to its page. Changes no setting.",
    build,
};

fn build(ctx: &ToolCtx) -> Vec<Arc<dyn AgentTool>> {
    if ctx.switches_off.is_empty() {
        return Vec::new();
    }
    specs::web_or_log(GROUP.key, SETTING_TOOL)
        .map(|spec| Arc::new(ShowSetting(spec)) as Arc<dyn AgentTool>)
        .into_iter()
        .collect()
}

/// `show_setting(switch)`.
struct ShowSetting(ToolSpec);

#[async_trait]
impl AgentTool for ShowSetting {
    fn spec(&self) -> &ToolSpec {
        &self.0
    }

    async fn call(&self, ctx: &ToolCtx, args: Map<String, Value>) -> ToolOutcome {
        let asked = args.get("switch").and_then(Value::as_str).unwrap_or("");
        let off = &ctx.switches_off;
        let said = match off.iter().find(|s| s.key() == asked.trim()) {
            Some(switch) => show(ctx, *switch),
            None => format!(
                "No card shown. The switches off here are: {}.",
                switches::keys(off)
            ),
        };
        ToolOutcome::Ok(wrap_tool_result(SETTING_TOOL, &said, &[]))
    }
}

/// Draw the card of `switch`, and what the model is told of it.
fn show(ctx: &ToolCtx, switch: Switch) -> String {
    let place = switch.place();
    let card = switch.card(ctx.scope.bot_id);
    if !ctx
        .viz
        .emit(SETTING_TOOL, SETTING_CARD, card, place.ability, "")
    {
        return ctx.viz.not_drawn("settings card", place.ability);
    }
    format!(
        "The card is shown: {} is off until the trader turns on \"{}\" in {}. Nothing was changed.",
        place.ability, place.name, place.page
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agent::contract::frames::Frame;
    use crate::agent::contract::tool::Surface;
    use crate::agent::tools::testkit::Kit;
    use serde_json::json;

    #[tokio::test]
    async fn the_card_names_the_switch_and_opens_its_page() {
        let kit = Kit::new();
        let mut ctx = kit.ctx(Surface::Chat);
        ctx.switches_off = vec![Switch::Trading];
        let said = kit
            .call_in(&GROUP, &ctx, SETTING_TOOL, json!({"switch": "trading"}))
            .await;
        assert!(said.text().contains(
            "Placing orders is off until the trader turns on \"Let the agent place orders\" in Agent settings, Trading. Nothing was changed."
        ), "{}", said.text());
        let [Frame::Viz {
            kind, spec, title, ..
        }] = &ctx.viz.drain()[..]
        else {
            panic!("one card")
        };
        assert_eq!(
            (kind.as_str(), title.as_str()),
            (SETTING_CARD, "Placing orders")
        );
        assert_eq!(
            Value::Object(spec.clone()),
            json!({
                "switch": "trading",
                "ability": "Placing orders",
                "name": "Let the agent place orders",
                "where": "Agent settings, Trading",
                "path": "/agent/config/trading",
            })
        );
    }

    /// A switch that is on has no card, whatever the model asks for, and a run
    /// with none off is not offered the tool.
    #[tokio::test]
    async fn only_a_switch_that_is_off_has_a_card() {
        let kit = Kit::new();
        let mut ctx = kit.ctx(Surface::Chat);
        assert!(build(&ctx).is_empty());
        ctx.switches_off = vec![Switch::Connectors];
        let said = kit
            .call_in(&GROUP, &ctx, SETTING_TOOL, json!({"switch": "trading"}))
            .await;
        assert!(said
            .text()
            .contains("No card shown. The switches off here are: connectors."));
        assert!(ctx.viz.drain().is_empty());
    }
}
