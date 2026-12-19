//! Discovery (`GET /.well-known/openalgo-device`): whether this server
//! offers device sign-in, and every URL an app needs, built from the
//! address the device used (web `blueprints/device_oauth.discovery` and
//! `utils/device_auth/public_base.py`).
//!
//! Desktop differences (design section 6.1, revision m5, M8):
//!
//! - The scheme is `https` only for a request through the built-in ngrok
//!   tunnel ([`Peer::tls`]). The web's `HOST_SERVER` rule is not ported: a
//!   device on the network that names the tunnel's host still gets `http`
//!   links, because only the tunnel's own requests are known to be TLS.
//! - The scheme is `https` too for a visitor the server build's trusted
//!   proxy says came over https (W5).
//! - `product` is `desktop` in both answers, so the app tells Desktop from
//!   the web (`docs/mobile.md`); `edition` says which build answers
//!   (`desktop` or `server`, `crate::edition`), which OpenAlgo Mobile 0.2.x
//!   ignores.
//! - The live feed is not offered through the tunnel: a tunnel caller gets
//!   `reachable_from_network: false` before any other `websocket` rule.

use super::network::Peer;
use super::service::DeviceFlowError;
use super::{catalogue, charts, settings};
use crate::server::source::Source;
use crate::state::{AppState, ServerStatus};
use serde_json::{json, Value};
use std::net::{Ipv4Addr, Ipv6Addr};

/// What an app compares to decide whether it can sign in here.
pub const DEVICE_AUTH_VERSION: u32 = 1;
/// How the app tells Desktop from the web.
pub const PRODUCT: &str = "desktop";
/// A `Host` that is not a plain host and port.
pub const BAD_HOST: &str =
    "This server's address could not be read. Use the address you open OpenAlgo with.";

const MAX_HOST_LENGTH: usize = 255;

fn label_ok(label: &str) -> bool {
    !label.is_empty()
        && label.len() <= 63
        && !label.starts_with('-')
        && !label.ends_with('-')
        && label
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

fn port_of(text: Option<&str>) -> Option<Option<u16>> {
    let Some(t) = text else {
        return Some(None);
    };
    if t.is_empty() || t.len() > 5 || !t.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let n: u32 = t.parse().ok()?;
    (1..65536).contains(&n).then_some(Some(n as u16))
}

/// A `Host` header split into the host (lower case; an IPv6 address keeps
/// its brackets) and the port, or `None` when it is not a hostname, an IPv4
/// address or a bracketed IPv6 address with an optional port, of at most
/// 255 characters (web `public_base.parse_host`).
pub fn parse_host(raw: &str) -> Option<(String, Option<u16>)> {
    if raw.is_empty() || raw.len() > MAX_HOST_LENGTH {
        return None;
    }
    if raw
        .chars()
        .any(|c| c.is_whitespace() || "@/\\?#%".contains(c))
    {
        return None;
    }
    let value = raw.to_ascii_lowercase();
    let (host, port_text) = if let Some(rest) = value.strip_prefix('[') {
        let end = rest.find(']')?;
        rest[..end].parse::<Ipv6Addr>().ok()?;
        let after = &rest[end + 1..];
        let port = match after {
            "" => None,
            p => Some(p.strip_prefix(':')?),
        };
        (format!("[{}]", &rest[..end]), port)
    } else {
        if value.matches(':').count() > 1 {
            return None;
        }
        let (host, port) = match value.split_once(':') {
            Some((h, p)) => (h, Some(p)),
            None => (value.as_str(), None),
        };
        if host.is_empty() {
            return None;
        }
        if host.parse::<Ipv4Addr>().is_err() {
            let trimmed = host.trim_end_matches('.');
            if trimmed.is_empty() || !trimmed.split('.').all(label_ok) {
                return None;
            }
        }
        (host.to_string(), port)
    };
    Some((host, port_of(port_text)?))
}

/// The origin every device link starts with (`scheme://host[:port]`, no
/// path) and the host alone, from the `Host` the device sent; `None` when
/// that is not acceptable (web `device_facing_base`).
pub fn device_facing_base(peer: &Peer, host: Option<&str>) -> Option<(String, String)> {
    let (name, port) = parse_host(host?)?;
    let scheme = if peer.tls { "https" } else { "http" };
    let base = match port {
        Some(p) => format!("{}://{}:{}", scheme, name, p),
        None => format!("{}://{}", scheme, name),
    };
    Some((base, name))
}

/// The host of a configured address, lower case, IPv6 in brackets.
fn url_host(url: &str) -> Option<String> {
    let parsed = url::Url::parse(url.trim()).ok()?;
    Some(parsed.host_str()?.to_ascii_lowercase())
}

/// The port the live feed listens on: the running feed's, else the one
/// configured.
fn feed_port(ctx: &AppState) -> u16 {
    match &*ctx.feed_status.read() {
        ServerStatus::Running { port, .. } => *port,
        _ => ctx.server_config().ws_port,
    }
}

/// Where the device's live feed is (web `websocket_hint`): never reachable
/// through a tunnel (the tunnel carries HTTP routes only); the configured
/// feed address when its host is the one the device used; otherwise the
/// device's host on the feed's port, reachable from the network only when
/// the trader allowed access from other devices.
fn websocket_hint(ctx: &AppState, peer: &Peer, base: &str, host: &str) -> Value {
    let cfg = ctx.server_config();
    let tunnel = peer.source == Source::Tunnel;
    let configured = cfg
        .websocket_url
        .as_deref()
        .map(str::trim)
        .filter(|u| !u.is_empty());
    if let Some(url) = configured.filter(|u| !tunnel && url_host(u).as_deref() == Some(host)) {
        return json!({"url": url, "auth_field": "access_token", "reachable_from_network": true});
    }
    let scheme = if base.starts_with("https://") {
        "wss"
    } else {
        "ws"
    };
    json!({
        "url": format!("{}://{}:{}", scheme, host, feed_port(ctx)),
        "auth_field": "access_token",
        "reachable_from_network": !tunnel && !cfg.is_loopback(),
    })
}

/// `1.0` of `1.0.11`.
fn major_minor(version: &str) -> String {
    version.split('.').take(2).collect::<Vec<_>>().join(".")
}

/// The discovery document for `peer`, which sent `host`. Off or not ready
/// answers why (200); a `Host` that cannot be read is `invalid_request`.
/// Blocking (the settings may be read).
pub fn document(ctx: &AppState, peer: &Peer, host: Option<&str>) -> Result<Value, DeviceFlowError> {
    if let Some(reason) = super::readiness(ctx).reason() {
        return Ok(json!({
            "device_sign_in": false,
            "device_auth_version": DEVICE_AUTH_VERSION,
            "reason": reason,
            "product": PRODUCT,
            "edition": crate::edition::EDITION,
        }));
    }
    let (base, name) = device_facing_base(peer, host)
        .ok_or_else(|| DeviceFlowError::new("invalid_request", BAD_HOST))?;
    let grantable: Vec<&str> = catalogue::grantable_now(&settings::current(ctx))
        .into_iter()
        .map(|s| s.as_str())
        .collect();
    let mut doc = json!({
        "device_sign_in": true,
        "device_auth_version": DEVICE_AUTH_VERSION,
        "product": PRODUCT,
        "edition": crate::edition::EDITION,
        "openalgo_version": major_minor(env!("CARGO_PKG_VERSION")),
        "device_authorization_endpoint": format!("{}/oauth/device/code", base),
        "token_endpoint": format!("{}/oauth/device/token", base),
        "revocation_endpoint": format!("{}/oauth/device/revoke", base),
        "verification_uri": format!("{}/device", base),
        "grant_types_supported": [super::service::DEVICE_CODE_GRANT, super::service::REFRESH_GRANT],
        "token_endpoint_auth_methods_supported": ["none"],
        "clients_supported": catalogue::CLIENTS.map(|c| c.client_id),
        "scopes_supported": grantable,
        "scopes_reserved": [],
        "api_bearer": true,
        "websocket": websocket_hint(ctx, peer, &base, &name),
    });
    if let Value::Object(map) = &mut doc {
        for (name, block) in charts::discovery_blocks(&base) {
            map.insert(name.to_string(), block);
        }
    }
    Ok(doc)
}

#[cfg(test)]
mod tests;
