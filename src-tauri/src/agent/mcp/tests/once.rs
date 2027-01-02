//! A tool call is not idempotent, and a slow tool is not a server that is
//! down (web openalgo#2693, `TestToolCalls` in `test_agent_mcp.py`): what
//! may be sent again, how long an answer is waited for, and what a call
//! without an answer does to the circuit breaker.

use super::client_for;
use crate::agent::mcp::client::McpClient;
use crate::agent::mcp::errors::Kind;
use crate::agent::mcp::registry::McpServerSpec;
use crate::agent::mcp::testing::{
    assert_trader_safe, reply_raw, respond, spec, FakeClock, FakeServer, Handler, Keyless, Seam,
};
use crate::agent::mcp::transport::{Clock, Failure, Header, Timeouts, Transport};
use crate::agent::mcp::wire::Reply;
use serde_json::{Map, Value};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;

const TOOL: &str = "get_market_mood";

/// Fails the first `n` requests with `fail`, then answers as usual.
pub(super) fn failing(
    n: usize,
    fail: impl Fn() -> Result<Reply, Failure> + Send + Sync + 'static,
) -> Handler {
    let left = AtomicUsize::new(n);
    respond(move |server: &FakeServer, seen| {
        if left.load(Ordering::SeqCst) == 0 {
            return server.default_reply(seen);
        }
        left.fetch_sub(1, Ordering::SeqCst);
        fail()
    })
}

pub(super) fn silence() -> Result<Reply, Failure> {
    Err(Failure::TimedOut("slow".into()))
}

fn refused_connection() -> Failure {
    Failure::NotSent {
        timed_out: false,
        detail: "refused".into(),
    }
}

/// A server whose answer to one method takes a while on the test's clock.
struct Slow {
    server: Arc<FakeServer>,
    clock: Arc<FakeClock>,
    method: &'static str,
    takes: Duration,
}

#[async_trait::async_trait]
impl Transport for Slow {
    async fn post(
        &self,
        url: &str,
        headers: &[Header<'_>],
        body: Vec<u8>,
        timeouts: Timeouts,
    ) -> Result<Reply, Failure> {
        let sent: Value = serde_json::from_slice(&body).unwrap();
        let seam = Seam(self.server.clone());
        let answer = seam.post(url, headers, body, timeouts).await;
        if sent["method"] != self.method {
            return answer;
        }
        let limit = timeouts.read.min(timeouts.total);
        self.clock.advance(self.takes.min(limit));
        if self.takes > limit {
            return silence();
        }
        answer
    }
}

fn slow(
    spec: McpServerSpec,
    method: &'static str,
    seconds: u64,
) -> (Keyless, Arc<FakeServer>, Arc<FakeClock>) {
    let server = Arc::new(FakeServer::default());
    let clock = Arc::new(FakeClock::default());
    let transport = Slow {
        server: server.clone(),
        clock: clock.clone(),
        method,
        takes: Duration::from_secs(seconds),
    };
    let client = McpClient::new(Arc::new(spec), Arc::new(transport), clock.clone());
    (Keyless(client), server, clock)
}

/// A server whose tool calls may take two minutes, as one the trader adds.
fn patient() -> McpServerSpec {
    let mut s = spec("demo_eod");
    s.call_deadline = Duration::from_secs(120);
    s
}

#[tokio::test]
async fn a_tool_call_whose_answer_timed_out_is_sent_once() {
    let (client, server, _) = client_for(spec("demo_eod"));
    server.on("tools/call", failing(1, silence));
    let e = client.call_tool(TOOL, &Map::new()).await.unwrap_err();
    assert_eq!(server.count("tools/call"), 1);
    assert_eq!((e.code(), e.may_have_run), ("no_answer", true));
    assert!(
        e.message.contains("may still be running it"),
        "{}",
        e.message
    );
    assert_trader_safe(&e.message);
}

#[tokio::test]
async fn a_tool_call_that_may_have_reached_the_server_is_never_sent_again() {
    let failures: [fn() -> Result<Reply, Failure>; 3] = [
        || Err(Failure::Unreachable("reset".into())),
        || Ok(reply_raw(502, &[], "Bad Gateway")),
        || Ok(reply_raw(504, &[], "Gateway Timeout")),
    ];
    for fail in failures {
        let (client, server, _) = client_for(spec("demo_eod"));
        server.on("tools/call", failing(1, fail));
        let e = client.call_tool(TOOL, &Map::new()).await.unwrap_err();
        assert_eq!(server.count("tools/call"), 1);
        assert_eq!((e.code(), e.may_have_run), ("unavailable", true));
        assert!(e.message.contains("may have run it"), "{}", e.message);
        assert_trader_safe(&e.message);
    }
}

#[tokio::test]
async fn a_tool_call_that_never_left_is_sent_again() {
    for timed_out in [false, true] {
        let (client, server, _) = client_for(spec("demo_eod"));
        server.on(
            "tools/call",
            failing(1, move || {
                Err(Failure::NotSent {
                    timed_out,
                    detail: "no route".into(),
                })
            }),
        );
        client.call_tool(TOOL, &Map::new()).await.unwrap();
        assert_eq!(server.count("tools/call"), 2);
    }
}

/// Only what a review found to read is worth a second try after a silence.
#[tokio::test]
async fn a_reviewed_read_is_sent_again() {
    let mut s = spec("demo_eod");
    s.reviewed_read_tools = vec![TOOL.into()];
    let failures: [fn() -> Result<Reply, Failure>; 2] =
        [silence, || Ok(reply_raw(504, &[], "Gateway Timeout"))];
    for fail in failures {
        let (client, server, _) = client_for(s.clone());
        server.on("tools/call", failing(1, fail));
        client.call_tool(TOOL, &Map::new()).await.unwrap();
        assert_eq!(server.count("tools/call"), 2);
    }
}

#[tokio::test]
async fn a_tool_answering_after_100_seconds_is_waited_for() {
    let (client, server, _) = slow(patient(), "tools/call", 100);
    client.call_tool(TOOL, &Map::new()).await.unwrap();
    assert_eq!(server.count("tools/call"), 1);
    let seen = server.seen.lock();
    let call = seen.iter().find(|s| s.method() == "tools/call").unwrap();
    assert!(call.timeouts.read >= Duration::from_secs(100));
    assert_eq!(call.timeouts.connect, Duration::from_secs(5));
}

#[tokio::test]
async fn a_tool_slower_than_its_deadline_is_given_up_at_the_deadline_once() {
    let (client, server, clock) = slow(patient(), "tools/call", 500);
    let started = clock.now();
    let e = client.call_tool(TOOL, &Map::new()).await.unwrap_err();
    assert_eq!(e.kind, Kind::NoAnswer);
    assert!(e.message.contains("within 120 seconds"), "{}", e.message);
    assert!(clock.now() - started <= Duration::from_secs(120));
    assert_eq!(server.count("tools/call"), 1);
}

/// However long a tool call may take, a listing and a session start are
/// given up at the read timeout and never past 25 seconds.
#[tokio::test]
async fn a_listing_and_a_session_start_still_give_up_at_the_read_timeout() {
    for method in ["tools/list", "initialize"] {
        let mut s = patient();
        s.max_retries = 3;
        let (client, server, clock) = slow(s, method, 30);
        let started = clock.now();
        let e = client.call_tool(TOOL, &Map::new()).await.err();
        let e = match method {
            "initialize" => e.unwrap(),
            _ => client.list_tools(false).await.unwrap_err(),
        };
        assert_eq!(e.kind, Kind::TimedOut);
        assert!(clock.now() - started <= Duration::from_secs(25));
        assert_eq!(server.count(method), 2);
        let calls = usize::from(method == "tools/list");
        assert_eq!(server.count("tools/call"), calls);
    }
}

#[tokio::test]
async fn a_tool_call_without_an_answer_never_pauses_the_server() {
    let mut s = spec("demo_eod");
    s.breaker_threshold = 1;
    let (client, server, _) = client_for(s);
    server.on("tools/call", failing(3, silence));
    for _ in 0..3 {
        let e = client.call_tool(TOOL, &Map::new()).await.unwrap_err();
        assert_eq!(e.kind, Kind::NoAnswer);
    }
    assert_eq!(server.count("tools/call"), 3);
    assert_eq!(client.breaker(), (0, false, Duration::ZERO));
}

#[tokio::test]
async fn a_failed_connection_or_a_5xx_on_a_tool_call_still_counts() {
    let failures: [fn() -> Result<Reply, Failure>; 2] = [
        || Err(refused_connection()),
        || Ok(reply_raw(502, &[], "Bad Gateway")),
    ];
    for fail in failures {
        let mut s = spec("demo_eod");
        s.breaker_threshold = 1;
        let (client, server, _) = client_for(s);
        server.on("tools/call", failing(2, fail));
        let first = client.call_tool(TOOL, &Map::new()).await.unwrap_err();
        assert_eq!(first.code(), "unavailable");
        let next = client.call_tool(TOOL, &Map::new()).await.unwrap_err();
        assert_eq!(next.code(), "paused");
    }
}

/// A server that let a listing run out is paused at once, so the next turn
/// does not wait again; the call that then tries it frees its turn when the
/// server is only slow.
#[tokio::test]
async fn a_silent_listing_pauses_at_once_and_a_slow_trial_leaves_the_next_to_test() {
    let (client, server, clock) = client_for(spec("demo_eod"));
    server.on("tools/list", failing(2, silence));
    server.on("tools/call", failing(1, silence));
    let e = client.list_tools(false).await.unwrap_err();
    assert_eq!(e.kind, Kind::TimedOut);
    assert!(client.breaker().1, "one silence pauses the server");
    clock.advance(Duration::from_secs(61));
    let e = client.call_tool(TOOL, &Map::new()).await.unwrap_err();
    assert_eq!(e.kind, Kind::NoAnswer);
    client.call_tool(TOOL, &Map::new()).await.unwrap();
    assert!(!client.breaker().1);
}

#[tokio::test]
async fn a_redirect_is_a_refusal_with_its_own_sentence() {
    let mut s = spec("demo_eod");
    s.breaker_threshold = 1;
    let (client, server, _) = client_for(s);
    server.on(
        "initialize",
        respond(|_, _| {
            Ok(reply_raw(
                307,
                &[("location", "https://example.invalid/")],
                "",
            ))
        }),
    );
    let e = client.list_tools(false).await.unwrap_err();
    assert_eq!(
        (e.code(), server.count("initialize")),
        ("protocol_error", 1)
    );
    assert!(e.message.contains("different address"), "{}", e.message);
    assert_trader_safe(&e.message);
    assert!(client.breaker().1);
}
