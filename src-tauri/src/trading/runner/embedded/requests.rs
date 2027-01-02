//! A run's requests to its own channel, answered in process.
//!
//! The run's `fetch` builds a request and hands it to the page routes'
//! router with `tower::ServiceExt::oneshot`, marked as the runner's own call
//! ([`InProcessRunnerCall`]), as `mcp::dispatch` hands a tool's request to
//! `/api/v1`. No socket, no port: the run's token never appears in a command
//! line, a URL a log could record or a network packet. The handlers, their
//! answers and the runner behind them are the desktop page's, unchanged.

use crate::server::routes::openscript_runner::{InProcessRunnerCall, TOKEN_HEADER};
use axum::body::Body;
use axum::http::{header, Method, Request};
use axum::Router;
use http_body_util::{BodyExt, Limited};
use tokio::runtime::Handle;
use tokio::task::JoinHandle;
use tower::ServiceExt;

/// The largest answer a run reads (its history is the largest).
const MAX_ANSWER_BYTES: usize = 64 * 1024 * 1024;

/// One request from a run.
pub(super) struct PageCall {
    pub method: String,
    pub path: String,
    pub token: String,
    pub body: Option<String>,
}

/// What came back: the status and the body, or `None` when no answer could
/// be read (the run treats it as no answer, never as a refusal).
pub(super) type PageAnswer = Option<(u16, String)>;

/// One run's way to its channel.
#[derive(Clone)]
pub(super) struct PageChannel {
    router: Router,
    runtime: Handle,
    /// `/openscript/runner/host/<run>/` for a live run (`super::role`): the
    /// only paths it may ask.
    prefix: String,
}

impl PageChannel {
    /// `prefix` is where this run's own paths begin.
    pub(super) fn new(router: Router, runtime: Handle, prefix: String) -> Self {
        Self {
            router,
            runtime,
            prefix,
        }
    }

    /// The path every request of this run starts with.
    pub(super) fn prefix(&self) -> &str {
        &self.prefix
    }

    /// Send `call` on the app's runtime; `deliver` gets the answer. The
    /// task is the caller's to keep and abort.
    pub(super) fn send(
        &self,
        call: PageCall,
        deliver: impl FnOnce(PageAnswer) + Send + 'static,
    ) -> JoinHandle<()> {
        let router = self.router.clone();
        let request = self.request(call);
        self.runtime.spawn(async move {
            let answer = match request {
                Some(req) => answer(router, req).await,
                // A path that is not this run's own: refused here, as the
                // routes would refuse another run's token.
                None => Some((
                    403,
                    r#"{"status":"error","message":"This strategy page is not running any more."}"#
                        .to_string(),
                )),
            };
            deliver(answer);
        })
    }

    fn request(&self, call: PageCall) -> Option<Request<Body>> {
        if !call.path.starts_with(&self.prefix) {
            return None;
        }
        let method = Method::from_bytes(call.method.as_bytes()).ok()?;
        let mut builder = Request::builder()
            .method(method)
            .uri(&call.path)
            .header(header::ACCEPT, "application/json")
            .header(TOKEN_HEADER, call.token);
        let body = match call.body {
            Some(text) => {
                builder = builder.header(header::CONTENT_TYPE, "application/json");
                Body::from(text)
            }
            None => Body::empty(),
        };
        let mut req = builder.body(body).ok()?;
        req.extensions_mut().insert(InProcessRunnerCall);
        Some(req)
    }
}

async fn answer(router: Router, req: Request<Body>) -> PageAnswer {
    let path = crate::services::monitor::loggable_path(req.uri().path());
    use futures_util::FutureExt;
    // A handler that panics answers nothing, never leaves the run waiting.
    let resp = match std::panic::AssertUnwindSafe(router.oneshot(req))
        .catch_unwind()
        .await
    {
        Ok(Ok(resp)) => resp,
        Ok(Err(never)) => match never {},
        Err(_) => {
            tracing::error!("A strategy's request to {} failed in its handler", path);
            return None;
        }
    };
    let status = resp.status().as_u16();
    match Limited::new(resp.into_body(), MAX_ANSWER_BYTES)
        .collect()
        .await
    {
        Ok(b) => Some((status, String::from_utf8_lossy(&b.to_bytes()).into_owned())),
        Err(e) => {
            tracing::error!("A strategy's answer from {} could not be read: {}", path, e);
            None
        }
    }
}
