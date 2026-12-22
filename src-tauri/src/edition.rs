//! Which build this is: the desktop app, or the server build that runs on
//! the open internet behind nginx (docs/server-build.md, W5 and W7). The
//! server build is the one built without the `desktop` feature.
//!
//! What the server build changes, and where:
//!
//! | Rule | Where |
//! | --- | --- |
//! | only the public host and loopback answer, never an IP address | `server::host` |
//! | no loopback in the page's `connect-src` | `server::csp` |
//! | no tunnel, no access-from-other-devices switch, listeners from the command line | `services::tunnel`, `server::routes::settings` |
//! | once a setup link was made, only its holder may create the account | `server::routes::setup_link` |
//! | the broker redirect follows the public host | `config::ServerConfig::public_base_url` |
//! | trader-facing text names "OpenAlgo server" | [`product_name!`](crate::product_name) |

/// Whether this is the server build (built without the `desktop` feature).
pub const SERVER: bool = cfg!(not(feature = "desktop"));

/// The build's name in `GET /auth/app-info` and the device discovery
/// document (`edition`). `product` stays `"desktop"` in both builds:
/// OpenAlgo Mobile 0.2.x reads any other value as OpenAlgo web and would
/// judge the version against web's feature floors (docs/mobile.md, the
/// plan's W7 fallback).
pub const EDITION: &str = if SERVER { "server" } else { "desktop" };

/// The product's name where a trader reads it, as a string literal so
/// constants can be built from it with `concat!`: "OpenAlgo Desktop", or
/// "OpenAlgo server" in the server build.
#[cfg(feature = "desktop")]
#[macro_export]
macro_rules! product_name {
    () => {
        "OpenAlgo Desktop"
    };
}

/// The product's name where a trader reads it, as a string literal so
/// constants can be built from it with `concat!`: "OpenAlgo Desktop", or
/// "OpenAlgo server" in the server build.
#[cfg(not(feature = "desktop"))]
#[macro_export]
macro_rules! product_name {
    () => {
        "OpenAlgo server"
    };
}

/// [`product_name!`] as a value.
pub const PRODUCT_NAME: &str = product_name!();
