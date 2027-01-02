//! What an approval card says of itself: a field it could not show as it
//! will be used is named in `missing`, and Approve stays off.

use super::*;
use crate::agent::contract::tool::Card;

/// A save whose card cannot show its text.
struct Save(ToolSpec);

#[async_trait]
impl AgentTool for Save {
    fn spec(&self) -> &ToolSpec {
        &self.0
    }
    fn card(&self, args: &Map<String, Value>) -> Card {
        Card {
            unshown: vec!["source".into(), "symbol".into()],
            ..Card::redacted(args)
        }
    }
    async fn call(&self, _: &ToolCtx, _: Map<String, Value>) -> ToolOutcome {
        ToolOutcome::json(&json!({"saved": true}))
    }
}

const SAVES: &[ToolGroup] = &[ToolGroup {
    build: |_| {
        vec![Arc::new(Save(ToolSpec {
            name: "place_order",
            description: "Save it.".into(),
            parameters: json!({
                "type": "object",
                "properties": {"symbol": {"type": "string"}, "source": {"type": "string"}},
                "required": ["symbol"],
                "additionalProperties": false
            }),
            needs_approval: true,
        }))]
    },
    ..TEST_TOOLKITS[0]
}];

#[tokio::test]
async fn what_a_card_could_not_show_keeps_approve_off() {
    let call = r#"{"symbol":"SBIN","source":"x"}"#;
    let h = harness(vec![Reply::Calls(vec![("c9", "place_order", call.into())])]).await;
    h.ctx().agent.set_toolkits(SAVES);
    let (confirm, _) = paused(&h).await;
    let card = &confirm["requirements"][0];
    assert_eq!(card["missing"], json!(["source", "symbol"]), "{card}");
}
