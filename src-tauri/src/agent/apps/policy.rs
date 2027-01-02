//! What a connector's page may load and talk to (the web's `csp.ts`, which
//! the chat still runs as a second layer, and `FRAME_POLICY`).
//!
//! A page names hosts in `_meta.ui.csp`: those it talks to and those it loads
//! from. They become the policy its frame is sent with ([`Network::header`]),
//! so they hold whatever the page or the chat around it does.
//!
//! SECURITY: no page's policy ever reaches OpenAlgo:
//!
//! - It never names `'self'`, nor any address OpenAlgo answers at: its public
//!   hosts, the numbers of this computer's own, and every port it uses, under
//!   every name of this computer ([`Place`]).
//! - Plain http reaches this computer alone. OpenAlgo speaks nothing else
//!   here, so a name that leads to this computer does not reach it either.
//! - A host on this computer is given to a page only where its connector runs
//!   on this computer, and the trader looks at it on this computer: on a
//!   phone, or with the server build, the same name is the visitor's own
//!   device.
//! - A number of the trader's network is given only to the page of a
//!   connector at that number.

use super::store::KeptPage;
use crate::agent::mcp::address::is_this_computer;
use crate::agent::mcp::apps::page::MAX_DOMAINS;
use crate::agent::outbound::place::{place, Place as Seen};
use crate::config::{DEFAULT_HTTP_PORT, DEFAULT_WS_PORT, DEV_HTTP_PORT, DEV_WS_PORT};
use crate::db::sqlite::credentials;
use crate::edition;
use crate::error::Result;
use crate::state::AppState;
use std::net::IpAddr;
use url::{Host, Url};

/// The most characters of one declared host, and of a refused one as the
/// trader is shown it.
const MAX_HOST_CHARS: usize = 300;
const SHOWN_CHARS: usize = 120;
/// The most characters the declared hosts add to the policy, which travels as
/// one header. A host past it is refused.
const MAX_HOSTS_IN_HEADER: usize = 12_000;
/// How many directives name what a page loads from, and what it talks to.
const LOADS: usize = 5;
const TALKS: usize = 1;

/// Where a page is shown, and where OpenAlgo is from there.
pub struct Place {
    /// The ports OpenAlgo answers at on this computer.
    pub(super) ports: Vec<u16>,
    /// The hosts OpenAlgo and its feed answer at besides this computer's own,
    /// those a broker sends the trader back to among them.
    pub(super) public_hosts: Vec<String>,
    /// The host of the page's connector.
    pub(super) connector: Option<Host<String>>,
    /// Whoever looks at the page does so on this computer.
    pub(super) seen_here: bool,
    /// The connector is on this computer, and so is whoever looks at its page.
    pub(super) here: bool,
}

impl Place {
    /// For a page of the connector at `url`, seen from this computer or not.
    /// Blocking.
    pub fn of(app: &AppState, url: &str, seen_here: bool) -> Result<Place> {
        let config = app.server_config();
        let url = Url::parse(url).ok();
        let seen_here = seen_here && !edition::SERVER;
        let mut public = credentials::redirect_urls(&*app.sqlite.conn()?)?;
        public.extend(config.host_server);
        public.extend(config.websocket_url);
        public.extend(config.redirect_url);
        Ok(Place {
            ports: vec![
                config.http_port,
                config.ws_port,
                app.listening_port(),
                DEFAULT_HTTP_PORT,
                DEFAULT_WS_PORT,
                DEV_HTTP_PORT,
                DEV_WS_PORT,
            ],
            public_hosts: public.iter().filter_map(|url| public_host(url)).collect(),
            seen_here,
            here: seen_here && url.as_ref().is_some_and(is_this_computer),
            connector: url.and_then(|url| url.host().map(|host| host.to_owned())),
        })
    }

    /// Whether the page may be given a host on this computer at all.
    pub fn is_here(&self) -> bool {
        self.here
    }

    /// A host as the policy names it; none for one a page does not get.
    fn allowed(&self, named: &str, sockets: bool) -> Option<String> {
        let source = Source::read(named)?;
        let secure = match source.scheme.as_str() {
            "https" => true,
            "http" => false,
            "wss" if sockets => true,
            "ws" if sockets => false,
            _ => return None,
        };
        let bare = source.host.strip_prefix("*.").unwrap_or(&source.host);
        let any_under = (source.host != bare).then(|| format!(".{bare}"));
        let is_own = |own: &String| {
            own == bare || any_under.as_ref().is_some_and(|under| own.ends_with(under))
        };
        if self.public_hosts.iter().any(is_own) {
            return None;
        }
        let allowed = match number(bare)? {
            _ if names_this_computer(bare) => {
                let port = source.port.filter(|port| !self.ports.contains(port));
                // A policy names an IPv6 address in no way a browser reads.
                let readable = matches!(source.host.as_str(), "localhost" | "127.0.0.1");
                self.here && readable && port.is_some()
            }
            Some(ip) => {
                let connectors = self.connector.as_ref().is_some_and(|host| match host {
                    Host::Ipv4(own) => IpAddr::V4(*own) == ip,
                    _ => false,
                });
                secure
                    && source.host == ip.to_string()
                    && match place(ip) {
                        Seen::Internet => true,
                        Seen::Network => connectors,
                        Seen::ThisComputer | Seen::Never => false,
                    }
            }
            None => secure && is_dotted(bare),
        };
        allowed.then(|| source.written())
    }
}

/// One host a page declared: `<scheme>://<host>[:<port>]`.
struct Source {
    scheme: String,
    host: String,
    port: Option<u16>,
}

impl Source {
    /// Read one that is nothing more: no path, query, user, quote or space,
    /// which would end the host in a policy and begin another rule.
    fn read(named: &str) -> Option<Source> {
        let breaks = |c: char| c.is_whitespace() || c.is_control() || "'\";,\\/?#@".contains(c);
        let (scheme, rest) = named.split_once("://")?;
        let rest = rest.strip_suffix('/').unwrap_or(rest);
        if named.chars().count() > MAX_HOST_CHARS || rest.contains(breaks) {
            return None;
        }
        let (host, port) = match rest.split_once(':') {
            Some((host, port)) => (host, Some(number_of_port(port)?)),
            None => (rest, None),
        };
        Some(Source {
            scheme: scheme.to_ascii_lowercase(),
            host: host.to_ascii_lowercase(),
            port,
        })
    }

    fn written(&self) -> String {
        let port = self.port.map(|port| format!(":{port}"));
        format!(
            "{}://{}{}",
            self.scheme,
            self.host,
            port.unwrap_or_default()
        )
    }
}

fn number_of_port(text: &str) -> Option<u16> {
    let plain = text.bytes().all(|c| c.is_ascii_digit()) && !text.starts_with('0');
    text.parse().ok().filter(|_| plain)
}

/// The address a host is, where a browser reads it as one however it is
/// written (`127.1`, `0x7f.1`); nothing for a host no browser reads.
fn number(host: &str) -> Option<Option<IpAddr>> {
    let url = Url::parse(&format!("https://{host}/")).ok()?;
    Some(match url.host()? {
        Host::Ipv4(ip) => Some(IpAddr::V4(ip)),
        Host::Ipv6(ip) => Some(IpAddr::V6(ip)),
        Host::Domain(_) => None,
    })
}

/// The host of an address OpenAlgo answers at, unless it is this computer,
/// which [`names_this_computer`] knows whatever the settings say.
fn public_host(own: &str) -> Option<String> {
    let own = Url::parse(own).ok()?;
    let host = own.host_str()?.trim_end_matches('.').to_ascii_lowercase();
    (!names_this_computer(&host)).then_some(host)
}

/// Every name and number of this computer, `ipc.localhost` and the other
/// names a web view gives its own pages among them.
pub(super) fn names_this_computer(host: &str) -> bool {
    host == "localhost"
        || host.ends_with(".localhost")
        || number(host)
            .flatten()
            .is_some_and(|ip| place(ip) == Seen::ThisComputer)
}

/// A name of at least two labels, as the internet's are.
fn is_dotted(host: &str) -> bool {
    let is_label = |label: &str| {
        let of_name = |c: u8| c.is_ascii_lowercase() || c.is_ascii_digit();
        let (bytes, inner) = (label.as_bytes(), |c: &u8| of_name(*c) || *c == b'-');
        (1..=63).contains(&bytes.len())
            && of_name(bytes[0])
            && of_name(bytes[bytes.len() - 1])
            && bytes.iter().all(inner)
    };
    host.contains('.') && host.split('.').all(is_label)
}

/// The hosts a page may load from and talk to, and those it may not.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Network {
    pub connect: Vec<String>,
    pub resources: Vec<String>,
    /// As the page named them, for the trader to read.
    pub refused: Vec<String>,
}

impl Network {
    pub fn of(page: &KeptPage, place: &Place) -> Network {
        let mut network = Network::default();
        let mut room = MAX_HOSTS_IN_HEADER;
        let mut kept = |declared: &[String], sockets: bool, times: usize| {
            let mut kept: Vec<String> = Vec::new();
            for named in declared {
                let Some(host) = place.allowed(named, sockets) else {
                    network.refused.push(shown(named));
                    continue;
                };
                if kept.contains(&host) {
                    continue;
                }
                let takes = (host.len() + 1) * times;
                if kept.len() == MAX_DOMAINS || takes > room {
                    network.refused.push(shown(named));
                    continue;
                }
                room -= takes;
                kept.push(host);
            }
            kept
        };
        let connect = kept(&page.connect, true, TALKS);
        let resources = kept(&page.resources, false, LOADS);
        Network {
            connect,
            resources,
            ..network
        }
    }

    /// The policy its frame is sent with. The frame has no origin of its own
    /// (`sandbox` without `allow-same-origin`): it reads no cookie, no storage
    /// and no page of OpenAlgo's, opens no window, downloads nothing and asks
    /// for nothing in OpenAlgo's name.
    pub fn header(&self) -> String {
        let loads: String = self.resources.iter().map(|h| format!(" {h}")).collect();
        let talks = match self.connect.is_empty() {
            true => "'none'".to_string(),
            false => self.connect.join(" "),
        };
        [
            "sandbox allow-scripts allow-forms".to_string(),
            "default-src 'none'".to_string(),
            format!("script-src 'unsafe-inline' 'unsafe-eval' 'wasm-unsafe-eval'{loads}"),
            format!("style-src 'unsafe-inline'{loads}"),
            format!("font-src data:{loads}"),
            format!("img-src data: blob:{loads}"),
            format!("media-src data: blob:{loads}"),
            format!("connect-src {talks}"),
            "worker-src blob:".to_string(),
            "frame-src 'none'".to_string(),
            "object-src 'none'".to_string(),
            "base-uri 'none'".to_string(),
            "form-action 'none'".to_string(),
            "frame-ancestors 'self'".to_string(),
        ]
        .join("; ")
    }
}

/// A refused host on one line, cut for reading.
fn shown(named: &str) -> String {
    let flat = named.chars().map(|c| if c.is_control() { ' ' } else { c });
    let flat = flat.collect::<String>();
    let flat = flat.trim();
    match flat.chars().count() > SHOWN_CHARS {
        true => flat.chars().take(SHOWN_CHARS - 3).collect::<String>() + "...",
        false => flat.to_string(),
    }
}
