//! A request that may only ever reach the sandbox, whatever analyzer mode
//! says: what an Agent bot that trades in the sandbox sends while OpenAlgo
//! is Live (the web's `settings_db.paper_trading`, openalgo#2687).
//!
//! The destination is decided once, where the run is built, and travels with
//! the request: the caller marks its in-process `/api/v1` request
//! ([`SandboxOnly`]), `mcp::dispatch::run_as` runs the handlers inside
//! [`within`], and the one reader every order and account path routes by
//! (`services::core::analyze_mode`, `order_service::Route::analyze`) answers
//! "sandbox" there. Nothing of such a request is queued for the Action
//! Center: an order waiting there is sent by the platform's mode when the
//! trader approves it, which may be Live (the web queues it).
//!
//! Security invariant: only the endpoints of [`ENDPOINTS`] may be called
//! with the mark. Each either routes by that reader or never touches the
//! account; any other (the analyzer switch, a strategy's start, an alert)
//! is not sent.

use std::future::Future;

/// On a request's extensions: run it as sandbox only. Only this process can
/// put it there, as with `order_service::ClosesPosition`.
#[derive(Debug, Clone, Copy)]
pub(crate) struct SandboxOnly;

tokio::task_local! {
    static WITHIN: ();
}

/// Run `work`, as sandbox only when `on`. Work it spawns is outside: a
/// service an endpoint of [`ENDPOINTS`] runs reads the destination in the
/// request's own task and passes it on.
pub(crate) async fn within<F: Future>(on: bool, work: F) -> F::Output {
    if on {
        WITHIN.scope((), work).await
    } else {
        work.await
    }
}

/// Whether the work in hand may only reach the sandbox.
pub(crate) fn applies() -> bool {
    WITHIN.try_with(|_| ()).is_ok()
}

/// What a sandbox-only request may call, after `/api/v1/`.
const ENDPOINTS: &[&str] = &[
    // Orders and GTT orders: the sandbox's.
    "placeorder",
    "placesmartorder",
    "modifyorder",
    "cancelorder",
    "cancelallorder",
    "closeposition",
    "basketorder",
    "splitorder",
    "optionsorder",
    "optionsmultiorder",
    "placegttorder",
    "modifygttorder",
    "cancelgttorder",
    "gttorderbook",
    // The account: the sandbox's.
    "funds",
    "orderbook",
    "tradebook",
    "positionbook",
    "holdings",
    "orderstatus",
    "openposition",
    "pnl/symbols",
    // Market data and symbols: no account is read.
    "ping",
    "quotes",
    "multiquotes",
    "depth",
    "history",
    "intervals",
    "symbol",
    "search",
    "expiry",
    "instruments",
    "optionsymbol",
    "optionchain",
    "syntheticfuture",
    "optiongreeks",
    "multioptiongreeks",
    "market/holidays",
    "market/timings",
];

/// Whether a sandbox-only request may go to `path`.
pub(crate) fn may_call(path: &str) -> bool {
    path.strip_prefix("/api/v1/")
        .is_some_and(|endpoint| ENDPOINTS.contains(&endpoint))
}

#[cfg(test)]
mod tests;
