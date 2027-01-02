//! A client for one MCP server over streamable HTTP (the web's
//! `services/agent/mcp/client.py`).
//!
//! The transport is plain: JSON-RPC 2.0 over HTTP POST, answered with a
//! JSON body or a short `text/event-stream`. Four methods cover everything
//! the Agent needs (`initialize`, `notifications/initialized`,
//! `tools/list`, `tools/call`), so this speaks them directly. What a
//! connector's own page in the chat asks is in [`pages`].
//!
//! **Failure handling.** The gateways this was first built against
//! answered the same request in 0.3 s, with a 504 after 10 s, or not at all
//! for 40 s, from one minute to the next. So:
//!
//! - A listing or a session start carries the server's read timeout and is
//!   bounded by `list_deadline`; a tool call waits for its answer, however
//!   long the server is silent, until `call_deadline` runs out.
//! - **A tool call reaches the server once** (web openalgo#2693). A timeout,
//!   a failed connection or a 5xx is tried again at most `max_retries` times
//!   for a listing, a session start or a reviewed read; any other tool call
//!   may change something, so it is sent again only when it provably never
//!   left this computer, and the model is told that the server may have run
//!   it (`McpError::may_have_run`).
//! - A per-server circuit breaker pauses a server after `breaker_threshold`
//!   consecutive failed operations, or at once after one that timed out,
//!   answers "paused" for `breaker_cooldown`, then lets one call through to
//!   test it. A tool call the server took and did not answer is not counted:
//!   a slow tool is not a server that is down.
//! - **A request the trader approved is sent one time** ([`McpClient::act`]),
//!   also where a read would be sent again: a session the server forgot, a
//!   tool a review found only to read. An answer that does not say whether it
//!   was done is told as one that may have been.
//! - A redirect is never followed, and counts as a refusal.
//! - The tool list is cached for `tools_cache_ttl` and a failed fetch
//!   remembered for `negative_cache_ttl`.
//!
//! **Header values.** The client holds none: each operation is handed the
//! values it sends ([`Credentials`]), and every form of them is hidden in
//! whatever the server answers before anything else reads it, an error's
//! detail in the log included.
//!
//! All state sits under one lock held for bookkeeping only; no request is
//! made while it is held. A trial call dropped mid-flight (the trader
//! stopped the turn) frees its slot, so the breaker never sticks.

mod pages;

use super::apps;
use super::errors::{self, Kind, McpError};
use super::headers::Credentials;
use super::listing::{tool_name, Listed};
use super::permissions::Permission;
use super::registry::McpServerSpec;
use super::server_info;
use super::transport::{Clock, Failure, Header, Timeouts, Transport, MAX_RESPONSE_CHARS};
use super::wire::{content_text, parse_sse, pick_response, with_something_to_read, Reply};
use crate::agent::media::found::{self, Found};
use parking_lot::Mutex;
use serde_json::{json, Map, Value};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Duration;
use tokio_util::sync::CancellationToken;

/// The protocol revision announced in `initialize`.
pub const PROTOCOL_VERSION: &str = "2025-06-18";

const TOOLS_CALL: &str = "tools/call";

/// JSON-RPC error codes that mean a bad tool name, bad arguments, which the
/// model can fix, or a resource that is not there, rather than a broken
/// server.
const ARGUMENT_ERROR_CODES: [i64; 3] = [-32602, -32601, -32002];

/// The User-Agent sent on every request: the web's prefix, then the app.
pub fn user_agent() -> String {
    format!(
        "OpenAlgo-Agent/{} OpenAlgo-Desktop",
        env!("CARGO_PKG_VERSION")
    )
}

/// One successful `tools/call`.
#[derive(Debug, Clone, PartialEq)]
pub struct ToolResult {
    pub text: String,
    pub structured: Option<Value>,
    /// What it marks as media.
    pub media: Vec<Found>,
    /// The media addresses its text names.
    pub links: Vec<Found>,
    /// The server's `CallToolResult` whole, for the connector's own page.
    pub whole: Map<String, Value>,
    pub elapsed_ms: u64,
}

/// One connection test: what the server listed and said about itself
/// (`server_info::clean`), or why it failed.
#[derive(Debug)]
pub struct ServerCheck {
    pub latency_ms: u64,
    pub result: Result<Answered, McpError>,
}

#[derive(Debug, Default)]
pub struct Answered {
    pub tools: Arc<Listed>,
    pub server_info: Map<String, Value>,
}

/// What the client last learnt about its server.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Evidence {
    /// Nothing has been sent yet.
    Unknown,
    Answering,
    /// The sentence for the trader.
    Failing(String),
}

#[derive(Default)]
struct Session {
    id: Option<String>,
    initialized: bool,
    server_info: Map<String, Value>,
}

#[derive(Default)]
struct State {
    failures: u32,
    open_until: Duration,
    probing: bool,
    session: Session,
    tools: Option<(Arc<Listed>, Duration)>,
    tools_generation: u64,
    failure: Option<(McpError, Duration)>,
    /// How the last operation that was answered or failed ended.
    last: Option<Result<(), String>>,
}

/// What every request of one operation carries.
#[derive(Clone, Copy)]
struct Call<'a> {
    credentials: &'a Credentials,
    deadline: Duration,
    /// Set for a request the trader approved: the stop of the answer it
    /// belongs to. It is sent one time, and not once that is stopped.
    approved: Option<&'a CancellationToken>,
}

/// A failure inside a session: the session expired, or anything else.
enum InSession {
    Expired,
    Failed(McpError),
}

impl From<McpError> for InSession {
    fn from(e: McpError) -> Self {
        InSession::Failed(e)
    }
}

/// How an operation ended, for the circuit breaker.
enum Outcome {
    /// The server answered; a tool error is an answer too.
    Answered,
    /// It could not be reached, or refused at the door.
    Failed,
    /// It ran out its whole deadline, so the next turn must not wait again.
    Silent,
}

/// One attempt's failure: worth one more attempt, or final.
enum Attempt {
    Retry(McpError),
    Final(McpError),
}

/// The client for one server, shared by every run.
pub struct McpClient {
    pub spec: Arc<McpServerSpec>,
    transport: Arc<dyn Transport>,
    clock: Arc<dyn Clock>,
    state: Mutex<State>,
    ids: AtomicU64,
}

/// The half-open trial slot, freed if the trial never settles (its future
/// was dropped).
struct Trial<'a> {
    client: &'a McpClient,
    armed: bool,
}

impl Drop for Trial<'_> {
    fn drop(&mut self) {
        if self.armed {
            self.client.state.lock().probing = false;
        }
    }
}

impl McpClient {
    pub fn new(
        spec: Arc<McpServerSpec>,
        transport: Arc<dyn Transport>,
        clock: Arc<dyn Clock>,
    ) -> Self {
        McpClient {
            spec,
            transport,
            clock,
            state: Mutex::new(State::default()),
            ids: AtomicU64::new(1),
        }
    }

    /// The server's tools, cached; a failed fetch is remembered briefly and
    /// answered from memory. `refresh` bypasses both.
    pub async fn list(
        &self,
        credentials: &Credentials,
        refresh: bool,
    ) -> Result<Arc<Listed>, McpError> {
        let now = self.clock.now();
        let generation = {
            let state = self.state.lock();
            if !refresh {
                if let Some((tools, until)) = &state.tools {
                    if now < *until {
                        return Ok(tools.clone());
                    }
                }
                if let Some((e, until)) = &state.failure {
                    if now < *until {
                        return Err(e.clone());
                    }
                }
            }
            state.tools_generation
        };
        let listed = self
            .operation("tools/list", json!({}), credentials, refresh, None)
            .await
            .and_then(|result| Listed::read(&self.spec, result));
        let mut state = self.state.lock();
        match listed {
            Ok(tools) => {
                let tools = Arc::new(tools);
                if state.tools_generation == generation {
                    state.tools =
                        Some((tools.clone(), self.clock.now() + self.spec.tools_cache_ttl));
                    state.tools_generation += 1;
                }
                state.failure = None;
                Ok(tools)
            }
            Err(e) => {
                // What is turned away now may be let in with renewed access.
                if !(self.spec.signs_in && matches!(e.kind, Kind::Refused { .. })) {
                    let until = self.clock.now() + self.spec.negative_cache_ttl;
                    state.failure = Some((e.clone(), until));
                }
                Err(e)
            }
        }
    }

    /// Whether the Agent may call a tool on its own. The name and the
    /// trader's setting decide for a reviewed connector, unless its server
    /// last listed the tool as one for its own page; for a connector the
    /// trader added, what its server says of the tool decides too.
    async fn may_call(&self, credentials: &Credentials, name: &str) -> Result<bool, McpError> {
        if !self.spec.offers(name) || self.spec.permissions.chosen(name) != Permission::Allow {
            return Ok(false);
        }
        if self.spec.added {
            return Ok(self.list(credentials, false).await?.offers(name));
        }
        let state = self.state.lock();
        Ok(!state.tools.as_ref().is_some_and(|(t, _)| t.keeps(name)))
    }

    /// Call one tool, the arguments passed as given: the server is the
    /// authority on them.
    pub async fn call_tool(
        &self,
        credentials: &Credentials,
        name: &str,
        arguments: &Map<String, Value>,
    ) -> Result<ToolResult, McpError> {
        if !self.may_call(credentials, name).await? {
            return Err(self.not_offered(name));
        }
        self.called(credentials, name, arguments, None).await
    }

    /// Send one request the trader approved, its arguments passed as given.
    /// What they approved is the caller's to compare; a tool that is not
    /// listed, blocked or named for an order is not called for anybody.
    ///
    /// The request is sent one time whatever comes of it, and not at all once
    /// `stop` is cancelled. An answer that leaves open whether it was done is
    /// an error that [may have run](McpError::may_have_run).
    pub async fn act(
        &self,
        credentials: &Credentials,
        name: &str,
        arguments: &Map<String, Value>,
        stop: &CancellationToken,
    ) -> Result<ToolResult, McpError> {
        let listed = self.list(credentials, false).await?;
        if !listed.told().any(|tool| tool_name(tool) == name) {
            return Err(self.not_offered(name));
        }
        self.called(credentials, name, arguments, Some(stop)).await
    }

    fn not_offered(&self, name: &str) -> McpError {
        errors::tool_error(
            format!("The tool {} is not offered from {}.", name, self.spec.title),
            String::new(),
        )
    }

    /// One `tools/call`, its answer read. An answer with nothing to read is a
    /// failure, and for a request the trader approved an unclear one: the
    /// server took it, so it may have done it.
    async fn called(
        &self,
        credentials: &Credentials,
        name: &str,
        arguments: &Map<String, Value>,
        approved: Option<&CancellationToken>,
    ) -> Result<ToolResult, McpError> {
        let started = self.clock.now();
        let answer = self
            .operation(
                TOOLS_CALL,
                json!({"name": name, "arguments": arguments}),
                credentials,
                false,
                approved,
            )
            .await?;
        let Some(result) = with_something_to_read(answer) else {
            let unread = self.unreadable_call();
            return Err(match approved {
                Some(_) => errors::no_clear_answer(&self.spec, unread),
                None => unread,
            });
        };
        let text = content_text(result.get("content"));
        let elapsed_ms = self.clock.now().saturating_sub(started).as_millis() as u64;
        if result.get("isError") == Some(&Value::Bool(true)) {
            return Err(errors::tool_error(
                format!("{} could not answer that request.", self.spec.title),
                text,
            ));
        }
        let (content, structured) = (result.get("content"), result.get("structuredContent"));
        Ok(ToolResult {
            text,
            media: found::in_answer(content, arguments),
            links: found::links_in_answer(content, structured, arguments),
            structured: structured.filter(|data| !data.is_null()).cloned(),
            whole: result,
            elapsed_ms,
        })
    }

    fn unreadable_call(&self) -> McpError {
        errors::protocol(
            &self.spec,
            "answered a tool call in a shape this platform cannot read",
            "",
            0,
        )
    }

    /// The connection test: a fresh session and the tool list, ignoring the
    /// breaker and the caches because the trader asked whether the server
    /// answers now. A pass closes the breaker and refreshes the list.
    pub async fn check(&self, credentials: &Credentials) -> ServerCheck {
        let started = self.clock.now();
        self.state.lock().session = Session::default();
        let listed = self.list(credentials, true).await;
        ServerCheck {
            latency_ms: self.clock.now().saturating_sub(started).as_millis() as u64,
            result: listed.map(|tools| Answered {
                tools,
                server_info: self.state.lock().session.server_info.clone(),
            }),
        }
    }

    /// Whether the server is answering, as the settings page shows it.
    pub fn evidence(&self) -> Evidence {
        let (_, open, retry_after) = self.breaker();
        if open {
            return Evidence::Failing(errors::paused(&self.spec, retry_after).message);
        }
        match &self.state.lock().last {
            None => Evidence::Unknown,
            Some(Ok(())) => Evidence::Answering,
            Some(Err(message)) => Evidence::Failing(message.clone()),
        }
    }

    /// The breaker's state: `(failures, open, retry after)`.
    pub fn breaker(&self) -> (u32, bool, Duration) {
        let now = self.clock.now();
        let state = self.state.lock();
        (
            state.failures,
            state.open_until > now,
            state.open_until.saturating_sub(now),
        )
    }

    /// Whether a half-open trial is in flight.
    #[cfg(test)]
    pub fn probing(&self) -> bool {
        self.state.lock().probing
    }

    /// Whether an operation may go out now; true when it is the half-open
    /// trial. Paused while open or while a trial is in flight.
    fn admit(&self, force: bool) -> Result<bool, McpError> {
        let now = self.clock.now();
        let mut state = self.state.lock();
        if force || state.failures < self.spec.breaker_threshold {
            return Ok(false);
        }
        if now < state.open_until || state.probing {
            let retry_after = state
                .open_until
                .saturating_sub(now)
                .max(Duration::from_secs(1));
            return Err(errors::paused(&self.spec, retry_after));
        }
        state.probing = true;
        Ok(true)
    }

    /// Record an operation on the breaker: an answer resets it, an outage
    /// counts, and enough of them, or one silence, open it for the cooldown.
    fn settle(&self, outcome: Outcome, message: Option<&str>, trial: &mut Trial<'_>) {
        trial.armed = false;
        let now = self.clock.now();
        let mut state = self.state.lock();
        state.probing = false;
        state.last = Some(match (&outcome, message) {
            (Outcome::Failed | Outcome::Silent, Some(message)) => Err(message.to_string()),
            _ => Ok(()),
        });
        match outcome {
            Outcome::Answered => {
                state.failures = 0;
                state.open_until = Duration::ZERO;
                return;
            }
            Outcome::Failed => state.failures += 1,
            Outcome::Silent => {
                state.failures = (state.failures + 1).max(self.spec.breaker_threshold);
            }
        }
        if state.failures >= self.spec.breaker_threshold {
            state.open_until = now + self.spec.breaker_cooldown;
            drop(state);
            tracing::warn!(
                "MCP server {} paused for {}s after {} consecutive failures",
                self.spec.key,
                self.spec.breaker_cooldown.as_secs(),
                self.spec.breaker_threshold
            );
        }
    }

    /// Whether this request may reach the server only once: a tool call,
    /// unless a review found that the tool only reads and nobody approved
    /// this one call of it.
    fn sent_once(&self, method: &str, params: &Value, call: Call<'_>) -> bool {
        let reviewed = || {
            params
                .get("name")
                .and_then(Value::as_str)
                .is_some_and(|name| self.spec.reviewed_read_tools.iter().any(|t| t == name))
        };
        method == TOOLS_CALL && (call.approved.is_some() || !reviewed())
    }

    /// One request inside a session, under the breaker and the deadline.
    async fn operation(
        &self,
        method: &str,
        params: Value,
        credentials: &Credentials,
        force: bool,
        approved: Option<&CancellationToken>,
    ) -> Result<Value, McpError> {
        let is_trial = self.admit(force)?;
        let mut trial = Trial {
            client: self,
            armed: is_trial,
        };
        let started = self.clock.now();
        let budget = if method == TOOLS_CALL {
            self.spec.call_deadline
        } else {
            self.spec.list_deadline()
        };
        let call = Call {
            credentials,
            deadline: started + budget,
            approved,
        };
        let result = self.in_session(method, &params, call).await;
        let elapsed = self.clock.now().saturating_sub(started).as_millis();
        match &result {
            Ok(_) => {
                self.settle(Outcome::Answered, None, &mut trial);
                tracing::info!(
                    "MCP {} {} answered in {} ms",
                    self.spec.key,
                    method,
                    elapsed
                );
            }
            // Neither an answer nor an outage: the count is left alone, and a
            // half-open trial's slot is freed as `trial` drops.
            Err(e) if e.kind == Kind::NoAnswer => {
                tracing::warn!(
                    "MCP {} {} was sent and not answered after {} ms, so it was not sent again: {}",
                    self.spec.key,
                    method,
                    elapsed,
                    e.detail
                );
            }
            Err(e) if e.kind == Kind::Stopped => {
                tracing::info!(
                    "MCP {} {} was stopped before it was sent",
                    self.spec.key,
                    method
                );
            }
            Err(e) => {
                let outcome = match (&e.kind, e.is_outage()) {
                    (Kind::TimedOut, _) => Outcome::Silent,
                    (_, true) => Outcome::Failed,
                    (_, false) => Outcome::Answered,
                };
                self.settle(outcome, Some(&e.message), &mut trial);
                if e.is_outage() {
                    tracing::warn!(
                        "MCP {} {} failed after {} ms: {}",
                        self.spec.key,
                        method,
                        elapsed,
                        e.detail
                    );
                }
            }
        }
        result
    }

    /// Send a request, initialising first, and once more if the session
    /// expired. One the trader approved is not sent a second time: what a
    /// server answers of a session it forgot is no proof that it did nothing.
    async fn in_session(
        &self,
        method: &str,
        params: &Value,
        call: Call<'_>,
    ) -> Result<Value, McpError> {
        for attempt in 0..2 {
            let session = self.ensure_session(call).await?;
            match self.rpc(method, params, session.as_deref(), call).await {
                Ok(v) => return Ok(v),
                Err(InSession::Failed(e)) => return Err(e),
                Err(InSession::Expired) => {
                    let mut state = self.state.lock();
                    if state.session.id == session {
                        state.session = Session::default();
                    }
                    drop(state);
                    if call.approved.is_some() {
                        let detail = "session expired under an approved request";
                        let refused =
                            errors::protocol(&self.spec, "refused the request", detail, 404);
                        return Err(errors::no_clear_answer(&self.spec, refused));
                    }
                    if attempt == 0 {
                        tracing::info!("MCP {} session expired; initialising again", self.spec.key);
                    }
                }
            }
        }
        Err(errors::protocol(
            &self.spec,
            "kept refusing a fresh session",
            "session expired twice",
            0,
        ))
    }

    /// The live session id, running `initialize` when there is none.
    async fn ensure_session(&self, call: Call<'_>) -> Result<Option<String>, McpError> {
        {
            let state = self.state.lock();
            if state.session.initialized {
                return Ok(state.session.id.clone());
            }
        }
        let call = Call {
            deadline: call
                .deadline
                .min(self.clock.now() + self.spec.list_deadline()),
            ..call
        };
        let id = self.ids.fetch_add(1, Ordering::Relaxed);
        let ua = user_agent();
        let message = json!({
            "jsonrpc": "2.0", "id": id, "method": "initialize",
            "params": {
                "protocolVersion": PROTOCOL_VERSION,
                "capabilities": {"extensions": apps::extensions()},
                "clientInfo": {"name": "openalgo-agent", "version": ua},
            },
        });
        let reply = self.send(&message, None, call, false).await?;
        if reply.status == 404 {
            return Err(errors::protocol(
                &self.spec,
                "refused to start a session",
                "initialize 404",
                404,
            ));
        }
        let response = self.decode(&reply, id, call.credentials)?;
        let result = self.result_of(response, "initialize")?;
        let session = reply
            .header("mcp-session-id")
            .filter(|s| !s.is_empty())
            .map(str::to_string);
        let server_info = server_info::clean(result.get("serverInfo"));
        // Required before any other request. A server that answers it with
        // an error has still given a session, so its status is not checked.
        let note = json!({"jsonrpc": "2.0", "method": "notifications/initialized"});
        self.send(&note, session.as_deref(), call, false).await?;
        self.state.lock().session = Session {
            id: session.clone(),
            initialized: true,
            server_info,
        };
        Ok(session)
    }

    /// One request inside an established session. An error that came back for
    /// one the trader approved must say whether it was done; an answer is read
    /// in [`McpClient::called`].
    async fn rpc(
        &self,
        method: &str,
        params: &Value,
        session: Option<&str>,
        call: Call<'_>,
    ) -> Result<Value, InSession> {
        match self.exchange(method, params, session, call).await {
            Err(InSession::Failed(e)) if call.approved.is_some() && e.leaves_open() => {
                Err(errors::no_clear_answer(&self.spec, e).into())
            }
            other => other,
        }
    }

    /// One request and its response.
    async fn exchange(
        &self,
        method: &str,
        params: &Value,
        session: Option<&str>,
        call: Call<'_>,
    ) -> Result<Value, InSession> {
        let id = self.ids.fetch_add(1, Ordering::Relaxed);
        let message = json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params});
        let once = self.sent_once(method, params, call);
        let reply = self.send(&message, session, call, once).await?;
        let mentions_session = || {
            let head: String = reply.text.chars().take(500).collect();
            head.to_lowercase().contains("session")
        };
        if session.is_some() && (reply.status == 404 || (reply.status == 400 && mentions_session()))
        {
            return Err(InSession::Expired);
        }
        let response = self.decode(&reply, id, call.credentials)?;
        Ok(self.result_of(response, method)?)
    }

    /// POST one message, retrying a timeout, a failed connection or a 5xx
    /// while the deadline has room for another attempt. A `once` message is
    /// sent again only when it never left, and waits for its answer until
    /// the deadline instead of the read timeout.
    async fn send(
        &self,
        message: &Value,
        session: Option<&str>,
        call: Call<'_>,
        once: bool,
    ) -> Result<Reply, McpError> {
        let body = serde_json::to_vec(message).unwrap_or_default();
        let agent = user_agent();
        let headers = request_headers(&agent, session, call.credentials);
        let mut last: Option<McpError> = None;
        for attempt in 0..=self.spec.max_retries {
            let remaining = call.deadline.saturating_sub(self.clock.now());
            // A retry that cannot even connect inside the deadline only adds
            // waiting to a failure that is already certain.
            if (attempt > 0 && remaining < self.spec.connect_timeout + Duration::from_secs(1))
                || remaining.is_zero()
            {
                break;
            }
            let timeouts = Timeouts {
                connect: self.spec.connect_timeout.min(remaining),
                read: if once {
                    remaining
                } else {
                    self.spec.read_timeout.min(remaining)
                },
                total: remaining,
            };
            if call.approved.is_some_and(CancellationToken::is_cancelled) {
                return Err(errors::stopped(&self.spec));
            }
            match self.attempt(body.clone(), &headers, timeouts, once).await {
                Ok(reply) => return Ok(reply),
                Err(Attempt::Final(e)) => return Err(e),
                Err(Attempt::Retry(e)) => {
                    if attempt < self.spec.max_retries {
                        tracing::info!(
                            "MCP {} attempt {} failed ({}); retrying",
                            self.spec.key,
                            attempt + 1,
                            e.detail
                        );
                    }
                    last = Some(e);
                }
            }
        }
        Err(last.unwrap_or_else(|| {
            errors::timed_out(&self.spec, "deadline reached before the request was sent")
        }))
    }

    /// One HTTP attempt, every failure translated. A `once` message that
    /// may have reached the server is never worth another attempt.
    async fn attempt(
        &self,
        body: Vec<u8>,
        headers: &[Header<'_>],
        timeouts: Timeouts,
        once: bool,
    ) -> Result<Reply, Attempt> {
        let reply = match self
            .transport
            .post(&self.spec.url, headers, body, timeouts)
            .await
        {
            Ok(reply) => reply,
            Err(Failure::NotSent { timed_out, detail }) => {
                let e = if timed_out {
                    errors::timed_out(&self.spec, &detail)
                } else {
                    errors::unreachable(&self.spec, &detail)
                };
                return Err(Attempt::Retry(e));
            }
            Err(Failure::TimedOut(d)) if once => {
                return Err(Attempt::Final(errors::unanswered(&self.spec, &d)))
            }
            Err(Failure::Unreachable(d)) if once => {
                return Err(Attempt::Final(errors::lost(&self.spec, &d)))
            }
            Err(Failure::TimedOut(d)) => {
                return Err(Attempt::Retry(errors::timed_out(&self.spec, &d)))
            }
            Err(Failure::Unreachable(d)) => {
                return Err(Attempt::Retry(errors::unreachable(&self.spec, &d)))
            }
        };
        if reply.status >= 500 {
            let detail = format!("HTTP {}", reply.status);
            return Err(if once {
                Attempt::Final(errors::lost(&self.spec, &detail))
            } else {
                Attempt::Retry(errors::unreachable(&self.spec, &detail))
            });
        }
        if (300..400).contains(&reply.status) {
            return Err(Attempt::Final(errors::redirected(&self.spec, reply.status)));
        }
        if reply.status == 429 {
            return Err(Attempt::Final(errors::slow_down(&self.spec)));
        }
        Ok(reply)
    }

    /// The JSON-RPC response to request `id` in a reply, every header value
    /// in it hidden.
    fn decode(
        &self,
        reply: &Reply,
        id: u64,
        credentials: &Credentials,
    ) -> Result<Map<String, Value>, McpError> {
        if reply.status >= 400 {
            let text = credentials.scrub_text(&reply.text);
            let head: String = text.chars().take(200).collect();
            let detail = format!("HTTP {}: {:?}", reply.status, head);
            if matches!(reply.status, 401 | 403) {
                // What an authorization server's metadata is found by.
                let sign_in = reply
                    .header("www-authenticate")
                    .is_some_and(|c| c.to_ascii_lowercase().contains("resource_metadata"));
                return Err(errors::refused(&self.spec, sign_in, reply.status, &detail));
            }
            return Err(errors::protocol(
                &self.spec,
                "refused the request",
                &detail,
                reply.status,
            ));
        }
        if reply.oversized || reply.text.chars().count() > MAX_RESPONSE_CHARS {
            return Err(errors::protocol(
                &self.spec,
                "sent a reply too large to use",
                "",
                0,
            ));
        }
        let event_stream = reply
            .header("content-type")
            .is_some_and(|t| t.to_lowercase().contains("text/event-stream"));
        let messages = if event_stream {
            parse_sse(&reply.text)
        } else if reply.text.trim().is_empty() {
            Vec::new()
        } else {
            vec![serde_json::from_str(&reply.text).map_err(|_| {
                errors::protocol(
                    &self.spec,
                    "sent a reply that is not readable data",
                    "bad JSON",
                    0,
                )
            })?]
        };
        let response = pick_response(messages, id).ok_or_else(|| {
            errors::protocol(
                &self.spec,
                "sent no answer to the request",
                "no response",
                0,
            )
        })?;
        Ok(credentials.scrub_map(response))
    }

    /// A response's `result`, or its `error` as a typed one.
    fn result_of(&self, mut response: Map<String, Value>, method: &str) -> Result<Value, McpError> {
        let Some(error) = response.remove("error").filter(|e| !e.is_null()) else {
            return Ok(response.remove("result").unwrap_or(Value::Null));
        };
        let code = error.get("code").and_then(Value::as_i64);
        let text: String = match (&error, error.get("message")) {
            (_, Some(Value::String(m))) => m.clone(),
            (Value::Object(_), other) => other.map_or("None".into(), |m| m.to_string()),
            (Value::String(s), _) => s.clone(),
            (other, _) => other.to_string(),
        }
        .chars()
        .take(1000)
        .collect();
        // The server's own refusal of what was asked, which is an answer.
        let not_found = match method {
            TOOLS_CALL => Some("refused that tool name or its arguments."),
            _ if method.starts_with(pages::RESOURCES) => Some("has nothing at that address."),
            _ => None,
        };
        let refused = code.is_some_and(|c| ARGUMENT_ERROR_CODES.contains(&c));
        if let Some(said) = not_found.filter(|_| refused) {
            let message = format!("{} {}", self.spec.title, said);
            return Err(errors::tool_error(message, text));
        }
        let head: String = text.chars().take(200).collect();
        let detail = format!("{} JSON-RPC error {:?}: {:?}", method, code, head);
        Err(errors::protocol(
            &self.spec,
            "returned an error",
            &detail,
            0,
        ))
    }
}

/// The headers of one request: the protocol's own, then the connector's.
fn request_headers<'a>(
    agent: &'a str,
    session: Option<&'a str>,
    credentials: &'a Credentials,
) -> Vec<Header<'a>> {
    let own = [
        ("Content-Type", "application/json"),
        ("Accept", "application/json, text/event-stream"),
        ("User-Agent", agent),
        ("MCP-Protocol-Version", PROTOCOL_VERSION),
    ];
    own.into_iter()
        .chain(session.map(|id| ("Mcp-Session-Id", id)))
        .map(|(name, value)| Header {
            name,
            value,
            secret: false,
        })
        .chain(credentials.headers().map(|(name, value)| Header {
            name,
            value: value.expose(),
            secret: true,
        }))
        .collect()
}

/// Whether an error is the server's own refusal of the tool or its
/// arguments, carrying its words.
pub fn tool_text(e: &McpError) -> Option<&str> {
    match &e.kind {
        Kind::Tool(text) => Some(text),
        _ => None,
    }
}
