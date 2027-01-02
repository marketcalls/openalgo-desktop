//! `request_mcp_action`: one request to a connector's tool, sent after the
//! trader approved exactly that (the web's `request_mcp_action`,
//! openalgo#2567).
//!
//! **What the card shows is what leaves this computer** ([`Request::card`]):
//! the connector, the tool and the arguments as they are sent, one JSON text,
//! never redacted, shortened or left out. A request the card could not show
//! so, and one that could not be sent, is not asked about: the model is told
//! at once what to mend ([`not_asked`]). The web shows such a card with
//! Approve switched off.
//!
//! **The approval is for that one request** ([`Request::mark`]): the tool as
//! its server described it, the arguments, and the connector with its address
//! as they stood when the card was drawn. Once approved, the tools are listed
//! again and the request is made up anew; where its mark is another one,
//! nothing is sent. The web compares nothing.
//!
//! **It is sent once** ([`McpClient::act`]), in a task of the app's own, so
//! that an answer stopped while the connector works leaves the audit trail
//! with what came of it. One stopped before sends nothing. An answer that
//! leaves open whether it was done is told so, with the `unclear` mark of an
//! order whose answer was lost, and never sent again.
//!
//! **A long call of `call_mcp_tool` is such a request too** ([`call::asks`]):
//! more than the Agent may send on its own goes out only from here, by the
//! name the model called it by. The card says how much is sent
//! ([`Request::size`]).
//!
//! Arguments are not built through the taint boundary of a call the Agent
//! makes on its own: here the trader reads them. No approval level answers
//! for a request (`AgentTool::only_saves` stays false), nor does a spoken yes
//! (`run::may_be_spoken`), and analyzer mode does not hold one back: it is no
//! order, and a tool named for one is never offered.
//!
//! [`McpClient::act`]: crate::agent::mcp::client::McpClient::act

use super::{answer, call, python_dumps_len, McpTool, MAX_ARGUMENT_CHARS};
use crate::agent::bots::lasting;
use crate::agent::contract::tool::{Asked, Card, ToolCtx, ToolOutcome};
use crate::agent::mcp::client::ToolResult;
use crate::agent::mcp::errors::{self, McpError};
use crate::agent::mcp::listing::{tool_name, Tool};
use crate::agent::mcp::permissions::{self, Permission, Review};
use crate::agent::mcp::registry::{hint, McpServerSpec};
use crate::agent::reordering;
use crate::agent::routines::happenings::origin;
use crate::agent::safety::audit::{self, Entry, Phase};
use crate::agent::tools::answer::wrapped;
use crate::state::AppState;
use serde::Serialize;
use serde_json::{json, Map, Value};
use std::sync::Arc;

/// The most one request sends, serialised as the web measures it: a diagram
/// of a thousand elements.
const MAX_REQUEST_CHARS: usize = 200_000;

const YOU_ASK: &str = "You set this tool to ask you first.";
const NOT_ALLOWED_YET: &str = "You have not allowed this tool, so it asks you first.";
const CHANGED: &str =
    "Its service describes this tool otherwise than when you allowed it, so it asks you first.";
const ASKED_ANYWAY: &str =
    "You allow this tool. The Agent asks you about this request all the same.";
const LONG: &str =
    "You allow this tool. This request is longer than the Agent may send on its own, so it asks you first.";

/// One request as it would be sent.
struct Request {
    spec: Arc<McpServerSpec>,
    /// As its server lists it.
    tool: Tool,
    arguments: Map<String, Value>,
}

/// What an approval is for, whole ([`Request::mark`]).
#[derive(Serialize)]
struct Exact<'a> {
    connector: &'a str,
    row: i64,
    revision: i64,
    address: &'a str,
    tool: &'a str,
    described: String,
    arguments: &'a Map<String, Value>,
}

impl Request {
    fn name(&self) -> &str {
        tool_name(&self.tool)
    }

    /// How many characters are sent, as the limits count them.
    fn size(&self) -> usize {
        python_dumps_len(&self.arguments)
    }

    fn mark(&self) -> String {
        lasting::mark(&Exact {
            connector: &self.spec.key,
            row: self.spec.version.row,
            revision: self.spec.version.revision,
            address: &self.spec.url,
            tool: self.name(),
            described: permissions::fingerprint(&self.tool),
            arguments: &self.arguments,
        })
    }

    /// The card, or what the model has to mend before the trader can read
    /// one. A control character is written out by JSON itself.
    fn card(&self) -> Result<Card, ToolOutcome> {
        let text = serde_json::to_string_pretty(&self.arguments).unwrap_or_default();
        if let Some(place) = reordering::first(&text) {
            return Err(ToolOutcome::invalid_argument(
                "arguments",
                &format!("they hold an invisible character ({}), so the operator could not read what is sent.", place),
                Some("Send them without it."),
            ));
        }
        let shown = json!({
            "server": self.spec.key,
            "title": self.spec.title,
            "tool": self.name(),
            "arguments": text,
            "characters": self.size(),
            "deletes": hint(&self.tool, "destructiveHint") == Some(true),
        });
        Ok(Card {
            args: shown.as_object().cloned().unwrap_or_default(),
            unshown: Vec::new(),
        })
    }

    /// Why the trader is asked, as the card tells them.
    fn reason(&self) -> &'static str {
        let standing = self.spec.standing(&self.tool);
        match (standing.locked, standing.review, standing.permission) {
            (Some(always), ..) => always,
            (None, Some(Review::New), _) => NOT_ALLOWED_YET,
            (None, Some(Review::Changed), _) => CHANGED,
            (None, None, Permission::Allow) if self.size() > MAX_ARGUMENT_CHARS => LONG,
            (None, None, Permission::Allow) => ASKED_ANYWAY,
            (None, None, _) => YOU_ASK,
        }
    }
}

/// The request `args` make of a tool the connector lists, read again when
/// `fresh`; else what the model is told of one that cannot be made.
async fn read(
    t: &McpTool,
    ctx: &ToolCtx,
    args: &Map<String, Value>,
    fresh: bool,
) -> Result<Request, ToolOutcome> {
    let spec = t.server(args.get("server"))?;
    let name = call::checked_tool(args.get("tool"))?;
    let arguments = call::arguments(args.get("arguments"))?;
    let size = python_dumps_len(&arguments);
    if size > MAX_REQUEST_CHARS {
        return Err(ToolOutcome::invalid_argument(
            "arguments",
            &format!(
                "they are {} characters, and one call may send at most {}.",
                size, MAX_REQUEST_CHARS
            ),
            Some("Send the work in parts the tool can take one at a time, each under the limit."),
        ));
    }
    let listed = t.listed(ctx, &spec, Some(&name), fresh).await?;
    let found = listed.told().find(|tool| tool_name(tool) == name).cloned();
    match found {
        Some(tool) => Ok(Request {
            spec,
            tool,
            arguments,
        }),
        None => Err(call::no_such_tool(&spec, &name, &listed)),
    }
}

/// What the trader is asked before the request goes out; none for one that
/// cannot be made as it stands.
pub(super) async fn asks(t: &McpTool, ctx: &ToolCtx, args: &Map<String, Value>) -> Option<Asked> {
    let request = read(t, ctx, args, false).await.ok()?;
    Some(Asked {
        card: request.card().ok()?,
        mark: request.mark(),
        reason: request.reason(),
        on_record: Some(call::read_out(args)),
    })
}

/// A call the trader was not asked about: what stands in its way. It sends
/// nothing, whatever it is for.
pub(super) async fn not_asked(
    t: &McpTool,
    ctx: &ToolCtx,
    args: &Map<String, Value>,
) -> ToolOutcome {
    let request = match read(t, ctx, args, false).await {
        Ok(request) => request,
        Err(told) => return told,
    };
    match request.card() {
        Err(told) => told,
        Ok(_) => ToolOutcome::Retry(format!(
            "Nothing was sent: the operator has not been asked about this request. Call {} again, and they are.",
            t.spec.name
        )),
    }
}

/// Send the request the trader approved on the card with this `mark`.
pub(super) async fn approved(
    t: &McpTool,
    ctx: &ToolCtx,
    args: &Map<String, Value>,
    mark: &str,
) -> ToolOutcome {
    let by = t.spec.name;
    let wants = call::wants(args).unwrap_or(answer::Wants::Page(1));
    let trail = Trail::begin(ctx, by, args).await;
    let request = match read(t, ctx, args, true).await {
        Ok(request) if request.mark() == mark => request,
        // It does not answer, which says itself that nothing was sent.
        Err(told) if told.is_ok() => {
            trail.nothing_sent(&ctx.app, "no list of tools").await;
            return told;
        }
        Ok(_) | Err(_) => {
            trail.nothing_sent(&ctx.app, "changed").await;
            return changed(t, args);
        }
    };
    let Request {
        spec,
        tool,
        arguments,
    } = request;
    let name = tool_name(&tool).to_string();
    let (tx, rx) = tokio::sync::oneshot::channel();
    let (app, stop) = (ctx.app.clone(), ctx.cancel.clone());
    let (to, called, sent) = (spec.clone(), name.clone(), arguments.clone());
    // A quit waits for it as for an order of the Agent's.
    let counted = ctx.app.requests.count();
    ctx.app.spawn(async move {
        let _counted = counted;
        // The connector as it is saved at this moment, once more: listing its
        // tools may have taken a while.
        let answered = match app.agent.mcp().open(&app, &to).await {
            Ok((client, credentials)) => {
                let acts = client.act(&credentials, &called, &sent, &stop);
                origin::connector_runs(&app, acts).await
            }
            Err(e) => Err(e),
        };
        trail.ended(&app, &answered).await;
        let _ = tx.send(answered);
    });
    let answered = rx
        .await
        .unwrap_or_else(|_| Err(errors::lost(&spec, "the app ended the request")));
    let sent = answer::Sent {
        by,
        spec: &spec,
        name: &name,
        arguments: &arguments,
        approved: true,
    };
    answer::finished(t, ctx, &sent, &tool, &wants, answered).await
}

#[derive(Serialize)]
struct Changed<'a> {
    ok: bool,
    server: &'a str,
    tool: &'a str,
    error: &'static str,
    message: String,
    next_step: String,
}

/// The approval was for a request that is not there any more.
fn changed(t: &McpTool, args: &Map<String, Value>) -> ToolOutcome {
    let key = super::as_text(args.get("server")).trim().to_lowercase();
    let tool = super::as_text(args.get("tool"));
    let known = t.servers.iter().find(|s| s.key == key);
    let payload = Changed {
        ok: false,
        server: &key,
        tool: tool.trim(),
        error: "changed",
        message: format!(
            "{}, or what its tool {} does, changed after you were asked, so nothing was sent.",
            known.map_or(key.as_str(), |s| s.title.as_str()),
            tool.trim()
        ),
        next_step: format!("Tell the operator. If they still want it, call list_mcp_tools for the tool as it is now and ask again with {}.", t.spec.name),
    };
    let labels = [
        ("server", Some(key.as_str())),
        ("mcp_tool", Some(tool.trim())),
    ];
    wrapped(t.spec.name, &payload, &labels)
}

/// The request in the audit trail: what was asked for before it is sent, and
/// then what came of it, never what the connector answered.
struct Trail {
    result: Entry,
}

impl Trail {
    async fn begin(ctx: &ToolCtx, by: &str, args: &Map<String, Value>) -> Trail {
        let mut attempt = Entry::of_run(Phase::Attempt, by, ctx);
        attempt.args = Some(Value::Object(call::read_out(args)));
        let mut result = Entry::of_run(Phase::Result, by, ctx);
        result.attempt_id = audit::append(&ctx.app, attempt).await;
        result.order_ids = Some(Vec::new());
        Trail { result }
    }

    async fn nothing_sent(self, app: &Arc<AppState>, stage: &str) {
        let response = json!({"status": "error", "stage": stage, "message": "Nothing was sent."});
        self.write(app, false, response).await;
    }

    async fn ended(self, app: &Arc<AppState>, answered: &Result<ToolResult, McpError>) {
        let response = match answered {
            Ok(_) => json!({"status": "success"}),
            Err(e) => json!({
                "status": if e.may_have_run { "unknown" } else { "error" },
                "message": e.message,
            }),
        };
        self.write(app, answered.is_ok(), response).await;
    }

    async fn write(mut self, app: &Arc<AppState>, ok: bool, response: Value) {
        self.result.ok = Some(ok);
        self.result.response = Some(response);
        audit::append(app, self.result).await;
    }
}
