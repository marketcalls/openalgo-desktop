//! Where the browser comes back to after OpenAI's page: a small listener on
//! this computer that lives for one sign-in.
//!
//! It is bound to 127.0.0.1 on a port the system picks, and answers only
//! `GET /auth/callback` with this sign-in's state and its own address as the
//! `Host`, so neither a page of another website (DNS rebinding) nor a stale
//! tab can finish a sign-in. The first valid callback ends it; dropping it
//! closes the port. A program that took the port anyway would get a code it
//! cannot use: the PKCE verifier never leaves this process.
//!
//! Nothing here is logged but the fact of a failure: the address the browser
//! asks for carries the code.

use super::words::{self, Refused};
use crate::security::Secret;
use futures_util::stream::{FuturesUnordered, StreamExt};
use std::time::Duration;
use subtle::ConstantTimeEq;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};

const PATH: &str = "/auth/callback";
/// How long one connection may take to send its request and take its page.
const CONNECTION_TIME: Duration = Duration::from_secs(5);
const MAX_HEAD: usize = 8192;
const MAX_PARAMETERS: usize = 32;
/// Connections read at once. A browser opens spare ones that send nothing,
/// and one of those must not hold the real request back.
const MAX_CONNECTIONS: usize = 8;

/// What OpenAI sent back with the browser.
pub struct Callback {
    pub code: Option<Secret>,
    pub client_id: Option<String>,
    pub scope: Option<String>,
    /// The trader said no, or OpenAI refused.
    pub denied: bool,
}

pub struct Listener {
    socket: TcpListener,
    port: u16,
}

enum Verdict {
    Valid(Callback),
    Invalid(Status),
}

#[derive(Clone, Copy)]
enum Status {
    Ok,
    BadRequest,
    NotFound,
    MethodNotAllowed,
}

impl Status {
    fn line(self) -> &'static str {
        match self {
            Status::Ok => "200 OK",
            Status::BadRequest => "400 Bad Request",
            Status::NotFound => "404 Not Found",
            Status::MethodNotAllowed => "405 Method Not Allowed",
        }
    }
}

impl Listener {
    pub async fn open() -> Result<Listener, Refused> {
        let opened = async {
            let socket = TcpListener::bind(("127.0.0.1", 0)).await?;
            let port = socket.local_addr()?.port();
            std::io::Result::Ok(Listener { socket, port })
        };
        opened.await.map_err(|e| {
            tracing::error!("The ChatGPT sign-in could not open a local port: {}", e);
            words::LISTENER_FAILED
        })
    }

    pub fn redirect_uri(&self) -> String {
        format!("http://127.0.0.1:{}{}", self.port, PATH)
    }

    /// Wait for the browser. Every request that is not this sign-in's gets a
    /// plain page and the wait goes on; the caller bounds the whole of it.
    pub async fn wait(self, state: &Secret) -> Callback {
        let host = format!("127.0.0.1:{}", self.port);
        let mut open = FuturesUnordered::new();
        loop {
            tokio::select! {
                Some(done) = open.next(), if !open.is_empty() => {
                    let Some((stream, verdict)) = done else { continue };
                    if let Some(callback) = answer(stream, verdict).await {
                        return callback;
                    }
                }
                accepted = self.socket.accept(), if open.len() < MAX_CONNECTIONS => {
                    match accepted {
                        Ok((stream, _)) => open.push(judge(stream, &host, state)),
                        // Out of descriptors, say: wait rather than spin.
                        Err(_) => tokio::time::sleep(Duration::from_millis(100)).await,
                    }
                }
            }
        }
    }
}

/// Read one request and decide what it is; `None` when it never came.
async fn judge(mut stream: TcpStream, host: &str, state: &Secret) -> Option<(TcpStream, Verdict)> {
    let head = tokio::time::timeout(CONNECTION_TIME, read_head(&mut stream))
        .await
        .ok()??;
    let verdict = match parse(&head, host, state) {
        Ok(callback) => Verdict::Valid(callback),
        Err(status) => Verdict::Invalid(status),
    };
    Some((stream, verdict))
}

/// The request up to its blank line, or `None` when it is longer than a
/// browser's would be or the connection ended first.
async fn read_head(stream: &mut TcpStream) -> Option<zeroize::Zeroizing<Vec<u8>>> {
    let mut head = zeroize::Zeroizing::new(Vec::with_capacity(MAX_HEAD));
    let mut chunk = zeroize::Zeroizing::new([0u8; 2048]);
    loop {
        let n = stream.read(&mut chunk[..]).await.ok()?;
        if n == 0 {
            return None;
        }
        head.extend_from_slice(&chunk[..n]);
        if let Some(end) = head.windows(4).position(|w| w == b"\r\n\r\n") {
            head.truncate(end);
            return Some(head);
        }
        if head.len() > MAX_HEAD {
            return None;
        }
    }
}

fn parse(head: &[u8], host: &str, state: &Secret) -> Result<Callback, Status> {
    let text = std::str::from_utf8(head)
        .ok()
        .filter(|t| t.is_ascii())
        .ok_or(Status::BadRequest)?;
    let mut lines = text.split("\r\n");
    let request: Vec<&str> = lines.next().unwrap_or_default().split(' ').collect();
    let [method, target, version] = request[..] else {
        return Err(Status::BadRequest);
    };
    if !version.starts_with("HTTP/1.") {
        return Err(Status::BadRequest);
    }
    if method != "GET" {
        return Err(Status::MethodNotAllowed);
    }
    let mut hosts = Vec::new();
    for line in lines {
        let (name, value) = line.split_once(':').ok_or(Status::BadRequest)?;
        if name.is_empty() || name != name.trim() {
            return Err(Status::BadRequest);
        }
        if name.eq_ignore_ascii_case("host") {
            hosts.push(value.trim());
        }
    }
    if hosts != [host] {
        return Err(Status::BadRequest);
    }
    let (path, query) = target.split_once('?').unwrap_or((target, ""));
    if path != PATH {
        return Err(Status::NotFound);
    }
    parameters(query, state).ok_or(Status::BadRequest)
}

/// The callback's parameters, when they carry this sign-in's state and none
/// is given twice (two codes, or two states, are somebody's doing).
fn parameters(query: &str, state: &Secret) -> Option<Callback> {
    let parts: Vec<&str> = query.split('&').collect();
    if parts.len() > MAX_PARAMETERS || parts.iter().any(|p| !p.contains('=')) {
        return None;
    }
    let mut seen = std::collections::HashMap::new();
    for (name, value) in url::form_urlencoded::parse(query.as_bytes()) {
        if seen.insert(name.into_owned(), Secret::new(value)).is_some() {
            return None;
        }
    }
    let given = seen.remove("state")?;
    if !bool::from(given.expose().as_bytes().ct_eq(state.expose().as_bytes())) {
        return None;
    }
    let mut text = |name: &str| seen.remove(name).map(|v| v.expose().to_string());
    Some(Callback {
        client_id: text("client_id"),
        scope: text("scope"),
        denied: text("error").is_some(),
        code: seen.remove("code"),
    })
}

/// Send the browser its page; the callback when this was it.
async fn answer(mut stream: TcpStream, verdict: Verdict) -> Option<Callback> {
    let (status, text, callback) = match verdict {
        Verdict::Valid(c) if c.denied => (Status::Ok, words::PAGE_DENIED, Some(c)),
        Verdict::Valid(c) => (Status::Ok, words::PAGE_FINISHING, Some(c)),
        Verdict::Invalid(status) => (status, words::PAGE_INVALID, None),
    };
    let page = format!(
        "<!DOCTYPE html><html lang=\"en\"><head><meta charset=\"utf-8\"><title>OpenAlgo</title></head><body><p>{}</p></body></html>",
        text
    );
    let reply = format!(
        "HTTP/1.1 {}\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nCache-Control: no-store\r\nReferrer-Policy: no-referrer\r\nX-Content-Type-Options: nosniff\r\nContent-Security-Policy: default-src 'none'\r\nConnection: close\r\n\r\n{}",
        status.line(),
        page.len(),
        page
    );
    let sent = tokio::time::timeout(CONNECTION_TIME, async {
        stream.write_all(reply.as_bytes()).await?;
        stream.shutdown().await
    });
    if !matches!(sent.await, Ok(Ok(()))) {
        tracing::debug!("The browser left before the ChatGPT sign-in page was sent");
    }
    callback
}
