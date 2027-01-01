//! The requests of a connector's sign-in, and which servers they may reach.
//!
//! The connector's own server is the trader's choice and may be anywhere a
//! connector may be (`super::super::address`). Every other server is named by
//! a document from outside, so it could be meant to make OpenAlgo ask this
//! computer or its network for something:
//!
//! - It must be https, unless it and the connector are both on this computer.
//! - A connector on the internet leads to addresses on the internet only, and
//!   only one on this computer leads to this computer, never to OpenAlgo
//!   itself.
//! - A name is looked up once, every address it has is checked, and the
//!   request connects to those addresses, so it cannot change in between. TLS
//!   still checks the name.
//!
//! No redirect is followed, no proxy is used (one would look the name up
//! itself), an answer is read up to [`MAX_BODY`], and nothing here logs an
//! address, a field or a body.

use crate::agent::mcp::address::{is_this_computer, never_dialled};
use crate::agent::providers::egress::{unwrap_v4, GuardedResolver, Lookup};
use crate::flow::nodes::http::guard;
use crate::security::Secret;
use reqwest_agent::{header, Method, RequestBuilder};
use serde_json::{Map, Value};
use std::net::{IpAddr, SocketAddr};
use std::sync::Arc;
use std::time::Duration;
use url::{Host, Url};

/// The most of an answer that is read.
pub const MAX_BODY: usize = 65_536;
const MAX_ADDRESS_CHARS: usize = 2048;
const DOCUMENT_TIME: Duration = Duration::from_secs(5);
const REQUEST_TIME: Duration = Duration::from_secs(10);

/// Where an address is, seen from here.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Place {
    ThisComputer,
    Network,
    Internet,
    Never,
}

fn place(ip: IpAddr) -> Place {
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

/// Whether a server at `target`, named from outside, may be reached for a
/// connector whose own server is at `connector`.
fn may_reach(target: &[Place], connector: &[Place], connector_is_here: bool) -> bool {
    if target.is_empty() || connector.is_empty() || target.contains(&Place::Never) {
        return false;
    }
    let on_the_internet = connector.iter().all(|p| *p == Place::Internet);
    target.iter().all(|place| match place {
        Place::Internet => true,
        Place::Network => !on_the_internet,
        // By its address in the text: a name that moves to this computer
        // once it is saved must not open it.
        Place::ThisComputer => connector_is_here,
        Place::Never => false,
    })
}

/// Why there is no answer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Failed {
    /// The request never left, so the service has seen nothing of it.
    NotSent,
    /// It may have been received, and nothing came back.
    NoAnswer,
}

/// What a service answered.
#[derive(Debug, Default)]
pub struct Answer {
    pub status: u16,
    /// The JSON object it carried; empty when it carried none, or too much.
    pub body: Map<String, Value>,
    /// Its `WWW-Authenticate` header.
    pub challenge: Option<String>,
}

impl Answer {
    pub fn ok(&self) -> bool {
        (200..300).contains(&self.status)
    }

    /// A text of the body.
    pub fn text(&self, name: &str) -> Option<&str> {
        self.body.get(name).and_then(Value::as_str)
    }
}

/// The servers one connector's sign-in may reach.
pub struct Reach {
    connector: Url,
    /// OpenAlgo's own port on this computer.
    own_port: u16,
    lookup: Arc<dyn Lookup>,
}

impl Reach {
    pub fn new(connector: Url, own_port: u16, lookup: Arc<dyn Lookup>) -> Reach {
        Reach {
            connector,
            own_port,
            lookup,
        }
    }

    pub fn connector(&self) -> &Url {
        &self.connector
    }

    /// An address a document from outside names, when a sign-in may use it.
    /// The name is checked again by what it resolves to as it is dialled.
    pub fn named(&self, address: &str) -> Option<Url> {
        if address.len() > MAX_ADDRESS_CHARS {
            return None;
        }
        let url = Url::parse(address).ok()?;
        let plain = url.username().is_empty()
            && url.password().is_none()
            && url.fragment().is_none()
            && url.host().is_some();
        if !plain || !matches!(url.scheme(), "http" | "https") {
            return None;
        }
        if url.origin() == self.connector.origin() {
            return Some(url);
        }
        let allowed = if is_this_computer(&url) {
            is_this_computer(&self.connector) && url.port_or_known_default() != Some(self.own_port)
        } else {
            url.scheme() == "https"
        };
        allowed.then_some(url)
    }

    async fn resolve(&self, url: &Url) -> Result<Vec<SocketAddr>, Failed> {
        let name = match url.host().ok_or(Failed::NotSent)? {
            Host::Ipv4(ip) => return Ok(vec![SocketAddr::new(ip.into(), 0)]),
            Host::Ipv6(ip) => return Ok(vec![SocketAddr::new(ip.into(), 0)]),
            Host::Domain(name) => name.to_string(),
        };
        let looking = self.lookup.lookup(name);
        match tokio::time::timeout(DOCUMENT_TIME, looking).await {
            Ok(Ok(found)) if !found.is_empty() => Ok(found),
            _ => Err(Failed::NotSent),
        }
    }

    /// The addresses a request to `url` connects to, every one checked.
    async fn dialled(&self, url: &Url) -> Result<Vec<SocketAddr>, Failed> {
        let places = |found: &[SocketAddr]| -> Vec<Place> {
            found.iter().map(|address| place(address.ip())).collect()
        };
        let found = self.resolve(url).await?;
        let allowed = if url.origin() == self.connector.origin() {
            !places(&found).contains(&Place::Never)
        } else {
            let own = self.resolve(&self.connector).await?;
            may_reach(
                &places(&found),
                &places(&own),
                is_this_computer(&self.connector),
            )
        };
        if !allowed {
            tracing::warn!("A connector's sign-in named a server it may not lead to; not asked");
            return Err(Failed::NotSent);
        }
        Ok(found)
    }

    async fn client(&self, url: &Url) -> Result<reqwest_agent::Client, Failed> {
        let addresses = self.dialled(url).await?;
        let built = crate::agent::run::client::client_rules(GuardedResolver::system())
            .map(|rules| {
                rules
                    .no_proxy()
                    .pool_max_idle_per_host(0)
                    .resolve_to_addrs(url.host_str().unwrap_or_default(), &addresses)
            })
            .and_then(|rules| rules.build().map_err(|e| e.to_string()));
        built.map_err(|_| {
            tracing::error!("The client for a connector's sign-in could not be built");
            Failed::NotSent
        })
    }

    async fn send(
        &self,
        method: Method,
        url: &Url,
        limit: Duration,
        fill: impl FnOnce(RequestBuilder) -> RequestBuilder,
    ) -> Result<Answer, Failed> {
        let client = self.client(url).await?;
        let request = fill(client.request(method, url.clone())).timeout(limit);
        let failed = |e: reqwest_agent::Error| match e.is_connect() || e.is_builder() {
            true => Failed::NotSent,
            false => Failed::NoAnswer,
        };
        let mut response = request.send().await.map_err(failed)?;
        let header = |name| {
            let value = response.headers().get(name)?;
            value.to_str().ok().map(str::to_string)
        };
        let mut answer = Answer {
            status: response.status().as_u16(),
            challenge: header(header::WWW_AUTHENTICATE),
            ..Answer::default()
        };
        // The body of a token request is a token.
        let mut body = zeroize::Zeroizing::new(Vec::new());
        while let Some(chunk) = response.chunk().await.map_err(failed)? {
            if body.len() + chunk.len() > MAX_BODY {
                return Ok(answer);
            }
            body.extend_from_slice(&chunk);
        }
        answer.body = serde_json::from_slice(&body).unwrap_or_default();
        Ok(answer)
    }

    /// One document: a JSON object from a 200, or nothing.
    pub async fn document(&self, url: &Url) -> Option<Map<String, Value>> {
        let accept = |r: RequestBuilder| r.header(header::ACCEPT, "application/json");
        let answer = self.send(Method::GET, url, DOCUMENT_TIME, accept).await;
        let body = answer.ok().filter(|a| a.status == 200)?.body;
        (!body.is_empty()).then_some(body)
    }

    /// POST a form, as a token endpoint takes it, with HTTP Basic when
    /// `basic` is its value.
    pub async fn form(
        &self,
        url: &Url,
        fields: &[(&str, &str)],
        basic: Option<&Secret>,
    ) -> Result<Answer, Failed> {
        // Gone before the request waits: it cannot move between threads.
        let body = url::form_urlencoded::Serializer::new(String::new())
            .extend_pairs(fields)
            .finish();
        self.send(Method::POST, url, REQUEST_TIME, |r| {
            let r = r
                .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
                .header(header::ACCEPT, "application/json")
                .body(body);
            match basic.and_then(|b| header::HeaderValue::from_str(b.expose()).ok()) {
                Some(mut value) => {
                    value.set_sensitive(true);
                    r.header(header::AUTHORIZATION, value)
                }
                None => r,
            }
        })
        .await
    }

    /// POST a JSON body.
    pub async fn json(&self, url: &Url, body: &Value, accept: &str) -> Result<Answer, Failed> {
        let fill = |r: RequestBuilder| r.header(header::ACCEPT, accept).json(body);
        self.send(Method::POST, url, REQUEST_TIME, fill).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agent::providers::egress::SystemLookup;

    fn reach(connector: &str) -> Reach {
        let connector = Url::parse(connector).unwrap();
        Reach::new(connector, 5000, Arc::new(SystemLookup))
    }

    /// The web's `test_discovery_urls_named_by_a_server_must_be_public_https`.
    #[test]
    fn a_server_on_the_internet_names_https_addresses_only() {
        let far = reach("https://mcp.example.com/mcp");
        for allowed in [
            "https://auth.example.com/authorize",
            "https://login.example.net:8443/token",
            "https://mcp.example.com/register",
        ] {
            assert!(far.named(allowed).is_some(), "{}", allowed);
        }
        for refused in [
            "http://auth.example.com/token",
            "http://127.0.0.1:8080/token",
            "https://127.0.0.1/token",
            "https://localhost/token",
            "https://127.1/token",
            "https://0x7f.0.0.1/token",
            "https://[::1]/token",
            "https://0.0.0.0/token",
            "https://user:word@auth.example.com/token",
            "https://auth.example.com/token#part",
            "file:///etc/passwd",
            "ftp://auth.example.com/",
            "auth.example.com",
            "",
        ] {
            assert!(far.named(refused).is_none(), "{}", refused);
        }
        let long = format!("https://auth.example.com/{}", "a".repeat(2048));
        assert!(far.named(&long).is_none());
    }

    #[test]
    fn a_server_on_this_computer_may_name_another_port_but_never_openalgo() {
        let here = reach("http://127.0.0.1:9000/mcp");
        assert!(here.named("http://127.0.0.1:9001/token").is_some());
        assert!(here.named("http://localhost:9001/token").is_some());
        assert!(here.named("https://auth.example.com/token").is_some());
        for own in ["http://127.0.0.1:5000/token", "http://localhost:5000/"] {
            assert!(here.named(own).is_none(), "{}", own);
        }
        assert!(here.named("http://auth.example.com/token").is_none());
    }

    #[test]
    fn what_a_name_resolves_to_decides() {
        use Place::*;
        let on_the_net = [Internet];
        assert!(may_reach(&[Internet], &on_the_net, false));
        for hidden in [ThisComputer, Network, Never] {
            assert!(!may_reach(&[hidden], &on_the_net, false));
            // One good address does not excuse another.
            assert!(!may_reach(&[Internet, hidden], &on_the_net, false));
        }
        assert!(may_reach(&[Network, Internet], &[Network], false));
        assert!(!may_reach(&[ThisComputer], &[Network], false));
        // A name that came to mean this computer is not one the trader
        // entered as this computer.
        assert!(!may_reach(&[ThisComputer], &[ThisComputer], false));
        assert!(may_reach(&[ThisComputer], &[ThisComputer], true));
        assert!(!may_reach(&[Never], &[ThisComputer], true));
        assert!(!may_reach(&[], &on_the_net, false));
        assert!(!may_reach(&[Internet], &[], false));
    }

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
            ("169.254.169.254", Place::Never),
            ("::ffff:169.254.169.254", Place::Never),
            ("fd00:ec2::254", Place::Never),
            ("224.0.0.1", Place::Never),
            ("255.255.255.255", Place::Never),
        ] {
            assert_eq!(place(address.parse().unwrap()), expected, "{}", address);
        }
    }

    struct Fixed(Vec<&'static str>);

    impl Lookup for Fixed {
        fn lookup(&self, _host: String) -> crate::agent::providers::egress::Looking {
            let found = self
                .0
                .iter()
                .map(|a| SocketAddr::new(a.parse().unwrap(), 0));
            let found = Ok(found.collect());
            Box::pin(async move { found })
        }
    }

    #[tokio::test]
    async fn a_name_that_leads_to_this_computer_or_its_network_is_not_dialled() {
        let connector = Url::parse("https://8.8.8.8/mcp").unwrap();
        let named = Url::parse("https://auth.example.com/token").unwrap();
        for hidden in ["127.0.0.1", "10.0.0.4", "169.254.169.254"] {
            let reach = Reach::new(
                connector.clone(),
                5000,
                Arc::new(Fixed(vec!["1.1.1.1", hidden])),
            );
            assert_eq!(
                reach.dialled(&named).await,
                Err(Failed::NotSent),
                "{}",
                hidden
            );
        }
        let reach = Reach::new(connector, 5000, Arc::new(Fixed(vec!["1.1.1.1"])));
        assert_eq!(reach.dialled(&named).await.unwrap().len(), 1);
    }

    #[tokio::test]
    async fn a_connector_whose_name_moved_to_a_metadata_service_is_not_asked() {
        let connector = Url::parse("https://mcp.example.com/mcp").unwrap();
        let reach = Reach::new(
            connector.clone(),
            5000,
            Arc::new(Fixed(vec!["169.254.169.254"])),
        );
        assert_eq!(reach.dialled(&connector).await, Err(Failed::NotSent));
    }
}
