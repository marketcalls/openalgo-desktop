//! The trusted-proxy rule (docs/server-build.md, W5): only the trusted
//! peer's forwarding headers name a visitor, a visitor is never this
//! computer, and a header from any other peer changes nothing.

use super::*;
use axum::http::HeaderValue;

const APP_PORT: u16 = 5000;

fn ip(s: &str) -> IpAddr {
    s.parse().unwrap()
}

fn headers(pairs: &[(&str, &str)]) -> HeaderMap {
    let mut h = HeaderMap::new();
    for (k, v) in pairs {
        h.append(
            axum::http::HeaderName::from_bytes(k.as_bytes()).unwrap(),
            HeaderValue::from_str(v).unwrap(),
        );
    }
    h
}

/// The proxy's secret in these tests (the installers write 64 hex digits).
const SECRET: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";

fn secret() -> Option<ProxySecret> {
    Some(ProxySecret::new(SECRET).unwrap())
}

/// `pairs` with the proxy's secret, as the installed nginx site sends it
/// on every request.
fn with_secret(pairs: &[(&str, &str)]) -> HeaderMap {
    let mut h = headers(pairs);
    h.insert(PROXY_SECRET_HEADER, HeaderValue::from_static(SECRET));
    h
}

fn listener_behind<'a>(
    own: &'a dyn Fn(Option<u16>) -> bool,
    trusted: Option<&str>,
    header: ClientIpHeader,
) -> Listener<'a> {
    Listener {
        own_port: own,
        trusted_proxy: trusted.map(|t| TrustedProxy {
            address: ip(t),
            header,
            secret: secret(),
        }),
    }
}

/// Who `peer` is behind the proxy at `trusted`, for a request carrying
/// `pairs` and the proxy's secret (whoever sends it).
fn classify_behind(trusted: Option<&str>, peer: &str, pairs: &[(&str, &str)]) -> Source {
    let own = |p: Option<u16>| p == Some(APP_PORT);
    let listener = listener_behind(&own, trusted, ClientIpHeader::RealIp);
    classify(Some(ip(peer)), &with_secret(pairs), None, &listener)
}

/// [`classify_behind`] with the visitor read from `header`.
fn classify_reading(header: ClientIpHeader, peer: &str, pairs: &[(&str, &str)]) -> Source {
    let own = |p: Option<u16>| p == Some(APP_PORT);
    let listener = listener_behind(&own, Some("127.0.0.1"), header);
    classify(Some(ip(peer)), &with_secret(pairs), None, &listener)
}

fn real_ip_proxy() -> Option<TrustedProxy> {
    Some(TrustedProxy {
        address: ip("127.0.0.1"),
        header: ClientIpHeader::RealIp,
        secret: secret(),
    })
}

const NGINX: &[(&str, &str)] = &[
    ("host", "algo.example.com"),
    ("x-real-ip", "203.0.113.7"),
    ("x-forwarded-for", "203.0.113.7"),
    ("x-forwarded-proto", "https"),
];

#[test]
fn the_trusted_proxy_names_the_visitor() {
    assert_eq!(
        classify_behind(Some("127.0.0.1"), "127.0.0.1", NGINX),
        Source::Proxied(ip("203.0.113.7"))
    );
    // Written as IPv4 in IPv6 by a dual-stack listener: the same peer.
    assert_eq!(
        classify_behind(Some("127.0.0.1"), "::ffff:127.0.0.1", NGINX),
        Source::Proxied(ip("203.0.113.7"))
    );
}

#[test]
fn the_docker_gateway_as_the_trusted_proxy_names_the_visitor() {
    assert_eq!(
        classify_behind(Some("172.30.0.1"), "172.30.0.1", NGINX),
        Source::Proxied(ip("203.0.113.7"))
    );
    // Another container on the same network is a device, whatever it says.
    assert_eq!(
        classify_behind(Some("172.30.0.1"), "172.30.0.5", NGINX),
        Source::Lan(ip("172.30.0.5"))
    );
}

#[test]
fn a_forged_header_from_any_other_peer_changes_nothing() {
    // Without a trusted proxy (the desktop app): the tunnel identity.
    assert_eq!(classify_behind(None, "127.0.0.1", NGINX), Source::Tunnel);
    // A device on the network naming someone else: still the device.
    assert_eq!(
        classify_behind(Some("127.0.0.1"), "198.51.100.9", NGINX),
        Source::Lan(ip("198.51.100.9"))
    );
    assert_eq!(
        classify_behind(None, "198.51.100.9", NGINX),
        Source::Lan(ip("198.51.100.9"))
    );
}

#[test]
fn the_trusted_proxy_without_a_visitor_it_can_be_held_to_is_the_tunnel_identity() {
    for pairs in [
        // A forwarding header, but no address.
        &[("host", "algo.example.com"), ("via", "1.1 nginx")][..],
        // Not an address.
        &[("host", "algo.example.com"), ("x-real-ip", "unknown")][..],
        // Twice: which one the proxy wrote cannot be told.
        &[
            ("host", "algo.example.com"),
            ("x-real-ip", "203.0.113.7"),
            ("x-real-ip", "198.51.100.1"),
        ][..],
    ] {
        assert_eq!(
            classify_behind(Some("127.0.0.1"), "127.0.0.1", pairs),
            Source::Tunnel,
            "{:?}",
            pairs
        );
    }
}

/// The default header, X-Real-IP (the installed nginx site overwrites
/// it): an X-Forwarded-For the client wrote, which a proxy may pass
/// through, names nobody.
#[test]
fn by_default_only_x_real_ip_names_the_visitor() {
    let spoofed_xff = [
        ("host", "algo.example.com"),
        ("x-forwarded-for", "198.51.100.23"),
    ];
    assert_eq!(
        classify_reading(ClientIpHeader::RealIp, "127.0.0.1", &spoofed_xff),
        Source::Tunnel
    );
    let both = [
        ("host", "algo.example.com"),
        ("x-forwarded-for", "10.0.0.1, 198.51.100.99"),
        ("x-real-ip", "198.51.100.23"),
    ];
    assert_eq!(
        classify_reading(ClientIpHeader::RealIp, "127.0.0.1", &both),
        Source::Proxied(ip("198.51.100.23"))
    );
}

/// `--client-ip-header x-forwarded-for`: only the entry the proxy
/// appended counts, and an X-Real-IP the client wrote names nobody.
#[test]
fn with_x_forwarded_for_chosen_only_its_last_entry_counts() {
    let appended = [
        ("host", "algo.example.com"),
        ("x-forwarded-for", "10.0.0.1, 192.0.2.44"),
        ("x-forwarded-for", "198.51.100.23"),
    ];
    assert_eq!(
        classify_reading(ClientIpHeader::ForwardedFor, "127.0.0.1", &appended),
        Source::Proxied(ip("198.51.100.23"))
    );
    let spoofed_real_ip = [
        ("host", "algo.example.com"),
        ("x-real-ip", "10.9.9.9"),
        ("x-forwarded-for", "10.0.0.1, 198.51.100.23"),
    ];
    assert_eq!(
        classify_reading(ClientIpHeader::ForwardedFor, "127.0.0.1", &spoofed_real_ip),
        Source::Proxied(ip("198.51.100.23"))
    );
    let real_ip_only = [("host", "algo.example.com"), ("x-real-ip", "10.9.9.9")];
    assert_eq!(
        classify_reading(ClientIpHeader::ForwardedFor, "127.0.0.1", &real_ip_only),
        Source::Tunnel
    );
}

/// Whichever header is chosen, a peer that is not the trusted proxy is
/// never classified from headers.
#[test]
fn no_header_choice_lets_another_peer_name_itself() {
    let forged = [
        ("host", "127.0.0.1:5000"),
        ("x-real-ip", "203.0.113.7"),
        ("x-forwarded-for", "203.0.113.7"),
    ];
    for header in [ClientIpHeader::RealIp, ClientIpHeader::ForwardedFor] {
        assert_eq!(
            classify_reading(header, "192.168.1.50", &forged),
            Source::Lan(ip("192.168.1.50")),
            "{:?}",
            header
        );
    }
}

#[test]
fn an_ipv6_visitor_is_counted_by_its_64_and_banned_by_its_address() {
    let s = classify_behind(
        Some("127.0.0.1"),
        "127.0.0.1",
        &[
            ("host", "algo.example.com"),
            ("x-real-ip", "2001:db8:1:2::abcd"),
        ],
    );
    assert_eq!(s, Source::Proxied(ip("2001:db8:1:2::abcd")));
    assert_eq!(s.ip(), ip("2001:db8:1:2::"));
    assert_eq!(s.network_address(), Some(ip("2001:db8:1:2::abcd")));
}

#[test]
fn a_proxied_caller_is_never_this_computer() {
    // nginx on the server forwarding a request the server itself made.
    let s = classify_behind(
        Some("127.0.0.1"),
        "127.0.0.1",
        &[("host", "127.0.0.1:5000"), ("x-real-ip", "127.0.0.1")],
    );
    assert_eq!(s, Source::Proxied(ip("127.0.0.1")));
    assert!(!s.is_local());
    // Not this computer's windows or exemptions, and no address to ban.
    assert_eq!(s.ip(), PROXIED_CALLER);
    assert_eq!(s.network_address(), None);
    let v = Source::Proxied(ip("203.0.113.7"));
    assert!(!v.is_local());
    assert_eq!(v.ip(), ip("203.0.113.7"));
    assert_eq!(v.network_address(), Some(ip("203.0.113.7")));
}

/// A program on the server reaching the app directly (`openalgo-server
/// status --health`, the trader's script over SSH) comes from the trusted
/// proxy's own address with no forwarding header, exactly as a visitor does
/// through a proxy that sends none. Neither is this computer: both are the
/// tunnel identity (security review 2026-12-20).
#[test]
fn the_trusted_proxy_without_a_forwarding_header_is_never_this_computer() {
    let direct = classify_behind(
        Some("127.0.0.1"),
        "127.0.0.1",
        &[("host", "127.0.0.1:5000")],
    );
    assert_eq!(direct, Source::Tunnel);
    // In Docker the trusted proxy is the compose network's gateway.
    let gateway = classify_behind(
        Some("172.30.0.1"),
        "172.30.0.1",
        &[("host", "algo.example.com")],
    );
    assert_eq!(gateway, Source::Tunnel);
}

/// Security audit 2026-12-21, M2: the proxy's address is every program on
/// the server too, so a forwarding header names a visitor only on a
/// request that carries the proxy's secret, exactly once. Without it, with
/// a wrong one, or with a proxy started without one, the request is the
/// tunnel identity: no program picks its own visitor address.
#[test]
fn a_request_without_the_proxys_secret_names_nobody() {
    let own = |p: Option<u16>| p == Some(APP_PORT);
    let listener = listener_behind(&own, Some("127.0.0.1"), ClientIpHeader::RealIp);
    let from_proxy = |h: &HeaderMap| classify(Some(ip("127.0.0.1")), h, None, &listener);
    assert_eq!(
        from_proxy(&with_secret(NGINX)),
        Source::Proxied(ip("203.0.113.7"))
    );
    assert_eq!(from_proxy(&headers(NGINX)), Source::Tunnel);
    let mut wrong = headers(NGINX);
    wrong.insert(
        PROXY_SECRET_HEADER,
        HeaderValue::from_static(
            "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdee",
        ),
    );
    assert_eq!(from_proxy(&wrong), Source::Tunnel);
    // A prefix of the secret is a wrong secret.
    let mut prefix = headers(NGINX);
    prefix.insert(PROXY_SECRET_HEADER, HeaderValue::from_static(&SECRET[..32]));
    assert_eq!(from_proxy(&prefix), Source::Tunnel);
    let mut twice = with_secret(NGINX);
    twice.append(PROXY_SECRET_HEADER, HeaderValue::from_static(SECRET));
    assert_eq!(from_proxy(&twice), Source::Tunnel);
    // No https either, whatever X-Forwarded-Proto says.
    assert!(proxied_https(
        Some(ip("127.0.0.1")),
        real_ip_proxy(),
        &with_secret(NGINX)
    ));
    assert!(!proxied_https(
        Some(ip("127.0.0.1")),
        real_ip_proxy(),
        &headers(NGINX)
    ));
    assert!(!proxied_https(
        Some(ip("127.0.0.1")),
        real_ip_proxy(),
        &wrong
    ));
    // A proxy configured without a secret vouches for nothing.
    let unproven = Listener {
        own_port: &own,
        trusted_proxy: Some(TrustedProxy {
            address: ip("127.0.0.1"),
            header: ClientIpHeader::RealIp,
            secret: None,
        }),
    };
    assert_eq!(
        classify(Some(ip("127.0.0.1")), &with_secret(NGINX), None, &unproven),
        Source::Tunnel
    );
    assert!(!proxied_https(
        Some(ip("127.0.0.1")),
        unproven.trusted_proxy,
        &with_secret(NGINX)
    ));
}

/// Security audit 2026-12-21, M1: with a trusted proxy configured (every
/// `openalgo-server serve`), no loopback peer is this computer: a program
/// binding 127.0.0.2 or ::1 is the tunnel identity, with or without the
/// proxy's secret and its headers. The desktop, which has no trusted
/// proxy, keeps its own programs local.
#[test]
fn every_other_loopback_peer_behind_a_proxy_is_the_tunnel_identity() {
    let bare = [("host", "127.0.0.1:5000")];
    for peer in ["127.0.0.2", "127.1.2.3", "::1", "::ffff:127.0.0.2"] {
        assert_eq!(
            classify_behind(Some("127.0.0.1"), peer, &bare),
            Source::Tunnel,
            "{}",
            peer
        );
        assert_eq!(
            classify_behind(Some("127.0.0.1"), peer, NGINX),
            Source::Tunnel,
            "{}",
            peer
        );
        // In Docker too, where the proxy is the gateway.
        assert_eq!(
            classify_behind(Some("172.30.0.1"), peer, &bare),
            Source::Tunnel,
            "{}",
            peer
        );
    }
    let own = |p: Option<u16>| p == Some(APP_PORT);
    let desktop = Listener {
        own_port: &own,
        trusted_proxy: None,
    };
    assert_eq!(
        classify(Some(ip("127.0.0.2")), &headers(&bare), None, &desktop),
        Source::Local
    );
    // An in-process call is this computer in both.
    let listener = listener_behind(&own, Some("127.0.0.1"), ClientIpHeader::RealIp);
    assert_eq!(
        classify(None, &headers(&[]), None, &listener),
        Source::Local
    );
}

#[test]
fn a_proxy_secret_is_long_visible_and_never_shown() {
    assert!(ProxySecret::new(&SECRET[..31]).is_err());
    assert!(ProxySecret::new("0123456789abcdef 0123456789abcdef").is_err());
    assert!(ProxySecret::new("").is_err());
    // The file's trailing newline is not part of it.
    assert_eq!(
        ProxySecret::new(&format!("{}\n", SECRET)).unwrap(),
        ProxySecret::new(SECRET).unwrap()
    );
    let shown = format!("{:?}", real_ip_proxy());
    assert!(!shown.contains(SECRET), "{}", shown);
    assert!(!shown.contains(&SECRET[..8]), "{}", shown);
}

#[test]
fn only_the_trusted_proxy_says_the_browser_used_https() {
    let h = with_secret(&[("x-real-ip", "203.0.113.7"), ("x-forwarded-proto", "https")]);
    let proxy = real_ip_proxy();
    assert!(proxied_https(Some(ip("127.0.0.1")), proxy, &h));
    // A program on the proxy's own address that names no visitor.
    let direct = with_secret(&[("x-forwarded-proto", "https")]);
    assert!(!proxied_https(Some(ip("127.0.0.1")), proxy, &direct));
    assert!(!proxied_https(Some(ip("198.51.100.9")), proxy, &h));
    assert!(!proxied_https(Some(ip("127.0.0.1")), None, &h));
    assert!(!proxied_https(None, proxy, &h));
    let plain = with_secret(&[("x-real-ip", "203.0.113.7"), ("x-forwarded-proto", "http")]);
    assert!(!proxied_https(Some(ip("127.0.0.1")), proxy, &plain));
    let twice = with_secret(&[
        ("x-real-ip", "203.0.113.7"),
        ("x-forwarded-proto", "https"),
        ("x-forwarded-proto", "http"),
    ]);
    assert!(!proxied_https(Some(ip("127.0.0.1")), proxy, &twice));
}

/// Web `test/test_client_address_headers.py` (openalgo#3040,
/// GHSA-c33p-3pm9-m7pm): the web read a visitor's own `CF-Connecting-IP`
/// before the address its proxy wrote, so anyone picked the address their
/// bans counted against. Here one header is read, the one the proxy writes;
/// whatever else a visitor sends names nobody, for a request and for a device
/// that signs in.
#[test]
fn a_visitor_cannot_claim_another_address() {
    const VISITOR: &str = "203.0.113.66";
    const CLAIMED: &str = "192.0.2.10";
    let through_nginx = |connected: &str, header: &str| {
        let mut sent = headers(&[("host", "algo.example.com"), (header, CLAIMED)]);
        // What the installed site writes, over what the visitor sent
        // (server/nginx/openalgo-proxy.conf).
        for name in ["x-real-ip", "x-forwarded-for"] {
            sent.insert(name, HeaderValue::from_str(connected).unwrap());
        }
        sent.insert(PROXY_SECRET_HEADER, HeaderValue::from_static(SECRET));
        sent
    };
    for header in [
        "cf-connecting-ip",
        "true-client-ip",
        "x-client-ip",
        "x-real-ip",
        "x-forwarded-for",
        "forwarded",
    ] {
        for read in [ClientIpHeader::RealIp, ClientIpHeader::ForwardedFor] {
            let seen = |connected: &str| {
                let own = |p: Option<u16>| p == Some(APP_PORT);
                let listener = listener_behind(&own, Some("127.0.0.1"), read);
                let sent = through_nginx(connected, header);
                classify(Some(ip("127.0.0.1")), &sent, None, &listener)
            };
            let visitor = seen(VISITOR);
            assert_eq!(visitor, Source::Proxied(ip(VISITOR)), "{header}");
            let device = crate::device_auth::network::Peer::new(visitor, true);
            assert_eq!(device.address, VISITOR, "{header}");
            // Cloudflare's own address is a visitor like any other: where a
            // site is behind Cloudflare, nginx reads the visitor's from it
            // (`openalgo-ctl cloudflare on`), so nobody inside Cloudflare's
            // network is believed by the app.
            let cloudflare = "172.68.10.20";
            assert_eq!(seen(cloudflare), Source::Proxied(ip(cloudflare)));
            // A tunnel on the server connects from loopback: one shared
            // caller, never an address it says.
            let tunnel = seen("127.0.0.1");
            assert_eq!(tunnel.network_address(), None, "{header}");
            assert_eq!(tunnel.ip(), PROXIED_CALLER, "{header}");
        }
    }
}
