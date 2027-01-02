//! A local fake Firstock for this adapter's tests.

use super::FirstockBroker;
use crate::brokers::common::ratelimit::Pacer;
use crate::brokers::common::symbols::{SymToken, SymbolResolver};
use crate::brokers::types::AuthToken;
use axum::body::Bytes;
use axum::http::{StatusCode, Uri};
use axum::response::{IntoResponse, Response};
use parking_lot::Mutex;
use serde_json::Value;
use std::sync::Arc;
use std::time::Duration;

/// Answers a request, given its path without the leading slash and its body.
type Answer = dyn Fn(&str, &Value) -> Reply + Send + Sync;

#[derive(Debug, Clone)]
pub(super) enum Reply {
    Json(u16, Value),
    Text(u16, &'static str),
    /// Headers, then the connection breaks inside the body: the request was
    /// sent and its answer lost.
    Cut,
}

impl Reply {
    fn respond(self) -> Response {
        let status = |code| StatusCode::from_u16(code).unwrap();
        match self {
            Reply::Json(code, v) => (status(code), v.to_string()).into_response(),
            Reply::Text(code, text) => (status(code), text).into_response(),
            Reply::Cut => {
                let broken = futures_util::stream::once(async {
                    Err::<Bytes, std::io::Error>(std::io::Error::other("connection cut"))
                });
                axum::body::Body::from_stream(broken).into_response()
            }
        }
    }
}

pub(super) struct Fake {
    pub base: String,
    seen: Arc<Mutex<Vec<(String, Value)>>>,
    task: tokio::task::JoinHandle<()>,
}

impl Drop for Fake {
    fn drop(&mut self) {
        self.task.abort();
    }
}

impl Fake {
    pub async fn start(answer: impl Fn(&str, &Value) -> Reply + Send + Sync + 'static) -> Self {
        let answer: Arc<Answer> = Arc::new(answer);
        let seen: Arc<Mutex<Vec<(String, Value)>>> = Arc::default();
        let log = seen.clone();
        let app = axum::Router::new().fallback(move |uri: Uri, body: Bytes| {
            let (answer, log) = (answer.clone(), log.clone());
            async move {
                let path = uri.path().trim_start_matches('/').to_string();
                let body = serde_json::from_slice(&body).unwrap_or(Value::Null);
                let reply = answer(&path, &body);
                log.lock().push((path, body));
                reply.respond()
            }
        });
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let task = tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });
        Self { base, seen, task }
    }

    /// The bodies sent to `path`, in order.
    pub fn sent(&self, path: &str) -> Vec<Value> {
        let seen = self.seen.lock();
        let to = seen.iter().filter(|(p, _)| p == path);
        to.map(|(_, body)| body.clone()).collect()
    }

    /// An adapter on this fake with `rows` as its master, its requests not
    /// spaced out.
    pub fn broker(&self, rows: Vec<SymToken>) -> FirstockBroker {
        let symbols = SymbolResolver::new();
        symbols.load(rows);
        let mut b = FirstockBroker::with_urls(symbols, &self.base, "ws://127.0.0.1:1");
        b.quote_pacer = Pacer::with_interval(Duration::ZERO);
        b.history_pacer = Pacer::with_interval(Duration::ZERO);
        b
    }
}

pub(super) fn auth() -> AuthToken {
    AuthToken::new("AB1234:::jkey-abc")
}

/// A master row: the exchange, the OpenAlgo symbol, Firstock's, the token.
pub(super) fn row(exchange: &str, symbol: &str, brsymbol: &str, token: &str) -> SymToken {
    SymToken {
        symbol: symbol.into(),
        brsymbol: brsymbol.into(),
        exchange: exchange.into(),
        brexchange: exchange.trim_end_matches("_INDEX").into(),
        token: token.into(),
        name: String::new(),
        expiry: String::new(),
        strike: 0.0,
        lot_size: 1,
        instrument_type: "EQ".into(),
        tick_size: 0.05,
    }
}
