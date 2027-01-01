//! Who signs people in for a connector, and where (the web's
//! `oauth_discovery.py`): RFC 9728 from the connector's server to its
//! authorization server, RFC 8414 or OpenID Connect for that one's addresses.
//!
//! It starts from a refusal of the connector's own server (a 401, or a 403
//! that asks for a Bearer token) and uses nothing a document names unless
//! [`Reach::named`] allows it.

use super::reach::{Answer, Reach};
use crate::agent::mcp::client::{user_agent, PROTOCOL_VERSION};
use regex::Regex;
use serde_json::{json, Map, Value};
use std::sync::LazyLock;
use url::Url;

pub const CLIENT_CREDENTIALS: &str = "client_credentials";

/// Microsoft Entra ID leaves PKCE out of what it says it takes, and refuses a
/// `resource` that is not the API its scopes name.
const MICROSOFT: [&str; 3] = [
    "login.microsoftonline.com",
    "login.microsoftonline.us",
    "login.chinacloudapi.cn",
];

/// How a connector's service signs in.
#[derive(Debug, Clone, PartialEq)]
pub struct Service {
    /// The authorization server as it names itself. A browser that comes back
    /// from another one is turned away (RFC 9207).
    pub issuer: String,
    /// Where the trader signs in; none when it offers no sign-in with PKCE.
    pub page: Option<Url>,
    pub token: Url,
    pub registration: Option<Url>,
    pub revocation: Option<Url>,
    pub scopes: Vec<String>,
    /// How a program proves itself at `token`, when it says.
    pub proofs: Option<Vec<String>>,
    /// It gives a program access of its own for a client ID and secret.
    pub own_access: bool,
    /// It says that the browser always comes back with its name.
    pub names_itself: bool,
}

impl Service {
    /// The sign-in's host as the trader knows it.
    pub fn host(&self) -> String {
        let page = self.page.as_ref().unwrap_or(&self.token);
        page.host_str().unwrap_or_default().to_string()
    }

    /// The connector the access is for (RFC 8707), where the service takes it.
    pub fn resource<'a>(&self, connector: &'a str) -> Option<(&'static str, &'a str)> {
        resource_for(&self.issuer, connector)
    }
}

pub fn resource_for<'a>(issuer: &str, connector: &'a str) -> Option<(&'static str, &'a str)> {
    (!is_microsoft(issuer)).then_some(("resource", connector))
}

fn is_microsoft(issuer: &str) -> bool {
    Url::parse(issuer).is_ok_and(|u| {
        u.scheme() == "https" && u.host_str().is_some_and(|host| MICROSOFT.contains(&host))
    })
}

/// Whether a refusal asks for a sign-in. A firewall's plain 403 does not.
pub fn asks_for_sign_in(status: u16, challenge: Option<&str>) -> bool {
    static BEARER: LazyLock<Option<Regex>> =
        LazyLock::new(|| Regex::new(r"(?i)(?:^|,)\s*bearer\b").ok());
    status == 401
        || (status == 403
            && challenge.is_some_and(|c| BEARER.as_ref().is_some_and(|b| b.is_match(c))))
}

/// The document a refusal names (`resource_metadata`, RFC 9728).
fn named_document(challenge: &str) -> Option<String> {
    static NAMED: LazyLock<Option<Regex>> =
        LazyLock::new(|| Regex::new(r#"(?i)resource_metadata\s*=\s*(?:"([^"]*)"|([^\s,]+))"#).ok());
    let found = NAMED.as_ref()?.captures(challenge)?;
    let address = found.get(1).or_else(|| found.get(2))?.as_str();
    (!address.is_empty()).then(|| address.to_string())
}

fn texts(document: &Map<String, Value>, name: &str) -> Option<Vec<String>> {
    let items = document.get(name)?.as_array()?;
    items
        .iter()
        .map(|item| item.as_str().map(str::to_string))
        .collect()
}

/// An address below `/.well-known/` of a server, with the path of what it is
/// about after it.
fn well_known(origin: &Url, name: &str, path: &str) -> Option<String> {
    let mut url = origin.clone();
    url.set_query(None);
    url.set_path(&format!(
        "/.well-known/{}{}",
        name,
        path.trim_end_matches('/')
    ));
    Some(url.to_string())
}

async fn first_of(
    reach: &Reach,
    candidates: impl IntoIterator<Item = Option<String>>,
) -> Option<Map<String, Value>> {
    let mut asked: Vec<Url> = Vec::new();
    for candidate in candidates.into_iter().flatten() {
        let Some(url) = reach.named(&candidate).filter(|url| !asked.contains(url)) else {
            continue;
        };
        if let Some(document) = reach.document(&url).await {
            return Some(document);
        }
        asked.push(url);
    }
    None
}

/// The refusal of a session without any credential, which discovery starts
/// from. Nothing when the server did not refuse, or did not answer.
async fn refusal(reach: &Reach) -> Option<Answer> {
    let hello = json!({
        "jsonrpc": "2.0", "id": 1, "method": "initialize",
        "params": {
            "protocolVersion": PROTOCOL_VERSION,
            "capabilities": {},
            "clientInfo": {"name": "openalgo-agent", "version": user_agent()},
        },
    });
    let accept = "application/json, text/event-stream";
    let answer = reach.json(reach.connector(), &hello, accept).await.ok()?;
    asks_for_sign_in(answer.status, answer.challenge.as_deref()).then_some(answer)
}

/// How the service of this connector signs in; nothing when its server asks
/// for no sign-in, or for one OpenAlgo cannot make.
pub async fn discover(reach: &Reach) -> Option<Service> {
    let refused = refusal(reach).await?;
    let connector = reach.connector();
    let about = first_of(
        reach,
        [
            refused.challenge.as_deref().and_then(named_document),
            well_known(connector, "oauth-protected-resource", connector.path()),
            well_known(connector, "oauth-protected-resource", ""),
        ],
    )
    .await
    .unwrap_or_default();
    let named = texts(&about, "authorization_servers").and_then(|s| s.into_iter().next());
    let issuer = named.unwrap_or_else(|| connector.origin().ascii_serialization());
    let at = reach.named(&issuer)?;
    let path = at.path().trim_end_matches('/');
    let below = (!path.is_empty()).then(|| {
        format!(
            "{}/.well-known/openid-configuration",
            issuer.trim_end_matches('/')
        )
    });
    let metadata = first_of(
        reach,
        [
            well_known(&at, "oauth-authorization-server", path),
            well_known(&at, "openid-configuration", path),
            below,
        ],
    )
    .await?;
    service(reach, &issuer, &about, &metadata)
}

/// A service from its metadata, refused when that is another's or leaves no
/// way to sign in.
fn service(
    reach: &Reach,
    issuer: &str,
    about: &Map<String, Value>,
    metadata: &Map<String, Value>,
) -> Option<Service> {
    let text = |name: &str| metadata.get(name).and_then(Value::as_str);
    let address = |name: &str| text(name).and_then(|a| reach.named(a));
    // RFC 8414 section 3.3: the metadata must be of the issuer it was asked
    // of.
    let itself = text("issuer").unwrap_or(issuer);
    if itself.trim_end_matches('/') != issuer.trim_end_matches('/') {
        return None;
    }
    let token = address("token_endpoint")?;
    let pkce = match texts(metadata, "code_challenge_methods_supported") {
        Some(methods) => methods.iter().any(|m| m == "S256"),
        None => is_microsoft(issuer),
    };
    let page = address("authorization_endpoint").filter(|_| pkce);
    let own_access = texts(metadata, "grant_types_supported")
        .is_some_and(|grants| grants.iter().any(|g| g == CLIENT_CREDENTIALS));
    if page.is_none() && !own_access {
        return None;
    }
    // A token to end is sent where tokens are made, or to the issuer.
    let home = Url::parse(issuer).ok()?.origin();
    let revocation = address("revocation_endpoint")
        .filter(|url| url.origin() == token.origin() || url.origin() == home);
    Some(Service {
        issuer: itself.to_string(),
        page,
        registration: address("registration_endpoint"),
        revocation,
        scopes: scopes(about, metadata),
        proofs: texts(metadata, "token_endpoint_auth_methods_supported").filter(|m| !m.is_empty()),
        own_access,
        names_itself: metadata.get("authorization_response_iss_parameter_supported")
            == Some(&Value::Bool(true)),
        token,
    })
}

/// What to ask for: what the connector's server names, and renewal where the
/// service has a scope for it.
fn scopes(about: &Map<String, Value>, metadata: &Map<String, Value>) -> Vec<String> {
    const RENEWAL: &str = "offline_access";
    let mut wanted = texts(about, "scopes_supported").unwrap_or_default();
    let has = |scopes: &[String]| scopes.iter().any(|s| s == RENEWAL);
    let offered = texts(metadata, "scopes_supported").unwrap_or_default();
    if !wanted.is_empty() && has(&offered) && !has(&wanted) {
        wanted.push(RENEWAL.into());
    }
    wanted
}
