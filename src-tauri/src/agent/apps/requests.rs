//! One request a page made of its connector: `tools/call`, `tools/list`,
//! `resources/read` or `resources/list` (the web's `rpc` in
//! `blueprints/agent_apps.py`).
//!
//! SECURITY: a page reaches its own connector and nothing else. The connector
//! is the one the kept page names ([`reach::reached`]), and everything goes
//! through that connector's client, never through a tool of OpenAlgo's, so
//! never to an order, an account read or a setting.
//!
//! - A tool has to be one the connector lists for its page, by a name a
//!   connector may offer, and is held to its Allow, Ask first or Blocked
//!   setting. The client holds it to all of that again
//!   (`McpClient::call_for_page`).
//! - **Ask first** runs on the trader's answer to that exact call
//!   ([`super::approvals`]), which names the tool as its server described it
//!   and the connector as it was saved ([`Exact`]). It is sent once, in a
//!   task of the app's own, and the audit trail has the answer, the call and
//!   what came of it, marked as a page's.
//! - **Nothing while signed out**: the session is looked at again before a
//!   call is sent, and before its answer is handed over.
//! - What the page is answered is the connector's own, with the values of its
//!   headers hidden. Nothing of OpenAlgo's is in it.

use super::reach::{self, refused, INVALID_PARAMS, METHOD_NOT_FOUND, REFUSED};
use crate::agent::bots::lasting;
use crate::agent::chat::Caller;
use crate::agent::mcp::apps::{self, MAX_URI_CHARS};
use crate::agent::mcp::client::{tool_text, McpClient, ToolResult};
use crate::agent::mcp::errors::{self, McpError};
use crate::agent::mcp::headers::Credentials;
use crate::agent::mcp::listing::{Listed, Tool};
use crate::agent::mcp::permissions::{self, Permission};
use crate::agent::mcp::registry::McpServerSpec;
use crate::agent::reply::Refusal;
use crate::agent::safety::audit::{self, Entry, Phase};
use crate::agent::tools::mcp::ACTION;
use crate::state::AppState;
use serde::Serialize;
use serde_json::{json, Map, Value};
use std::sync::Arc;
use std::time::Instant;

/// The largest request, and the largest arguments in it.
pub const MAX_BODY_BYTES: usize = 96 * 1024;
const MAX_ARGUMENT_BYTES: usize = 64 * 1024;

pub const UNREADABLE: &str = "This request is not one a view can send.";
const NO_CALL: &str = "tools/call needs a tool name and its arguments.";
const TOO_LARGE: &str = "Those arguments are too large for a view.";
const NO_ADDRESS: &str = "resources/read needs a uri.";
const UNKNOWN: &str = "A view cannot ask for that here.";
const APPROVAL_CLOSED: &str =
    "That approval is not open for this call any more. The view can ask again.";
const DECLINED: &str = "The trader did not allow this call.";
const BUSY: &str = "Too many views are asking at once. The view can ask again.";
const SIGNED_OUT: &str = "Sign in to OpenAlgo to use this view.";

/// How an audit row says that a page asked, not the model.
const SOURCE: &str = "view";

/// What a page asked, and the trader's answer where there was one.
pub struct PageRequest {
    page: String,
    method: String,
    params: Map<String, Value>,
    /// The approval's id, and whether the trader allowed the call.
    answered: Option<(String, bool)>,
}

impl PageRequest {
    pub fn read(body: &[u8]) -> Result<PageRequest, Refusal> {
        let body = match serde_json::from_slice::<Value>(body) {
            Ok(Value::Object(body)) if body.contains_key("page") => body,
            _ => return Err(refused(400, UNREADABLE, INVALID_PARAMS)),
        };
        let text = |name: &str| body.get(name).and_then(Value::as_str).unwrap_or_default();
        let answered = body.get("approval").and_then(|given| {
            let id = given.get("id")?.as_str()?.to_string();
            Some((id, given.get("approved")?.as_bool()?))
        });
        Ok(PageRequest {
            page: text("page").to_string(),
            method: text("method").to_string(),
            params: body
                .get("params")
                .and_then(Value::as_object)
                .cloned()
                .unwrap_or_default(),
            answered,
        })
    }
}

/// A request on its way: whose it is, and the connector it goes to.
struct Asking<'a> {
    app: &'a Arc<AppState>,
    caller: &'a Caller,
    chat: i64,
    page: &'a str,
    spec: Arc<McpServerSpec>,
}

/// Run one request of a page in the caller's `chat`.
pub async fn run(
    app: &Arc<AppState>,
    caller: &Caller,
    chat: i64,
    asked: PageRequest,
) -> Result<Value, Refusal> {
    let (user, page) = (caller.user.clone(), asked.page.clone());
    let reached = app.blocking(move |app| Ok(reach::reached(app, &user, chat, &page)));
    let spec = reached.await.map_err(reach::failed)??;
    let place = app.agent.apps().asking.try_acquire();
    let _place = place.map_err(|_| refused(429, BUSY, REFUSED))?;
    let asking = Asking {
        app,
        caller,
        chat,
        page: &asked.page,
        spec,
    };
    let answer = match asked.method.as_str() {
        "tools/call" => asking.call(&asked.params, asked.answered).await?,
        "tools/list" => asking.tools().await?,
        "resources/read" => asking.resource(&asked.params).await?,
        "resources/list" => asking.resources(&asked.params).await?,
        _ => return Err(refused(404, UNKNOWN, METHOD_NOT_FOUND)),
    };
    asking.signed_in()?;
    tracing::info!(
        "A connector's page in chat {} ran {} on {}",
        chat,
        asked.method,
        asking.spec.key
    );
    Ok(answer)
}

/// A connector that brought no answer, in the trader's words.
fn unanswered(e: McpError) -> Refusal {
    refused(502, e.message, REFUSED)
}

/// What an approval is for, whole.
#[derive(Serialize)]
struct Exact<'a> {
    user: &'a str,
    /// Another sign-in is not asked by it, so one opened just as the trader
    /// signed out is nobody's.
    session: &'a str,
    chat: i64,
    page: &'a str,
    connector: &'a str,
    row: i64,
    revision: i64,
    address: &'a str,
    tool: &'a str,
    described: String,
    arguments: &'a Map<String, Value>,
}

impl Asking<'_> {
    fn signed_in(&self) -> Result<(), Refusal> {
        match crate::session::is_signed_in(self.app, &self.caller.session) {
            true => Ok(()),
            false => Err(refused(401, SIGNED_OUT, REFUSED)),
        }
    }

    async fn ask<T, F>(
        &self,
        ask: impl Fn(Arc<McpClient>, Arc<Credentials>) -> F,
    ) -> Result<T, Refusal>
    where
        F: std::future::Future<Output = Result<T, McpError>>,
    {
        let mcp = self.app.agent.mcp();
        mcp.ask(self.app, &self.spec, ask).await.map_err(unanswered)
    }

    /// The connector's tools, read again when `fresh`.
    async fn listed(&self, fresh: bool) -> Result<Arc<Listed>, Refusal> {
        let list = move |client: Arc<McpClient>, sent: Arc<Credentials>| async move {
            client.list(&sent, fresh).await
        };
        self.ask(list).await
    }

    async fn tools(&self) -> Result<Value, Refusal> {
        let listed = self.listed(false).await?;
        Ok(json!({"tools": listed.for_pages().collect::<Vec<_>>()}))
    }

    async fn resource(&self, params: &Map<String, Value>) -> Result<Value, Refusal> {
        let uri = params.get("uri").and_then(Value::as_str);
        let uri = uri.filter(|uri| !uri.is_empty() && uri.chars().count() <= MAX_URI_CHARS);
        let uri = uri.ok_or_else(|| refused(400, NO_ADDRESS, INVALID_PARAMS))?;
        let read = move |client: Arc<McpClient>, sent: Arc<Credentials>| async move {
            client.read_resource(&sent, uri).await
        };
        self.ask(read).await
    }

    async fn resources(&self, params: &Map<String, Value>) -> Result<Value, Refusal> {
        let cursor = params.get("cursor").and_then(Value::as_str);
        let list = move |client: Arc<McpClient>, sent: Arc<Credentials>| async move {
            client.list_resources(&sent, cursor).await
        };
        self.ask(list).await
    }

    async fn call(
        &self,
        params: &Map<String, Value>,
        answered: Option<(String, bool)>,
    ) -> Result<Value, Refusal> {
        let none = Map::new();
        let arguments = match params.get("arguments") {
            None => Some(&none),
            Some(arguments) => arguments.as_object(),
        };
        let name = params.get("name").and_then(Value::as_str);
        let (Some(name), Some(arguments)) = (name.filter(|name| !name.is_empty()), arguments)
        else {
            return Err(refused(400, NO_CALL, INVALID_PARAMS));
        };
        if serde_json::to_vec(arguments).map_or(0, |sent| sent.len()) > MAX_ARGUMENT_BYTES {
            return Err(refused(400, TOO_LARGE, INVALID_PARAMS));
        }
        // What the trader allowed is held to the tool as it is now.
        let fresh = matches!(answered, Some((_, true)));
        let tool = match self.tool(name, fresh).await {
            Ok(tool) => tool,
            Err(why) => {
                self.close(answered.as_ref());
                return Err(why);
            }
        };
        // An answer counts although the tool may be allowed by now: it may
        // be a no.
        if answered.is_some() || self.spec.standing(&tool).permission == Permission::Ask {
            return self.asked(&tool, name, arguments, answered).await;
        }
        self.signed_in()?;
        let call = move |client: Arc<McpClient>, sent: Arc<Credentials>| async move {
            client.call_for_page(&sent, name, arguments, None).await
        };
        let mcp = self.app.agent.mcp();
        as_result(mcp.ask(self.app, &self.spec, call).await)
    }

    /// The tool `name`, when the page may ask for it at all.
    async fn tool(&self, name: &str, fresh: bool) -> Result<Tool, Refusal> {
        let listed = self.listed(fresh).await?;
        let title = &self.spec.title;
        let Some(tool) = listed.named(name) else {
            let why = format!("{title} offers this view no tool named {name}.");
            return Err(refused(403, why, INVALID_PARAMS));
        };
        if !apps::visibility(tool).app {
            let why = format!("{name} on {title} is not one its views may call.");
            return Err(refused(403, why, INVALID_PARAMS));
        }
        if self.spec.standing(tool).permission == Permission::Block {
            let why = format!("{name} on {title} is blocked in Settings.");
            return Err(refused(403, why, REFUSED));
        }
        Ok(tool.clone())
    }

    /// Close an approval that was answered for a call that cannot be made.
    fn close(&self, answered: Option<&(String, bool)>) {
        if let Some((id, _)) = answered {
            let approvals = &self.app.agent.apps().approvals;
            approvals.take(id, "", Instant::now());
        }
    }

    /// A call of a tool that asks first: ask the trader, or do as they said.
    async fn asked(
        &self,
        tool: &Tool,
        name: &str,
        arguments: &Map<String, Value>,
        answered: Option<(String, bool)>,
    ) -> Result<Value, Refusal> {
        let approvals = &self.app.agent.apps().approvals;
        let mark = lasting::mark(&Exact {
            user: &self.caller.user,
            session: &self.caller.session,
            chat: self.chat,
            page: self.page,
            connector: &self.spec.key,
            row: self.spec.version.row,
            revision: self.spec.version.revision,
            address: &self.spec.url,
            tool: name,
            described: permissions::fingerprint(tool),
            arguments,
        });
        self.signed_in()?;
        let Some((id, approved)) = answered else {
            let title = &self.spec.title;
            let asks = json!({
                "code": REFUSED,
                "needs_approval": true,
                "approval_id": approvals.open(mark, Instant::now()),
                "tool": name,
                "title": title,
                "arguments": arguments,
            });
            let why = format!("{name} on {title} asks you first.");
            return Err(Refusal::new(409, why, Some(asks)));
        };
        if !approvals.take(&id, &mark, Instant::now()) {
            let closed = json!({"code": REFUSED, "approval_closed": true});
            return Err(Refusal::new(403, APPROVAL_CLOSED, Some(closed)));
        }
        let trail = Trail {
            chat: self.chat,
            args: json!({
                "server": self.spec.key,
                "tool": name,
                "arguments": arguments,
                "source": SOURCE,
            }),
        };
        trail.decided(self.app, &self.caller.user, approved).await;
        if !approved {
            return Err(refused(403, DECLINED, REFUSED));
        }
        self.send_once(name, arguments, trail).await
    }

    /// Send the call the trader allowed. It goes on, and is recorded, when
    /// the page that asked is closed.
    async fn send_once(
        &self,
        name: &str,
        arguments: &Map<String, Value>,
        trail: Trail,
    ) -> Result<Value, Refusal> {
        let attempt = trail.attempted(self.app).await;
        let (tx, rx) = tokio::sync::oneshot::channel();
        let (app, spec) = (self.app.clone(), self.spec.clone());
        let (session, name) = (self.caller.session.clone(), name.to_string());
        let arguments = arguments.clone();
        // A quit waits for it as for an order of the Agent's.
        let counted = self.app.requests.count();
        self.app.spawn(async move {
            let _counted = counted;
            let answered = match app.agent.mcp().open(&app, &spec).await {
                Ok(_) if !crate::session::is_signed_in(&app, &session) => {
                    Err(errors::stopped(&spec))
                }
                Ok((client, sent)) => {
                    // Nobody stops it: it was allowed, and the trail says
                    // what came of it.
                    let stop = tokio_util::sync::CancellationToken::new();
                    client
                        .call_for_page(&sent, &name, &arguments, Some(&stop))
                        .await
                }
                Err(e) => Err(e),
            };
            trail.ended(&app, attempt, &answered).await;
            let _ = tx.send(answered);
        });
        let lost = || Err(errors::lost(&self.spec, "the app ended the request"));
        as_result(rx.await.unwrap_or_else(|_| lost()))
    }
}

/// A call's answer as its server sent it, or the server's own refusal of it
/// as the error a tool answers with.
fn as_result(answered: Result<ToolResult, McpError>) -> Result<Value, Refusal> {
    match answered {
        Ok(result) => Ok(Value::Object(result.whole)),
        Err(e) => match tool_text(&e) {
            Some(text) => {
                let text = if text.is_empty() { &e.message } else { text };
                Ok(json!({"content": [{"type": "text", "text": text}], "isError": true}))
            }
            None => Err(unanswered(e)),
        },
    }
}

/// A call the trader answered for, in the audit trail: never what the
/// connector answered.
struct Trail {
    chat: i64,
    args: Value,
}

impl Trail {
    fn entry(&self, phase: Phase) -> Entry {
        Entry {
            conversation_id: Some(self.chat),
            ..Entry::new(phase, ACTION)
        }
    }

    async fn decided(&self, app: &Arc<AppState>, user: &str, approved: bool) {
        let verdict = match approved {
            true => "decision:approved",
            false => "decision:rejected",
        };
        let entry = Entry {
            // What was decided on, as every decision keeps it.
            args: Some(json!({ "arguments": self.args })),
            risk_verdict: Some(verdict.into()),
            ok: Some(approved),
            response: Some(json!({"approved": approved, "actor": user})),
            ..self.entry(Phase::Decision)
        };
        audit::append(app, entry).await;
    }

    async fn attempted(&self, app: &Arc<AppState>) -> Option<i64> {
        let entry = Entry {
            args: Some(self.args.clone()),
            ..self.entry(Phase::Attempt)
        };
        audit::append(app, entry).await
    }

    async fn ended(
        self,
        app: &Arc<AppState>,
        attempt: Option<i64>,
        answered: &Result<ToolResult, McpError>,
    ) {
        let status = match answered {
            Ok(_) => "success",
            Err(e) if e.may_have_run => "unknown",
            Err(_) => "error",
        };
        let entry = Entry {
            attempt_id: attempt,
            ok: Some(answered.is_ok()),
            response: Some(json!({"status": status, "source": SOURCE})),
            order_ids: Some(Vec::new()),
            ..self.entry(Phase::Result)
        };
        audit::append(app, entry).await;
    }
}
