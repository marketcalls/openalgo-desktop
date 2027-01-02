//! Where an address named from outside leads, for the requests that follow
//! one: a connector's sign-in (`mcp::oauth::reach`), its media
//! (`agent::media::fetch`) and a web page (`websearch::page_reader`). A name
//! is looked up once, every address it has is judged, and the request connects
//! to those same addresses ([`pinned`]), so it cannot change in between. TLS
//! still checks the name.

use crate::agent::mcp::address::never_dialled;
use crate::agent::providers::egress::{unwrap_v4, GuardedResolver, Lookup};
use crate::flow::nodes::http::guard;
use std::net::{IpAddr, SocketAddr};
use std::time::Duration;
use url::{Host, Url};

const LOOKUP_TIME: Duration = Duration::from_secs(5);

/// Where an address is, seen from here.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Place {
    ThisComputer,
    Network,
    Internet,
    Never,
}

pub fn place(ip: IpAddr) -> Place {
    let ip = unwrap_v4(ip);
    if never_dialled(ip) {
        Place::Never
    } else if ip.is_loopback()
        || ip.is_unspecified()
        || crate::server::addr::own_addresses_cached().contains(&ip)
    {
        Place::ThisComputer
    } else if guard::is_refused(ip) {
        Place::Network
    } else {
        Place::Internet
    }
}

/// A name only this computer or the trader's own network answers to, in lower
/// case and without a dot at its end.
pub fn is_local_name(name: &str) -> bool {
    let local = [".localhost", ".local", ".internal", ".lan"];
    name == "localhost" || local.iter().any(|end| name.ends_with(end))
}

/// The addresses of a URL's host; nothing when it has none, or none was
/// answered in time.
pub async fn resolve(lookup: &dyn Lookup, url: &Url) -> Option<Vec<SocketAddr>> {
    let name = match url.host()? {
        Host::Ipv4(ip) => return Some(vec![SocketAddr::new(ip.into(), 0)]),
        Host::Ipv6(ip) => return Some(vec![SocketAddr::new(ip.into(), 0)]),
        Host::Domain(name) => name.to_string(),
    };
    let looking = lookup.lookup(name);
    match tokio::time::timeout(LOOKUP_TIME, looking).await {
        Ok(Ok(found)) if !found.is_empty() => Some(found),
        _ => None,
    }
}

/// A client for one request to `url`, which connects to `addresses` alone.
/// It follows no redirect and uses no proxy, which would look the name up
/// itself.
pub fn pinned(url: &Url, addresses: &[SocketAddr]) -> Result<reqwest_agent::ClientBuilder, String> {
    Ok(
        crate::agent::run::client::client_rules(GuardedResolver::system())?
            .no_proxy()
            .pool_max_idle_per_host(0)
            .resolve_to_addrs(url.host_str().unwrap_or_default(), addresses),
    )
}

/// Why no request goes to an address.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NotDialled {
    /// Its host has no address.
    Unknown,
    /// Its host has an address that is somewhere else.
    Elsewhere,
    NoClient,
}

/// A client for one request to `url` ([`pinned`]), whose host has its every
/// address at `wanted`.
pub async fn dialled(
    lookup: &dyn Lookup,
    url: &Url,
    wanted: Place,
) -> Result<reqwest_agent::ClientBuilder, NotDialled> {
    let found = resolve(lookup, url).await.ok_or(NotDialled::Unknown)?;
    if !found.iter().all(|address| place(address.ip()) == wanted) {
        return Err(NotDialled::Elsewhere);
    }
    // The model client's crate turns gzip on for every client here. It would
    // be decoded without a bound, and its header gone before it is read.
    pinned(url, &found)
        .map(|rules| rules.no_gzip().no_deflate().no_brotli().no_zstd())
        .map_err(|_| NotDialled::NoClient)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_address_has_its_place() {
        for (address, expected) in [
            ("8.8.8.8", Place::Internet),
            ("127.0.0.1", Place::ThisComputer),
            ("127.9.9.9", Place::ThisComputer),
            ("0.0.0.0", Place::ThisComputer),
            ("::1", Place::ThisComputer),
            ("::ffff:127.0.0.1", Place::ThisComputer),
            ("10.1.2.3", Place::Network),
            ("100.64.0.9", Place::Network),
            ("fd12::1", Place::Network),
            ("::ffff:10.1.2.3", Place::Network),
            ("64:ff9b::10.1.2.3", Place::Network),
            ("2002:a01:203::1", Place::Network),
            ("168.63.129.16", Place::Network),
            ("169.254.169.254", Place::Never),
            ("::ffff:169.254.169.254", Place::Never),
            ("fd00:ec2::254", Place::Never),
            ("224.0.0.1", Place::Never),
            ("255.255.255.255", Place::Never),
        ] {
            assert_eq!(place(address.parse().unwrap()), expected, "{}", address);
        }
    }
}
