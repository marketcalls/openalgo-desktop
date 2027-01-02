//! A link a page wants the trader to open: whether they are asked at all.
//!
//! SECURITY: a browser opens a link as it opens an address the trader typed,
//! sign-in and all, and some addresses do something when they are read:
//! OpenAlgo's sign-out does, and so do the pages of many a router. So a page
//! never has the trader open
//!
//! - OpenAlgo, by any name or number it answers at and whatever the port: on
//!   this computer, on the network and at its public hosts;
//! - this computer, unless the page's connector runs on it, and then never at
//!   a port of OpenAlgo's;
//! - a device on the trader's network, unless the connector is in reach of it
//!   anyway.
//!
//! The chat shows the address this answers with and opens that one, so what
//! was judged is what is opened. A public name that leads to a device on the
//! network is not seen through: only the browser that opens it knows where it
//! leads then.

use super::policy::{names_this_computer, Place};
use super::reach::{self, refused, REFUSED};
use crate::agent::outbound::place::{is_local_name, place, Place as Seen};
use crate::agent::providers::egress::unwrap_v4;
use crate::agent::reply::Refusal;
use crate::state::AppState;
use serde_json::{json, Value};
use std::net::IpAddr;
use url::{Host, Url};

const MAX_LINK_CHARS: usize = 2048;

pub const UNREADABLE: &str = "Only http and https links of at most 2,048 characters, without a user name or password, can be opened.";
pub(super) const OURS: &str = "A view cannot open a page of OpenAlgo or of this computer.";
pub(super) const ON_THE_NETWORK: &str =
    "A view cannot open a page on your own network: its connector is not on it.";

/// Names of private networks besides [`is_local_name`]'s: a home's, and those
/// Tailscale gives the trader's own devices.
const PRIVATE_NAMES: [&str; 2] = [".home.arpa", ".ts.net"];

/// Who looks at the page that names a link.
pub struct Viewer<'a> {
    pub user: &'a str,
    /// They look at it on this computer.
    pub here: bool,
    /// The host their browser has OpenAlgo open at.
    pub at: Option<&'a str>,
}

/// The link `named` of a page of `viewer`'s chat, as the trader is shown it
/// and opens it. Blocking.
pub fn checked(
    app: &AppState,
    viewer: &Viewer<'_>,
    chat: i64,
    digest: &str,
    named: &str,
) -> Result<Value, Refusal> {
    let (_, spec) = reach::shown(app, viewer.user, chat, digest)?;
    let place = Place::of(app, &spec.url, viewer.here).map_err(reach::failed)?;
    let url = judged(&place, named, viewer.at).map_err(|why| refused(403, why, REFUSED))?;
    Ok(json!({ "url": url.as_str() }))
}

/// The address the link `named` stands for, or why the trader is not asked.
pub(super) fn judged(
    place: &Place,
    named: &str,
    seen_at: Option<&str>,
) -> Result<Url, &'static str> {
    let (url, to) = read(named).ok_or(UNREADABLE)?;
    match place.keeps_from(&url, &to, seen_at) {
        Some(why) => Err(why),
        None => Ok(url),
    }
}

fn read(named: &str) -> Option<(Url, Host<String>)> {
    let url = Url::parse(named).ok()?;
    let plain = matches!(url.scheme(), "http" | "https")
        && url.username().is_empty()
        && url.password().is_none()
        && named.len() <= MAX_LINK_CHARS
        && url.as_str().len() <= MAX_LINK_CHARS;
    let to = url.host().and_then(one_spelling)?;
    plain.then_some((url, to))
}

/// A host without what only its spelling adds: the dot at the end of a name,
/// and the IPv6 form of an IPv4 number.
fn one_spelling(host: Host<&str>) -> Option<Host<String>> {
    let number = match host {
        Host::Domain(name) => {
            let name = name.trim_end_matches('.').to_ascii_lowercase();
            return (!name.is_empty()).then_some(Host::Domain(name));
        }
        Host::Ipv4(ip) => IpAddr::V4(ip),
        Host::Ipv6(ip) => unwrap_v4(IpAddr::V6(ip)),
    };
    Some(match number {
        IpAddr::V4(ip) => Host::Ipv4(ip),
        IpAddr::V6(ip) => Host::Ipv6(ip),
    })
}

/// A host named on its own, with a port or without.
fn host_of(authority: &str) -> Option<Host<String>> {
    let url = Url::parse(&format!("http://{authority}/")).ok()?;
    url.host().and_then(one_spelling)
}

/// Where a host is, as far as its name or number says.
fn whereabouts(host: &Host<String>) -> Seen {
    let on_the_network = |name: &str| {
        !name.contains('.')
            || is_local_name(name)
            || PRIVATE_NAMES.iter().any(|end| name.ends_with(end))
    };
    match host {
        Host::Domain(name) if names_this_computer(name) => Seen::ThisComputer,
        Host::Domain(name) if on_the_network(name) => Seen::Network,
        Host::Domain(_) => Seen::Internet,
        Host::Ipv4(ip) => place(IpAddr::V4(*ip)),
        Host::Ipv6(ip) => place(IpAddr::V6(*ip)),
    }
}

impl Place {
    /// Why a page seen here may not have the trader open `url`, which is at
    /// the host `to`; none when it may.
    fn keeps_from(
        &self,
        url: &Url,
        to: &Host<String>,
        seen_at: Option<&str>,
    ) -> Option<&'static str> {
        let our_port = url
            .port_or_known_default()
            .is_none_or(|port| self.ports.contains(&port));
        let public = self.public_hosts.iter().map(String::as_str);
        let is_ours = public.chain(seen_at).filter_map(host_of).any(|o| o == *to);
        let connector = self.connector.as_ref();
        let connector = connector.and_then(|host| host_of(&host.to_string()));
        match whereabouts(to) {
            Seen::ThisComputer => (our_port || !self.here).then_some(OURS),
            Seen::Never => Some(ON_THE_NETWORK),
            _ if is_ours => Some(OURS),
            Seen::Internet => None,
            Seen::Network if our_port => Some(OURS),
            Seen::Network => {
                let in_reach = connector.as_ref().is_some_and(|connector| {
                    let near = [Seen::ThisComputer, Seen::Network];
                    connector == to || (self.seen_here && near.contains(&whereabouts(connector)))
                });
                (!in_reach).then_some(ON_THE_NETWORK)
            }
        }
    }
}
