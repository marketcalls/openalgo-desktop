//! Which network a device or a browser is on (web
//! `utils/device_auth/client_ip.py`: `network_class`, `same_network`).
//!
//! Desktop never reads a forwarding header (CLAUDE.md, "Security work"):
//! the caller is the [`Source`] the HTTP server classified once. This
//! computer is `127.0.0.1` on the local network; a device on the network is
//! its own address; every caller behind a tunnel or proxy is `unknown`, on
//! an unknown network, and is over TLS only when it came through the
//! built-in ngrok tunnel, which opens `https://` endpoints only. So the web's
//! trusted proxies, client IP header and Docker gateway have no Desktop
//! counterpart.

use crate::server::source::Source;
use crate::state::AppState;
use std::net::IpAddr;

/// What the approval page and the audit log say about an address.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NetworkClass {
    /// Loopback and private ranges: 127/8, 10/8, 172.16/12, 192.168/16,
    /// 100.64/10 (CGNAT), 169.254/16, ::1, fc00::/7, fe80::/10.
    Local,
    Internet,
    /// Not an address (a tunnel caller), unspecified or multicast.
    Unknown,
}

impl NetworkClass {
    pub fn as_str(self) -> &'static str {
        match self {
            NetworkClass::Local => "local network",
            NetworkClass::Internet => "internet",
            NetworkClass::Unknown => "unknown",
        }
    }
}

/// The address of a caller whose address cannot be known (a tunnel).
pub const UNKNOWN_ADDRESS: &str = "unknown";

fn is_local(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => {
            let o = v4.octets();
            v4.is_loopback()
                || v4.is_private()
                || v4.is_link_local()
                || (o[0] == 100 && (o[1] & 0xc0) == 64)
        }
        IpAddr::V6(v6) => {
            let first = v6.segments()[0];
            v6.is_loopback() || (first & 0xfe00) == 0xfc00 || (first & 0xffc0) == 0xfe80
        }
    }
}

/// `local network`, `internet` or `unknown` for an address written as text.
pub fn network_class(address: &str) -> NetworkClass {
    let Some(ip) = crate::server::addr::parse(address) else {
        return NetworkClass::Unknown;
    };
    if ip.is_unspecified() || ip.is_multicast() {
        return NetworkClass::Unknown;
    }
    if is_local(ip) {
        NetworkClass::Local
    } else {
        NetworkClass::Internet
    }
}

/// Equal addresses, two local ones, or two public ones in one /24 (IPv4)
/// or /64 (IPv6). Anything `unknown` is a different network.
pub fn same_network(a: &str, b: &str) -> bool {
    let (class_a, class_b) = (network_class(a), network_class(b));
    if class_a == NetworkClass::Unknown || class_b == NetworkClass::Unknown {
        return false;
    }
    let (Some(ip_a), Some(ip_b)) = (crate::server::addr::parse(a), crate::server::addr::parse(b))
    else {
        return false;
    };
    if ip_a == ip_b {
        return true;
    }
    if class_a == NetworkClass::Local && class_b == NetworkClass::Local {
        return true;
    }
    if class_a != NetworkClass::Internet || class_b != NetworkClass::Internet {
        return false;
    }
    match (ip_a, ip_b) {
        (IpAddr::V4(x), IpAddr::V4(y)) => x.octets()[..3] == y.octets()[..3],
        (IpAddr::V6(x), IpAddr::V6(y)) => x.segments()[..4] == y.segments()[..4],
        _ => false,
    }
}

/// Who is calling, as device sign-in records and judges it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Peer {
    pub source: Source,
    /// `127.0.0.1`, a device's canonical address, or `unknown`.
    pub address: String,
    pub network: NetworkClass,
    /// Over TLS: a request through the built-in tunnel, or one the
    /// server build's trusted proxy says came over https.
    pub tls: bool,
}

impl Peer {
    /// The peer of an HTTP request, from what the outer layers stored on
    /// it (`server::middleware::source_of`, `ThroughBuiltInTunnel`,
    /// `server::https::ProxiedHttps`).
    pub fn of_request(ext: &axum::http::Extensions) -> Peer {
        let tls = ext
            .get::<crate::server::source::ThroughBuiltInTunnel>()
            .is_some()
            || crate::server::https::proxied_https(ext);
        Peer::new(crate::server::middleware::source_of(ext), tls)
    }

    /// The peer of a request from `source`; `over_tls` when it came through
    /// the built-in tunnel (`server::source::ThroughBuiltInTunnel`) or, for
    /// a proxied visitor, when the trusted proxy says it came over https.
    /// Ignored for any other source: a client's own word never makes it TLS.
    pub fn new(source: Source, over_tls: bool) -> Peer {
        // A proxied visitor is placed by the address the proxy reports, as
        // a device is; one at this machine's loopback by none.
        let address = match (source, source.network_address()) {
            (Source::Local, _) => "127.0.0.1".to_string(),
            (Source::Lan(_) | Source::Proxied(_), Some(ip)) => {
                crate::server::addr::canonical(ip).to_string()
            }
            _ => UNKNOWN_ADDRESS.to_string(),
        };
        let network = match source {
            Source::Local => NetworkClass::Local,
            _ => network_class(&address),
        };
        Peer {
            source,
            address,
            network,
            tls: matches!(source, Source::Tunnel | Source::Proxied(_)) && over_tls,
        }
    }

    /// Why `code` and `token` may not be used from here over plain HTTP,
    /// or `None` when they may: over TLS, or from the local network
    /// (`docs/mobile.md` section 8; web 975270160).
    pub fn plain_http_refusal(&self) -> Option<&'static str> {
        if self.tls {
            return None;
        }
        match self.network {
            NetworkClass::Local => None,
            NetworkClass::Internet => Some(HTTPS_REQUIRED),
            NetworkClass::Unknown => Some(UNPLACED),
        }
    }
}

/// The host of a configured address (`http://name:port/...`), lower case.
fn url_host(url: Option<&str>) -> Option<String> {
    let parsed = url::Url::parse(url?).ok()?;
    let host = parsed.host_str()?.trim_matches(|c| c == '[' || c == ']');
    Some(host.to_ascii_lowercase())
}

/// Whether the approval page may name this `Host` (as a device sent it) as
/// an address of this server (web `public_base.host_is_recognised`): a
/// loopback name, one of this machine's own addresses, the tunnel's host
/// or the configured feed address's host. Otherwise the page says "an
/// address this server does not recognise".
pub fn host_is_recognised(ctx: &AppState, host: &str) -> bool {
    let Some((name, _)) = crate::server::source::split_authority(host) else {
        return false;
    };
    if name.is_empty() {
        return false;
    }
    if crate::server::source::is_loopback_name(&name) {
        return true;
    }
    let cfg = ctx.server_config();
    let known = [
        url_host(cfg.host_server.as_deref()),
        url_host(cfg.websocket_url.as_deref()),
    ];
    if known.iter().flatten().any(|k| *k == name) {
        return true;
    }
    crate::server::addr::parse(&name).is_some_and(|ip| {
        crate::server::addr::own_addresses_cached()
            .iter()
            .any(|own| crate::server::addr::canonical(*own) == ip)
    })
}

/// A device on a public address over plain HTTP.
#[cfg(feature = "desktop")]
pub const HTTPS_REQUIRED: &str = concat!(
    "This device is not on your local network. Sign in through \
",
    crate::product_name!(),
    "'s ngrok address, which uses https."
);
/// A device on a public address over plain HTTP.
#[cfg(not(feature = "desktop"))]
pub const HTTPS_REQUIRED: &str =
    "This device reached OpenAlgo without https. Sign in at the server's https address.";
/// A caller behind a tunnel or proxy that is not the built-in one.
#[cfg(feature = "desktop")]
pub const UNPLACED: &str = concat!(
    crate::product_name!(),
    " cannot tell which network this device connects \
from. Sign in from your local network or through ",
    crate::product_name!(),
    "'s own ngrok address."
);
/// A caller behind a tunnel or proxy that is not the trusted one.
#[cfg(not(feature = "desktop"))]
pub const UNPLACED: &str = "OpenAlgo cannot tell which network this device connects from. \
Sign in at the server's https address.";

#[cfg(test)]
mod tests;
