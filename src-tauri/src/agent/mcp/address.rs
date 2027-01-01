//! Where a connector the trader adds may point (the web's `check_url`,
//! `address_refusal` and `_is_this_apps_mcp` in `mcp/store.py`).
//!
//! - https anywhere, or http to this computer only: a header may carry a
//!   key, which never crosses a network in the clear.
//! - No user name, password, key-like query parameter or fragment: an
//!   address is shown on the page and written to the log.
//! - Never a link-local, multicast or reserved address, by its number or by
//!   what its name resolves to now. The host is classed by the guard every
//!   model endpoint goes through (`providers::base_url`), and the request
//!   resolves names through the same rule again (`providers::egress`), so a
//!   name that later moves there is refused as it connects.
//! - Never this app's own `/mcp`: that server offers OpenAlgo's order tools,
//!   and through it the Agent would trade outside the order tools' approval
//!   and limits.
//!
//! Private and loopback addresses are allowed: a connector on the trader's
//! own computer or network is an ordinary one.

use crate::agent::providers::base_url::{self, HostClass};
use crate::agent::providers::egress::{is_refused, unwrap_v4, Lookup, SystemLookup};
use crate::state::AppState;
use std::net::IpAddr;
use std::time::Duration;
use url::{Host, Url};

const MAX_URL_CHARS: usize = 2048;

/// How long the check waits for a name to resolve; the request resolves it
/// again under its own limits.
const LOOKUP_WAIT: Duration = Duration::from_secs(5);

pub const REFUSED: &str = "OpenAlgo does not connect to this address: it is a link-local, multicast or reserved network address, such as a cloud metadata service.";
pub const OWN_SERVER: &str = "That address is OpenAlgo's own MCP server. The agent already has OpenAlgo's tools, with your approval for orders; add a different server.";

/// Query parameters that carry a key, by their decoded name.
const KEY_PARAMETERS: [&str; 11] = [
    "apikey",
    "api_key",
    "api-key",
    "key",
    "token",
    "accesstoken",
    "access_token",
    "access-token",
    "auth",
    "secret",
    "password",
];

/// Where this app itself answers: its port on this computer, and the
/// address its tunnel or proxy is reached at.
pub struct OwnServer {
    pub port: u16,
    pub public_host: Option<String>,
}

impl OwnServer {
    pub fn of(app: &AppState) -> OwnServer {
        let config = app.server_config();
        OwnServer {
            port: config.http_port,
            public_host: crate::server::https::tunnel_host(&config),
        }
    }

    /// Whether an address is this app's `/mcp`: on this computer at the
    /// app's own port or a reverse proxy's default one, or at the public
    /// address.
    fn is_at(&self, url: &Url) -> bool {
        if !names_mcp(url.path()) {
            return false;
        }
        if is_this_computer(url) {
            let port = url.port_or_known_default();
            return port == Some(self.port) || matches!(port, Some(80 | 443));
        }
        let host = url.host_str().unwrap_or_default().trim_end_matches('.');
        self.public_host
            .as_deref()
            .is_some_and(|own| own.eq_ignore_ascii_case(host))
    }
}

/// This computer by name, or by a loopback, unspecified or own address.
pub(super) fn is_this_computer(url: &Url) -> bool {
    base_url::host_class(url) == Some(HostClass::Loopback)
        || number_of(url).map(unwrap_v4).is_some_and(|ip| {
            ip.is_unspecified() || crate::server::addr::own_addresses_cached().contains(&ip)
        })
}

/// Whether a path is `/mcp` or under it, however it is spelled.
fn names_mcp(path: &str) -> bool {
    let decoded = urlencoding::decode(path).unwrap_or(path.into());
    let first = decoded.split('/').find(|part| !part.is_empty());
    first.is_some_and(|part| part.eq_ignore_ascii_case("mcp"))
}

fn carries_a_key(url: &Url) -> bool {
    url.query_pairs().any(|(name, _)| {
        KEY_PARAMETERS
            .iter()
            .any(|key| name.trim().eq_ignore_ascii_case(key))
    })
}

/// A connector's address as it is saved and requested, or the sentence that
/// refuses it. Reads the text only; [`resolves_to_refused`] looks its name
/// up.
pub fn checked(raw: Option<&str>, own: &OwnServer) -> Result<Url, String> {
    let text = raw.unwrap_or_default().trim();
    if text.is_empty() {
        return Err("Enter the connector's address.".into());
    }
    if text.chars().count() > MAX_URL_CHARS {
        return Err(format!(
            "The address may be at most {} characters.",
            MAX_URL_CHARS
        ));
    }
    let url = base_url::check(text).map_err(|refused| match refused.as_str() {
        base_url::BAD_CHARACTERS => {
            "The address must not contain spaces or control characters.".to_string()
        }
        base_url::BAD_SCHEME => "The address must start with https://.".to_string(),
        base_url::HAS_CREDENTIALS => {
            "The address must not carry a user name or password.".to_string()
        }
        base_url::NO_HOST => "The address must name a host.".to_string(),
        base_url::METADATA => REFUSED.to_string(),
        _ => "The address could not be read. Check it and try again.".to_string(),
    })?;
    if url.scheme() == "http" && base_url::host_class(&url) != Some(HostClass::Loopback) {
        return Err(
            "Use an https address. Plain http is allowed only for a server on this computer."
                .into(),
        );
    }
    if carries_a_key(&url) {
        return Err("Put a key in a header, not in the address.".into());
    }
    if url.fragment().is_some() {
        return Err("The address must not end with a # part.".into());
    }
    if number_of(&url).is_some_and(never_dialled) {
        return Err(REFUSED.into());
    }
    if own.is_at(&url) {
        return Err(OWN_SERVER.into());
    }
    Ok(url)
}

/// Whether two addresses are of one server: the same scheme, host and port.
/// One that cannot be read is of no other's.
pub fn same_server(one: &str, other: &str) -> bool {
    match (Url::parse(one), Url::parse(other)) {
        (Ok(one), Ok(other)) => one.origin() == other.origin(),
        _ => false,
    }
}

/// The address a host written as a number means.
fn number_of(url: &Url) -> Option<IpAddr> {
    match url.host()? {
        Host::Domain(_) => None,
        Host::Ipv4(ip) => Some(IpAddr::V4(ip)),
        Host::Ipv6(ip) => Some(IpAddr::V6(ip)),
    }
}

/// Link-local, multicast or reserved (240.0.0.0/4).
pub(super) fn never_dialled(ip: IpAddr) -> bool {
    is_refused(ip)
        || match unwrap_v4(ip) {
            IpAddr::V4(ip) => ip.is_multicast() || ip.octets()[0] >= 240,
            IpAddr::V6(ip) => ip.is_multicast(),
        }
}

/// Whether a connector's name resolves now to an address OpenAlgo never
/// dials, so the trader is told why before a request fails. A name that does
/// not resolve is not refused: the request says so.
pub async fn resolves_to_refused(url: &Url) -> bool {
    resolves_with(url, &SystemLookup).await
}

/// [`resolves_to_refused`] through a given lookup (a test's).
pub async fn resolves_with(url: &Url, lookup: &dyn Lookup) -> bool {
    let Some(Host::Domain(name)) = url.host() else {
        return false;
    };
    let looking = lookup.lookup(name.to_string());
    match tokio::time::timeout(LOOKUP_WAIT, looking).await {
        Ok(Ok(found)) => found.iter().any(|address| never_dialled(address.ip())),
        _ => false,
    }
}
