//! A connector's address as a file holds it (the web's
//! `transfer/package.portable_address`).
//!
//! SECURITY: any part of an address after its host may be the key (a token
//! in its query, a key as a part of its path, however it is encoded), and
//! nothing tells which, so none of it leaves. Nor does a part of the host
//! that was made for one address: a UUID, a random run, a tunnel's name.

use super::mask::Masker;
use url::{Host, Url};

/// What stands for a part of a host that reads as a token.
const HIDDEN: &str = "hidden";
const TOKEN_CHARS: usize = 8;
const TOKEN_DIGITS: usize = 3;
const LONG_CHARS: usize = 16;

/// Services that give each tunnel a made-up name under their own domain.
const TUNNEL_DOMAINS: [&str; 9] = [
    "trycloudflare.com",
    "ngrok.io",
    "ngrok-free.app",
    "ngrok.app",
    "loca.lt",
    "serveo.net",
    "localhost.run",
    "lhr.life",
    "pinggy.link",
];

/// An address as a file holds it.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Address {
    /// Empty when even what is left of it looks like a key.
    pub url: String,
    /// Whether anything was taken out, so it needs its real address again.
    pub hidden: bool,
}

/// What an address comes to without the parts that may be a key.
struct Kept {
    /// Its scheme, host and port.
    origin: String,
    /// A user, a password, a query, a fragment or a part of the host went.
    hidden: bool,
    path: String,
}

fn kept(raw: &str, masker: &Masker) -> Option<Kept> {
    let url = Url::parse(raw.trim()).ok()?;
    let (host, renamed) = match url.host()? {
        Host::Domain("") => return None,
        Host::Domain(name) => kept_host(name, masker),
        ip => (ip.to_string(), false),
    };
    let port = url.port().map(|p| format!(":{}", p)).unwrap_or_default();
    let origin = format!("{}://{}{}", url.scheme(), host, port);
    let signed = !url.username().is_empty() || url.password().is_some();
    let more = url.query().is_some() || url.fragment().is_some();
    let path = url.path().trim_matches('/').to_string();
    (!masker.hides(&origin)).then_some(Kept {
        origin,
        hidden: renamed || signed || more,
        path,
    })
}

fn nothing_of(raw: &str) -> Address {
    Address {
        url: String::new(),
        hidden: !raw.trim().is_empty(),
    }
}

/// `raw` with its scheme, host and port and nothing after them, and no part
/// of its host that reads as a token.
pub fn portable(raw: &str, masker: &Masker) -> Address {
    kept(raw, masker).map_or_else(
        || nothing_of(raw),
        |kept| Address {
            hidden: kept.hidden || !kept.path.is_empty(),
            url: kept.origin,
        },
    )
}

/// The parts of a path that are no key: what MCP servers answer under.
const PLAIN_PARTS: [&str; 8] = ["mcp", "sse", "api", "v1", "v2", "v3", "server", "http"];

/// The address of a connector in a file as it is saved here: [`portable`],
/// with its path when every part of that is a word servers answer under.
/// Another assistant names the whole address of a service, which is none
/// without its `/mcp`.
pub fn brought(raw: &str, masker: &Masker) -> Address {
    let plain = |path: &str| path.split('/').all(|part| PLAIN_PARTS.contains(&part));
    match kept(raw, masker) {
        Some(kept) if plain(&kept.path) => Address {
            url: format!("{}/{}", kept.origin, kept.path),
            hidden: kept.hidden,
        },
        _ => portable(raw, masker),
    }
}

/// `host` with every part before its last two that reads as a token, and
/// every one a tunnel service names, as [`HIDDEN`]; and whether one was.
fn kept_host(host: &str, masker: &Masker) -> (String, bool) {
    let parts: Vec<&str> = host.split('.').collect();
    let Some(before) = parts.len().checked_sub(2).filter(|before| *before > 0) else {
        return (host.to_string(), false);
    };
    let (made, domain) = parts.split_at(before);
    let domain = domain.join(".");
    let tunnel = TUNNEL_DOMAINS.contains(&domain.to_lowercase().as_str());
    let hidden = |part: &&str| tunnel || reads_as_token(part, masker);
    let kept: Vec<&str> = made
        .iter()
        .map(|part| if hidden(&part) { HIDDEN } else { *part })
        .collect();
    (format!("{}.{}", kept.join("."), domain), kept != made)
}

/// A UUID, a run of letters mixed with several digits, or a key.
fn reads_as_token(part: &str, masker: &Masker) -> bool {
    let letters = part.chars().filter(|c| c.is_alphabetic()).count();
    let digits = part.chars().filter(|c| c.is_numeric()).count();
    let long = part.chars().count();
    let mixed = letters > 0
        && ((long >= TOKEN_CHARS && digits >= TOKEN_DIGITS) || (long >= LONG_CHARS && digits > 0));
    mixed || is_uuid(part) || masker.hides(part)
}

fn is_uuid(part: &str) -> bool {
    let hex: String = part.chars().filter(|c| *c != '-').collect();
    hex.len() == 32 && part.len() <= 36 && hex.chars().all(|c| c.is_ascii_hexdigit())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agent::transfer::mask::tests::knowing;

    /// Web `test_agent_transfer_safety.py`, the addresses of a connector.
    #[test]
    fn only_the_scheme_the_host_and_the_port_are_kept() {
        let masker = knowing(&["quiet-river"]);
        for (raw, url, hidden) in [
            (
                "https://tools.example.com",
                "https://tools.example.com",
                false,
            ),
            (
                "https://tools.example.com/",
                "https://tools.example.com",
                false,
            ),
            (
                "https://tools.example.com/mcp",
                "https://tools.example.com",
                true,
            ),
            (
                "https://tools.example.com/?key=abc",
                "https://tools.example.com",
                true,
            ),
            (
                "https://tools.example.com/#abc",
                "https://tools.example.com",
                true,
            ),
            (
                "https://me:pw@tools.example.com/",
                "https://tools.example.com",
                true,
            ),
            ("http://127.0.0.1:8931/mcp", "http://127.0.0.1:8931", true),
            ("http://[::1]:8931/", "http://[::1]:8931", false),
            (
                "https://0b3e8ea7-54e7-4326-85a3-27e80ceed71c.example.com",
                "https://hidden.example.com",
                true,
            ),
            (
                "https://ab12cd34.mcp.example.com",
                "https://hidden.mcp.example.com",
                true,
            ),
            (
                "https://red-fox-runs.trycloudflare.com",
                "https://hidden.trycloudflare.com",
                true,
            ),
            (
                "https://quiet-river.example.com",
                "https://hidden.example.com",
                true,
            ),
            ("https://quiet-river.com", "", true),
            ("not an address", "", true),
            ("", "", false),
        ] {
            let found = portable(raw, &masker);
            assert_eq!((found.url.as_str(), found.hidden), (url, hidden), "{}", raw);
        }
    }

    #[test]
    fn a_path_comes_in_only_when_it_is_no_key() {
        let masker = knowing(&["quiet-river"]);
        for (raw, url, hidden) in [
            (
                "https://news.example.com/mcp",
                "https://news.example.com/mcp",
                false,
            ),
            (
                "https://news.example.com/api/mcp/",
                "https://news.example.com/api/mcp",
                false,
            ),
            (
                "https://news.example.com",
                "https://news.example.com",
                false,
            ),
            (
                "https://news.example.com/mcp?ws=1",
                "https://news.example.com/mcp",
                true,
            ),
            (
                "https://news.example.com/mcp/s/abc",
                "https://news.example.com",
                true,
            ),
            (
                "https://news.example.com/river",
                "https://news.example.com",
                true,
            ),
            (
                "https://quiet-river.example.com/mcp",
                "https://hidden.example.com/mcp",
                true,
            ),
        ] {
            let found = brought(raw, &masker);
            assert_eq!((found.url.as_str(), found.hidden), (url, hidden), "{}", raw);
        }
    }
}
