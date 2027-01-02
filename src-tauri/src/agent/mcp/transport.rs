//! Where an external data request goes out (the web's `_shared_post`), and
//! the clock the breaker and the caches read.
//!
//! [`HttpTransport`] is the Agent's own HTTP client rules
//! (`run::client::client_rules`: rustls on ring, no redirect followed, names
//! resolved through the guarded resolver that never hands out a link-local
//! address) with the server's connect timeout; each request carries its own
//! limit for a read and is bounded by what is left of its call's deadline.
//! One per connector, built when it is first used. No OpenAlgo key or
//! broker credential is ever sent: a connector gets only the headers saved
//! for it.

use super::wire::Reply;
use async_trait::async_trait;
use std::collections::HashMap;
use std::time::{Duration, Instant};

/// The most characters of a reply this client reads (the web's
/// `MAX_RESPONSE_CHARS`): an answer larger than this is not something the
/// toolkit could hand the model anyway.
pub const MAX_RESPONSE_CHARS: usize = 2_000_000;

/// A monotonic clock (a test moves its own by hand).
pub trait Clock: Send + Sync {
    /// Time since an arbitrary start.
    fn now(&self) -> Duration;
}

/// The process's monotonic clock.
pub struct SystemClock(Instant);

impl Default for SystemClock {
    fn default() -> Self {
        SystemClock(Instant::now())
    }
}

impl Clock for SystemClock {
    fn now(&self) -> Duration {
        self.0.elapsed()
    }
}

/// One attempt's limits: connecting, each read, and the whole request.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Timeouts {
    pub connect: Duration,
    pub read: Duration,
    pub total: Duration,
}

/// Why no reply came back. The first is the only one after which the server
/// has provably not received the request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Failure {
    /// Never left this computer: a refused connection, a failed lookup or
    /// handshake, or (`timed_out`) a connection that took too long.
    NotSent { timed_out: bool, detail: String },
    /// No answer within a limit.
    TimedOut(String),
    /// The connection failed after the request may have gone out.
    Unreachable(String),
}

impl Failure {
    /// A request that could not even be written.
    fn unsendable(detail: &str) -> Failure {
        Failure::NotSent {
            timed_out: false,
            detail: detail.into(),
        }
    }
}

/// One header of a request. A `secret` value is marked for the HTTP client,
/// which then leaves it out of anything it prints.
#[derive(Clone, Copy)]
pub struct Header<'a> {
    pub name: &'a str,
    pub value: &'a str,
    pub secret: bool,
}

/// One POST of one JSON-RPC message.
#[async_trait]
pub trait Transport: Send + Sync {
    async fn post(
        &self,
        url: &str,
        headers: &[Header<'_>],
        body: Vec<u8>,
        timeouts: Timeouts,
    ) -> Result<Reply, Failure>;
}

/// The real transport, on the Agent's HTTP client rules.
pub struct HttpTransport {
    client: reqwest_agent::Client,
}

impl HttpTransport {
    /// A client for one server, with its connect timeout.
    pub fn new(connect: Duration) -> Result<HttpTransport, String> {
        let client = crate::agent::run::client::client_rules(
            crate::agent::providers::egress::GuardedResolver::system(),
        )?
        .connect_timeout(connect)
        .pool_idle_timeout(Duration::from_secs(90))
        .build()
        .map_err(|e| format!("The external data client could not be built: {}", e))?;
        Ok(HttpTransport { client })
    }
}

fn failure(e: &reqwest_agent::Error) -> Failure {
    if e.is_connect() {
        return Failure::NotSent {
            timed_out: e.is_timeout(),
            detail: "connect error".into(),
        };
    }
    if e.is_timeout() {
        Failure::TimedOut("timeout".into())
    } else {
        Failure::Unreachable("transport error".into())
    }
}

/// `step` within `limit`; past it the request has gone out unanswered.
async fn within<T>(
    limit: Duration,
    step: impl std::future::Future<Output = Result<T, reqwest_agent::Error>>,
) -> Result<T, Failure> {
    match tokio::time::timeout(limit, step).await {
        Ok(done) => done.map_err(|e| failure(&e)),
        Err(_) => Err(Failure::TimedOut("read timeout".into())),
    }
}

#[async_trait]
impl Transport for HttpTransport {
    async fn post(
        &self,
        url: &str,
        headers: &[Header<'_>],
        body: Vec<u8>,
        timeouts: Timeouts,
    ) -> Result<Reply, Failure> {
        let mut request = self.client.post(url).timeout(timeouts.total).body(body);
        for header in headers {
            let mut value = reqwest_agent::header::HeaderValue::from_str(header.value)
                .map_err(|_| Failure::unsendable("a header value cannot be sent"))?;
            value.set_sensitive(header.secret);
            request = request.header(header.name, value);
        }
        // A connection that is not made ends at the shorter connect timeout,
        // as not sent; what this limit ends may have gone out.
        let mut response = within(timeouts.read, request.send()).await?;
        let status = response.status().as_u16();
        let headers: HashMap<String, String> = response
            .headers()
            .iter()
            .filter_map(|(k, v)| Some((k.as_str().to_lowercase(), v.to_str().ok()?.to_string())))
            .collect();
        // Read at most what the longest usable answer could take in UTF-8,
        // so a server cannot make the app hold an unbounded body.
        let cap = MAX_RESPONSE_CHARS * 4;
        let mut bytes: Vec<u8> = Vec::new();
        let mut oversized = false;
        while let Some(chunk) = within(timeouts.read, response.chunk()).await? {
            bytes.extend_from_slice(&chunk);
            if bytes.len() > cap {
                oversized = true;
                break;
            }
        }
        Ok(Reply {
            status,
            headers,
            text: String::from_utf8_lossy(&bytes).into_owned(),
            oversized,
        })
    }
}
