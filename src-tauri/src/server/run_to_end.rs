//! Every request runs to its end, whether or not its caller waits for it.
//!
//! The HTTP library drops a handler as soon as its caller closes the
//! connection (a page reloaded, a phone off the network, a client with a
//! short timeout, a proxy that passes the disconnect on). Dropped while an
//! order was at the broker, the order was placed and never recorded: a
//! strategy leg without its stop loss, a stop that sent no exit, a kill
//! switch that locked the webhook and stopped nothing. OpenAlgo web runs
//! every request to its end; so does this layer, for every route, so no
//! handler has to remember it.
//!
//! The work runs in a task the app owns (`AppState::spawn`) and the
//! connection waits for its answer. A caller that leaves ends the wait,
//! never the work; the answer is then dropped with its body, so an export
//! or an event stream still ends with its reader. A caller that leaves
//! while it is still sending leaves nothing half-done: its body ends in an
//! error, and every handler refuses it.
//!
//! Left out ([`ends_with_its_caller`]): the live updates (`/socket.io`),
//! whose long poll and WebSocket are the caller's connection, and `HEAD`
//! and `OPTIONS`, which change nothing.

use super::envelope;
use crate::device_auth::reply::machine_refusal;
use crate::state::AppState;
use axum::{
    extract::{Request, State},
    http::{Method, StatusCode},
    middleware::Next,
    response::Response,
};
use futures_util::FutureExt;
use std::panic::AssertUnwindSafe;
use std::sync::Arc;
use std::time::Duration;
use tokio_util::task::{task_tracker::TaskTrackerToken, TaskTracker};
use tracing::Instrument;

/// The longest a quit waits for requests on their way: a turn at the
/// broker's pacer (10 s) and a slow answer after it, as for OpenScript's
/// batches (`trading::runner::batches`). With the server's own 5 s before
/// it and the services' stop after it, a server's stop stays inside the
/// 35 s it has (`headless::serve::STOP_WITHIN`). An order still unanswered
/// then is looked for at the next start (`strategy::recovery`).
const FINISH_WITHIN: Duration = Duration::from_secs(20);

/// What a caller is told when its request failed half-way or was ended by
/// a quit: it may have reached the broker, so it is never told to simply
/// send it again.
const FAILED: &str = "OpenAlgo could not finish this request. If it was for an order, check the \
                      order book before sending it again.";
const ENDED: &str = "OpenAlgo stopped before this request was finished. If it was for an order, \
                     check the order book before sending it again.";

/// The requests being worked on that may change something, which a quit
/// waits for (`AppState::shutdown`).
#[derive(Default)]
pub struct Requests(TaskTracker);

impl Requests {
    /// Count one piece of work until the token is dropped.
    pub(crate) fn count(&self) -> TaskTrackerToken {
        self.0.token()
    }

    /// Wait for them, at most [`FINISH_WITHIN`]; at once when there are
    /// none.
    pub(crate) async fn finish(&self) {
        self.0.close();
        if tokio::time::timeout(FINISH_WITHIN, self.0.wait())
            .await
            .is_err()
        {
            tracing::warn!(
                "{} request(s) still running after {:?} at shutdown; they are ended",
                self.0.len(),
                FINISH_WITHIN
            );
        }
        self.0.reopen();
    }
}

/// The requests that end with their caller, as every request did.
fn ends_with_its_caller(method: &Method, path: &str) -> bool {
    method == Method::HEAD
        || method == Method::OPTIONS
        || path == "/socket.io"
        || path.starts_with("/socket.io/")
}

/// Run the rest of the stack in a task of the app's and answer with its
/// response.
///
/// A quit waits for every request that may change something, and not for a
/// `GET`, which only reads: a page's long poll or a slow report would hold
/// the quit up for nothing.
pub(super) async fn layer(State(ctx): State<Arc<AppState>>, req: Request, next: Next) -> Response {
    if ends_with_its_caller(req.method(), req.uri().path()) {
        return next.run(req).await;
    }
    let counted = (req.method() != Method::GET).then(|| ctx.requests.count());
    let path = req.uri().path().to_string();
    let (tx, rx) = tokio::sync::oneshot::channel();
    let work = async move {
        let answer = AssertUnwindSafe(next.run(req)).catch_unwind().await;
        let answer = answer.unwrap_or_else(|_| failed(&path));
        if tx.send(answer).is_err() {
            tracing::debug!("A request was finished after its caller had left");
        }
        drop(counted);
    };
    ctx.spawn(work.instrument(tracing::Span::current()));
    rx.await.unwrap_or_else(|_| ended())
}

/// The answer to a request whose handler panicked. The released builds end
/// the whole app on a panic (`panic = "abort"`), so this is for the
/// development and test builds.
fn failed(path: &str) -> Response {
    tracing::error!(
        "The handler of {} failed",
        crate::services::monitor::loggable_path(path)
    );
    let status = StatusCode::INTERNAL_SERVER_ERROR;
    machine_refusal(path, status).unwrap_or_else(|| envelope::error(status, FAILED))
}

/// The answer to a request a quit ended before it was finished.
pub(super) fn ended() -> Response {
    envelope::error(StatusCode::SERVICE_UNAVAILABLE, ENDED)
}

#[cfg(test)]
mod tests;
