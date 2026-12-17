//! OpenAlgo Desktop: a single-user desktop port of OpenAlgo web.
//!
//! The Rust process owns everything: one HTTP server (UI, session routes,
//! broker callbacks, `/api/v1`, Socket.IO), the services, the event bus and
//! the databases. The Tauri window is a browser pointed at that server.

// Code health (CLAUDE.md): no unwrap, expect, todo or print macros in
// production code. Tests may use them. CI runs clippy with -D warnings, so
// these warnings fail the build.
#![cfg_attr(
    not(test),
    warn(
        clippy::unwrap_used,
        clippy::expect_used,
        clippy::dbg_macro,
        clippy::print_stdout,
        clippy::print_stderr,
        clippy::todo,
        clippy::unimplemented
    )
)]

pub mod agent;
pub mod analytics;
pub mod brokers;
pub mod cache;
pub mod chartink;
pub mod clock;
pub mod commands;
pub mod config;
pub mod db;
mod desktop;
pub mod device_auth;
// CI's native E2E test build only; see src/e2e.rs. Its features do not
// build outside a debug build unless build.rs saw OPENALGO_E2E_BUILD=1.
#[cfg(all(
    any(feature = "e2e-debug-port", feature = "e2e-broker"),
    not(any(e2e_build_allowed, debug_assertions))
))]
compile_error!(
    "The e2e-debug-port and e2e-broker features (a WebView2 debugging port, a scripted broker) \
     are only for CI's native E2E test build: build it with OPENALGO_E2E_BUILD=1, never for a \
     release."
);
#[cfg(any(all(windows, feature = "e2e-debug-port"), feature = "e2e-broker"))]
mod e2e;
pub mod error;
pub mod events;
pub mod feed;
pub mod flow;
pub mod historify;
pub mod mcp;
pub mod messaging;
pub mod risk;
pub mod sandbox;
pub mod scalping;
pub mod security;
pub mod server;
pub mod services;
pub mod session;
mod startup;
pub mod state;
pub mod strategy;
pub mod trading;
pub mod updater;
pub mod websocket;

pub use desktop::run;
