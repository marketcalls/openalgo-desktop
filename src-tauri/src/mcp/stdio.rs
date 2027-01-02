//! `openalgo-desktop mcp --url <app>`: the stdio transport.
//!
//! The MCP token comes from the `OPENALGO_MCP_TOKEN` environment variable,
//! which the AI client sets from its own server configuration (the `env`
//! block of `claude_desktop_config.json`, `claude mcp add -e`). It is never
//! a command-line argument, so it does not show in the process list or in
//! shell history, and it is never logged or echoed.
//!
//! An rmcp server over stdin and stdout that forwards `tools/list` and
//! `tools/call` to the running app's `POST /mcp` over loopback (see the
//! module docs of [`crate::mcp`] for why it never opens the data
//! directory). It handles the MCP handshake itself, so a client can start
//! it before the app is open; a call made while the app is closed answers
//! with a message saying so.
//!
//! Nothing but MCP messages is written to stdout; diagnostics go to stderr.

use rmcp::model::{
    CallToolRequestParams, CallToolResponse, CallToolResult, ErrorCode, ErrorData, Implementation,
    ListToolsResult, PaginatedRequestParams, ServerCapabilities, ServerConfig,
};
use rmcp::service::RequestContext;
use rmcp::{RoleServer, ServerHandler, ServiceExt};
use serde_json::{json, Value};
use std::time::Duration;

/// How long the bridge waits for the app's answer (TIME-04). A wait that
/// ends first reports the answer lost although the app is still working.
#[derive(Debug, Clone, Copy)]
struct Waits {
    /// Every request but a long tool call: longer than a tool's own limit
    /// (120 s for an `/api/v1` call), so the app answers first.
    call: Duration,
    /// A research call or `get_instruments`: it may wait for a slot and
    /// then run to its deadline (`research::LONGEST_RUN`).
    long: Duration,
}

impl Default for Waits {
    fn default() -> Self {
        Self {
            call: Duration::from_secs(150),
            long: crate::mcp::research::LONGEST_RUN + Duration::from_secs(10),
        }
    }
}

pub const NOT_RUNNING: &str = concat!(
    crate::product_name!(),
    " is not running, so this request could not be sent. \
Open ",
    crate::product_name!(),
    ", sign in, and try again."
);
pub const BAD_TOKEN: &str = concat!(
    "OpenAlgo did not accept this AI client's token: it was revoked or copied incorrectly. \
Create a new token on the API Key page in ",
    crate::product_name!(),
    " and update this client's configuration."
);
pub const BUSY: &str =
    "OpenAlgo is receiving too many requests from this AI client. Wait a minute and try again.";
/// OpenAlgo Desktop is running and refused the request because nobody is
/// signed in (KEY-01). Nothing was done.
pub const LOCKED: &str = crate::mcp::http::LOCKED_MESSAGE;
/// The request reached OpenAlgo Desktop and its answer was lost (N-03):
/// never "could not be sent".
pub const ANSWER_LOST: &str = concat!(
    crate::product_name!(),
    " received this request, but its answer was lost. If the request placed, \
changed or cancelled an order, it may have taken effect: check the order book (get_order_book) \
before trying again. Do not retry blindly."
);

/// The environment variable that carries the MCP token.
pub const TOKEN_ENV: &str = "OPENALGO_MCP_TOKEN";

pub const USAGE: &str = concat!(
    "Usage: openalgo-desktop mcp [--url http://127.0.0.1:5000]\n\
The token is read from the OPENALGO_MCP_TOKEN environment variable, set in the AI client's \
configuration. Create it on the API Key page in ",
    crate::product_name!(),
    ", which shows the full configuration."
);

/// Shown when the client configuration does not supply the token.
pub const MISSING_TOKEN: &str = concat!(
    crate::product_name!(),
    " could not connect this AI client because no token was given. \
Create a token on the API Key page in ",
    crate::product_name!(),
    ", paste the configuration it shows into this \
AI client (it sets OPENALGO_MCP_TOKEN), then restart the client."
);

/// The forwarding server.
#[derive(Clone)]
pub struct Bridge {
    http: reqwest::Client,
    endpoint: String,
    token: String,
    waits: Waits,
}

/// Why a forwarded request got no JSON-RPC answer.
#[derive(Debug, Clone, PartialEq)]
pub enum Failure {
    /// Trader-facing text (app closed, token refused, too many requests).
    Message(String),
}

impl Bridge {
    pub fn new(base_url: &str, token: &str) -> Result<Self, reqwest::Error> {
        Self::with_waits(base_url, token, Waits::default())
    }

    fn with_waits(base_url: &str, token: &str, waits: Waits) -> Result<Self, reqwest::Error> {
        let http = reqwest::Client::builder()
            .connect_timeout(Duration::from_secs(5))
            .no_proxy()
            .build()?;
        Ok(Self {
            http,
            endpoint: format!("{}/mcp", base_url.trim_end_matches('/')),
            token: token.to_string(),
            waits,
        })
    }

    /// How long to wait for the answer to this request.
    fn wait_for(&self, method: &str, params: &Value) -> Duration {
        let tool = params
            .get("name")
            .and_then(Value::as_str)
            .unwrap_or_default();
        if method == "tools/call" && crate::mcp::research::runs_long(tool) {
            self.waits.long
        } else {
            self.waits.call
        }
    }

    /// One JSON-RPC request to the app; `Ok` carries the JSON-RPC reply.
    pub async fn forward(&self, method: &str, params: Value) -> Result<Value, Failure> {
        let wait = self.wait_for(method, &params);
        let body = json!({"jsonrpc": "2.0", "id": 1, "method": method, "params": params});
        let resp = self
            .http
            .post(&self.endpoint)
            .bearer_auth(&self.token)
            .timeout(wait)
            .json(&body)
            .send()
            .await;
        let resp = match resp {
            Ok(r) => r,
            // Only a connection that never opened proves nothing was sent.
            Err(e) if e.is_connect() || e.is_builder() => {
                tracing::warn!("OpenAlgo Desktop not reachable at {}: {}", self.endpoint, e);
                return Err(Failure::Message(NOT_RUNNING.into()));
            }
            Err(e) => {
                tracing::warn!(
                    "OpenAlgo Desktop's answer to an MCP request was lost: {}",
                    e
                );
                return Err(Failure::Message(ANSWER_LOST.into()));
            }
        };
        let status = resp.status().as_u16();
        let value = match read_capped(resp).await {
            Some(v) => v,
            // Sent, and the answer could not be read.
            None if status == 200 || status >= 500 => {
                return Err(Failure::Message(ANSWER_LOST.into()))
            }
            None => Value::Null,
        };
        match status {
            200 => Ok(value),
            401 => Err(Failure::Message(BAD_TOKEN.into())),
            403 => Err(Failure::Message(
                value
                    .get("error_description")
                    .and_then(Value::as_str)
                    .filter(|s| !s.is_empty())
                    .unwrap_or(BAD_TOKEN)
                    .to_string(),
            )),
            429 => Err(Failure::Message(BUSY.into())),
            // OpenAlgo refused before doing anything because nobody is
            // signed in (KEY-01): say so, never "the answer was lost".
            503 if value.get("error").and_then(Value::as_str)
                == Some(crate::mcp::http::LOCKED_ERROR) =>
            {
                Err(Failure::Message(LOCKED.into()))
            }
            other => {
                // The app answered: the request was sent, and may have run.
                tracing::warn!("OpenAlgo Desktop answered {} to an MCP request", other);
                Err(Failure::Message(ANSWER_LOST.into()))
            }
        }
    }
}

/// Largest reply the bridge reads from the app.
pub const MAX_REPLY_BYTES: usize = 64 * 1024 * 1024;

/// The reply as JSON, read up to [`MAX_REPLY_BYTES`]; `None` when it could
/// not be read whole (cut off, over the limit, not JSON).
pub(crate) async fn read_capped(mut resp: reqwest::Response) -> Option<Value> {
    let mut buf: Vec<u8> = Vec::new();
    loop {
        match resp.chunk().await {
            Ok(Some(c)) => {
                if buf.len() + c.len() > MAX_REPLY_BYTES {
                    tracing::warn!("OpenAlgo Desktop sent an MCP reply over the size limit");
                    return None;
                }
                buf.extend_from_slice(&c);
            }
            Ok(None) => break,
            Err(_) => return None,
        }
    }
    serde_json::from_slice(&buf).ok()
}

fn rpc_error(reply: &Value) -> Option<ErrorData> {
    let e = reply.get("error")?;
    Some(ErrorData::new(
        ErrorCode(e.get("code").and_then(Value::as_i64).unwrap_or(-32603) as i32),
        e.get("message")
            .and_then(Value::as_str)
            .unwrap_or("error")
            .to_string(),
        e.get("data").cloned(),
    ))
}

/// The trader-facing reason of an `order_placement_off` refusal.
fn order_placement_off_reason(reply: &Value) -> Option<String> {
    let e = reply.get("error")?;
    if e.get("message").and_then(Value::as_str) != Some("order_placement_off") {
        return None;
    }
    let reason = e
        .pointer("/data/reason")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .unwrap_or(crate::mcp::http::LOCAL_ORDER_PLACEMENT_OFF_MESSAGE);
    Some(reason.to_string())
}

fn internal(msg: &str) -> ErrorData {
    ErrorData::new(ErrorCode(-32603), msg.to_string(), None)
}

impl ServerHandler for Bridge {
    fn get_info(&self) -> ServerConfig {
        ServerConfig::new(ServerCapabilities::builder().enable_tools().build())
            .with_server_info(Implementation::new("openalgo", env!("CARGO_PKG_VERSION")))
            .with_instructions(super::instructions::instructions())
    }

    async fn list_tools(
        &self,
        _request: Option<PaginatedRequestParams>,
        _context: RequestContext<RoleServer>,
    ) -> Result<ListToolsResult, ErrorData> {
        let reply = match self.forward("tools/list", json!({})).await {
            Ok(r) => r,
            Err(Failure::Message(m)) => return Err(internal(&m)),
        };
        if let Some(e) = rpc_error(&reply) {
            return Err(e);
        }
        let result = reply.get("result").cloned().unwrap_or(json!({"tools": []}));
        serde_json::from_value(result).map_err(|e| {
            tracing::error!("Unreadable tools/list reply: {}", e);
            internal(concat!(
                crate::product_name!(),
                " sent a tool list this client could not read."
            ))
        })
    }

    async fn call_tool(
        &self,
        request: CallToolRequestParams,
        _context: RequestContext<RoleServer>,
    ) -> Result<CallToolResponse, ErrorData> {
        let params =
            json!({"name": request.name, "arguments": request.arguments.unwrap_or_default()});
        let reply = match self.forward("tools/call", params).await {
            Ok(r) => r,
            Err(Failure::Message(m)) => {
                let r: CallToolResult = serde_json::from_value(json!({
                    "content": [{"type": "text", "text": m}],
                    "isError": true,
                }))
                .map_err(|_| internal(NOT_RUNNING))?;
                return Ok(r.into());
            }
        };
        // Order placement off (web #2734): /mcp answers the web's -32000
        // `order_placement_off`, whose reason sits in `error.data`, which
        // most clients do not show. The trader gets the reason as the
        // tool's text, as the bridge gave the refusal before.
        if let Some(reason) = order_placement_off_reason(&reply) {
            let r: CallToolResult = serde_json::from_value(json!({
                "content": [{"type": "text", "text": reason}],
                "isError": true,
            }))
            .map_err(|_| internal(&reason))?;
            return Ok(r.into());
        }
        if let Some(e) = rpc_error(&reply) {
            return Err(e);
        }
        let result = reply.get("result").cloned().unwrap_or(Value::Null);
        let r: CallToolResult = serde_json::from_value(result).map_err(|e| {
            tracing::error!("Unreadable tools/call reply: {}", e);
            internal(concat!(
                crate::product_name!(),
                " sent a reply this client could not read."
            ))
        })?;
        Ok(r.into())
    }
}

/// Serve MCP on `reader` / `writer` until the client closes it.
pub async fn serve<R, W>(bridge: Bridge, reader: R, writer: W) -> Result<(), String>
where
    R: tokio::io::AsyncRead + Send + Unpin + 'static,
    W: tokio::io::AsyncWrite + Send + Unpin + 'static,
{
    let running = bridge
        .serve((reader, writer))
        .await
        .map_err(|e| format!("MCP session did not start: {}", e))?;
    running
        .waiting()
        .await
        .map_err(|e| format!("MCP session ended with an error: {}", e))?;
    Ok(())
}

/// Parsed `mcp` subcommand arguments (the token is never one of them).
#[derive(Debug, Clone, PartialEq)]
pub struct Options {
    pub url: String,
}

/// The app's default address (development port in debug builds).
pub fn default_url() -> String {
    default_url_for(
        std::env::var(crate::config::DEV_PORTS_ENV).ok().as_deref(),
        cfg!(debug_assertions),
    )
}

/// The default address for a value of the development override, read
/// with the app's own parser so the bridge and the app pick the same port.
pub fn default_url_for(dev_override: Option<&str>, debug_build: bool) -> String {
    let port = if crate::config::dev_ports_from(dev_override, debug_build) {
        crate::config::DEV_HTTP_PORT
    } else {
        crate::config::DEFAULT_HTTP_PORT
    };
    format!("http://127.0.0.1:{}", port)
}

/// Refused: the bearer token would cross the network unencrypted.
pub const PLAIN_HTTP_REMOTE: &str = concat!(
    crate::product_name!(),
    " will not send the MCP token to another \
computer over plain http, where anyone on the network could read it. Use an https address \
(for example a tunnel), or http://127.0.0.1 for ",
    crate::product_name!(),
    " on this computer."
);

/// Refused: not a web address the bridge can use.
pub const BAD_URL: &str =
    "The --url address must start with http:// or https://, for example http://127.0.0.1:5000.";

/// The token travels as a bearer header on every request, so plain http is
/// allowed only to this computer; any other host needs https (security
/// review SEC-08). The address is never echoed.
fn check_url(url: &str) -> Result<(), String> {
    let u = url::Url::parse(url).map_err(|_| BAD_URL.to_string())?;
    let loopback = match u.host() {
        Some(url::Host::Ipv4(ip)) => ip.is_loopback(),
        Some(url::Host::Ipv6(ip)) => ip.is_loopback(),
        Some(url::Host::Domain(d)) => d.eq_ignore_ascii_case("localhost"),
        None => return Err(BAD_URL.into()),
    };
    match u.scheme() {
        "https" => Ok(()),
        "http" if loopback => Ok(()),
        "http" => Err(PLAIN_HTTP_REMOTE.into()),
        _ => Err(BAD_URL.into()),
    }
}

/// Parse `--url`. Anything else is refused without echoing its value.
pub fn parse_args(args: &[String]) -> Result<Options, String> {
    let mut url = None;
    let mut it = args.iter();
    while let Some(a) = it.next() {
        let (key, inline) = match a.split_once('=') {
            Some((k, v)) if k.starts_with("--") => (k, Some(v.to_string())),
            _ => (a.as_str(), None),
        };
        match key {
            "--url" => url = inline.or_else(|| it.next().cloned()),
            "-h" | "--help" => return Err(USAGE.into()),
            other if other.starts_with('-') => {
                return Err(format!("Unknown option {}.\n{}", other, USAGE))
            }
            _ => return Err(format!("Unexpected argument.\n{}", USAGE)),
        }
    }
    let url = url.unwrap_or_else(default_url);
    check_url(&url)?;
    Ok(Options { url })
}

/// The token from the environment variable's value; refused when missing.
pub fn token_from(value: Option<String>) -> Result<String, &'static str> {
    value
        .map(|t| t.trim().to_string())
        .filter(|t| !t.is_empty())
        .ok_or(MISSING_TOKEN)
}

/// Entry point of `openalgo-desktop mcp ...` (called from `main` before
/// Tauri starts). Returns the process exit code.
#[allow(
    clippy::print_stderr,
    reason = "messages for the person who ran the command; stdout carries the MCP protocol"
)]
pub fn main(args: &[String]) -> i32 {
    let _ = tracing_subscriber::fmt()
        .with_writer(std::io::stderr)
        .with_env_filter(tracing_subscriber::EnvFilter::new("warn"))
        .try_init();
    let opts = match parse_args(args) {
        Ok(o) => o,
        Err(m) => {
            eprintln!("{}", m);
            return 2;
        }
    };
    let token = match token_from(std::env::var(TOKEN_ENV).ok()) {
        Ok(t) => t,
        Err(m) => {
            eprintln!("{}", m);
            return 2;
        }
    };
    let rt = match tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
    {
        Ok(rt) => rt,
        Err(e) => {
            eprintln!("Could not start: {}", e);
            return 1;
        }
    };
    rt.block_on(async {
        let bridge = match Bridge::new(&opts.url, &token) {
            Ok(b) => b,
            Err(e) => {
                eprintln!("Could not start: {}", e);
                return 1;
            }
        };
        let (stdin, stdout) = rmcp::transport::io::stdio();
        match serve(bridge, stdin, stdout).await {
            Ok(()) => 0,
            Err(e) => {
                eprintln!("{}", e);
                1
            }
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(v: &[&str]) -> Vec<String> {
        v.iter().map(|x| x.to_string()).collect()
    }

    #[test]
    fn arguments_have_no_token_flag() {
        let o = parse_args(&s(&["--url", "http://127.0.0.1:5000"])).unwrap();
        assert_eq!(o.url, "http://127.0.0.1:5000");
        assert_eq!(
            parse_args(&s(&["--url=http://localhost:5500"]))
                .unwrap()
                .url,
            "http://localhost:5500"
        );
        assert_eq!(parse_args(&s(&[])).unwrap().url, default_url());
        // A token on the command line is refused and never echoed.
        for bad in [
            &["--token", "oamcp_secret"][..],
            &["--token=oamcp_secret"],
            &["oamcp_secret"],
        ] {
            let e = parse_args(&s(bad)).unwrap_err();
            assert!(!e.contains("oamcp_secret"), "{}", e);
        }
    }

    /// SEC-08: the bearer token never goes to another computer over plain
    /// http; https anywhere and http to this computer are fine.
    #[test]
    fn plain_http_only_to_this_computer() {
        for remote in [
            "http://192.168.1.5:5000",
            "http://example.com/mcp",
            "http://10.0.0.2",
        ] {
            let e = parse_args(&s(&["--url", remote])).unwrap_err();
            assert_eq!(e, PLAIN_HTTP_REMOTE, "{}", remote);
            assert!(!e.contains(remote));
        }
        for ok in [
            "https://x.ngrok.app",
            "https://192.168.1.5:5000",
            "http://127.0.0.1:5000",
            "http://localhost:5500",
            "http://[::1]:5000",
        ] {
            assert!(parse_args(&s(&["--url", ok])).is_ok(), "{}", ok);
        }
        for bad in ["ftp://127.0.0.1", "127.0.0.1:5000", "not a url"] {
            assert_eq!(
                parse_args(&s(&["--url", bad])).unwrap_err(),
                BAD_URL,
                "{}",
                bad
            );
        }
    }

    /// CFG-04: the bridge reads the development override exactly as the app
    /// does, for every value and build.
    #[test]
    fn the_bridge_and_the_app_pick_the_same_port() {
        for debug in [false, true] {
            for (value, dev_in_release) in [
                (None, false),
                (Some("1"), true),
                (Some("true"), true),
                (Some("TRUE"), true),
                (Some("false"), false),
                (Some("0"), false),
            ] {
                let app_dev = crate::config::dev_ports_from(value, debug);
                assert_eq!(
                    app_dev,
                    debug || dev_in_release,
                    "{:?} debug={}",
                    value,
                    debug
                );
                let port = if app_dev { 5500 } else { 5000 };
                assert_eq!(
                    default_url_for(value, debug),
                    format!("http://127.0.0.1:{}", port),
                    "{:?} debug={}",
                    value,
                    debug
                );
            }
        }
    }

    /// TIME-04: a research call or get_instruments is waited for as long as
    /// it may run; every other request gets the short wait. Scaled down:
    /// the stub app answers after 300 ms, the short wait is 100 ms and the
    /// long one 5 s.
    #[tokio::test]
    async fn a_long_tool_call_is_waited_for_and_a_short_one_is_not() {
        let app = axum::Router::new().route(
            "/mcp",
            axum::routing::post(|| async {
                tokio::time::sleep(Duration::from_millis(300)).await;
                axum::Json(json!({"jsonrpc": "2.0", "id": 1,
                    "result": {"content": [], "isError": false}}))
            }),
        );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let server = tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });
        let waits = Waits {
            call: Duration::from_millis(100),
            long: Duration::from_secs(5),
        };
        let bridge = Bridge::with_waits(&url, "oamcp_test", waits).unwrap();
        for tool in [
            "screen_instruments",
            "calculate_indicator",
            "get_instruments",
        ] {
            let params = json!({"name": tool, "arguments": {}});
            let got = bridge.forward("tools/call", params).await;
            assert!(got.is_ok(), "{}: {:?}", tool, got);
        }
        for (method, params) in [
            ("tools/call", json!({"name": "get_quote", "arguments": {}})),
            ("tools/list", json!({})),
        ] {
            assert_eq!(
                bridge.forward(method, params).await,
                Err(Failure::Message(ANSWER_LOST.into())),
                "{}",
                method
            );
        }
        server.abort();
    }

    #[test]
    fn the_waits_outlast_what_the_app_allows() {
        use crate::mcp::research::{runs_long, RESEARCH_DEADLINE, RESEARCH_TOOLS, SLOT_WAIT};
        let w = Waits::default();
        assert!(w.long > SLOT_WAIT + RESEARCH_DEADLINE);
        assert!(w.call > crate::mcp::dispatch::SDK_TIMEOUT);
        for tool in RESEARCH_TOOLS.iter().chain(["get_instruments"].iter()) {
            assert!(runs_long(tool), "{}", tool);
        }
        assert!(!runs_long("get_quote"));
        assert!(!runs_long("place_order"));
    }

    #[test]
    fn token_comes_from_the_environment_value() {
        assert_eq!(token_from(Some(" oamcp_x ".into())).unwrap(), "oamcp_x");
        assert_eq!(token_from(None).unwrap_err(), MISSING_TOKEN);
        assert_eq!(token_from(Some("  ".into())).unwrap_err(), MISSING_TOKEN);
    }
}
