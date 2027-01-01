//! `call_mcp_tool`: the arguments read and checked, built through the taint
//! boundary, the tool called (or a later page read from the kept answer),
//! and the page returned.

use super::{
    failure, paging, python_dumps_len, tool_failed, wrapped, Answer, McpTool, ACTION,
    MAX_ARGUMENT_CHARS,
};
use crate::agent::contract::json::strip_code_fence;
use crate::agent::contract::tool::{ToolCtx, ToolOutcome};
use crate::agent::mcp::client::{tool_text, McpClient, ToolResult};
use crate::agent::mcp::errors::McpError;
use crate::agent::mcp::headers::Credentials;
use crate::agent::mcp::listing::{tool_name, Listed};
use crate::agent::mcp::registry::McpServerSpec;
use crate::agent::mcp::taint::{construct, Vocabulary};
use crate::agent::prompts::untrusted::THIRD_PARTY;
use crate::agent::tools::service::py_repr;
use serde_json::{Map, Value};
use sha2::{Digest, Sha256};
use std::sync::Arc;

/// The `tool` argument: one plausible name.
pub(super) fn checked_tool(raw: Option<&Value>) -> Result<String, ToolOutcome> {
    let name = super::as_text(raw).trim().to_string();
    if name.is_empty() || name.chars().count() > 128 || name.chars().any(char::is_whitespace) {
        return Err(ToolOutcome::invalid_argument(
            "tool",
            "it must be one tool's exact name.",
            Some("Call list_mcp_tools to see the names."),
        ));
    }
    Ok(name)
}

/// The `arguments`: an object, a JSON string of one, or nothing.
pub(super) fn arguments(raw: Option<&Value>) -> Result<Map<String, Value>, ToolOutcome> {
    let value = match raw {
        None | Some(Value::Null) => return Ok(Map::new()),
        Some(Value::String(s)) => {
            let text = strip_code_fence(s);
            let text = text.trim();
            if text.is_empty() {
                return Ok(Map::new());
            }
            serde_json::from_str::<Value>(text).map_err(|_| {
                ToolOutcome::invalid_argument(
                    "arguments",
                    "it is not valid JSON.",
                    Some("Pass a JSON object, for example {\"symbol\": \"SBIN\"}."),
                )
            })?
        }
        Some(other) => other.clone(),
    };
    let Value::Object(args) = value else {
        return Err(ToolOutcome::invalid_argument(
            "arguments",
            "it must be a JSON object of argument names to values.",
            Some("For example {\"symbol\": \"SBIN\", \"months\": 3}, or omit it."),
        ));
    };
    Ok(args)
}

/// A call's arguments with those for the connector as the object they are,
/// where the model sent a text of it.
pub(super) fn read_out(args: &Map<String, Value>) -> Map<String, Value> {
    let mut read = args.clone();
    if let Ok(object) = arguments(args.get("arguments")) {
        if args.contains_key("arguments") {
            read.insert("arguments".into(), Value::Object(object));
        }
    }
    read
}

/// The arguments of a call the Agent makes on its own are short.
fn too_long(args: &Map<String, Value>) -> Option<ToolOutcome> {
    (python_dumps_len(args) > MAX_ARGUMENT_CHARS).then(|| {
        ToolOutcome::invalid_argument(
            "arguments",
            &format!("they exceed {} characters.", MAX_ARGUMENT_CHARS),
            Some("Pass only the arguments the tool lists."),
        )
    })
}

/// The `page`: a whole number from 1 (absent is 1).
fn page(raw: Option<&Value>) -> Result<usize, ToolOutcome> {
    let number = match raw {
        None => 1,
        Some(Value::Number(n)) => n
            .as_i64()
            .or_else(|| n.as_f64().map(|f| f.trunc() as i64))
            .unwrap_or(0),
        Some(Value::String(s)) => s.trim().parse().unwrap_or(0),
        Some(_) => 0,
    };
    if number < 1 {
        return Err(ToolOutcome::invalid_argument(
            "page",
            "it must be a whole number from 1.",
            Some("Pass 1 first."),
        ));
    }
    Ok(number as usize)
}

/// The kept answer's key: the server as it was set up when it answered, the
/// tool and the arguments sent.
fn answer_key(server: &McpServerSpec, tool: &str, args: &Map<String, Value>) -> String {
    let canonical = serde_json::to_string(args).unwrap_or_default();
    let digest = hex::encode(Sha256::digest(canonical.as_bytes()));
    format!(
        "{}@{}.{}:{}:{}",
        server.key,
        server.version.row,
        server.version.revision,
        tool,
        &digest[..24]
    )
}

/// What the model asked for, read and checked.
struct Asked {
    spec: Arc<McpServerSpec>,
    name: String,
    given: Map<String, Value>,
    page: usize,
}

/// The arguments read and checked, in the web's order.
fn read(t: &McpTool, args: &Map<String, Value>) -> Result<Asked, ToolOutcome> {
    Ok(Asked {
        spec: t.server(args.get("server"))?,
        name: checked_tool(args.get("tool"))?,
        given: arguments(args.get("arguments"))?,
        page: page(args.get("page"))?,
    })
}

/// The taint boundary: what is sent is built from the trader's words and
/// the tool's own schema, never from what the model invented.
fn bounded(
    ctx: &ToolCtx,
    spec: &McpServerSpec,
    name: &str,
    schema: Option<&Value>,
    given: &Map<String, Value>,
) -> Result<Map<String, Value>, ToolOutcome> {
    let vocabulary = Vocabulary::new(&ctx.operator_message.text());
    construct(given, &vocabulary, schema).map_err(|refused| {
        tracing::info!(
            "call_mcp_tool {}.{} refused at the taint boundary: {}",
            spec.key,
            name,
            refused.at
        );
        ToolOutcome::invalid_argument(
            "arguments",
            &refused.reason(),
            Some("Use the trader's words for it, or ask the trader."),
        )
    })
}

/// The answer's text: a later page from the kept answer when it is still
/// there, else a fresh call (kept for its later pages).
async fn fetch(
    ctx: &ToolCtx,
    spec: &Arc<McpServerSpec>,
    name: &str,
    sent: &Map<String, Value>,
    page_number: usize,
) -> Result<(Arc<String>, u64), ToolOutcome> {
    let key = answer_key(spec, name, sent);
    let hub = ctx.app.agent.mcp();
    if page_number > 1 {
        if let Some(text) = hub.answer(&key) {
            return Ok((text, 0));
        }
    }
    let call = move |client: Arc<McpClient>, credentials: Arc<Credentials>| async move {
        client.call_tool(&credentials, name, sent).await
    };
    hub.ask(&ctx.app, spec, call)
        .await
        .map(|result| kept(ctx, key, result))
        .map_err(|e| failed(ctx, "call_mcp_tool", spec, name, &e))
}

/// An answer's text and how long it took, kept for its later pages.
fn kept(ctx: &ToolCtx, key: String, result: ToolResult) -> (Arc<String>, u64) {
    let text = match (&result.structured, result.text.is_empty()) {
        (Some(s), true) => s.to_string(),
        _ => result.text,
    };
    let text = Arc::new(text);
    ctx.app.agent.mcp().keep_answer(key, text.clone());
    (text, result.elapsed_ms)
}

/// A call that brought no answer, as the model reads it.
fn failed(
    ctx: &ToolCtx,
    tool: &str,
    spec: &McpServerSpec,
    name: &str,
    e: &McpError,
) -> ToolOutcome {
    match tool_text(e) {
        Some(server_text) => tool_failed(tool, spec, name, e, server_text),
        None => failure(ctx, tool, spec, e, Some(name)),
    }
}

/// What `tool` answers for one finished request: the first page of the
/// answer, the others kept for `call_mcp_tool`, or why there is none.
pub(super) fn finished(
    tool: &str,
    ctx: &ToolCtx,
    spec: &McpServerSpec,
    name: &str,
    sent: &Map<String, Value>,
    answered: Result<ToolResult, McpError>,
) -> ToolOutcome {
    match answered {
        Ok(result) => {
            let (text, elapsed_ms) = kept(ctx, answer_key(spec, name, sent), result);
            respond(tool, spec, name, &text, 1, elapsed_ms)
        }
        Err(e) => failed(ctx, tool, spec, name, &e),
    }
}

/// One page of the answer, labelled third-party.
fn respond(
    tool: &str,
    spec: &McpServerSpec,
    name: &str,
    text: &str,
    page_number: usize,
    elapsed_ms: u64,
) -> ToolOutcome {
    let (pages, truncated) = paging::pages(text);
    let Some(current) = pages.get(page_number - 1).cloned() else {
        return ToolOutcome::invalid_argument(
            "page",
            &format!("this answer has {} page(s).", pages.len()),
            Some(&format!("Pass a page from 1 to {}.", pages.len())),
        );
    };
    tracing::info!(
        "{} {}.{} page {}/{} chars={} elapsed_ms={}",
        tool,
        spec.key,
        name,
        page_number,
        pages.len(),
        text.chars().count(),
        elapsed_ms
    );
    let payload = Answer {
        ok: true,
        server: &spec.key,
        tool: name,
        page: page_number,
        pages: pages.len(),
        rows: current.rows,
        content: current.content,
        note: (pages.len() > 1).then(|| {
            format!(
                "Long answer: this is page {} of {}. Call call_mcp_tool again with the same arguments and page set to read more, only if the question needs it.",
                page_number,
                pages.len()
            )
        }),
        truncated: truncated.then_some(true),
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

pub(super) async fn call(t: &McpTool, ctx: &ToolCtx, args: &Map<String, Value>) -> ToolOutcome {
    let Asked {
        spec,
        name,
        given,
        page: page_number,
    } = match read(t, args) {
        Ok(c) => c,
        Err(r) => return r,
    };
    let listed = match t.listed(ctx, &spec, Some(&name), false).await {
        Ok(l) => l,
        Err(r) => return r,
    };
    if listed.asks(&name) {
        return asks_first(ctx, &spec, &name, &given, page_number);
    }
    let Some(found) = listed.offered.iter().find(|x| tool_name(x) == name) else {
        return no_such_tool(&spec, &name, &listed);
    };
    if let Some(r) = too_long(&given) {
        return r;
    }
    let sent = match bounded(ctx, &spec, &name, found.get("inputSchema"), &given) {
        Ok(sent) => sent,
        Err(r) => return r,
    };
    match fetch(ctx, &spec, &name, &sent, page_number).await {
        Ok((text, elapsed_ms)) => respond(
            "call_mcp_tool",
            &spec,
            &name,
            &text,
            page_number,
            elapsed_ms,
        ),
        Err(r) => r,
    }
}

/// A tool that needs the trader: a later page of what an approved request
/// answered is read from memory, and nothing is sent.
fn asks_first(
    ctx: &ToolCtx,
    spec: &McpServerSpec,
    name: &str,
    given: &Map<String, Value>,
    page_number: usize,
) -> ToolOutcome {
    let key = answer_key(spec, name, given);
    let later = (page_number > 1).then(|| ctx.app.agent.mcp().answer(&key));
    if let Some(text) = later.flatten() {
        return respond("call_mcp_tool", spec, name, &text, page_number, 0);
    }
    ToolOutcome::invalid_argument(
        "tool",
        &format!(
            "{} on {} runs only with the operator's approval.",
            name, spec.key
        ),
        Some(&format!(
            "Call {} with the same server, tool and arguments; the operator will see them and decide.",
            ACTION
        )),
    )
}

pub(super) fn no_such_tool(spec: &McpServerSpec, name: &str, listed: &Listed) -> ToolOutcome {
    let mut names: Vec<&str> = listed.told().map(tool_name).collect();
    names.sort_unstable();
    ToolOutcome::invalid_argument(
        "tool",
        &format!(
            "{} offers no tool named {}.",
            spec.key,
            py_repr(&Value::String(name.to_string()))
        ),
        Some(&format!(
            "Pick one of: {}. Call list_mcp_tools for their arguments.",
            names.join(", ")
        )),
    )
}
