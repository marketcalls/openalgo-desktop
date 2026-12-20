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

fn classify_behind(trusted: Option<&str>, peer: &str, pairs: &[(&str, &str)]) -> Source {
    let own = |p: Option<u16>| p == Some(APP_PORT);
    let listener = Listener {
        own_port: &own,
        trusted_proxy: trusted.map(|t| TrustedProxy {
            address: ip(t),
            header: ClientIpHeader::RealIp,
        }),
    };
    classify(Some(ip(peer)), &headers(pairs), None, &listener)
}

/// [`classify_behind`] with the visitor read from `header`.
fn classify_reading(header: ClientIpHeader, peer: &str, pairs: &[(&str, &str)]) -> Source {
    let own = |p: Option<u16>| p == Some(APP_PORT);
    let listener = Listener {
        own_port: &own,
        trusted_proxy: Some(TrustedProxy {
            address: ip("127.0.0.1"),
            header,
        }),
    };
    classify(Some(ip(peer)), &headers(pairs), None, &listener)
}

fn real_ip_proxy() -> Option<TrustedProxy> {
    Some(TrustedProxy {
        address: ip("127.0.0.1"),
        header: ClientIpHeader::RealIp,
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
/// through a proxy that sends none. In the server build neither is this
/// computer: both are the tunnel identity (security review 2026-12-20).
#[test]
fn the_trusted_proxy_without_a_forwarding_header_is_never_this_computer() {
    let direct = classify_behind(
        Some("127.0.0.1"),
        "127.0.0.1",
        &[("host", "127.0.0.1:5000")],
    );
    let want = if crate::edition::SERVER {
        Source::Tunnel
    } else {
        Source::Local
    };
    assert_eq!(direct, want);
    // In Docker the trusted proxy is the compose network's gateway.
    let gateway = classify_behind(
        Some("172.30.0.1"),
        "172.30.0.1",
        &[("host", "algo.example.com")],
    );
    let want = if crate::edition::SERVER {
        Source::Tunnel
    } else {
        Source::Lan(ip("172.30.0.1"))
    };
    assert_eq!(gateway, want);
}

#[test]
fn only_the_trusted_proxy_says_the_browser_used_https() {
    let h = headers(&[("x-real-ip", "203.0.113.7"), ("x-forwarded-proto", "https")]);
    let proxy = real_ip_proxy();
    assert!(proxied_https(Some(ip("127.0.0.1")), proxy, &h));
    // A program on the proxy's own address that names no visitor.
    let direct = headers(&[("x-forwarded-proto", "https")]);
    assert!(!proxied_https(Some(ip("127.0.0.1")), proxy, &direct));
    assert!(!proxied_https(Some(ip("198.51.100.9")), proxy, &h));
    assert!(!proxied_https(Some(ip("127.0.0.1")), None, &h));
    assert!(!proxied_https(None, proxy, &h));
    let plain = headers(&[("x-real-ip", "203.0.113.7"), ("x-forwarded-proto", "http")]);
    assert!(!proxied_https(Some(ip("127.0.0.1")), proxy, &plain));
    let twice = headers(&[
        ("x-real-ip", "203.0.113.7"),
        ("x-forwarded-proto", "https"),
        ("x-forwarded-proto", "http"),
    ]);
    assert!(!proxied_https(Some(ip("127.0.0.1")), proxy, &twice));
}
