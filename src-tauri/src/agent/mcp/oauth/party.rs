//! Whether two addresses of a sign-in belong to one service.
//!
//! A connector's server names the page the trader signs in at and the address
//! the code is redeemed at. Were those two parties, the trader would see and
//! trust the first while the second gets the code, its PKCE verifier and with
//! them the access. So they have to be one party: the same host, or two hosts
//! of one site. A site is the registrable domain of the public suffix list
//! (<https://publicsuffix.org>, the `psl` crate): `workers.dev`, `vercel.app`
//! and `github.io` are suffixes there, so two names below one of them are two
//! sites.
//!
//! The list writes an international name in its own letters and an address
//! carries it as `xn--`. Such a name is not looked up and counts as its exact
//! host alone.

use url::{Host, Url};

/// Services that are known to sign people in at one site and to give access
/// at another, by exact host.
///
/// - Google: `authorization_endpoint` and `token_endpoint` of
///   <https://accounts.google.com/.well-known/openid-configuration>.
const KNOWN: [[&str; 2]; 1] = [["accounts.google.com", "oauth2.googleapis.com"]];

/// The registrable domain of a host that has one.
fn site(host: &str) -> Option<&str> {
    let international = host.split('.').any(|label| label.starts_with("xn--"));
    (!international).then(|| psl::domain_str(host)).flatten()
}

/// Whether `a` and `b` are one party.
pub fn one_party(a: &Url, b: &Url) -> bool {
    if a.host() == b.host() {
        return a.host().is_some();
    }
    let (Some(Host::Domain(a)), Some(Host::Domain(b))) = (a.host(), b.host()) else {
        return false;
    };
    let (a, b) = (a.trim_end_matches('.'), b.trim_end_matches('.'));
    let known = KNOWN
        .iter()
        .any(|hosts| hosts.contains(&a) && hosts.contains(&b));
    known || a == b || site(a).is_some_and(|of| site(b) == Some(of))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn same(a: &str, b: &str) -> bool {
        let at = |host: &str| Url::parse(&format!("https://{}/x", host)).unwrap();
        let (one, other) = (one_party(&at(a), &at(b)), one_party(&at(b), &at(a)));
        assert_eq!(one, other, "{} and {}", a, b);
        one
    }

    #[test]
    fn one_host_or_one_site_is_one_party() {
        for (a, b) in [
            ("auth.example.com", "auth.example.com"),
            ("auth.example.com:8443", "auth.example.com"),
            ("auth.example.com", "example.com"),
            ("auth.example.com", "api.v2.example.com"),
            ("AUTH.example.com", "api.example.com."),
            ("auth.example.co.in", "api.example.co.in"),
            ("a.team.workers.dev", "b.team.workers.dev"),
            ("127.0.0.1:9000", "127.0.0.1:9001"),
            ("localhost", "localhost:9000"),
            ("accounts.google.com", "oauth2.googleapis.com"),
        ] {
            assert!(same(a, b), "{} and {}", a, b);
        }
    }

    #[test]
    fn two_sites_are_two_parties() {
        for (a, b) in [
            ("auth.example.com", "auth.example.net"),
            ("auth.example.com", "example.com.evil.net"),
            ("auth.example.co.in", "auth.other.co.in"),
            // A suffix itself is nobody's site.
            ("one.workers.dev", "workers.dev"),
            ("one.workers.dev", "two.workers.dev"),
            ("one.vercel.app", "two.vercel.app"),
            ("one.github.io", "two.github.io"),
            ("one.ngrok-free.app", "two.ngrok-free.app"),
            ("10.0.0.1", "10.0.0.2"),
            ("localhost", "127.0.0.1"),
            // The exception is for two hosts, not for their sites.
            ("accounts.google.com", "storage.googleapis.com"),
            ("www.google.com", "oauth2.googleapis.com"),
            ("accounts.google.com.evil.net", "oauth2.googleapis.com"),
            // Two companies below 公司.cn.
            ("one.xn--55qx5d.cn", "two.xn--55qx5d.cn"),
        ] {
            assert!(!same(a, b), "{} and {}", a, b);
        }
    }
}
