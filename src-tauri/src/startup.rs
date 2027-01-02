//! Starting and stopping the app's services, the same in every build: the
//! desktop app calls these from its Tauri setup and exit, the server build
//! (`openalgo-server serve`) from its own runtime. Nothing here may use a
//! window or any Tauri type.

use crate::state::{self, AppState};
use crate::{agent, feed, server, services, session, strategy};
use std::sync::Arc;
use tracing_subscriber::{layer::SubscriberExt, util::SubscriberInitExt};

/// The fixed log filter (no environment read): info in release, debug in
/// development. The socket libraries are pinned at info whatever the
/// catch-all says: tungstenite traces the whole handshake request, path and
/// query included, and some brokers (mStock, Kite) carry their API key and
/// session token on the socket address. The model client (genai) is off: it
/// logs a refused request with the provider's whole answer, which may quote
/// the API key it was sent. A run logs the refusal itself, without the key
/// (`agent::run::sent_key`).
pub(crate) fn log_filter(development: bool) -> &'static str {
    if development {
        "openalgo_desktop_lib=debug,openalgo_desktop=debug,tauri=info,tungstenite=info,tokio_tungstenite=info,genai=off,warn"
    } else {
        "openalgo_desktop_lib=info,openalgo_desktop=info,tauri=warn,tungstenite=info,tokio_tungstenite=info,genai=off,warn"
    }
}

/// The process log on standard output, plus the error log's capture.
/// `plain`: no colour codes, for output that is not a terminal (journald,
/// `docker logs`); otherwise the formatter's own default.
pub(crate) fn init_logging(development: bool, plain: bool) {
    let fmt = tracing_subscriber::fmt::layer();
    let fmt = if plain { fmt.with_ansi(false) } else { fmt };
    let _ = tracing_subscriber::registry()
        .with(tracing_subscriber::EnvFilter::new(log_filter(development)))
        .with(fmt)
        .with(services::error_log::CaptureLayer)
        .try_init();
}

/// Errors on standard error for `openalgo-server`'s commands other than
/// `serve`: the cause behind a refusal ("could not open its data folder"),
/// which the operator could not see at all. Nothing else is printed, so an
/// installer may read a command's output.
#[cfg(feature = "server")]
pub(crate) fn init_command_logging() {
    let errors = tracing_subscriber::fmt::layer()
        .with_writer(std::io::stderr)
        .with_ansi(false)
        .with_target(false)
        .without_time();
    let _ = tracing_subscriber::registry()
        .with(tracing_subscriber::EnvFilter::new("error"))
        .with(errors)
        .try_init();
}

/// The stores and brokers the desktop app opens with: the installed app's.
#[cfg(feature = "desktop")]
pub(crate) fn open_options() -> state::OpenOptions {
    with_test_brokers(state::OpenOptions::production())
}

/// The stores and brokers `openalgo-server` opens with: no keychain (W3).
#[cfg(feature = "server")]
pub(crate) fn server_open_options() -> state::OpenOptions {
    with_test_brokers(state::OpenOptions::server())
}

/// `options` as they are, except in CI's native E2E test build, which puts
/// its scripted broker in the Dhan (Sandbox) slot (src/e2e.rs).
#[cfg(any(feature = "desktop", feature = "server"))]
fn with_test_brokers(options: state::OpenOptions) -> state::OpenOptions {
    #[cfg(feature = "e2e-broker")]
    let options = crate::e2e::with_scripted_broker(options);
    options
}

/// What [`start_services`] started and [`stop_services`] stops.
pub(crate) struct Started {
    /// The local server; `None` when it could not start (its status in
    /// `AppState::server_status` says why).
    pub server: Option<server::ServerHandle>,
    /// The market data feed for SDK clients; a taken port is kept in its
    /// status with a trader-facing message.
    pub feed: Arc<feed::FeedService>,
}

/// The local server, the strategy, OpenScript and Chartink services, and
/// the market data feed for SDK clients.
pub(crate) async fn start_services(ctx: &Arc<AppState>) -> Started {
    session::spawn_expiry_task(ctx.clone());
    services::system_info::mark_start();
    services::monitor::start(ctx);
    services::health_service::start(ctx);
    // Sleep and wake: feeds reconnect and orders are checked (owned task).
    services::lifecycle::wake::start(ctx);
    let server = server::start(ctx.clone()).await.ok();
    // Recovery, prices, checkpoints and the IST scheduler (owned
    // tasks, stopped by `AppState::shutdown`).
    let started = ctx.strategy.start().await;
    tracing::debug!("Strategy module started: {}", started);
    // Once: which of an older version's strategy positions were Live and
    // which Sandbox (an owned task).
    strategy::book::sort_undecided(ctx);
    // OpenScript schedules (an owned task, stopped at shutdown).
    ctx.trading.start(ctx.now(), &ctx.sqlite);
    // Chartink intraday square-offs (owned task).
    ctx.chartink.start();
    // The Agent's model catalogue: LiteLLM's price table refreshed once,
    // 5 s, as the web gets it at import (owned task; the bundled copy
    // stays on any failure).
    agent::catalog::refresh::start(ctx);
    // Market data feed for SDK clients; a taken port is kept in
    // its status with a trader-facing message.
    let feed = feed::FeedService::new(ctx.clone());
    feed.start().await;
    Started { server, feed }
}

/// Stop the market data feed, the server and every service, in that order.
pub(crate) async fn stop_services(
    ctx: &AppState,
    server: Option<server::ServerHandle>,
    feed: Option<&feed::FeedService>,
) {
    if let Some(f) = feed {
        f.stop().await;
    }
    if let Some(h) = server {
        h.stop().await;
    }
    ctx.shutdown().await;
}

#[cfg(test)]
mod tests;
