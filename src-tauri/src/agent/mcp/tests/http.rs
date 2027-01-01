//! The real HTTP transport against a local fake MCP server on an ephemeral
//! port, its answers written from rmcp's own model types (the MCP SDK the
//! desktop's server uses): the handshake, the session header, a JSON and an
//! event-stream reply, UTF-8, an expired session, no redirect followed, a
//! read timeout, and a tool call that takes longer than one.

use crate::agent::mcp::client::McpClient;
use crate::agent::mcp::registry::McpServerSpec;
use crate::agent::mcp::testing::{found, Keyless};
use crate::agent::mcp::transport::{HttpTransport, SystemClock};
use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::post;
use parking_lot::Mutex;
use rmcp::model::{
    CallToolResult, ContentBlock, Implementation, InitializeResult, ListToolsResult,
    ServerCapabilities, Tool,
};
use serde_json::{json, Map, Value};
use std::sync::Arc;
use std::time::Duration;

#[derive(Default)]
struct Seen {
    user_agents: Vec<String>,
    sessions: Vec<Option<String>>,
    forget_next: bool,
    issued: usize,
    dripped: usize,
}

type Shared = Arc<Mutex<Seen>>;

fn rpc(id: &Value, result: Value) -> String {
    json!({"jsonrpc": "2.0", "id": id, "result": result}).to_string()
}

async fn mcp(State(seen): State<Shared>, headers: HeaderMap, body: String) -> Response {
    let message: Value = serde_json::from_str(&body).unwrap_or(Value::Null);
    let session = headers
        .get("mcp-session-id")
        .and_then(|v| v.to_str().ok())
        .map(str::to_string);
    let mut s = seen.lock();
    s.user_agents.push(
        headers
            .get("user-agent")
            .and_then(|v| v.to_str().ok())
            .unwrap_or("")
            .into(),
    );
    s.sessions.push(session.clone());
    let id = message["id"].clone();
    match message["method"].as_str() {
        Some("initialize") => {
            s.issued += 1;
            let result = InitializeResult::new(ServerCapabilities::default())
                .with_server_info(Implementation::new("rmcp-fake", "1"));
            let mut r = rpc(&id, serde_json::to_value(result).unwrap()).into_response();
            r.headers_mut()
                .insert("mcp-session-id", format!("h{}", s.issued).parse().unwrap());
            r.headers_mut()
                .insert("content-type", "application/json".parse().unwrap());
            r
        }
        Some("notifications/initialized") => StatusCode::ACCEPTED.into_response(),
        Some(_) if s.forget_next => {
            s.forget_next = false;
            (StatusCode::NOT_FOUND, "Session not found").into_response()
        }
        Some("tools/list") => {
            let schema = json!({"type": "object", "properties": {"symbol": {"type": "string"}}});
            let tool = Tool::new(
                "get_close",
                "Close in \u{20b9} for one symbol.",
                Arc::new(schema.as_object().cloned().unwrap()),
            );
            let listed = serde_json::to_value(ListToolsResult::with_all_items(vec![tool])).unwrap();
            let body = format!(
                ": keepalive\n\nevent: message\ndata: {}\n\n",
                rpc(&id, listed)
            );
            ([("content-type", "text/event-stream")], body).into_response()
        }
        Some("tools/call") => {
            let result = CallToolResult::success(vec![ContentBlock::text("{\"close\":812.5}")]);
            (
                [("content-type", "application/json")],
                rpc(&id, serde_json::to_value(result).unwrap()),
            )
                .into_response()
        }
        _ => StatusCode::BAD_REQUEST.into_response(),
    }
}

async fn moved() -> Response {
    (StatusCode::TEMPORARY_REDIRECT, [("location", "/mcp")], "").into_response()
}

async fn silent() -> Response {
    std::future::pending::<()>().await;
    StatusCode::OK.into_response()
}

/// A tool that answers after three read timeouts; everything else at once.
async fn patient(state: State<Shared>, headers: HeaderMap, body: String) -> Response {
    if body.contains("tools/call") {
        tokio::time::sleep(READ * 3).await;
    }
    mcp(state, headers, body).await
}

/// A tool whose answer never ends: a keep-alive comment every now and then.
async fn drip(state: State<Shared>, headers: HeaderMap, body: String) -> Response {
    if !body.contains("tools/call") {
        return mcp(state, headers, body).await;
    }
    state.lock().dripped += 1;
    let comments = futures_util::stream::unfold((), |()| async {
        tokio::time::sleep(READ / 2).await;
        Some((Ok::<_, std::io::Error>(": keepalive\n\n"), ()))
    });
    let body = axum::body::Body::from_stream(comments);
    ([("content-type", "text/event-stream")], body).into_response()
}

const READ: Duration = Duration::from_millis(200);

struct Fake {
    port: u16,
    seen: Shared,
    task: tokio::task::JoinHandle<()>,
}

impl Drop for Fake {
    fn drop(&mut self) {
        self.task.abort();
    }
}

async fn fake() -> Fake {
    let seen: Shared = Arc::default();
    let app = axum::Router::new()
        .route("/mcp", post(mcp))
        .route("/moved", post(moved))
        .route("/silent", post(silent))
        .route("/patient", post(patient))
        .route("/drip", post(drip))
        .with_state(seen.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let task = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });
    Fake { port, seen, task }
}

fn client(port: u16, path: &str, read: Duration) -> Keyless {
    client_of(port, path, read, Duration::from_secs(25))
}

fn client_of(port: u16, path: &str, read: Duration, call: Duration) -> Keyless {
    let mut spec = McpServerSpec::new(
        "local",
        "Local data",
        &format!("http://127.0.0.1:{}{}", port, path),
        "d",
        "u",
    );
    spec.read_timeout = read;
    spec.call_deadline = call;
    spec.max_retries = 0;
    let transport = HttpTransport::new(spec.connect_timeout).unwrap();
    Keyless(McpClient::new(
        Arc::new(spec),
        Arc::new(transport),
        Arc::new(SystemClock::default()),
    ))
}

#[tokio::test]
async fn the_real_transport_speaks_to_an_mcp_server() {
    let f = fake().await;
    let c = client(f.port, "/mcp", Duration::from_secs(10));
    let check = c.check().await;
    assert_eq!(found(&check), (1, "rmcp-fake"));
    let tools = c.list_tools(false).await.unwrap();
    assert!(tools[0]["description"]
        .as_str()
        .unwrap()
        .contains('\u{20b9}'));
    let r = c.call_tool("get_close", &Map::new()).await.unwrap();
    assert_eq!(r.text, "{\"close\":812.5}");
    {
        let s = f.seen.lock();
        assert!(s
            .user_agents
            .iter()
            .all(|u| u.starts_with("OpenAlgo-Agent/")));
        assert_eq!(s.sessions[0], None);
        assert_eq!(s.sessions.last().cloned().flatten().as_deref(), Some("h1"));
    }
    // The server forgets the session: one fresh handshake, then the call.
    f.seen.lock().forget_next = true;
    c.call_tool("get_close", &Map::new()).await.unwrap();
    assert_eq!(f.seen.lock().issued, 2);
}

#[tokio::test]
async fn a_redirect_is_never_followed() {
    let f = fake().await;
    let e = client(f.port, "/moved", Duration::from_secs(10))
        .list_tools(true)
        .await
        .unwrap_err();
    assert_eq!(e.code(), "protocol_error");
    assert!(
        f.seen.lock().user_agents.is_empty(),
        "the redirect target was never asked"
    );
}

#[tokio::test]
async fn a_server_that_holds_the_request_times_out() {
    let f = fake().await;
    let e = client(f.port, "/silent", Duration::from_millis(300))
        .list_tools(true)
        .await
        .unwrap_err();
    assert_eq!(e.code(), "timed_out");
    assert!(e.message.starts_with("Local data took too long to answer."));
}

/// A silent tool is waited for past the read timeout, up to the call's own
/// deadline; a listing on the same server is not.
#[tokio::test]
async fn a_tool_answer_slower_than_the_read_timeout_is_waited_for() {
    let f = fake().await;
    let c = client(f.port, "/patient", READ);
    let r = c.call_tool("get_close", &Map::new()).await.unwrap();
    assert_eq!(r.text, "{\"close\":812.5}");
}

/// Keep-alive comments hold a reply open for ever; the call still ends at
/// its deadline, sent once.
#[tokio::test]
async fn a_tool_that_never_finishes_costs_its_deadline_and_is_sent_once() {
    let f = fake().await;
    let c = client_of(f.port, "/drip", READ, Duration::from_millis(900));
    let started = std::time::Instant::now();
    let e = c.call_tool("get_close", &Map::new()).await.unwrap_err();
    assert_eq!((e.code(), e.may_have_run), ("no_answer", true));
    assert!(started.elapsed() >= Duration::from_millis(700));
    assert_eq!(f.seen.lock().dripped, 1);
}

/// Windows asks a closed port on this computer three times and says no after
/// about two seconds, so this waits longer than the other tests.
#[tokio::test]
async fn a_refused_connection_never_counts_as_sent() {
    let closed = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = closed.local_addr().unwrap().port();
    drop(closed);
    let c = client(port, "/mcp", Duration::from_secs(20));
    let e = c.call_tool("get_close", &Map::new()).await.unwrap_err();
    assert_eq!((e.code(), e.may_have_run), ("unavailable", false));
}
