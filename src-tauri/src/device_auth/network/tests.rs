use super::*;
use crate::device_auth::tests::Fx;

/// Web test/test_device_auth_client_ip.py::test_network_class
#[test]
fn network_classes() {
    let cases = [
        ("127.0.0.1", "local network"),
        ("::1", "local network"),
        ("10.1.2.3", "local network"),
        ("172.16.5.4", "local network"),
        ("172.31.255.1", "local network"),
        ("192.168.1.23", "local network"),
        ("100.64.0.1", "local network"),
        ("100.127.255.254", "local network"),
        ("169.254.1.1", "local network"),
        ("fd12:3456::1", "local network"),
        ("fe80::1", "local network"),
        ("49.36.12.7", "internet"),
        ("8.8.8.8", "internet"),
        ("172.32.0.1", "internet"),
        ("100.128.0.1", "internet"),
        ("203.0.113.9", "internet"),
        ("2001:4860::8888", "internet"),
        ("", "unknown"),
        ("garbage", "unknown"),
        ("unknown", "unknown"),
        ("0.0.0.0", "unknown"),
        ("224.0.0.1", "unknown"),
    ];
    for (ip, expected) in cases {
        assert_eq!(network_class(ip).as_str(), expected, "{}", ip);
    }
}

/// Web test/test_device_auth_client_ip.py::test_same_network
#[test]
fn same_network_cases() {
    let cases = [
        ("49.36.12.7", "49.36.12.7", true),
        ("192.168.1.23", "10.0.0.5", true),
        ("127.0.0.1", "192.168.1.23", true),
        ("49.36.12.7", "49.36.12.200", true),
        ("49.36.12.7", "49.36.13.7", false),
        ("2001:db8:1:2::1", "2001:db8:1:2::ffff", true),
        ("2001:db8:1:2::1", "2001:db8:1:3::1", false),
        ("192.168.1.23", "49.36.12.7", false),
        ("", "", false),
        ("garbage", "garbage", false),
        ("49.36.12.7", "2001:db8::1", false),
    ];
    for (a, b, expected) in cases {
        assert_eq!(same_network(a, b), expected, "{} {}", a, b);
        assert_eq!(same_network(b, a), expected, "{} {}", b, a);
    }
}

/// Web test/test_device_auth_client_ip.py::test_a_client_through_a_tunnel_is_never_your_local_network
#[test]
fn a_caller_through_a_tunnel_is_never_your_local_network() {
    for marked in [false, true] {
        let p = Peer::new(Source::Tunnel, marked);
        assert_eq!(p.address, "unknown");
        assert_eq!(p.network, NetworkClass::Unknown);
        assert!(!same_network(&p.address, "192.168.1.40"));
        assert!(!same_network(&p.address, &p.address));
    }
}

/// Design 11: the caller as the HTTP server classified it, never a
/// forwarding header (Desktop reads none, so the web's trusted proxies,
/// client IP header and Docker gateway cases do not apply).
#[test]
fn the_peer_of_each_source() {
    let local = Peer::new(Source::Local, false);
    assert_eq!(
        (local.address.as_str(), local.network, local.tls),
        ("127.0.0.1", NetworkClass::Local, false)
    );
    let lan = Peer::new(Source::Lan("192.168.1.23".parse().unwrap()), false);
    assert_eq!(
        (lan.address.as_str(), lan.network),
        ("192.168.1.23", NetworkClass::Local)
    );
    let mapped = Peer::new(Source::Lan("::ffff:192.168.1.23".parse().unwrap()), false);
    assert_eq!(
        mapped.address, "192.168.1.23",
        "an IPv4-mapped address is its IPv4"
    );
    let public = Peer::new(Source::Lan("49.36.12.7".parse().unwrap()), false);
    assert_eq!(public.network, NetworkClass::Internet);
    assert!(
        Peer::new(Source::Tunnel, true).tls,
        "the built-in tunnel opens https only"
    );
    assert!(
        !Peer::new(Source::Tunnel, false).tls,
        "another proxy proves nothing"
    );
    assert!(!Peer::new(Source::Lan("192.168.1.23".parse().unwrap()), true).tls);
}

/// Web 975270160 (docs/mobile.md section 8): code and token over plain HTTP
/// only from this computer or the local network; the built-in tunnel is
/// TLS; anything else is refused with its sentence.
#[test]
fn the_plain_http_rule() {
    assert_eq!(Peer::new(Source::Local, false).plain_http_refusal(), None);
    let lan = Peer::new(Source::Lan("10.0.0.5".parse().unwrap()), false);
    assert_eq!(lan.plain_http_refusal(), None);
    let public = Peer::new(Source::Lan("49.36.12.7".parse().unwrap()), false);
    assert_eq!(public.plain_http_refusal(), Some(HTTPS_REQUIRED));
    assert_eq!(Peer::new(Source::Tunnel, true).plain_http_refusal(), None);
    assert_eq!(
        Peer::new(Source::Tunnel, false).plain_http_refusal(),
        Some(UNPLACED)
    );
}

/// Web test/test_device_auth_public_base.py::test_host_is_recognised
/// (the parts Desktop has: loopback names, this machine's own addresses,
/// the configured addresses; never a host with user information).
#[tokio::test]
async fn host_is_recognised_cases() {
    let fx = Fx::off();
    let ctx = fx.ctx();
    assert!(host_is_recognised(ctx, "127.0.0.1:5000"));
    assert!(host_is_recognised(ctx, "localhost:5000"));
    assert!(host_is_recognised(ctx, "[::1]:5000"));
    assert!(!host_is_recognised(ctx, "evil.example"));
    assert!(!host_is_recognised(ctx, "user@localhost"));
    assert!(!host_is_recognised(ctx, ""));
    if let Some(own) = crate::server::addr::own_addresses_cached()
        .iter()
        .find(|ip| !ip.is_loopback())
    {
        let host = match own {
            std::net::IpAddr::V4(v4) => format!("{}:5000", v4),
            std::net::IpAddr::V6(v6) => format!("[{}]:5000", v6),
        };
        assert!(host_is_recognised(ctx, &host), "{}", host);
    }
}

/// The sentences the app shows as they are (design 6.6).
#[test]
fn the_refusals_name_the_way_out_of_this_build() {
    if crate::edition::SERVER {
        // The server build has no tunnel and no local network to offer.
        for s in [HTTPS_REQUIRED, UNPLACED] {
            assert!(s.contains("https address"), "{}", s);
            assert!(!s.contains("ngrok"), "{}", s);
        }
    } else {
        assert!(HTTPS_REQUIRED.contains("ngrok address"));
        assert!(UNPLACED.contains("local network"));
    }
    for s in [HTTPS_REQUIRED, UNPLACED] {
        assert!(!s.contains("OpenAlgo web"));
        assert!(!s.contains("HTTP "));
    }
}
