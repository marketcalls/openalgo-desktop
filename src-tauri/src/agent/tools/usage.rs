//! `usage_report`: a week of the Agent's own usage, as text (the web's
//! `services/agent/tools/usage.py`). It reads the usage ledger's totals and
//! never a chat's words.

use super::check_back::answer;
use super::specs;
use crate::agent::contract::tool::{
    AgentTool, Surfaces, ToolCtx, ToolGroup, ToolOutcome, ToolSpec,
};
use crate::agent::usage::{report, text};
use async_trait::async_trait;
use serde_json::{Map, Value};
use std::sync::Arc;

const TOOL: &str = "usage_report";

/// The toolkit: every bot has it, so none is set up with it.
pub const GROUP: ToolGroup = ToolGroup {
    key: "usage",
    surfaces: Surfaces::CHAT_AND_CHART,
    requires: &[],
    order: 79,
    description: "Read the agent's weekly usage report: tokens and spend by source and bot.",
    build,
};

fn build(_ctx: &ToolCtx) -> Vec<Arc<dyn AgentTool>> {
    specs::web_or_log(GROUP.key, TOOL)
        .map(|spec| Arc::new(UsageTool(spec)) as Arc<dyn AgentTool>)
        .into_iter()
        .collect()
}

struct UsageTool(ToolSpec);

#[async_trait]
impl AgentTool for UsageTool {
    fn spec(&self) -> &ToolSpec {
        &self.0
    }

    async fn call(&self, ctx: &ToolCtx, args: Map<String, Value>) -> ToolOutcome {
        let Some(weeks_ago) = weeks_ago(args.get("weeks_ago")) else {
            return answer(TOOL, "", Err(report::weeks_refused()));
        };
        let read = text::of_week(&ctx.app, weeks_ago).await;
        answer(TOOL, "", read.map_err(String::from))
    }
}

/// The week asked for: this one when none is named.
fn weeks_ago(asked: Option<&Value>) -> Option<u32> {
    match asked {
        None | Some(Value::Null) => Some(0),
        Some(Value::Number(n)) => report::weeks_ago_of(&n.to_string()),
        Some(Value::String(digits)) => report::weeks_ago_of(digits),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agent::contract::tool::Surface;
    use crate::agent::tools::spec_contract::all_capabilities;
    use crate::agent::tools::testing;
    use crate::brokers::BrokerRegistry;
    use serde_json::json;

    /// The report word for word, and a week there is none of.
    #[tokio::test]
    async fn the_bot_reads_the_week_it_asks_for() {
        let t = crate::state::testing::build(BrokerRegistry::new(), chrono::Utc::now());
        let ctx = testing::ctx(t.ctx.clone(), Surface::Chat, all_capabilities());
        let tool = build(&ctx).remove(0);
        let asked = |weeks: Value| {
            let args = json!({ "weeks_ago": weeks });
            args.as_object().cloned().unwrap_or_default()
        };
        let week = text::of_week(&t.ctx, 1).await.unwrap();
        let read = tool.call(&ctx, asked(json!(1))).await;
        assert!(matches!(read, ToolOutcome::Ok(_)), "{}", read.text());
        assert!(read.text().contains(&week), "{}", read.text());
        let refused = tool.call(&ctx, asked(json!(53))).await;
        assert!(matches!(refused, ToolOutcome::Retry(_)));
        assert!(refused.text().contains(&report::weeks_refused()));
    }

    #[test]
    fn a_week_is_a_whole_number_or_its_digits() {
        assert_eq!(weeks_ago(None), Some(0));
        assert_eq!(weeks_ago(Some(&json!(null))), Some(0));
        assert_eq!(weeks_ago(Some(&json!(1))), Some(1));
        assert_eq!(weeks_ago(Some(&json!("52"))), Some(52));
        for asked in [
            json!(-1),
            json!(53),
            json!(1.5),
            json!(true),
            json!("last"),
            json!([1]),
        ] {
            assert_eq!(weeks_ago(Some(&asked)), None, "{}", asked);
        }
    }
}
