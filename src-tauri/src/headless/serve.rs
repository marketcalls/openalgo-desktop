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
use crate::services::lifecycle::drain::FINISH_WITHIN;
use crate::startup::{self, Started};
use crate::state::{AppState, ServerStatus};
use crate::trading::runner::embedded::EmbeddedHost;
use std::io::IsTerminal;
use std::process::ExitCode;
use std::sync::Arc;
use std::time::Duration;

/// How long the services get to stop. With [`RUNTIME_DRAIN`] after it, a
/// stop takes 40 s at most, which leaves 5 s of Docker's 45 s grace period
/// (`stop_grace_period`; systemd's stop timeout is 50 s) before a kill.
const STOP_WITHIN: Duration = Duration::from_secs(35);
/// The other steps of a stop at their limits (`services::lifecycle::drain`):
/// the market data feed 5 s, the server 5 s, Flow 4 s, the bus 2 s.
const OTHER_STEPS: u64 = 5 + 5 + 4 + 2;
const _: () = assert!(FINISH_WITHIN.as_secs() + OTHER_STEPS < STOP_WITHIN.as_secs());
/// How long the runtime waits for blocking work still running after the
/// services stopped.
const RUNTIME_DRAIN: Duration = Duration::from_secs(5);

/// The line that says the server has started (the desktop's is
/// "Starting OpenAlgo Desktop", which the binary tests watch for).
const START_LINE: &str = "Starting OpenAlgo server";

pub(super) fn run(mut args: ServeArgs) -> ExitCode {
    startup::init_logging(false, !std::io::stdout().is_terminal());
    tracing::info!("{} {}", START_LINE, env!("CARGO_PKG_VERSION"));
    if let Some(path) = args.proxy_secret_file.as_deref() {
        match read_proxy_secret(path) {
            Ok(secret) => args.trusted_proxy.secret = Some(secret),
            Err(problem) => {
                refuse(&problem);
                return ExitCode::FAILURE;
            }
        }
    }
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
    let _lock = match DataFolderLock::acquire_or_refuse(&args.data) {
        Ok(lock) => lock,
        Err(Refusal::InUse) => {
            refuse(&format!(
                "Another OpenAlgo server is already running with the data folder {}. Stop it first, \
                 or give this one a folder of its own.",
                args.data.display()
            ));
            return ExitCode::FAILURE;
        }
        Err(other) => return not_opened(&OpenError::Refused(other), &args.data),
    };
    let ctx = match AppState::open_upgrading(
        &args.data,
        startup::server_open_options(),
        env!("CARGO_PKG_VERSION"),
    ) {
        Ok(ctx) => ctx,
        Err(why) => return not_opened(&why, &args.data),
    };
    ctx.pin_listeners(
        Some(&args.bind.to_string()),
        args.http_port,
        args.ws_port,
        Some(args.trusted_proxy),
    );
    // Before any listener starts: any browser may create the account until a
    // setup link is made, and changing two-factor asks for the password (W6).
    ctx.account_rules.use_server_rules();
    // OpenScript live runs in this process, set before the services start
    // so a scheduled start finds it (docs/server-build.md, W4).
    let runtime = tokio::runtime::Handle::current();
    ctx.trading
        .runner
        .set_host(Arc::new(EmbeddedHost::new(&ctx, runtime.clone())));
    ctx.trading.jobs.set_host(
        Arc::new(EmbeddedHost::for_jobs(&ctx, runtime)),
        crate::trading::script_jobs::IN_PROCESS_AT_ONCE,
    );
    let started = startup::start_services(&ctx).await;
    let code = match listener_problem(&ctx, &started) {
        Some(problem) => {
            refuse(&problem);
            ExitCode::FAILURE
        }
        None => {
            waiting_for_sign_in(&ctx);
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

/// The longest proxy secret file read (the installers write 65 bytes).
const PROXY_SECRET_FILE_MAX: u64 = 4096;

/// The trusted proxy's secret from `--proxy-secret-file`
/// (docs/server-build.md, W5): a systemd credential natively, a Docker
/// secret in the container. Never logged or shown.
fn read_proxy_secret(path: &std::path::Path) -> Result<crate::server::source::ProxySecret, String> {
    use std::io::Read;
    let mut text = String::new();
    std::fs::File::open(path)
        .and_then(|f| f.take(PROXY_SECRET_FILE_MAX).read_to_string(&mut text))
        .map_err(|e| {
            format!(
                "OpenAlgo could not read the proxy secret {} ({}). The installers write it; \
                 for Docker see docker-compose.yaml's proxy_secret.",
                path.display(),
                e.kind()
            )
        })?;
    crate::server::source::ProxySecret::new(&text)
        .map_err(|problem| format!("{} ({})", problem, path.display()))
}

/// The data folder was not opened (a newer version's, a failed upgrade put
/// back, a damaged or unreadable file): the reason the desktop's start-up
/// page shows, the detail in the log, and a failure's exit code.
fn not_opened(why: &OpenError, data: &std::path::Path) -> ExitCode {
    tracing::error!("OpenAlgo did not open its data folder: {}", why.detail());
    refuse(&why.message(data));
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

/// The restart-waiting notice (docs/server-build.md, "Locked after every
/// restart"). The alert channels cannot carry it: their tokens and webhook
/// addresses are sealed with the data key, which stays locked until the
/// trader signs in (KEY-01), and nothing is stored outside the vault to
/// send it. So it goes where a locked server can still speak: a WARN line
/// in the service journal (`openalgo-server logs`, `journalctl`), beside
/// `openalgo-server status` ("locked until you sign in") and the 503 that
/// `/api/v1` and the webhooks answer until then.
pub(crate) const WAITING_FOR_SIGN_IN: &str = "OpenAlgo server started and is waiting for you to \
sign in. Until then /api/v1 answers 503, TradingView, Chartink, GoCharting and Flow alerts are \
refused, the bots do not run and the broker session does not resume.";

fn waiting_for_sign_in(ctx: &crate::state::AppState) {
    let cfg = ctx.server_config();
    let at = cfg
        .host_server
        .as_deref()
        .map(str::trim)
        .filter(|h| !h.is_empty())
        .unwrap_or("this server's address");
    tracing::warn!("{} Sign in at {}.", WAITING_FOR_SIGN_IN, at);
}
