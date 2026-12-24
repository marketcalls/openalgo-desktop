//! The broker's own word that a session has ended (web openalgo#2682,
//! `utils/httpx_client.py::watch_for_refused_token`).
//!
//! A stored session is ended only when the broker says it is over. An
//! adapter answers `AppError::Auth` for more than that: a session it could
//! not build, an address the broker does not know, a sign-in that failed;
//! and a timeout, a rate limit or an outage says nothing about the session.
//! So an adapter marks the one answer that does, at the place that reads the
//! code its broker documents for it: `by_broker(session_expired())`. The
//! error is the same with and without the mark; only [`watching`] reads it,
//! and a check in which the broker also answered 5xx or 429 is no refusal.
//!
//! An adapter that marks nothing errs on the safe side: its sessions are
//! asked again at the next sign-in. `docs/architecture.md` lists which mark
//! what.

use crate::error::AppError;
use std::cell::Cell;
use std::future::Future;

#[derive(Default)]
struct Watch {
    refused: Cell<bool>,
    /// A 5xx or a 429 was answered inside the watch.
    undecided: Cell<bool>,
}

tokio::task_local! {
    static WATCH: Watch;
}

/// Run `fut`; with its answer, whether the broker refused the session in it.
pub(crate) async fn watching<F: Future>(fut: F) -> (F::Output, bool) {
    WATCH
        .scope(Watch::default(), async {
            let out = fut.await;
            let refused = WATCH.with(|w| w.refused.get() && !w.undecided.get());
            (out, refused)
        })
        .await
}

/// `e`, from an answer in which the broker said, with the code it documents
/// for it, that the session sent has ended.
pub(crate) fn by_broker(e: AppError) -> AppError {
    let _ = WATCH.try_with(|w| w.refused.set(true));
    e
}

/// The broker answered 5xx or 429 (`http::read_json`,
/// `outcome::note_server_error`).
pub(crate) fn note_undecided() {
    let _ = WATCH.try_with(|w| w.undecided.set(true));
}

#[cfg(test)]
mod tests;
