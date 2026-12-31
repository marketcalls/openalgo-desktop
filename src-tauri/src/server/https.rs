//! Whether a page reached the browser over https, and what that changes
//! in the response: the session cookie marked `Secure` and
//! `Strict-Transport-Security` (docs/server-build.md, W5).
//!
//! A request came over https when it names the configured public host and
//! that address is `https` (the tunnel, or the server build's domain), or
//! when the trusted reverse proxy says so (`X-Forwarded-Proto`,
//! [`crate::server::source::proxied_https`]). Plain loopback never does.

use crate::server::source::split_authority;
use crate::state::AppState;
use axum::{
    extract::{ConnectInfo, Request, State},
    http::{header, HeaderMap, HeaderValue},
    middleware::Next,
    response::Response,
};
use std::net::SocketAddr;
use std::sync::Arc;

/// Two years, the web installers' nginx value (`install/install.sh`). No
/// `includeSubDomains`: other names under the trader's domain are not this
/// app's to decide.
const HSTS: &str = "max-age=63072000";

/// Marks a request the trusted proxy says the browser sent over https,
/// for checks that must not take a client's `Host` for it (device sign-in
/// refuses its codes over plain HTTP from the internet).
#[derive(Clone, Copy, Debug)]
pub struct ProxiedHttps;

/// Whether the request carries [`ProxiedHttps`].
pub fn proxied_https(ext: &axum::http::Extensions) -> bool {
    ext.get::<ProxiedHttps>().is_some()
}

/// The configured public host (`host_server`), lower case.
pub(crate) fn tunnel_host(cfg: &crate::config::ServerConfig) -> Option<String> {
    cfg.host_server
        .as_deref()
        .and_then(|h| url::Url::parse(h).ok())
        .and_then(|u| u.host_str().map(|h| h.to_ascii_lowercase()))
}

fn host_name(headers: &HeaderMap) -> Option<String> {
    let host = headers.get(header::HOST)?.to_str().ok()?;
    split_authority(host).map(|(name, _)| name)
}

/// The request names the configured public host and that address is https.
fn names_https_public_host(cfg: &crate::config::ServerConfig, headers: &HeaderMap) -> bool {
    let https_public = cfg
        .host_server
        .as_deref()
        .and_then(|h| url::Url::parse(h).ok())
        .is_some_and(|u| u.scheme() == "https");
    https_public
        && tunnel_host(cfg).is_some_and(|t| host_name(headers).as_deref() == Some(t.as_str()))
}

/// Marks a request the trusted proxy says came over https
/// ([`ProxiedHttps`]) and, on the response of any request that came over
/// https (see the module), the session cookie `Secure` (security review
/// S-16) and `Strict-Transport-Security`, so a missing proxy header is not
/// a gap. Outside every layer that answers by itself, so refusals carry
/// them too.
pub async fn layer(State(ctx): State<Arc<AppState>>, mut req: Request, next: Next) -> Response {
    let peer = req
        .extensions()
        .get::<ConnectInfo<SocketAddr>>()
        .map(|c| c.0.ip());
    let cfg = ctx.server_config();
    let by_proxy = crate::server::source::proxied_https(peer, cfg.trusted_proxy, req.headers());
    // Or the request names the https public host (`host_server`): a
    // tunnel (cloudflared, the built-in ngrok) or nginx terminated TLS for
    // it, so a proxy that leaves out `X-Forwarded-Proto` is no gap (W5).
    let https = by_proxy || names_https_public_host(&cfg, req.headers());
    if by_proxy {
        req.extensions_mut().insert(ProxiedHttps);
    }
    let mut resp = next.run(req).await;
    if https {
        mark_cookies_secure(&mut resp);
        resp.headers_mut().insert(
            header::STRICT_TRANSPORT_SECURITY,
            HeaderValue::from_static(HSTS),
        );
    }
    resp
}

/// Add `Secure` to every cookie of a response served over https, so the
/// browser never sends it over plain HTTP. Plain loopback keeps the cookie
/// as it is.
fn mark_cookies_secure(resp: &mut Response) {
    let cookies: Vec<HeaderValue> = resp
        .headers()
        .get_all(header::SET_COOKIE)
        .iter()
        .cloned()
        .collect();
    if cookies.is_empty() {
        return;
    }
    resp.headers_mut().remove(header::SET_COOKIE);
    for c in cookies {
        let v = match c.to_str() {
            Ok(s) if !s.to_ascii_lowercase().contains("; secure") => {
                HeaderValue::from_str(&format!("{}; Secure", s)).unwrap_or(c)
            }
            _ => c,
        };
        resp.headers_mut().append(header::SET_COOKIE, v);
    }
}
