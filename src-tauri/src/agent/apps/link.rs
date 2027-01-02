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

use super::policy::{one_spelling, whereabouts, Place, Viewer};
use super::reach::{self, refused, REFUSED};
use crate::agent::outbound::place::Place as Seen;
use crate::agent::reply::Refusal;
use crate::state::AppState;
use serde_json::{json, Value};
use url::{Host, Url};

const MAX_LINK_CHARS: usize = 2048;

pub const UNREADABLE: &str = "Only http and https links of at most 2,048 characters, without a user name or password, can be opened.";
pub(super) const OURS: &str = "A view cannot open a page of OpenAlgo or of this computer.";
pub(super) const ON_THE_NETWORK: &str =
    "A view cannot open a page on your own network: its connector is not on it.";

/// The link `named` of a page of `viewer`'s chat, as the trader is shown it
/// and opens it. Blocking.
pub fn checked(
    app: &AppState,
    viewer: &Viewer,
    chat: i64,
    digest: &str,
    named: &str,
) -> Result<Value, Refusal> {
    let (_, spec) = reach::shown(app, &viewer.user, chat, digest)?;
    let place = Place::of(app, &spec.url, viewer).map_err(reach::failed)?;
    let url = judged(&place, named).map_err(|why| refused(403, why, REFUSED))?;
    Ok(json!({ "url": url.as_str() }))
}

/// The address the link `named` stands for, or why the trader is not asked.
pub(super) fn judged(place: &Place, named: &str) -> Result<Url, &'static str> {
    let (url, to) = read(named).ok_or(UNREADABLE)?;
    match place.keeps_from(&url, &to) {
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

/// A host named on its own.
fn host_of(name: &str) -> Option<Host<String>> {
    let url = Url::parse(&format!("http://{name}/")).ok()?;
    url.host().and_then(one_spelling)
}

impl Place {
    /// Why a page seen here may not have the trader open `url`, which is at
    /// the host `to`; none when it may.
    fn keeps_from(&self, url: &Url, to: &Host<String>) -> Option<&'static str> {
        let our_port = url
            .port_or_known_default()
            .is_none_or(|port| self.ports.contains(&port));
        let mut public = self.public_hosts.iter().filter_map(|own| host_of(own));
        let is_ours = public.any(|own| own == *to);
        match whereabouts(to) {
            Seen::ThisComputer => (our_port || !self.here).then_some(OURS),
            Seen::Never => Some(ON_THE_NETWORK),
            _ if is_ours => Some(OURS),
            Seen::Internet => None,
            Seen::Network if our_port => Some(OURS),
            Seen::Network => {
                let in_reach = self.connector.as_ref().is_some_and(|connector| {
                    let near = [Seen::ThisComputer, Seen::Network];
                    connector == to || (self.seen_here && near.contains(&whereabouts(connector)))
                });
                (!in_reach).then_some(ON_THE_NETWORK)
            }
        }
    }
}
