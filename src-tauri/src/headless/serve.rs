//! `openalgo-server serve`: the desktop app's start-up without the window.
//! The data folder is opened as the desktop opens it (one running copy per
//! folder, an older folder backed up before its migrations, a newer one
//! refused), the listeners are pinned to the command line's addresses, and
//! the same services start (`crate::startup`), with OpenScript live runs on
//! the embedded engine instead of a window. The keys stay locked until
//! the trader signs in. A stop request (SIGTERM or SIGINT) stops the feed,
//! the server and every service, as the desktop does when it quits.

use super::cli::ServeArgs;
use super::refuse;
use crate::db::upgrade::{DataFolderLock, OpenError, Refusal};
use crate::startup::{self, Started};
use crate::state::{AppState, ServerStatus};
use crate::trading::runner::embedded::EmbeddedHost;
use std::io::IsTerminal;
use std::process::ExitCode;
use std::sync::Arc;
use std::time::Duration;

/// How long the services get to stop: inside Docker's 45 s grace period
/// (`stop_grace_period`) and systemd's stop timeout.
const STOP_WITHIN: Duration = Duration::from_secs(40);
/// How long the runtime waits for blocking work still running after the
/// services stopped.
const RUNTIME_DRAIN: Duration = Duration::from_secs(5);

/// The line that says the server has started (the desktop's is
/// "Starting OpenAlgo Desktop", which the binary tests watch for).
const START_LINE: &str = "Starting OpenAlgo server";

pub(super) fn run(args: ServeArgs) -> ExitCode {
    startup::init_logging(false, !std::io::stdout().is_terminal());
    tracing::info!("{} {}", START_LINE, env!("CARGO_PKG_VERSION"));
    let runtime = match tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
    {
        Ok(r) => r,
        Err(e) => {
            tracing::error!("Could not start the async runtime: {}", e);
            refuse(
                "OpenAlgo could not start. Check that the system has free memory and try again.",
            );
            return ExitCode::FAILURE;
        }
    };
    let code = runtime.block_on(serve(args));
    runtime.shutdown_timeout(RUNTIME_DRAIN);
    code
}

async fn serve(args: ServeArgs) -> ExitCode {
    // Listening for a stop from the start, so a stop asked for while the
    // folder is migrated or the services start waits for them and then
    // stops them cleanly, rather than killing the process midway.
    let mut stop_request = tokio::spawn(stop_requested());
    let code = open_and_serve(args, &mut stop_request).await;
    stop_request.abort();
    code
}

async fn open_and_serve(
    args: ServeArgs,
    stop_request: &mut tokio::task::JoinHandle<&'static str>,
) -> ExitCode {
    // Held until the process ends: no second copy opens this folder.
    let _lock = match DataFolderLock::acquire(&args.data) {
        Ok(lock) => lock,
        Err(Refusal::InUse) => {
            refuse(&format!(
                "Another OpenAlgo server is already running with the data folder {}. Stop it first, \
                 or give this one a folder of its own.",
                args.data.display()
            ));
            return ExitCode::FAILURE;
        }
        Err(other) => return refused(&other),
    };
    let ctx = match AppState::open_upgrading(
        &args.data,
        startup::server_open_options(),
        env!("CARGO_PKG_VERSION"),
    ) {
        Ok(ctx) => ctx,
        Err(OpenError::Refused(r)) => return refused(&r),
        Err(OpenError::Open(e)) => {
            tracing::error!("Could not open the data folder: {}", e);
            refuse(&format!(
                "OpenAlgo could not open its data folder {}. Check that it exists, that this user \
                 may write to it, and that the disk has free space.",
                args.data.display()
            ));
            return ExitCode::FAILURE;
        }
    };
    ctx.pin_listeners(Some(&args.bind.to_string()), args.http_port, args.ws_port);
    // Before any listener starts: the account only from the command line,
    // and two-factor sign-in required (W6).
    ctx.account_rules.use_server_rules();
    // OpenScript live runs in this process, set before the services start
    // so a scheduled start finds it (docs/server-build.md, W4).
    ctx.trading.runner.set_host(Arc::new(EmbeddedHost::new(
        &ctx,
        tokio::runtime::Handle::current(),
    )));
    let started = startup::start_services(&ctx).await;
    let code = match listener_problem(&ctx, &started) {
        Some(problem) => {
            refuse(&problem);
            ExitCode::FAILURE
        }
        None => {
            tracing::info!(
                "OpenAlgo server ready; the keys stay locked until you sign in. Stop it with Ctrl+C \
                 or your service manager."
            );
            let why = stop_request.await.unwrap_or("the stop listener ended");
            tracing::info!("Stopping OpenAlgo server ({})", why);
            ExitCode::SUCCESS
        }
    };
    if stop(&ctx, started).await {
        code
    } else {
        ExitCode::FAILURE
    }
}

/// The data folder was refused (a newer version's, a failed upgrade put
/// back): the same reason the desktop's start-up page shows.
fn refused(r: &Refusal) -> ExitCode {
    tracing::error!("OpenAlgo did not open its data folder: {}", r.detail());
    refuse(&r.message());
    ExitCode::FAILURE
}

/// Why a listener is not running, with the fix for a server; `None` when
/// both are.
fn listener_problem(ctx: &AppState, started: &Started) -> Option<String> {
    let fix = "Choose another port with --http or --ws, or stop the program that uses it.";
    if started.server.is_none() {
        return Some(match &*ctx.server_status.read() {
            ServerStatus::PortInUse { message, .. } | ServerStatus::Failed { message } => {
                format!("The OpenAlgo server did not start: {} {}", message, fix)
            }
            _ => format!("The OpenAlgo server did not start. {}", fix),
        });
    }
    match started.feed.status() {
        ServerStatus::PortInUse { message, .. } | ServerStatus::Failed { message } => Some(
            format!("The market data feed did not start: {} {}", message, fix),
        ),
        _ => None,
    }
}

/// Stop everything, bounded; false when it did not finish in time.
async fn stop(ctx: &Arc<AppState>, started: Started) -> bool {
    let Started { server, feed } = started;
    let stopping = startup::stop_services(ctx, server, Some(&feed));
    match tokio::time::timeout(STOP_WITHIN, stopping).await {
        Ok(()) => {
            tracing::info!("OpenAlgo server stopped");
            true
        }
        Err(_) => {
            tracing::error!(
                "OpenAlgo server did not stop within {} s; exiting anyway",
                STOP_WITHIN.as_secs()
            );
            false
        }
    }
}

/// Resolves with the name of the first stop request.
#[cfg(unix)]
async fn stop_requested() -> &'static str {
    use tokio::signal::unix::{signal, SignalKind};
    let mut term = listen("SIGTERM", signal(SignalKind::terminate()));
    let mut int = listen("SIGINT", signal(SignalKind::interrupt()));
    tokio::select! {
        _ = or_never(term.as_mut().map(|s| s.recv())) => "SIGTERM",
        _ = or_never(int.as_mut().map(|s| s.recv())) => "SIGINT",
    }
}

/// Elsewhere (the server build targets Linux; this keeps it building on
/// any system): Ctrl+C only.
#[cfg(not(unix))]
async fn stop_requested() -> &'static str {
    if let Err(e) = tokio::signal::ctrl_c().await {
        tracing::warn!("Ctrl+C will not stop the server: {}", e);
        std::future::pending::<()>().await;
    }
    "Ctrl+C"
}

/// A stop request's listener, or `None` (logged) when the system refused it.
#[cfg(unix)]
fn listen<T>(name: &str, registered: std::io::Result<T>) -> Option<T> {
    registered
        .map_err(|e| tracing::warn!("{} will not stop the server: {}", name, e))
        .ok()
}

/// Waits for `f`, or forever when there is none.
#[cfg(unix)]
async fn or_never<F: std::future::Future>(f: Option<F>) {
    match f {
        Some(f) => {
            f.await;
        }
        None => std::future::pending::<()>().await,
    }
}
