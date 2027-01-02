//! `check_back`: the bot comes back to its chat later (the web's
//! `services/agent/tools/check_back.py`). What it sets, and why it may not,
//! is [`crate::agent::check_backs`]'s.

use super::specs;
use crate::agent::chat::build::whole_number;
use crate::agent::check_backs::{self, Setter, Told, Wanted, TOOLKIT};
use crate::agent::contract::tool::{
    AgentTool, Surfaces, ToolCtx, ToolGroup, ToolOutcome, ToolSpec,
};
use crate::agent::prompts::untrusted::{wrap_tool_outcome, wrap_tool_result, Outcome};
use crate::agent::unattended::TurnOrigin;
use async_trait::async_trait;
use serde_json::{Map, Value};
use std::sync::Arc;

const TOOL: &str = "check_back";

pub(super) const NO_CHAT: &str = "This turn has no chat to come back to.";
const A_ROUTINE: &str =
    "A routine's run sets no check-backs: the routine runs again on its schedule.";

/// The toolkit: the typed chats, which a later answer can be read in.
pub const GROUP: ToolGroup = ToolGroup {
    key: TOOLKIT,
    surfaces: Surfaces::CHAT_AND_CHART,
    requires: &[],
    order: 76,
    description: "Come back to a chat at a set time to check on something.",
    build,
};

fn build(_ctx: &ToolCtx) -> Vec<Arc<dyn AgentTool>> {
    specs::web_or_log(GROUP.key, TOOL)
        .map(|spec| Arc::new(CheckBackTool(spec)) as Arc<dyn AgentTool>)
        .into_iter()
        .collect()
}

/// An argument as text; one left out is empty.
pub(super) fn text(args: &Map<String, Value>, name: &str) -> String {
    let given = args.get(name).and_then(Value::as_str);
    given.unwrap_or_default().to_string()
}

/// The row a call names in `name`; none for none, and for 0.
pub(super) fn row_in(args: &Map<String, Value>, name: &str) -> Option<i64> {
    whole_number(args.get(name)).filter(|row| *row != 0)
}

/// The channels a call names, where it names any or says there are none.
pub(super) fn send_to(args: &Map<String, Value>) -> Option<Value> {
    args.get("send_to").filter(|v| !v.is_null()).cloned()
}

/// What the bot reads of a call: refused, it can call again.
pub(super) fn answer(tool: &str, refused: &str, told: Told) -> ToolOutcome {
    match told {
        Ok(said) => ToolOutcome::Ok(wrap_tool_result(tool, &said, &[])),
        Err(why) => {
            let why = format!("{} {}", refused, why);
            let why = why.trim_start();
            ToolOutcome::Retry(wrap_tool_outcome(tool, Outcome::Failed, why, &[]))
        }
    }
}

struct CheckBackTool(ToolSpec);

#[async_trait]
impl AgentTool for CheckBackTool {
    fn spec(&self) -> &ToolSpec {
        &self.0
    }

    async fn call(&self, ctx: &ToolCtx, args: Map<String, Value>) -> ToolOutcome {
        let Some(by) = Setter::of(ctx) else {
            return answer(TOOL, "", Err(NO_CHAT.into()));
        };
        let routine = |s: crate::agent::unattended::StartedFor| s.origin == TurnOrigin::Routine;
        if ctx.unattended.is_some_and(routine) {
            return answer(TOOL, "", Err(A_ROUTINE.into()));
        }
        let app = &ctx.app;
        if let Some(row) = row_in(&args, "cancel") {
            let told = check_backs::cancel(app, &by.user, by.chat, row).await;
            return answer(TOOL, "", told);
        }
        if let Some(row) = row_in(&args, "change") {
            let told = check_backs::change_send_to(app, by, row, send_to(&args)).await;
            return answer(TOOL, "Not changed.", told);
        }
        let wanted = Wanted {
            note: text(&args, "note"),
            at: text(&args, "at"),
            in_minutes: whole_number(args.get("in_minutes")).unwrap_or(0),
            send_to: send_to(&args),
        };
        answer(TOOL, "Not set.", check_backs::set(app, by, wanted).await)
    }
}
