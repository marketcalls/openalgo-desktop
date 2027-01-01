//! A fake model provider for tests: a local HTTP server speaking the
//! OpenAI chat-completions stream (and the Responses stream), so a test
//! drives genai and the whole run end to end with no network.
//!
//! Each request takes the next scripted [`Reply`] and is recorded, so a
//! test can read what the run sent (the system prompt, the history, the
//! tools, the tool results).

use crate::agent::contract::model::{
    ModelCapabilities, ModelError, ModelResolver, NoCredentials, Prices, Pricing, ResolvedModel,
};
use crate::state::AppState;
use async_trait::async_trait;
use parking_lot::Mutex;
use serde_json::{json, Value};
use std::collections::VecDeque;
use std::sync::Arc;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio::sync::{watch, Notify};

/// One scripted answer.
#[derive(Debug, Clone)]
pub enum Reply {
    /// Prose in these chunks, then usage.
    Text(Vec<&'static str>),
    /// Tool calls: `(call id, tool name, arguments as JSON text)`, each
    /// streamed as an announcement then its arguments in two halves.
    Calls(Vec<(&'static str, &'static str, String)>),
    /// A provider error: status and body.
    Fail(u16, &'static str),
    /// A raw SSE body (the Responses stream).
    Raw(String),
    /// A raw SSE body whose connection drops before its end.
    Dropped(String),
    /// Hold the stream open, sending nothing, until the client closes it.
    Hang,
    /// Say this, wait until the test lets it go on, then answer the rest.
    Held(&'static str, Arc<Notify>, Box<Reply>),
    /// Read the request, then answer: for arguments only it holds, such as
    /// a result's label.
    Reading(fn(&Value) -> Reply),
}

pub struct FakeProvider {
    pub port: u16,
    script: Arc<Mutex<VecDeque<Reply>>>,
    pub requests: Arc<Mutex<Vec<Value>>>,
    paths: Arc<Mutex<Vec<String>>>,
    counts: Arc<Counts>,
    task: tokio::task::JoinHandle<()>,
}

/// What a test can wait on: requests seen, and connections still open.
#[derive(Default)]
struct Counts {
    seen: watch::Sender<usize>,
    open: watch::Sender<usize>,
}

/// One accepted connection; counted open until dropped.
struct Open(Arc<Counts>);

impl Drop for Open {
    fn drop(&mut self) {
        self.0.open.send_modify(|n| *n -= 1);
    }
}

impl Drop for FakeProvider {
    fn drop(&mut self) {
        self.task.abort();
    }
}

impl FakeProvider {
    pub async fn start(script: Vec<Reply>) -> FakeProvider {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let script = Arc::new(Mutex::new(VecDeque::from(script)));
        let requests = Arc::new(Mutex::new(Vec::new()));
        let counts = Arc::new(Counts::default());
        let paths = Arc::new(Mutex::new(Vec::new()));
        let (s, r, c, p) = (
            script.clone(),
            requests.clone(),
            counts.clone(),
            paths.clone(),
        );
        let task = tokio::spawn(async move {
            loop {
                let Ok((sock, _)) = listener.accept().await else {
                    return;
                };
                c.open.send_modify(|n| *n += 1);
                let open = Open(c.clone());
                let (s, r, p) = (s.clone(), r.clone(), p.clone());
                tokio::spawn(async move { serve(sock, s, r, p, open).await });
            }
        });
        FakeProvider {
            port,
            script,
            requests,
            paths,
            counts,
            task,
        }
    }

    /// Wait until `n` requests have arrived in all.
    pub async fn wait_for_requests(&self, n: usize) {
        let _ = self.counts.seen.subscribe().wait_for(|c| *c >= n).await;
    }

    /// Wait until every connection a client opened has been closed.
    pub async fn wait_all_closed(&self) {
        let _ = self.counts.open.subscribe().wait_for(|n| *n == 0).await;
    }

    pub fn endpoint(&self) -> String {
        format!("http://127.0.0.1:{}/v1/", self.port)
    }

    pub fn push(&self, reply: Reply) {
        self.script.lock().push_back(reply);
    }

    /// The path of each request, in order.
    pub fn paths(&self) -> Vec<String> {
        self.paths.lock().clone()
    }

    /// The JSON bodies the run sent, in order.
    pub fn sent(&self) -> Vec<Value> {
        self.requests.lock().clone()
    }
}

async fn serve(
    mut sock: tokio::net::TcpStream,
    script: Arc<Mutex<VecDeque<Reply>>>,
    requests: Arc<Mutex<Vec<Value>>>,
    paths: Arc<Mutex<Vec<String>>>,
    open: Open,
) {
    let mut buf = Vec::new();
    let mut chunk = [0u8; 65536];
    let body_start = loop {
        let Ok(n) = sock.read(&mut chunk).await else {
            return;
        };
        if n == 0 {
            return;
        }
        buf.extend_from_slice(&chunk[..n]);
        if let Some(i) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
            break i + 4;
        }
    };
    let head = String::from_utf8_lossy(&buf[..body_start]).to_lowercase();
    let path = String::from_utf8_lossy(&buf[..body_start])
        .split_whitespace()
        .nth(1)
        .unwrap_or_default()
        .to_string();
    let length: usize = head
        .lines()
        .find_map(|l| l.strip_prefix("content-length:"))
        .and_then(|v| v.trim().parse().ok())
        .unwrap_or(0);
    while buf.len() < body_start + length {
        let Ok(n) = sock.read(&mut chunk).await else {
            return;
        };
        if n == 0 {
            break;
        }
        buf.extend_from_slice(&chunk[..n]);
    }
    let body: Value = serde_json::from_slice(&buf[body_start..]).unwrap_or(Value::Null);
    requests.lock().push(body.clone());
    paths.lock().push(path);
    let scripted = script.lock().pop_front();
    let reply = match scripted.unwrap_or(Reply::Text(vec!["(no script)"])) {
        Reply::Reading(answer) => answer(&body),
        reply => reply,
    };
    open.0.seen.send_modify(|c| *c += 1);
    // What the head promises beyond the body that is sent.
    let missing = usize::from(matches!(reply, Reply::Dropped(_)));
    let (status, payload) = match reply {
        Reply::Fail(status, body) => (status, body.to_string()),
        Reply::Hang => {
            let _ = sock
                .write_all(b"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\n\r\n")
                .await;
            // Nothing more is sent; the read ends when the client hangs up.
            while matches!(sock.read(&mut chunk).await, Ok(n) if n > 0) {}
            return;
        }
        Reply::Held(first, go_on, rest) => {
            let head =
                "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\n";
            let _ = sock.write_all(head.as_bytes()).await;
            let _ = sock.write_all(said(first).as_bytes()).await;
            tokio::select! {
                () = go_on.notified() => {}
                // The client hung up.
                _ = sock.read(&mut chunk) => return,
            }
            let _ = sock.write_all(chat_completions(&rest).as_bytes()).await;
            let _ = sock.shutdown().await;
            return;
        }
        Reply::Raw(sse) | Reply::Dropped(sse) => (200, sse),
        other => (200, chat_completions(&other)),
    };
    let kind = if status == 200 {
        "text/event-stream"
    } else {
        "application/json"
    };
    let head = format!(
        "HTTP/1.1 {} X\r\nContent-Type: {}\r\nConnection: close\r\nContent-Length: {}\r\n\r\n",
        status,
        kind,
        payload.len() + missing
    );
    let _ = sock.write_all(head.as_bytes()).await;
    let _ = sock.write_all(payload.as_bytes()).await;
    let _ = sock.shutdown().await;
}

/// One chat-completions event.
pub(crate) fn chunk(delta: Value, finish: Option<&str>) -> String {
    let v = json!({
        "id": "chatcmpl-1", "object": "chat.completion.chunk", "created": 1, "model": "gpt-fake",
        "choices": [{"index": 0, "delta": delta, "finish_reason": finish}]
    });
    format!("data: {}\n\n", v)
}

/// A piece of prose.
fn said(text: &str) -> String {
    chunk(json!({"role": "assistant", "content": text}), None)
}

fn chat_completions(reply: &Reply) -> String {
    let mut out = String::new();
    let finish = match reply {
        Reply::Text(parts) => {
            for p in parts {
                out.push_str(&said(p));
            }
            "stop"
        }
        Reply::Calls(calls) => {
            for (i, (id, name, args)) in calls.iter().enumerate() {
                out.push_str(&chunk(
                    json!({"tool_calls": [{"index": i, "id": id, "type": "function", "function": {"name": name, "arguments": ""}}]}),
                    None,
                ));
                let mid = args.len() / 2;
                for half in [&args[..mid], &args[mid..]] {
                    out.push_str(&chunk(
                        json!({"tool_calls": [{"index": i, "function": {"arguments": half}}]}),
                        None,
                    ));
                }
            }
            "tool_calls"
        }
        _ => "stop",
    };
    out.push_str(&chunk(json!({}), Some(finish)));
    let usage = json!({
        "id": "chatcmpl-1", "object": "chat.completion.chunk", "created": 1, "model": "gpt-fake",
        "choices": [],
        "usage": {"prompt_tokens": 100, "completion_tokens": 10, "total_tokens": 110,
                  "prompt_tokens_details": {"cached_tokens": 40}}
    });
    out.push_str(&format!("data: {}\n\ndata: [DONE]\n\n", usage));
    out
}

/// A model on the fake provider, priced per token.
pub fn fake_model(endpoint: &str, adapter: genai::adapter::AdapterKind) -> ResolvedModel {
    ResolvedModel {
        id: 7,
        provider_kind: "openai".into(),
        model_name: "gpt-fake".into(),
        display_name: "Fake GPT".into(),
        catalog_id: "openai/gpt-fake".into(),
        adapter,
        endpoint: endpoint.into(),
        credentials: Arc::new(NoCredentials),
        capabilities: ModelCapabilities::default(),
        context_window: Some(128_000),
        pricing: Pricing::Metered(Some(Prices {
            input: Some(0.000_001),
            output: Some(0.000_002),
            cache_read: Some(0.000_000_5),
        })),
    }
}

/// A resolver that knows these models; the first is the default.
pub struct FakeModels(pub Vec<ResolvedModel>);

#[async_trait]
impl ModelResolver for FakeModels {
    fn is_configured(&self, _app: &AppState) -> bool {
        true
    }

    async fn resolve(
        &self,
        _app: &Arc<AppState>,
        requested: Option<i64>,
    ) -> Result<ResolvedModel, ModelError> {
        let id = requested.unwrap_or(self.0[0].id);
        let known = self.0.iter().find(|m| m.id == id);
        known.cloned().ok_or_else(|| {
            ModelError::NotFound(format!(
                "Model {} is not registered. Choose one of the configured models.",
                id
            ))
        })
    }
}

/// A resolver that always answers the fake model.
pub struct FakeResolver(pub ResolvedModel);

#[async_trait]
impl ModelResolver for FakeResolver {
    fn is_configured(&self, _app: &AppState) -> bool {
        true
    }

    async fn resolve(
        &self,
        _app: &Arc<AppState>,
        requested: Option<i64>,
    ) -> Result<ResolvedModel, ModelError> {
        match requested {
            Some(id) if id != self.0.id => Err(ModelError::NotFound(format!(
                "Model {} is not registered. Choose one of the configured models.",
                id
            ))),
            _ => Ok(self.0.clone()),
        }
    }
}
