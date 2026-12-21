//! Who is calling (security review S-02, S-03, S-10): the one classifier
//! the HTTP server (`middleware::peer_layer`) and the market data feed's
//! handshake (`feed::server::handshake_source`) both use, with one list of
//! forwarding headers, one `Host` parser and canonical addresses, so the
//! two can never see different callers for the same connection.
//!
//! The server build runs behind nginx (docs/server-build.md, W5): there,
//! and only there, the forwarding headers of one peer, the trusted proxy
//! (`openalgo-server serve --trusted-proxy`), name the visitor
//! ([`Source::Proxied`]), and only on a request that carries the proxy's
//! secret ([`PROXY_SECRET_HEADER`], `--proxy-secret-file`): the proxy's
//! address alone is also every program on the server, any of which could
//! otherwise pick its own visitor address (security audit 2026-12-21, M2).
//! Every other peer's headers are never read as an address.

use axum::http::{header, HeaderMap};
use sha2::{Digest, Sha256};
use std::net::{IpAddr, Ipv4Addr};
use subtle::ConstantTimeEq;

/// Where a request comes from. Classified once per request or feed
/// connection by [`classify`] and stored; every per-caller control (rate
/// limits, failure and sign-in budgets, bans, the webhook allowlist, the
/// Remote MCP switch, account setup) reads the stored value, and nothing
/// else reads forwarding headers.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Source {
    /// A program on this computer: a loopback peer (127.0.0.0/8, ::1, or
    /// loopback inside IPv6) that sent no forwarding-type header and names
    /// this computer on the listener's own port, where no trusted proxy is
    /// configured (the desktop); with one (the server build) only an
    /// in-process call. A peer using one of this machine's LAN addresses
    /// is a device on the network, like any other.
    Local,
    /// A device on the network: a socket peer that is not loopback. Its
    /// headers are never read.
    Lan(IpAddr),
    /// A caller behind a tunnel or proxy on this computer: a loopback peer
    /// that sent a forwarding-type header or named any other host, and
    /// every request through the built-in tunnel ([`ThroughBuiltInTunnel`]).
    /// Its address is unknown: no forwarding header is ever read as one, so
    /// every tunnel caller is one shared identity ([`PROXIED_CALLER`]).
    Tunnel,
    /// A visitor reaching the server build through its reverse proxy: the
    /// socket peer is the trusted proxy, the request carries the proxy's
    /// secret ([`PROXY_SECRET_HEADER`]), and the address is the one that
    /// proxy wrote in `X-Real-IP` (else the last `X-Forwarded-For` entry,
    /// the one it appended). Counted, limited and banned per address as a
    /// device on the network is, but it is never this computer, whatever
    /// address it carries (a request through nginx from the server itself
    /// carries 127.0.0.1), and never a device on the trader's own network:
    /// it is granted nothing `Lan` grants.
    Proxied(IpAddr),
}

/// Set by the built-in tunnel (`server::tunnel`) on each request it hands
/// to the router, before any layer runs: the request is a tunnel caller
/// whatever its headers say. No client can set it.
#[derive(Clone, Copy, Debug)]
pub struct ThroughBuiltInTunnel;

impl Source {
    /// The address per-caller controls (rate limits, failure budgets,
    /// monitoring and automatic bans) count this caller under: a device on
    /// the network by [`crate::server::addr::budget_key`] (its address;
    /// a foreign IPv6 device by its /64); every tunnel caller shares
    /// [`PROXIED_CALLER`]; a visitor through the trusted proxy by its
    /// address as a device is, or, when the proxy reports this machine's
    /// loopback, by [`PROXIED_CALLER`] too, so it never shares this
    /// computer's windows or exemptions.
    pub fn ip(self) -> IpAddr {
        match self {
            Source::Local => IpAddr::V4(Ipv4Addr::LOCALHOST),
            Source::Lan(ip) => crate::server::addr::budget_key(ip),
            Source::Proxied(ip) => match visitor_address(ip) {
                Some(ip) => crate::server::addr::budget_key(ip),
                None => PROXIED_CALLER,
            },
            Source::Tunnel => PROXIED_CALLER,
        }
    }

    /// The device's own address, which IP allowlists match and bans are
    /// checked for (with its /64 too, `Monitor::is_banned_peer`): a device
    /// on the network, or a visitor through the trusted proxy (TradingView's
    /// addresses on a strategy's allowlist, for example). This computer,
    /// tunnel callers and a proxied loopback address have none.
    pub fn network_address(self) -> Option<IpAddr> {
        match self {
            Source::Lan(ip) => Some(ip),
            Source::Proxied(ip) => visitor_address(ip),
            _ => None,
        }
    }

    pub fn is_local(self) -> bool {
        self == Source::Local
    }
}

/// Stand-in address for callers that reach the app through a proxy or
/// tunnel on this machine whose address is not known: one shared,
/// non-loopback identity, so they are never trusted as local and never
/// share limits with the trader's own programs. In the discard-only
/// `100::/64` block, like the MCP dispatcher's address.
pub const PROXIED_CALLER: IpAddr = IpAddr::V6(std::net::Ipv6Addr::new(0x100, 0, 0, 0, 0, 0, 0, 2));

/// Header names a reverse proxy, tunnel or CDN adds (ngrok, cloudflared,
/// Tailscale Funnel, Fastly, Fly, nginx, Caddy, Envoy), besides every
/// `x-forwarded-*`. A loopback request carrying any of them, whatever its
/// value (empty and repeated ones included), came from somewhere else.
const FORWARDING_HEADERS: [&str; 13] = [
    "forwarded",
    "via",
    "x-real-ip",
    "x-client-ip",
    "x-cluster-client-ip",
    "x-original-forwarded-for",
    "true-client-ip",
    "cf-connecting-ip",
    "cf-ray",
    "fastly-client-ip",
    "fly-client-ip",
    "tailscale-funnel-request",
    "x-envoy-external-address",
];

/// Whether a forwarding-type header is present. Header names are matched
/// case-insensitively (they are stored in lower case).
pub fn forwarded(headers: &HeaderMap) -> bool {
    headers.keys().any(|k| {
        let n = k.as_str();
        n.starts_with("x-forwarded-") || FORWARDING_HEADERS.contains(&n)
    })
}

/// A proxied visitor's address as an address of its own: `None` for this
/// machine's loopback or an unspecified address, which name no visitor.
fn visitor_address(ip: IpAddr) -> Option<IpAddr> {
    let ip = crate::server::addr::canonical(ip);
    (!ip.is_loopback() && !ip.is_unspecified()).then_some(ip)
}

/// The one header the trusted proxy names the visitor in
/// (`openalgo-server serve --client-ip-header`). The other is never read:
/// a proxy that overwrites one header and passes the other through as the
/// client wrote it would otherwise let a visitor pick its own identity,
/// and with it a fresh rate limit and sign-in budget.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ClientIpHeader {
    /// `X-Real-IP`, sent exactly once. The installed nginx site sets it to
    /// `$remote_addr`, overwriting what the client sent.
    #[default]
    RealIp,
    /// The last entry of `X-Forwarded-For`: the one the trusted proxy
    /// appended (nginx's `$proxy_add_x_forwarded_for`, or a proxy that
    /// overwrites the header). Earlier entries are the client's words.
    ForwardedFor,
}

impl ClientIpHeader {
    /// The option's value, as the header is named.
    pub fn parse(value: &str) -> Option<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "x-real-ip" => Some(Self::RealIp),
            "x-forwarded-for" => Some(Self::ForwardedFor),
            _ => None,
        }
    }

    /// The visitor this header names, or `None` when it names no one
    /// address (missing, sent twice, unreadable): such a caller is a
    /// tunnel caller, never an address picked from what the client wrote.
    fn visitor(self, headers: &HeaderMap) -> Option<IpAddr> {
        match self {
            Self::RealIp => {
                let mut real = headers.get_all("x-real-ip").iter();
                match (real.next(), real.next()) {
                    (Some(v), None) => v.to_str().ok().and_then(crate::server::addr::parse),
                    _ => None,
                }
            }
            Self::ForwardedFor => {
                let last = headers
                    .get_all("x-forwarded-for")
                    .iter()
                    .next_back()?
                    .to_str()
                    .ok()?
                    .rsplit(',')
                    .next()?;
                crate::server::addr::parse(last)
            }
        }
    }
}

/// The header the trusted proxy proves itself in: the installed nginx site
/// sets it to the instance's secret on every request it forwards
/// (`proxy_set_header`, replacing any copy the client sent), from a file
/// only root reads (docs/server-build.md, W5).
pub const PROXY_SECRET_HEADER: &str = "x-openalgo-proxy-secret";

/// The trusted proxy's secret (`--proxy-secret-file`), kept only as its
/// SHA-256: a request is compared by the digest of what it carries, in
/// constant time, so neither the comparison's time nor a memory dump
/// gives the secret away. `Debug` never shows it.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct ProxySecret([u8; 32]);

impl std::fmt::Debug for ProxySecret {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("ProxySecret(redacted)")
    }
}

impl ProxySecret {
    /// The shortest secret accepted, in characters (the installers write
    /// 64 hex digits).
    pub const MIN_LEN: usize = 32;

    /// The secret from its file's text (surrounding white space dropped):
    /// at least [`Self::MIN_LEN`] visible ASCII characters, which a header
    /// can carry as they are.
    pub fn new(text: &str) -> Result<Self, String> {
        let secret = text.trim();
        if secret.len() < Self::MIN_LEN || !secret.bytes().all(|b| b.is_ascii_graphic()) {
            return Err(format!(
                "The proxy secret must be at least {} visible characters with no spaces (the \
                 installers write 64 hex digits).",
                Self::MIN_LEN
            ));
        }
        Ok(Self(Sha256::digest(secret.as_bytes()).into()))
    }

    /// Whether the request carries this secret in [`PROXY_SECRET_HEADER`],
    /// exactly once.
    fn carried_by(&self, headers: &HeaderMap) -> bool {
        let mut sent = headers.get_all(PROXY_SECRET_HEADER).iter();
        match (sent.next(), sent.next()) {
            (Some(v), None) => {
                let digest: [u8; 32] = Sha256::digest(v.as_bytes()).into();
                bool::from(digest.ct_eq(&self.0))
            }
            _ => false,
        }
    }
}

/// The reverse proxy trusted to name visitors (the server build's
/// `--trusted-proxy`, `--client-ip-header` and `--proxy-secret-file`;
/// never in the desktop app).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TrustedProxy {
    /// The one address it connects from, canonical.
    pub address: IpAddr,
    pub header: ClientIpHeader,
    /// The secret it sends on every request; `None` (a server listening
    /// on loopback started without one) means no request is ever taken
    /// as forwarded by it.
    pub secret: Option<ProxySecret>,
}

impl TrustedProxy {
    /// Whether the socket peer has the proxy's address. Not proof that the
    /// proxy sent the request: see [`Self::vouches_for`].
    pub fn is(&self, peer: IpAddr) -> bool {
        crate::server::addr::canonical(peer) == self.address
    }

    /// Whether the proxy itself sent this request: the peer has its
    /// address and the request carries its secret.
    pub fn vouches_for(&self, peer: IpAddr, headers: &HeaderMap) -> bool {
        self.is(peer) && self.secret.is_some_and(|s| s.carried_by(headers))
    }
}

/// Whether the browser reached the trusted proxy over https: the proxy
/// vouches for the request (its address and its secret), it named the
/// visitor (a request it forwarded, so [`Source::Proxied`]) and it sent
/// `X-Forwarded-Proto: https` exactly once. What any other peer, or a
/// direct program on the proxy's address, says about its scheme is
/// ignored.
pub fn proxied_https(
    peer: Option<IpAddr>,
    trusted_proxy: Option<TrustedProxy>,
    headers: &HeaderMap,
) -> bool {
    let Some(proxy) =
        trusted_proxy.filter(|p| peer.is_some_and(|peer| p.vouches_for(peer, headers)))
    else {
        return false;
    };
    let mut proto = headers.get_all("x-forwarded-proto").iter();
    proxy.header.visitor(headers).is_some()
        && match (proto.next(), proto.next()) {
            (Some(v), None) => v
                .to_str()
                .is_ok_and(|v| v.trim().eq_ignore_ascii_case("https")),
            _ => false,
        }
}

/// `host[:port]` split into its name (lower case, IPv6 without brackets)
/// and port. `None` for a malformed port or bracket.
pub fn split_authority(host: &str) -> Option<(String, Option<u16>)> {
    let host = host.trim().to_ascii_lowercase();
    if let Some(rest) = host.strip_prefix('[') {
        let (name, after) = rest.split_once(']')?;
        let port = match after.strip_prefix(':') {
            Some(p) => Some(p.parse::<u16>().ok()?),
            None if after.is_empty() => None,
            None => return None,
        };
        return Some((name.to_string(), port));
    }
    match host.rsplit_once(':') {
        Some((name, p)) => Some((name.to_string(), Some(p.parse::<u16>().ok()?))),
        None => Some((host, None)),
    }
}

/// The names this computer answers to on loopback.
pub fn is_loopback_name(name: &str) -> bool {
    matches!(name, "127.0.0.1" | "localhost" | "::1")
}

/// Whether `host` names this computer on loopback on one of the
/// listener's own ports.
fn names_this_computer(host: &str, own_port: &dyn Fn(Option<u16>) -> bool) -> bool {
    split_authority(host).is_some_and(|(name, port)| is_loopback_name(&name) && own_port(port))
}

/// What a caller is classified against: the listener's own ports, and the
/// reverse proxy trusted to name visitors (the server build's
/// `--trusted-proxy`; `None` in the desktop app).
pub struct Listener<'a> {
    /// Whether a port (or none) is the listener's own: the app's pages for
    /// HTTP, the feed's port for the feed.
    pub own_port: &'a dyn Fn(Option<u16>) -> bool,
    pub trusted_proxy: Option<TrustedProxy>,
}

/// Who is calling. `peer` is the connection's socket peer (`None` for an
/// in-process call with no connection, as in tests); `authority` the
/// request target's authority (HTTP/2 `:authority`, or an absolute-form
/// HTTP/1.1 target).
///
/// * A request the trusted proxy vouches for (its address and its secret,
///   [`TrustedProxy::vouches_for`]) that carries a forwarding-type header
///   is [`Source::Proxied`] with the visitor its chosen header names
///   ([`ClientIpHeader`]), or [`Source::Tunnel`] when it names none it can
///   be held to.
/// * With a trusted proxy configured (`openalgo-server serve` always
///   configures one; the desktop never does), any other request from the
///   proxy's address, or from any loopback address, is [`Source::Tunnel`]:
///   that address is also every program on the server (natively) or every
///   host process (in Docker), a proxy of the operator's own that sends no
///   forwarding header must not make each visitor this computer (security
///   review 2026-12-20), and a program binding 127.0.0.2 must not be this
///   computer either (security audit 2026-12-21, M1). Only in-process
///   calls are this computer there.
/// * A peer that is not loopback is [`Source::Lan`], by canonical address
///   (one of this machine's own LAN addresses included); its headers are
///   never read (anyone can send them).
/// * A loopback peer (or no connection) is [`Source::Local`] only when no
///   forwarding-type header is present and every host it names (`Host`,
///   exactly once, and the target's authority) is this computer on
///   loopback on the listener's own port. A request with a connection must
///   name one. No list of interfaces ever makes a caller local.
/// * Anything else is [`Source::Tunnel`]: never local, no address, one
///   shared identity.
pub fn classify(
    peer: Option<IpAddr>,
    headers: &HeaderMap,
    authority: Option<&str>,
    listener: &Listener<'_>,
) -> Source {
    let own_port = listener.own_port;
    if let Some(peer) = peer.map(crate::server::addr::canonical) {
        if let Some(proxy) = listener.trusted_proxy {
            if proxy.vouches_for(peer, headers) && forwarded(headers) {
                return proxy
                    .header
                    .visitor(headers)
                    .map_or(Source::Tunnel, Source::Proxied);
            }
            if proxy.is(peer) || peer.is_loopback() {
                return Source::Tunnel;
            }
        }
        if !peer.is_loopback() {
            return Source::Lan(peer);
        }
    }
    let mut hosts = headers.get_all(header::HOST).iter();
    let host_ok = match (hosts.next(), hosts.next()) {
        (Some(h), None) => h.to_str().is_ok_and(|h| names_this_computer(h, own_port)),
        (None, _) => authority.is_some() || peer.is_none(),
        _ => false,
    };
    let authority_ok = authority.is_none_or(|a| names_this_computer(a, own_port));
    if forwarded(headers) || !host_ok || !authority_ok {
        Source::Tunnel
    } else {
        Source::Local
    }
}

#[cfg(test)]
mod tests;
