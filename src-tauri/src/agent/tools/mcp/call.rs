//! `call_mcp_tool`: the arguments read and checked, built through the taint
//! boundary, and the tool called, unless a later page or a query is read from
//! the kept answer. What the model is told of an answer is in [`answer`].
//!
//! A call longer than the Agent may send on its own is held for the trader
//! ([`asks`]), who reads on a card how much is sent, to whom and all of it.
//! It is then a request like those of [`action`], sent from there.

use super::answer::{self, Sent, Wants};
use super::{action, fits, McpTool, ACTION, CALL};
use crate::agent::contract::json::strip_code_fence;
use crate::agent::contract::tool::{self, ToolCtx, ToolOutcome};
use crate::agent::mcp::apps;
use crate::agent::mcp::client::McpClient;
use crate::agent::mcp::headers::Credentials;
use crate::agent::mcp::listing::{tool_name, Listed};
use crate::agent::mcp::registry::McpServerSpec;
use crate::agent::mcp::taint::{construct, Vocabulary};
use crate::agent::routines::happenings::origin;
use crate::agent::tools::service::py_repr;
use serde_json::{Map, Value};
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

/// What the model asked for, read and checked.
struct Asked {
    spec: Arc<McpServerSpec>,
    name: String,
    given: Map<String, Value>,
    wants: Wants,
}

impl Asked {
    /// It with its arguments as they were given.
    fn as_given(&self) -> Sent<'_> {
        Sent {
            by: CALL,
            spec: &self.spec,
            name: &self.name,
            arguments: &self.given,
            approved: false,
        }
    }
}

/// The part of the answer that is asked for: `page`, or the rows `sql` picks.
pub(super) fn wants(args: &Map<String, Value>) -> Result<Wants, ToolOutcome> {
    let page = page(args.get("page"))?;
    let sql = super::as_text(args.get("sql")).trim().to_string();
    match (sql.is_empty(), page) {
        (true, page) => Ok(Wants::Page(page)),
        (false, 1) => Ok(Wants::Rows(sql)),
        (false, _) => Err(ToolOutcome::invalid_argument(
            "page",
            "pass page or sql, not both.",
            Some("Drop page: a query reads every row."),
        )),
    }
}

/// The arguments read and checked, in the web's order.
fn read(t: &McpTool, args: &Map<String, Value>) -> Result<Asked, ToolOutcome> {
    Ok(Asked {
        spec: t.server(args.get("server"))?,
        name: checked_tool(args.get("tool"))?,
        given: arguments(args.get("arguments"))?,
        wants: wants(args)?,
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
            "{} {}.{} refused at the taint boundary: {}",
            CALL,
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

/// What the trader is asked before a call longer than the Agent may send on
/// its own; none for any other, for one that cannot be made as it stands,
/// and for a later page that is read from memory.
pub(super) async fn asks(
    t: &McpTool,
    ctx: &ToolCtx,
    args: &Map<String, Value>,
) -> Option<tool::Asked> {
    let asked = read(t, args).ok().filter(|asked| !fits(&asked.given))?;
    let listed = t.listed(ctx, &asked.spec, Some(&asked.name), false).await;
    let sends = listed.ok()?.offers(&asked.name)
        && answer::kept(ctx, &asked.as_given(), &asked.wants).is_none();
    if !sends {
        return None;
    }
    action::asks(t, ctx, args).await
}

/// SECURITY: this runs with nobody asked, so a call over the Agent's own
/// length is never sent from here.
pub(super) async fn call(t: &McpTool, ctx: &ToolCtx, args: &Map<String, Value>) -> ToolOutcome {
    let asked = match read(t, args) {
        Ok(asked) => asked,
        Err(r) => return r,
    };
    let Asked {
        spec,
        name,
        given,
        wants,
    } = &asked;
    let listed = match t.listed(ctx, spec, Some(name), false).await {
        Ok(l) => l,
        Err(r) => return r,
    };
    if listed.asks(name) {
        return asks_first(ctx, &asked).await;
    }
    let Some(found) = listed.offered.iter().find(|x| tool_name(x) == name) else {
        return no_such_tool(spec, name, &listed);
    };
    if !fits(given) {
        return match answer::of_kept(ctx, &asked.as_given(), wants).await {
            Some(told) => told,
            None => action::not_asked(t, ctx, args).await,
        };
    }
    let arguments = match bounded(ctx, spec, name, found.get("inputSchema"), given) {
        Ok(arguments) => arguments,
        Err(r) => return r,
    };
    let sent = Sent {
        arguments: &arguments,
        ..asked.as_given()
    };
    if let Some(told) = answer::of_kept(ctx, &sent, wants).await {
        return told;
    }
    let (app, called, with) = (&ctx.app, sent.name, sent.arguments);
    let call = move |client: Arc<McpClient>, credentials: Arc<Credentials>| async move {
        origin::connector_runs(app, client.call_tool(&credentials, called, with)).await
    };
    let answered = ctx.app.agent.mcp().ask(&ctx.app, spec, call).await;
    answer::finished(t, ctx, &sent, found, wants, answered).await
}

/// A tool that needs the trader: a later page of what an approved request
/// answered, or a query over it, is read from memory, and nothing is sent.
async fn asks_first(ctx: &ToolCtx, asked: &Asked) -> ToolOutcome {
    if let Some(told) = answer::of_kept(ctx, &asked.as_given(), &asked.wants).await {
        return told;
    }
    ToolOutcome::invalid_argument(
        "tool",
        &format!(
            "{} on {} runs only with the operator's approval.",
            asked.name, asked.spec.key
        ),
        Some(&format!(
            "Call {} with the same server, tool and arguments; the operator will see them and decide.",
            ACTION
        )),
    )
}

/// A tool the Agent is not told of: one the connector keeps for its own page,
/// or one that is not there for it.
pub(super) fn no_such_tool(spec: &McpServerSpec, name: &str, listed: &Listed) -> ToolOutcome {
    if listed.keeps(name) {
        return ToolOutcome::invalid_argument(
            "tool",
            &apps::kept_for_its_page(name, &spec.key),
            Some("Call list_mcp_tools to see the tools you may call."),
        );
    }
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
