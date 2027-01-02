//! External data over MCP: one toolkit for every connector switched on (the
//! web's `services/agent/tools/mcp.py`, toolkit `mcp`).
//!
//! Four tools, whatever the number of servers: `list_mcp_tools` returns a
//! catalogue (or one tool in full), and `call_mcp_tool` checks the server
//! and the tool against the registry and the live list, builds the
//! arguments through the taint boundary (`agent::mcp::taint`, a desktop
//! fix of the web's D-021) and calls it. The arguments are not checked
//! against the server's schema: the server is the authority, and its
//! refusal comes back as a tool error the model can act on.
//!
//! An image, video or sound an answer carries is shown in the chat
//! ([`media`]), and `show_media` shows one it only names.
//!
//! What needs the trader goes through `request_mcp_action` ([`action`]): the
//! exact request on a card, sent once they approved it. It is offered while
//! a connector here may ask (`McpServerSpec::may_ask`). A call of
//! `call_mcp_tool` that is longer than the Agent may send on its own
//! ([`MAX_ARGUMENT_CHARS`]) is held for the same card.
//!
//! A tool a connector keeps for its own page in the chat
//! (`agent::mcp::apps`) is in neither list, and a call of it is refused.
//!
//! Building the toolkit does no network work. Everything a server returns,
//! its own error text included, is third-party text and is wrapped
//! `trust="third-party"`. No OpenAlgo key or broker credential ever goes to a
//! server.
//!
//! Every operation asks for its connector again (`ExternalData::open`): one
//! the trader changed, switched off or deleted while the turn runs is sent
//! nothing more.
//!
//! A long answer is paged ([`paging`]), and a list of records in it can be
//! queried ([`query`]); the full text is kept five minutes so neither needs a
//! second call, and page one always calls, so a live snapshot is never served
//! from memory.

mod action;
mod answer;
mod call;
mod media;
mod page;
mod paging;
mod query;
mod sign_in;

pub(crate) use answer::{answer_key, readable};

use super::specs::web_or_log;
use crate::agent::contract::tool::{
    AgentTool, Asked, Capability, Surfaces, ToolCtx, ToolGroup, ToolOutcome, ToolSpec,
};
use crate::agent::mcp::catalogue;
use crate::agent::mcp::client::McpClient;
use crate::agent::mcp::errors::{Kind, McpError};
use crate::agent::mcp::headers::Credentials;
use crate::agent::mcp::listing::{tool_name, Listed, Tool};
use crate::agent::mcp::registry::McpServerSpec;
use crate::agent::prompts::untrusted::THIRD_PARTY;
use crate::agent::redact::redact_map;
use crate::agent::tools::answer::wrapped;
use crate::agent::tools::phrases::{self, Working};
use crate::agent::tools::service::py_repr;
use async_trait::async_trait;
use serde::Serialize;
use serde_json::{Map, Value};
use std::borrow::Cow;
use std::collections::BTreeMap;
use std::sync::Arc;

/// The tool that sends one request after the trader approved it.
pub const ACTION: &str = "request_mcp_action";
/// The tool that calls one on the Agent's own.
const CALL: &str = "call_mcp_tool";
/// The tool that shows an image, video or sound a connector named.
const SHOW: &str = "show_media";

/// Whether an approval of this tool is for one request to a connector, whose
/// card shows the exact text that is sent.
pub fn is_request(tool: &str) -> bool {
    [ACTION, CALL].contains(&tool)
}

/// Ceiling on the arguments the model may send on its own, serialised as the
/// web measures them. The web lets it send 200,000 characters with nobody
/// asked, which is room for a whole portfolio; here a longer call asks.
pub const MAX_ARGUMENT_CHARS: usize = 4000;

/// Whether the arguments of a call nobody approved are short enough to send.
pub fn fits(args: &Map<String, Value>) -> bool {
    python_dumps_len(args) <= MAX_ARGUMENT_CHARS
}

/// What the model is told to do after a server failed.
const UNAVAILABLE: &str = "Tell the operator this source is unavailable right now and answer from the broker tools where you can. Do not call this server again this turn.";
/// And after a call that the server may have run (the web's `_MAY_HAVE_RUN`).
const MAY_HAVE_RUN: &str = "Do not call this tool again: the server may still be running it, or may have run it, and a second call could do it twice. Tell the operator the request was sent and no answer came back in time, so they can check the service for its result before asking again.";

/// The toolkit (web `ToolkitSpec` `mcp`): every surface, each server
/// narrowing its own; only when the run's external data switch is on.
pub const GROUP: ToolGroup = ToolGroup {
    key: "mcp",
    surfaces: Surfaces::ALL,
    requires: &[Capability::Mcp],
    order: 85,
    description: "Read external market data from the registered MCP servers.",
    build,
};

fn build(ctx: &ToolCtx) -> Vec<Arc<dyn AgentTool>> {
    let servers = ctx
        .app
        .agent
        .mcp()
        .offered(&ctx.app, ctx.surface, &ctx.scope);
    let asks = servers.iter().any(|s| s.may_ask());
    let links_since = ctx.app.agent.media().links().generation();
    [
        ("list_mcp_tools", Which::List),
        (CALL, Which::Call),
        (SHOW, Which::Show),
        (ACTION, Which::Act),
    ]
    .into_iter()
    .filter(|(name, _)| asks || *name != ACTION)
    .filter_map(|(name, kind)| {
        let mut spec = web_or_log(GROUP.key, name)?;
        if kind != Which::Show {
            spec.description = Cow::Owned(described(&spec.description, &servers));
        }
        Some(Arc::new(McpTool {
            spec,
            kind,
            servers: servers.clone(),
            links_since,
        }) as Arc<dyn AgentTool>)
    })
    .collect()
}

/// A tool's description with the servers offered here named in it: a
/// model picks a tool by its description, and a generic one lost every
/// exchange statistic to web search in the web's live testing.
fn described(base: &str, servers: &[Arc<McpServerSpec>]) -> String {
    if servers.is_empty() {
        return base.to_string();
    }
    let catalogue: Vec<String> = servers
        .iter()
        .map(|s| {
            format!(
                "{} ({}): {}",
                s.key,
                s.title,
                s.use_for.trim_end_matches(['.', ' '])
            )
        })
        .collect();
    format!(
        "{}\n\nServers offered here: {}. Prefer these to web search for any figure they publish.",
        base,
        catalogue.join("; ")
    )
}

#[derive(Clone, Copy, PartialEq)]
enum Which {
    List,
    Call,
    Act,
    Show,
}

struct McpTool {
    spec: ToolSpec,
    kind: Which,
    servers: Vec<Arc<McpServerSpec>>,
    /// `Links::generation` as the run began: what its connectors name after
    /// the trader signed out is not kept.
    links_since: u64,
}

#[derive(Serialize)]
struct Row {
    name: String,
    summary: String,
    arguments: BTreeMap<String, Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    required: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    approval_required: Option<bool>,
}

#[derive(Serialize)]
struct Listing<'a> {
    ok: bool,
    server: &'a str,
    title: &'a str,
    tool_count: usize,
    tools: Vec<Row>,
    note: String,
}

#[derive(Serialize)]
struct OneTool {
    name: String,
    description: String,
    input_schema: catalogue::CompactSchema,
    #[serde(skip_serializing_if = "Option::is_none")]
    approval_required: Option<bool>,
}

#[derive(Serialize)]
struct Described<'a> {
    ok: bool,
    server: &'a str,
    title: &'a str,
    tool: OneTool,
}

#[derive(Serialize)]
struct Unavailable<'a> {
    ok: bool,
    server: &'a str,
    /// `unknown` for a request the trader approved that may have been done:
    /// its step says so instead of that it failed.
    #[serde(skip_serializing_if = "Option::is_none")]
    status: Option<&'static str>,
    error: &'static str,
    message: String,
    next_step: Cow<'static, str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    retry_after_seconds: Option<u64>,
}

#[derive(Serialize)]
struct ToolFailed<'a> {
    ok: bool,
    server: &'a str,
    tool: &'a str,
    error: &'static str,
    message: String,
    server_message: String,
    next_step: &'static str,
}

/// A server that could not be reached or understood: the client's trader
/// sentence, never a status code. Our own words, so no trust label. `approved`
/// says that the trader had read and approved the request.
fn failure(
    ctx: &ToolCtx,
    tool: &str,
    spec: &McpServerSpec,
    e: &McpError,
    mcp_tool: Option<&str>,
    approved: bool,
) -> ToolOutcome {
    let payload = Unavailable {
        ok: false,
        server: &spec.key,
        status: (e.may_have_run && approved).then_some("unknown"),
        error: e.code(),
        message: e.message.clone(),
        next_step: match e.kind {
            _ if e.may_have_run => MAY_HAVE_RUN.into(),
            Kind::SignIn { expired } => sign_in::next_step(ctx, spec, expired).into(),
            _ => UNAVAILABLE.into(),
        },
        retry_after_seconds: match e.kind {
            Kind::Paused(after) => Some(after.as_secs() + 1),
            _ => None,
        },
    };
    wrapped(
        tool,
        &payload,
        &[("server", Some(spec.key.as_str())), ("mcp_tool", mcp_tool)],
    )
}

/// A tool the server ran and reported as failed: its own words kept (they
/// usually name the bad argument), as third-party text.
fn tool_failed(
    tool: &str,
    spec: &McpServerSpec,
    name: &str,
    e: &McpError,
    text: &str,
) -> ToolOutcome {
    let payload = ToolFailed {
        ok: false,
        server: &spec.key,
        tool: name,
        error: e.code(),
        message: e.message.clone(),
        server_message: text.chars().take(2000).collect(),
        next_step: "Read server_message. If it names a bad argument, fix it once (list_mcp_tools shows the arguments); otherwise report it to the operator.",
    };
    wrapped(
        tool,
        &payload,
        &[
            ("server", Some(spec.key.as_str())),
            ("mcp_tool", Some(name)),
            ("trust", Some(THIRD_PARTY)),
        ],
    )
}

/// Python's `str()` of an argument as sent.
fn as_text(v: Option<&Value>) -> String {
    match v {
        None | Some(Value::Null) => String::new(),
        Some(Value::String(s)) => s.clone(),
        Some(other) => other.to_string(),
    }
}

/// Python's `json.dumps` length of the arguments with its default separators
/// (`, ` and `: `), which the web's argument caps measure.
fn python_dumps_len(args: &Map<String, Value>) -> usize {
    2 + args
        .iter()
        .map(|(k, v)| json_len(&Value::String(k.clone())) + 2 + json_len(v))
        .sum::<usize>()
        + 2 * args.len().saturating_sub(1)
}

fn json_len(v: &Value) -> usize {
    match v {
        Value::Array(items) => {
            2 + items.iter().map(json_len).sum::<usize>() + 2 * items.len().saturating_sub(1)
        }
        Value::Object(map) => python_dumps_len(map),
        other => other.to_string().chars().count(),
    }
}

impl McpTool {
    /// The `server` argument among this surface's servers.
    fn server(&self, raw: Option<&Value>) -> Result<Arc<McpServerSpec>, ToolOutcome> {
        let given = as_text(raw);
        let wanted = given.trim().to_lowercase();
        if let Some(s) = self.servers.iter().find(|s| s.key == wanted) {
            return Ok(s.clone());
        }
        let keys: Vec<&str> = self.servers.iter().map(|s| s.key.as_str()).collect();
        let shown: String = given.chars().take(60).collect();
        Err(ToolOutcome::invalid_argument(
            "server",
            &format!(
                "{} is not an external data server here.",
                py_repr(&Value::String(shown))
            ),
            Some(&format!(
                "Use one of: {}.",
                if keys.is_empty() {
                    "none".to_string()
                } else {
                    keys.join(", ")
                }
            )),
        ))
    }

    /// The tools the server lists, read again when `fresh`, or its failure as
    /// the model reads it.
    async fn listed(
        &self,
        ctx: &ToolCtx,
        spec: &Arc<McpServerSpec>,
        mcp_tool: Option<&str>,
        fresh: bool,
    ) -> Result<Arc<Listed>, ToolOutcome> {
        let list = move |client: Arc<McpClient>, sent: Arc<Credentials>| async move {
            client.list(&sent, fresh).await
        };
        let listed = ctx.app.agent.mcp().ask(&ctx.app, spec, list).await;
        listed.map_err(|e| failure(ctx, self.spec.name, spec, &e, mcp_tool, false))
    }

    async fn list(&self, ctx: &ToolCtx, args: &Map<String, Value>) -> ToolOutcome {
        let tool = "list_mcp_tools";
        let spec = match self.server(args.get("server")) {
            Ok(s) => s,
            Err(r) => return r,
        };
        let wanted = as_text(args.get("tool")).trim().to_string();
        let listed = match self.listed(ctx, &spec, None, false).await {
            Ok(t) => t,
            Err(r) => return r,
        };
        let tools: Vec<&Tool> = listed.told().collect();
        let asks = |t: &Tool| listed.asks(tool_name(t)).then_some(true);
        let labels = [
            ("server", Some(spec.key.as_str())),
            ("trust", Some(THIRD_PARTY)),
        ];
        if wanted.is_empty() {
            let rows: Vec<Row> = tools
                .iter()
                .map(|t| Row {
                    name: tool_name(t).to_string(),
                    summary: catalogue::summary(t.get("description")),
                    arguments: catalogue::argument_types(t.get("inputSchema")),
                    required: catalogue::compact_schema(t.get("inputSchema")).required,
                    approval_required: asks(t),
                })
                .collect();
            let payload = Listing {
                ok: true,
                server: &spec.key,
                title: &spec.title,
                tool_count: rows.len(),
                note: list_note(&rows),
                tools: rows,
            };
            return wrapped(tool, &payload, &labels);
        }
        let Some(found) = tools.iter().find(|t| tool_name(t) == wanted) else {
            let mut names: Vec<&str> = tools.iter().map(|t| tool_name(t)).collect();
            names.sort_unstable();
            let shown: String = wanted.chars().take(80).collect();
            return ToolOutcome::invalid_argument(
                "tool",
                &format!(
                    "{} offers no tool named {}.",
                    spec.key,
                    py_repr(&Value::String(shown))
                ),
                Some(&format!("Pick one of: {}.", names.join(", "))),
            );
        };
        let told = catalogue::told(found);
        let payload = Described {
            ok: true,
            server: &spec.key,
            title: &spec.title,
            tool: OneTool {
                name: tool_name(found).to_string(),
                description: told.description,
                input_schema: told.input_schema,
                approval_required: asks(found),
            },
        };
        wrapped(tool, &payload, &labels)
    }
}

/// What the model is told beside a list of tools.
fn list_note(rows: &[Row]) -> String {
    let mut note = "Call list_mcp_tools again with tool set to one name for its full description and argument details.".to_string();
    if rows.iter().any(|row| row.approval_required.is_some()) {
        note.push_str(" A tool marked approval_required runs only through request_mcp_action, which asks the operator first.");
    }
    note
}

#[async_trait]
impl AgentTool for McpTool {
    fn spec(&self) -> &ToolSpec {
        &self.spec
    }

    async fn call(&self, ctx: &ToolCtx, args: Map<String, Value>) -> ToolOutcome {
        match self.kind {
            Which::List => self.list(ctx, &args).await,
            Which::Call => call::call(self, ctx, &args).await,
            Which::Act => action::not_asked(self, ctx, &args).await,
            Which::Show => media::show(ctx, &args).await,
        }
    }

    fn may_ask(&self) -> bool {
        self.kind == Which::Call
    }

    fn draws_its_card(&self) -> bool {
        self.kind == Which::Act
    }

    /// A call the trader had to approve among them: they are told when it did
    /// not go through, also while the chat hides its steps.
    fn changes(&self, args: &Map<String, Value>) -> bool {
        let is_long = || call::arguments(args.get("arguments")).is_ok_and(|given| !fits(&given));
        self.spec.needs_approval || (self.kind == Which::Call && is_long())
    }

    async fn asks(&self, ctx: &ToolCtx, args: &Map<String, Value>) -> Option<Asked> {
        match self.kind {
            Which::Act => action::asks(self, ctx, args).await,
            Which::Call => call::asks(self, ctx, args).await,
            Which::List | Which::Show => None,
        }
    }

    async fn call_approved(
        &self,
        ctx: &ToolCtx,
        args: Map<String, Value>,
        mark: &str,
    ) -> ToolOutcome {
        match self.kind {
            Which::Act | Which::Call => action::approved(self, ctx, &args, mark).await,
            Which::List | Which::Show => self.call(ctx, args).await,
        }
    }

    /// Arguments sent as one text are read first: a secret in it goes by the
    /// name it stands under, as in any others.
    fn listed_args(&self, args: &Map<String, Value>) -> Map<String, Value> {
        redact_map(&call::read_out(args))
    }

    /// The connector by the name the trader knows it by.
    fn at_work(&self, args: &Map<String, Value>) -> Working {
        let server = self.server(args.get("server")).ok();
        let title = server.as_ref().map_or("", |s| s.title.as_str());
        phrases::in_connector(self.spec.name, title)
    }
}
