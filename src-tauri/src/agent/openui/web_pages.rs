//! The web pages one turn's own web steps returned or opened, for a view to
//! cite.
//!
//! A view never fetches a page. It may cite pages with `WebSources`, so its
//! Sources line names where figures written into it came from, and
//! `render_ui` accepts a citation only for a URL that this turn's web search,
//! research or page read returned or opened. The two match on
//! [`citation_key`]: the same scheme, host, port, path and query, only the
//! fragment ignored.

use crate::agent::outbound::place::is_local_name;
use crate::agent::words::printable;
use crate::flow::nodes::http::guard::{is_refused, same_host};
use crate::flow::nodes::http::url::urlsplit;
use parking_lot::Mutex;
use std::collections::HashSet;
use std::net::IpAddr;
use std::sync::Arc;
use url::{Host, Url};

/// Longest URL a view may cite.
const MAX_URL_CHARS: usize = 2048;

/// Pages one turn keeps; a turn's searches return a few dozen at most.
const MAX_PAGES: usize = 300;

const UNREADABLE: &str = "a cited URL cannot be read as an address";
const NOT_PUBLIC: &str =
    "a cited page must be on the public web, not this machine or a private network";
const OWN: &str = "a cited page must be on another site, not on OpenAlgo itself";

/// A turn's page record, shared by every tool of its run.
#[derive(Debug, Clone, Default)]
pub struct WebPages {
    seen: Arc<Mutex<HashSet<String>>>,
    /// The host the trader's own OpenAlgo answers at, where it has one.
    own: Option<String>,
}

impl WebPages {
    /// The record of a turn in an OpenAlgo that answers at `own`, the address
    /// it is set up with.
    pub fn beside(own: Option<&str>) -> WebPages {
        WebPages {
            own: own.and_then(site),
            ..WebPages::default()
        }
    }

    /// Why a view cannot cite `url`, whoever returned it; `None` when it can.
    pub fn refusal(&self, url: &str) -> Option<String> {
        let own = || self.own.is_some() && site(url) == self.own;
        refusal(url).or_else(|| own().then(|| OWN.into()))
    }

    /// Record a page a web step returned or opened, when it can be cited.
    pub fn note(&self, url: &str) {
        let exact = without_fragment(url.trim());
        if let Ok(key) = citation_key(exact) {
            let mut pages = self.seen.lock();
            if pages.len() < MAX_PAGES {
                pages.insert(key);
            }
        }
    }

    /// Whether this turn's web steps returned or opened `url`.
    pub fn has(&self, url: &str) -> bool {
        citation_key(without_fragment(url)).is_ok_and(|key| self.seen.lock().contains(&key))
    }
}

/// The host an address is at, written in one way.
fn site(url: &str) -> Option<String> {
    let url = Url::parse(url).ok()?;
    Some(url.host_str()?.trim_end_matches('.').to_lowercase())
}

fn without_fragment(url: &str) -> &str {
    url.split('#').next().unwrap_or_default()
}

/// Why `url` cannot be cited, or `None` when it can.
///
/// A citation is an http or https address on the public web, with a host and
/// no login, holding no white space, quote, bracket, backslash or character
/// that is invisible when shown. Its host is not this machine, not a name or
/// an address of a private network, and not a numeric address written in any
/// way but four plain numbers.
pub(super) fn refusal(url: &str) -> Option<String> {
    citation_key(url).err()
}

/// The form a cited address and a recorded page must share to match, or why
/// the address cannot be cited.
fn citation_key(url: &str) -> Result<String, String> {
    if url.is_empty() {
        return Err("a cited page needs its URL".into());
    }
    if url.chars().count() > MAX_URL_CHARS {
        return Err(format!(
            "a cited URL is longer than {MAX_URL_CHARS} characters"
        ));
    }
    let is_unsafe =
        |char: char| char.is_whitespace() || char.is_control() || "\"'<>`\\".contains(char);
    if url.chars().any(is_unsafe) {
        return Err("a cited URL holds a space, a quote, a bracket or a control character".into());
    }
    if !url.chars().all(printable) {
        return Err("a cited URL holds an invisible formatting character".into());
    }
    let parts = urlsplit(url).map_err(|_| UNREADABLE)?;
    let port = parts.port().map_err(|_| UNREADABLE)?;
    let scheme = parts.scheme.to_lowercase();
    let standard = match scheme.as_str() {
        "http" => 80,
        "https" => 443,
        _ => return Err("only http and https pages can be cited".into()),
    };
    let host = parts.hostname().filter(|host| !host.is_empty());
    let host = host.ok_or("a cited URL names no site")?;
    if parts.netloc.contains('@') {
        return Err("a cited URL carries a user name or password".into());
    }
    if let Some(reason) = host_refusal(url, &host) {
        return Err(reason.into());
    }
    let port = port.filter(|port| *port != standard);
    let port = port.map(|port| format!(":{port}")).unwrap_or_default();
    let host = if host.contains(':') {
        format!("[{host}]")
    } else {
        host
    };
    let path = if parts.path.is_empty() {
        "/"
    } else {
        &parts.path
    };
    let query = if parts.query.is_empty() {
        String::new()
    } else {
        format!("?{}", parts.query)
    };
    Ok(format!("{scheme}://{host}{port}{path}{query}"))
}

/// Why a cited page's host is not a public site, as the browser that opens
/// the page would read it.
fn host_refusal(url: &str, host: &str) -> Option<&'static str> {
    let Ok(parsed) = Url::parse(url) else {
        return Some(UNREADABLE);
    };
    match parsed.host() {
        Some(Host::Ipv4(address)) => {
            if address.to_string() != host {
                return Some("a cited URL's numeric address is not written as a plain IP address");
            }
            is_refused(IpAddr::V4(address)).then_some(NOT_PUBLIC)
        }
        Some(Host::Ipv6(address)) => is_refused(IpAddr::V6(address)).then_some(NOT_PUBLIC),
        Some(Host::Domain(name)) => {
            let name = name.trim_end_matches('.').to_lowercase();
            if is_local_name(&name) {
                return Some(NOT_PUBLIC);
            }
            (!same_host(url, host)).then_some(UNREADABLE)
        }
        None => Some("a cited URL names no site"),
    }
}
