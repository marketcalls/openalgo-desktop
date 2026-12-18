//! Whether a page reached the browser over https, and what that changes
//! in the response: the session cookie marked `Secure`.

use crate::server::source::split_authority;
use axum::{
    http::{header, HeaderMap, HeaderValue},
    response::Response,
};

/// The configured tunnel host (`host_server`), lower case.
fn tunnel_host(cfg: &crate::config::ServerConfig) -> Option<String> {
    cfg.host_server
        .as_deref()
        .and_then(|h| url::Url::parse(h).ok())
        .and_then(|u| u.host_str().map(|h| h.to_ascii_lowercase()))
}

fn host_name(headers: &HeaderMap) -> Option<String> {
    let host = headers.get(header::HOST)?.to_str().ok()?;
    split_authority(host).map(|(name, _)| name)
}

/// The page was served to the browser over HTTPS by the configured tunnel
/// (the request names the tunnel host and the tunnel address is https).
pub(crate) fn served_over_https(cfg: &crate::config::ServerConfig, headers: &HeaderMap) -> bool {
    let https_tunnel = cfg
        .host_server
        .as_deref()
        .and_then(|h| url::Url::parse(h).ok())
        .is_some_and(|u| u.scheme() == "https");
    https_tunnel
        && tunnel_host(cfg).is_some_and(|t| host_name(headers).as_deref() == Some(t.as_str()))
}

/// Add `Secure` to the session cookie of a response served through an
/// HTTPS tunnel, so the browser never sends it over plain HTTP (security
/// review S-16). Plain loopback keeps the cookie as it is.
pub(crate) fn mark_cookies_secure(resp: &mut Response) {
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
