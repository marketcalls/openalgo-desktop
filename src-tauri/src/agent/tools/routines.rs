//! `routine_manage`, `routine_code`, `routine_resume` and `routine_delete`: a
//! bot makes, changes, pauses, resumes and deletes automations when the trader
//! asks it in a chat (the web's `services/agent/tools/routines.py`). What they
//! do, and when the trader is asked first, is
//! [`crate::agent::routines::by_bot`]'s.

mod code;

use super::specs::web_or_log;
use crate::agent::chat::build::whole_number;
use crate::agent::contract::frames::{Frame, NoticeLevel};
use crate::agent::contract::tool::{
    AgentTool, Asked, Card, Surfaces, ToolCtx, ToolGroup, ToolOutcome, ToolSpec,
};
use crate::agent::prompts::untrusted::{wrap_tool_outcome, wrap_tool_result, Outcome};
use crate::agent::routines::by_bot::{carry_out, question, unread, Action, By, Request, TOOLKIT};
use async_trait::async_trait;
use serde_json::{json, Map, Value};
use std::sync::Arc;

/// The toolkit (web `ToolkitSpec` `routines`): the typed chats.
pub const GROUP: ToolGroup = ToolGroup {
    key: TOOLKIT,
    surfaces: Surfaces::CHAT_AND_CHART,
    requires: &[],
    order: 77,
    description: "Do a task on a schedule, each run in a new chat.",
    build,
};

/// SECURITY: an answer OpenAlgo started itself has none of them: nobody there
/// asked for an automation, and what started it may be a page or a broker.
fn build(ctx: &ToolCtx) -> Vec<Arc<dyn AgentTool>> {
    if ctx.unattended.is_some() {
        return Vec::new();
    }
    let all = [
        ("routine_manage", None),
        (code::NAME, Some(Action::Code)),
        ("routine_resume", Some(Action::Resume)),
        ("routine_delete", Some(Action::Delete)),
    ];
    all.into_iter()
        .filter_map(|(name, always)| {
            let spec = match name {
                code::NAME => code::spec(),
                _ => web_or_log(GROUP.key, name)?,
            };
            Some(Arc::new(RoutineTool { spec, always }) as Arc<dyn AgentTool>)
        })
        .collect()
}

struct RoutineTool {
    spec: ToolSpec,
    /// What the tool does, where it does one thing and the trader approves
    /// every call of it.
    always: Option<Action>,
}

/// A text the call gives; none for one left out or empty.
fn given(args: &Map<String, Value>, name: &str) -> Option<String> {
    let text = args.get(name).and_then(Value::as_str)?.trim();
    (!text.is_empty()).then(|| text.to_string())
}

fn number(args: &Map<String, Value>) -> i64 {
    whole_number(args.get("routine")).unwrap_or(0)
}

/// The fields a call sets, as the Automations page would send them.
fn values(args: &Map<String, Value>) -> Map<String, Value> {
    let mut set = Map::new();
    for (argument, field) in [("name", "name"), ("task", "task"), ("when", "schedule")] {
        if let Some(text) = given(args, argument) {
            set.insert(field.into(), json!(text));
        }
    }
    if let Some(event) = args.get("event").filter(|event| !event.is_null()) {
        set.insert("event".into(), event.clone());
    }
    if let Some(limit) = whole_number(args.get("ai_runs_per_day")).filter(|runs| *runs != 0) {
        set.insert("ai_runs_per_day".into(), json!(limit));
    }
    if let Some(url) = given(args, "watch_url") {
        set.insert("kind".into(), json!("check"));
        set.insert("check".into(), json!({"type": "url", "url": url}));
    }
    set
}

impl RoutineTool {
    /// What a call asks for; an action there is none of is named back.
    fn request(&self, args: &Map<String, Value>) -> Result<Request, String> {
        if let Some(action) = self.always {
            let mut set = Map::new();
            if action == Action::Code {
                set = values(args);
                set.extend(code::values(args));
            }
            return Ok(Request {
                action,
                routine: number(args),
                values: set,
                by_card: true,
            });
        }
        let asked = given(args, "action").unwrap_or_default().to_lowercase();
        Ok(Request {
            action: Action::parse(&asked).ok_or(asked)?,
            routine: number(args),
            values: values(args),
            by_card: false,
        })
    }

    async fn run(
        &self,
        ctx: &ToolCtx,
        args: &Map<String, Value>,
        approved: Option<&str>,
    ) -> ToolOutcome {
        let request = match self.request(args) {
            Ok(request) => request,
            Err(asked) => {
                let fix = match asked.as_str() {
                    "delete" => "Delete with routine_delete.".to_string(),
                    _ => format!("Use one of {}.", Action::NAMES),
                };
                let why = format!("{:?} is not an action.", asked);
                return ToolOutcome::invalid_argument("action", &why, Some(&fix));
            }
        };
        let done = match By::of(ctx, approved) {
            Ok(by) => carry_out(&ctx.app, by, request).await,
            Err(why) => Err(why),
        };
        match done {
            Ok(told) => {
                if let Some(message) = told.notice {
                    let level = NoticeLevel::Info;
                    let notice = Frame::Notice { level, message };
                    ctx.viz.emit_frame(self.spec.name, notice);
                }
                ToolOutcome::Ok(wrap_tool_result(self.spec.name, &told.reply, &[]))
            }
            Err(why) => {
                let (name, failed) = (self.spec.name, Outcome::Failed);
                ToolOutcome::Retry(wrap_tool_outcome(name, failed, &why, &[]))
            }
        }
    }
}

#[async_trait]
impl AgentTool for RoutineTool {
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
        !self
            .request(args)
            .is_ok_and(|asked| asked.action == Action::List)
    }

    /// A script that cannot be saved as it was sent draws no card: the bot is
    /// told why at once, and nothing was saved.
    fn draws_its_card(&self) -> bool {
        self.always == Some(Action::Code)
    }

    /// Where a tool that always asks finds no such automation, its card says
    /// so and cannot be approved.
    fn card(&self, args: &Map<String, Value>) -> Card {
        unread(number(args))
    }

    async fn asks(&self, ctx: &ToolCtx, args: &Map<String, Value>) -> Option<Asked> {
        let by = By::of(ctx, None).ok()?;
        question(&ctx.app, by, self.request(args).ok()?).await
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
