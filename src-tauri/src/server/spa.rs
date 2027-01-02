//! The built React app (`dist/`), embedded in release builds with
//! `rust-embed` and read from disk in debug builds. In development the Tauri
//! window points at Vite, which proxies API calls here.
//!
//! Known frontend routes get `index.html` with 200; any other path gets
//! `index.html` with 404 (the web does the same, and React shows its
//! NotFound page). The route list must follow the frontend router: adding a
//! page means adding its path here in the same change.

use axum::{
    body::Body,
    http::{header, HeaderValue, StatusCode, Uri},
    response::{IntoResponse, Response},
};
use rust_embed::RustEmbed;

#[derive(RustEmbed)]
// Relative to the crate root. rust-embed expands `$VAR` in this path only
// with its `interpolate-folder-path` feature; without it a `$CARGO_MANIFEST_DIR`
// prefix was taken literally, so debug builds looked in a folder that does not
// exist and release builds embedded nothing (allowed by `allow_missing`).
#[folder = "../dist"]
#[allow_missing = true]
struct Assets;

/// Frontend routes (web `App.tsx`), minus the out-of-scope pandas
/// backtesters, and minus the Python Strategy Host (`/python`), which is not
/// part of this version (maintainer, 2026-10-12): its paths get the app's 404
/// page. The Agent (`/agent`, `/agent/config`) is back in 1.0.4; Flow
/// (`/flow`, `/flow/shortcuts`, `/flow/editor/:id`) comes in 1.0.5; device
/// sign-in (`/device`, `/devices`, `/admin/device-sign-in`) in 1.0.11. `:x`
/// matches one path segment; in a route of [`WHOLE_NUMBER_ROUTES`], only
/// one of digits, and in [`AGENT_CONFIG`] only the name of a settings section.
/// `:x?` at the end may be left out.
pub const SPA_ROUTES: &[&str] = &[
    "/",
    "/:broker/auth",
    "/action-center",
    "/admin",
    "/admin/device-sign-in",
    "/admin/diagnostics",
    "/admin/freeze",
    "/admin/holidays",
    "/admin/remote-mcp",
    "/admin/timings",
    "/agent",
    "/agent/automations/:bot?",
    "/agent/backtests/:run",
    "/agent/c/:conversationId",
    "/agent/config/:section?",
    "/agent/config/connectors/:kind/:name",
    "/agent/inbox",
    "/alerts",
    "/analyzer",
    "/apikey",
    "/arbitrage",
    "/broker",
    "/broker/:broker/totp",
    "/broker/config",
    "/broker/samco/auth",
    "/chart/test",
    "/chartink",
    "/chartink/:strategyId",
    "/chartink/:strategyId/configure",
    "/chartink/new",
    "/charts",
    "/dashboard",
    "/device",
    "/devices",
    "/discord",
    "/download",
    "/error",
    "/faq",
    "/flow",
    "/flow/editor/:id",
    "/flow/shortcuts",
    "/gammadensity",
    "/gex",
    "/gocharting",
    "/health",
    "/historify",
    "/historify/charts",
    "/historify/charts/:symbol",
    "/holdings",
    "/ivchart",
    "/ivsmile",
    "/leverage",
    "/login",
    "/logs",
    "/logs/latency",
    "/logs/live",
    "/logs/sandbox",
    "/logs/security",
    "/logs/traffic",
    "/master-contract",
    "/maxpain",
    "/oiprofile",
    "/oirange",
    "/oitracker",
    "/optionchain",
    "/orderbook",
    "/platforms",
    "/playground",
    "/pnl-tracker",
    "/positions",
    "/profile",
    "/rate-limited",
    "/reset-password",
    "/sandbox",
    "/sandbox/calculator",
    "/sandbox/commissions",
    "/sandbox/mypnl",
    "/scalping",
    "/search",
    "/search/token",
    "/sector-rotation",
    "/settings/server",
    "/setup",
    "/slack",
    "/straddle",
    "/straddlepnl",
    "/strategy",
    "/strategy/:strategyId",
    "/strategy/:strategyId/edit",
    "/strategy/new",
    "/strategybuilder",
    "/strategybuilder/portfolio",
    "/strikeprofile",
    "/telegram",
    "/telegram/analytics",
    "/telegram/config",
    "/telegram/users",
    "/tools",
    "/tools/strategy",
    "/tools/strategy/portfolio",
    "/tradebook",
    // The charting page's former address: the app forwards it to /charts.
    "/trading",
    "/tradingview",
    "/volsurface",
    "/websocket/order",
    "/websocket/test",
    "/websocket/test/20",
    "/websocket/test/200",
    "/websocket/test/30",
    "/websocket/test/50",
    "/whatsapp",
];

/// Routes whose `:x` the web declares `<int:...>`: any other segment
/// there is the app's 404 page, as on the web (`/flow/editor/abc`).
const WHOLE_NUMBER_ROUTES: &[&str] = &["/agent/c/:conversationId", "/flow/editor/:id"];

/// The automations of every bot, of the built-in one, or of the bot with this
/// number, as `botOfAddress` reads it (`src/lib/agent/automations.ts`).
const AGENT_AUTOMATIONS: &str = "/agent/automations/:bot?";

/// The Agent's settings page, each section at its own address.
const AGENT_CONFIG: &str = "/agent/config/:section?";

/// The sections the settings page shows (`src/components/agent/config/sections.ts`).
/// Any other name there is the app's 404 page, as on the web, whose route
/// names its sections one by one (`blueprints/react_app.py`,
/// `react_agent_config_section`).
const AGENT_CONFIG_SECTIONS: &[&str] = &[
    "models",
    "behaviour",
    "usage",
    "trading",
    "chat-apps",
    "connectors",
    "web-search",
    "voice",
    "move",
];

/// One connector's page: a module's by its slug, or one the trader added by
/// its key (the web's `react_agent_connector`).
const AGENT_CONNECTOR: &str = "/agent/config/connectors/:kind/:name";

fn is_whole_number(segment: &str) -> bool {
    !segment.is_empty() && segment.bytes().all(|c| c.is_ascii_digit())
}

fn is_connector_name(name: &str) -> bool {
    (2..=32).contains(&name.len())
        && name.starts_with(|c: char| c.is_ascii_lowercase())
        && name
            .bytes()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'_')
}

/// Whether one segment of an address fits the same segment of `route`.
fn segment_fits(route: &str, pattern: &str, segment: &str) -> bool {
    if !pattern.starts_with(':') {
        return pattern == segment;
    }
    if route == AGENT_AUTOMATIONS {
        return matches!(segment, "all" | "builtin") || is_whole_number(segment);
    }
    if route == AGENT_CONFIG {
        return AGENT_CONFIG_SECTIONS.contains(&segment);
    }
    if route == AGENT_CONNECTOR {
        return match pattern {
            ":kind" => matches!(segment, "module" | "custom"),
            _ => is_connector_name(segment),
        };
    }
    match WHOLE_NUMBER_ROUTES.contains(&route) {
        true => is_whole_number(segment),
        false => !segment.is_empty(),
    }
}

pub fn is_spa_route(path: &str) -> bool {
    let path = if path.len() > 1 {
        path.trim_end_matches('/')
    } else {
        path
    };
    let segments: Vec<&str> = path.split('/').collect();
    SPA_ROUTES.iter().any(|route| {
        let mut patterns: Vec<&str> = route.split('/').collect();
        if route.ends_with('?') && segments.len() + 1 == patterns.len() {
            patterns.pop();
        }
        patterns.len() == segments.len()
            && patterns
                .iter()
                .zip(&segments)
                .all(|(pattern, segment)| segment_fits(route, pattern, segment))
    })
}

const FALLBACK_INDEX: &str = concat!(
    "<!doctype html><html lang=\"en\"><head><meta charset=\"UTF-8\"><title>OpenAlgo</title></head>\
<body><p>The OpenAlgo interface is not built in this copy of the app. Reinstall ",
    crate::product_name!(),
    ".</p></body></html>"
);

/// One file of the built interface, by its path under `dist/` (the server
/// build's runner bundle, `trading::runner::embedded::BUNDLE`).
#[cfg(feature = "embedded-runner")]
pub fn asset(path: &str) -> Option<std::borrow::Cow<'static, [u8]>> {
    Assets::get(path).map(|f| f.data)
}

pub fn index_response(status: StatusCode) -> Response {
    let body = Assets::get("index.html")
        .map(|f| Body::from(f.data.into_owned()))
        .unwrap_or_else(|| Body::from(FALLBACK_INDEX));
    let mut r = (status, body).into_response();
    r.headers_mut().insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("text/html; charset=utf-8"),
    );
    r.headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-cache"));
    r
}

/// Static asset or SPA page for a GET that matched no API route.
pub fn serve(uri: &Uri) -> Response {
    let path = uri.path();
    let rel = path.trim_start_matches('/');
    if !rel.is_empty() && !rel.ends_with('/') && !rel.contains("..") {
        if let Some(f) = Assets::get(rel) {
            let mime = mime_guess::from_path(rel).first_or_octet_stream();
            let mut r = Body::from(f.data.into_owned()).into_response();
            if let Ok(v) = HeaderValue::from_str(mime.as_ref()) {
                r.headers_mut().insert(header::CONTENT_TYPE, v);
            }
            let cache = if rel.starts_with("assets/") {
                "public, max-age=31536000, immutable"
            } else {
                "no-cache"
            };
            r.headers_mut()
                .insert(header::CACHE_CONTROL, HeaderValue::from_static(cache));
            return r;
        }
    }
    if is_spa_route(path) {
        index_response(StatusCode::OK)
    } else {
        index_response(StatusCode::NOT_FOUND)
    }
}

#[cfg(test)]
mod tests {
    /// The interface ships inside the app. When the frontend has been built
    /// (CI builds it before the Tauri bundle), index.html must be found;
    /// a wrong folder path would otherwise only show up as a blank app.
    #[test]
    fn built_interface_is_found_when_present() {
        let dist = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("..")
            .join("dist")
            .join("index.html");
        if dist.exists() {
            assert!(
                super::Assets::get("index.html").is_some(),
                "dist/index.html exists but the server cannot see it"
            );
        }
    }

    use super::*;

    #[test]
    fn route_matching() {
        assert!(is_spa_route("/"));
        assert!(is_spa_route("/dashboard"));
        assert!(is_spa_route("/dashboard/"));
        assert!(is_spa_route("/broker/angel/totp"));
        assert!(is_spa_route("/strategy/42/edit"));
        assert!(!is_spa_route("/doesnotexist"));
        assert!(!is_spa_route("/python"));
        assert!(is_spa_route("/agent"));
        assert!(is_spa_route("/agent/config"));
        // Each chat has its own address (web openalgo#2604), a whole number.
        assert!(is_spa_route("/agent/c/12"));
        assert!(is_spa_route("/agent/c/12/"));
        assert!(!is_spa_route("/agent/c"));
        assert!(!is_spa_route("/agent/c/abc"));
        assert!(!is_spa_route("/agent/c/-1"));
        assert!(is_spa_route("/flow"));
        assert!(is_spa_route("/flow/shortcuts"));
        assert!(is_spa_route("/flow/editor/7"));
        assert!(is_spa_route("/flow/editor/7/"));
        assert!(!is_spa_route("/flow/editor"));
        // The web's route is `<int:workflow_id>` (parity F-101).
        assert!(!is_spa_route("/flow/editor/abc"));
        assert!(!is_spa_route("/flow/editor/-1"));
        assert!(!is_spa_route("/flow/editor/7x"));
        // Other parameters still take any segment.
        assert!(is_spa_route("/chartink/abc/configure"));
        assert!(!is_spa_route("/broker/angel/totp/x"));
    }

    /// The sandbox charges pages are pages, as on the web
    /// (`blueprints/react_app.py`, marketcalls/openalgo#2496): a reload or a
    /// link to the brokerage plan, its report tab or the calculator gets the
    /// app with 200, not the 404 page. Their API paths stay the server's.
    #[test]
    fn sandbox_charges_pages_are_served() {
        assert!(is_spa_route("/sandbox/commissions"));
        assert!(is_spa_route("/sandbox/commissions/"));
        assert!(is_spa_route("/sandbox/calculator"));
        assert!(!is_spa_route("/sandbox/commissions/api/settings"));
        assert!(!is_spa_route("/sandbox/commissions/export"));
        assert!(!is_spa_route("/sandbox/calculator/api/estimate"));
    }

    /// The charting page is Charts, at /charts (web openalgo#2962). Its
    /// former address stays a page, so a bookmark or a link in an old alert
    /// or chat opens the app, which forwards it with the symbol it names.
    #[test]
    fn the_charts_page_and_its_former_address_are_served() {
        assert!(is_spa_route("/charts"));
        assert!(is_spa_route("/charts/"));
        assert!(is_spa_route("/trading"));
        assert!(!is_spa_route("/charts/api/x"));
    }

    /// The device sign-in pages are pages, as on the web (2d9f2fc1a,
    /// `blueprints/react_app.py`, `strict_slashes=False`): the approval page
    /// a device's link opens, Connected devices and Admin, Device sign-in.
    /// Their session and settings APIs stay the server's.
    #[test]
    fn device_sign_in_pages_are_served() {
        assert!(is_spa_route("/device"));
        assert!(is_spa_route("/device/"));
        assert!(is_spa_route("/devices"));
        assert!(is_spa_route("/devices/"));
        assert!(is_spa_route("/admin/device-sign-in"));
        assert!(!is_spa_route("/devices/api/list"));
        assert!(!is_spa_route("/devices/api/gid-1/sign-out"));
        assert!(!is_spa_route("/admin/api/device-sign-in"));
    }

    /// Each section of the Agent's settings has its own address, so a link to
    /// one or a reload opens it (marketcalls/openalgo#2684,
    /// `react_agent_config_section`), and the names served are the page's own.
    #[test]
    fn agent_settings_sections_are_served() {
        let list = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../src/components/agent/config/sections.ts");
        let source = std::fs::read_to_string(&list).unwrap();
        let page: Vec<&str> = source
            .split("slug: '")
            .skip(1)
            .filter_map(|rest| rest.split('\'').next())
            .collect();
        assert_eq!(page, AGENT_CONFIG_SECTIONS);
        for section in page {
            assert!(is_spa_route(&format!("/agent/config/{section}")));
            assert!(is_spa_route(&format!("/agent/config/{section}/")));
        }
        assert!(is_spa_route("/agent/config"));
        assert!(is_spa_route("/agent/config/"));
        assert!(!is_spa_route("/agent/config/nothing"));
        assert!(!is_spa_route("/agent/config/models/more"));
    }

    /// A bookmark of a bot's automations, or a reload there, opens them.
    #[test]
    fn the_automations_of_a_bot_are_served() {
        for page in ["", "/", "/all", "/builtin", "/12", "/12/"] {
            let page = format!("/agent/automations{page}");
            assert!(is_spa_route(&page), "{page}");
        }
        for page in ["/none", "/-1", "/12/runs"] {
            let page = format!("/agent/automations{page}");
            assert!(!is_spa_route(&page), "{page}");
        }
    }

    /// marketcalls/openalgo#2594, `react_agent_connector`.
    #[test]
    fn a_connectors_page_is_served_by_its_kind_and_name() {
        for page in ["module/nse", "custom/acme_notes_2", "custom/acme/"] {
            let page = format!("/agent/config/connectors/{page}");
            assert!(is_spa_route(&page), "{page}");
        }
        let long = format!("custom/{}", "a".repeat(33));
        for page in [
            "module",
            "other/nse",
            "custom/Acme",
            "custom/a",
            "custom/2nd",
            "custom/a.b",
            "custom/acme/more",
            &long,
        ] {
            let page = format!("/agent/config/connectors/{page}");
            assert!(!is_spa_route(&page), "{page}");
        }
    }

    /// Every page the frontend router knows is served here, and nothing
    /// else (CLAUDE.md "Adding a page"; UI-08: `/settings/server` was a
    /// route only the router knew, so a reload of it answered 404).
    #[test]
    fn routes_follow_the_frontend_router() {
        let app = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("..")
            .join("src")
            .join("App.tsx");
        let source = std::fs::read_to_string(&app).unwrap();
        let mut router: Vec<&str> = source
            .split("path=\"")
            .skip(1)
            .filter_map(|rest| rest.split('"').next())
            // The catch-all is the app's 404 page.
            .filter(|p| *p != "*")
            .collect();
        router.sort_unstable();
        router.dedup();
        assert!(
            router.len() > 50,
            "read {} routes from {:?}",
            router.len(),
            app
        );
        let mut served: Vec<&str> = SPA_ROUTES.to_vec();
        served.sort_unstable();
        assert_eq!(router, served);
    }
}
