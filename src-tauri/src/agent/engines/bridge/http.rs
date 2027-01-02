//! The bridge's listener: MCP over HTTP on this computer, for one answer.
//!
//! SECURITY: every program of this computer, and every web page open in a
//! browser on it, can connect to a port here. So before anything of a request
//! is read beyond its head, it has to name exactly this address (a page that
//! points a name of its own at this computer names that), come from no page,
//! and carry the answer's key, compared without telling how much of it was
//! right. A refusal says nothing but its number.

use super::rpc::{self, Said};
use super::{Answer, Asked, LONGEST_MESSAGE};
use crate::security::Secret;
use axum::body::Body;
use axum::http::{header, HeaderMap, Method, Request, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::Json;
use hyper::body::Incoming;
use hyper_util::rt::{TokioIo, TokioTimer};
use serde_json::{Map, Value};
use std::convert::Infallible;
use std::net::Ipv4Addr;
use std::sync::Arc;
use std::time::Duration;
use subtle::ConstantTimeEq;
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{mpsc, oneshot};
use tokio::task::JoinSet;

pub const HERE: Ipv4Addr = Ipv4Addr::LOCALHOST;
pub const PATH: &str = "/mcp";
/// Connections at a time. An engine needs two or three.
const MOST_CONNECTIONS: usize = 16;
/// How long a request may take to arrive, head and body each.
const TO_ARRIVE: Duration = Duration::from_secs(10);

/// The head of a request, and how much of its body is held at a time.
const MOST_HELD: usize = 16 * 1024;

/// What a call hears whose answer has ended, before the turn took it and
/// after.
const NOT_RUN: &str = "This reply has ended, so the tool was not run. Do not call it again.";
const ENDED: &str = "This reply has ended before the tool answered. Do not call it again.";

/// One answer's side of the bridge.
pub struct Host {
    pub address: String,
    pub key: Arc<Secret>,
    /// The answer to `tools/list`.
    pub tools: Value,
    pub calls: mpsc::Sender<Asked>,
}

/// Answer until it is dropped, with every connection there is.
pub async fn serve(listener: TcpListener, host: Arc<Host>) {
    let mut open = JoinSet::new();
    loop {
        tokio::select! {
            Some(_) = open.join_next() => {}
            taken = listener.accept(), if open.len() < MOST_CONNECTIONS => match taken {
                Ok((stream, _)) => {
                    open.spawn(connection(stream, host.clone()));
                }
                Err(e) => {
                    tracing::warn!("An AI engine could not be connected: {}", e);
                    tokio::time::sleep(Duration::from_millis(100)).await;
                }
            }
        }
    }
}

/// One request. Its caller going away ends it, and withdraws what it asked.
async fn connection(stream: TcpStream, host: Arc<Host>) {
    let service = hyper::service::service_fn(move |request| {
        let host = host.clone();
        async move { Ok::<_, Infallible>(host.answer(request).await) }
    });
    let mut builder = hyper::server::conn::http1::Builder::new();
    builder
        .timer(TokioTimer::new())
        .header_read_timeout(TO_ARRIVE)
        .max_buf_size(MOST_HELD)
        .keep_alive(false);
    let served = builder.serve_connection(TokioIo::new(stream), service);
    if let Err(e) = served.await {
        tracing::debug!("An AI engine's connection ended: {}", e);
    }
}

/// The header's value, when it is there once.
fn single<'a>(headers: &'a HeaderMap, name: header::HeaderName) -> Option<&'a [u8]> {
    let mut all = headers.get_all(name).iter();
    let first = all.next()?;
    all.next().is_none().then(|| first.as_bytes())
}

impl Host {
    /// Why a request is not answered, by its head alone.
    fn refusal(&self, request: &Request<Incoming>) -> Option<StatusCode> {
        let headers = request.headers();
        let from_a_page = headers.contains_key(header::ORIGIN)
            || headers
                .keys()
                .any(|name| name.as_str().starts_with("sec-fetch-"));
        if from_a_page || single(headers, header::HOST) != Some(self.address.as_bytes()) {
            return Some(StatusCode::FORBIDDEN);
        }
        let sent = single(headers, header::AUTHORIZATION).unwrap_or_default();
        let key = sent.strip_prefix(b"Bearer ").unwrap_or_default();
        if !bool::from(key.ct_eq(self.key.expose().as_bytes())) {
            return Some(StatusCode::UNAUTHORIZED);
        }
        if request.uri().path() != PATH {
            return Some(StatusCode::NOT_FOUND);
        }
        (request.method() != Method::POST).then_some(StatusCode::METHOD_NOT_ALLOWED)
    }

    async fn answer(&self, request: Request<Incoming>) -> Response {
        if let Some(status) = self.refusal(&request) {
            return status.into_response();
        }
        let body = axum::body::to_bytes(Body::new(request.into_body()), LONGEST_MESSAGE);
        let message = match tokio::time::timeout(TO_ARRIVE, body).await {
            Ok(Ok(message)) => message,
            Ok(Err(_)) => return StatusCode::PAYLOAD_TOO_LARGE.into_response(),
            Err(_) => return StatusCode::REQUEST_TIMEOUT.into_response(),
        };
        match rpc::read(&message) {
            Said::Answered(answer) => Json(answer).into_response(),
            Said::Noted | Said::Withdrawn(_) => StatusCode::ACCEPTED.into_response(),
            Said::List(id) => Json(rpc::result(&id, self.tools.clone())).into_response(),
            Said::Call { id, name, args, .. } => {
                let answer = self.call(name, args).await;
                Json(rpc::answered(&id, &answer)).into_response()
            }
        }
    }

    /// Hand a call to the turn and wait for its answer, as long as it takes.
    async fn call(&self, name: String, args: Map<String, Value>) -> Answer {
        let over = |text: &str| Answer {
            text: text.to_string(),
            failed: true,
        };
        let (answer, answered) = oneshot::channel();
        match self.calls.send(Asked { name, args, answer }).await {
            Ok(()) => answered.await.unwrap_or_else(|_| over(ENDED)),
            Err(_) => over(NOT_RUN),
        }
    }
}
