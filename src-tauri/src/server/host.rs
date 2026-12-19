//! The Host check (DNS rebinding): which names the server answers to.

use crate::server::envelope::error;
use crate::state::AppState;
use axum::{
    extract::{ConnectInfo, Request, State},
    http::{header, StatusCode},
    middleware::Next,
    response::Response,
};
use std::net::{IpAddr, SocketAddr};
use std::sync::Arc;

/// Hosts the server answers to. Blocks DNS rebinding: a page on
/// `evil.example` resolving to 127.0.0.1 sends `Host: evil.example`.
pub fn host_allowed(ctx: &AppState, host: &str) -> bool {
    host_allowed_for(
        &ctx.server_config(),
        ctx.listening_port(),
        host,
        crate::edition::SERVER,
    )
}

/// [`host_allowed`] for the desktop app or the server build (`server`):
/// the configured public host (`host_server`), and this computer's
/// loopback names on the app's port. The desktop also answers any IP
/// address once the trader bound beyond loopback (access from other
/// devices); the server build never does, so the server's own IP address
/// or a name other than the domain is refused even where Docker binds
/// `0.0.0.0` (docs/server-build.md, W5).
pub(crate) fn host_allowed_for(
    cfg: &crate::config::ServerConfig,
    listening: u16,
    host: &str,
    server: bool,
) -> bool {
    let host = host.to_ascii_lowercase();
    let (name, port) = if let Some(rest) = host.strip_prefix('[') {
        // [v6]:port
        match rest.split_once(']') {
            Some((n, p)) => (
                n.to_string(),
                p.strip_prefix(':').and_then(|p| p.parse::<u16>().ok()),
            ),
            None => return false,
        }
    } else {
        match host.rsplit_once(':') {
            Some((n, p)) => (n.to_string(), Some(p.parse::<u16>().unwrap_or(0))),
            None => (host.clone(), None),
        }
    };
    if let Some(public) = cfg
        .host_server
        .as_deref()
        .and_then(|h| url::Url::parse(h).ok())
    {
        if public
            .host_str()
            .map(|h| h.eq_ignore_ascii_case(&name))
            .unwrap_or(false)
        {
            return true;
        }
    }
    let port_ok = match port {
        None => cfg.http_port == 80,
        Some(p) => p == cfg.http_port || p == listening || (cfg!(debug_assertions) && p == 5173),
    };
    if !port_ok {
        return false;
    }
    if matches!(name.as_str(), "127.0.0.1" | "localhost" | "::1") {
        return true;
    }
    // LAN access by IP address is allowed when the trader bound beyond
    // loopback; hostnames other than localhost never are.
    !server && !cfg.is_loopback() && name.parse::<IpAddr>().is_ok()
}

pub async fn host_check(State(ctx): State<Arc<AppState>>, req: Request, next: Next) -> Response {
    // HTTP/1.1 names the host in `Host`; HTTP/2 in `:authority`, which
    // arrives as the URI's authority.
    let named = match req.headers().get(header::HOST) {
        Some(h) => Some(h.to_str().ok()),
        None => req.uri().authority().map(|a| Some(a.as_str())),
    };
    match named {
        Some(Some(host)) if host_allowed(&ctx, host) => {}
        // A request over a real connection must name the host (security
        // review S-13); in-process callers (the tests) have no connection
        // and no `Host`.
        None if req.extensions().get::<ConnectInfo<SocketAddr>>().is_none() => {}
        _ => {
            tracing::warn!("Rejected request with a missing or unexpected Host header");
            return crate::device_auth::reply::machine_refusal(
                req.uri().path(),
                StatusCode::BAD_REQUEST,
            )
            .unwrap_or_else(|| error(StatusCode::BAD_REQUEST, "Request blocked."));
        }
    }
    next.run(req).await
}

#[cfg(test)]
mod tests;
