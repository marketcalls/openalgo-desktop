use super::*;
use crate::device_auth::tests::{lan, local, tunnel, Fx};

fn save_config(fx: &Fx, update: crate::config::ServerConfigUpdate) {
    let conn = fx.conn();
    crate::config::save(&conn, &update).unwrap();
    drop(conn);
    fx.ctx().reload_config().unwrap();
}

/// Web test/test_device_auth_public_base.py::test_bad_host_is_refused
#[test]
fn a_host_that_is_not_a_plain_host_and_port_is_refused() {
    let long = "a".repeat(300);
    for host in [
        "user@192.168.1.20:5000",
        "192.168.1.20:5000/path",
        "192.168.1.20 :5000",
        long.as_str(),
        "fe80::1",
        "host:notaport",
        "host:99999",
        "host:0",
        "",
        "-bad.example",
        "bad..example",
        "host?x=1",
        "host#frag",
        "[fe80::1",
        "[fe80::1]5000",
        "[nonsense]:5000",
    ] {
        assert_eq!(parse_host(host), None, "{:?}", host);
        assert_eq!(device_facing_base(&local(), Some(host)), None, "{:?}", host);
    }
    assert_eq!(device_facing_base(&local(), None), None, "no Host at all");
}

/// Web test/test_device_auth_public_base.py::test_good_hosts and
/// ::test_host_is_lowercased
#[test]
fn plain_hosts_are_read_and_lowercased() {
    assert_eq!(
        parse_host("DEMO.openalgo.in:443"),
        Some(("demo.openalgo.in".into(), Some(443)))
    );
    assert_eq!(
        parse_host("192.168.1.20"),
        Some(("192.168.1.20".into(), None))
    );
    assert_eq!(
        parse_host("localhost:5000"),
        Some(("localhost".into(), Some(5000)))
    );
    assert_eq!(parse_host("[::1]:5000"), Some(("[::1]".into(), Some(5000))));
    assert_eq!(
        device_facing_base(&local(), Some("DEMO.OpenAlgo.in")).map(|b| b.0),
        Some("http://demo.openalgo.in".to_string())
    );
}

/// Web test/test_device_auth_public_base.py::test_lan_address and
/// ::test_bracketed_ipv6_host: the base keeps the port the device used.
#[test]
fn the_base_is_the_address_the_device_used() {
    let peer = lan("192.168.1.30");
    assert_eq!(
        device_facing_base(&peer, Some("192.168.1.20:5000")),
        Some(("http://192.168.1.20:5000".into(), "192.168.1.20".into()))
    );
    assert_eq!(
        device_facing_base(&peer, Some("[fe80::1]:5000")),
        Some(("http://[fe80::1]:5000".into(), "[fe80::1]".into()))
    );
}

/// Design 2.3 (web test_host_server_https_makes_its_own_host_https is not
/// ported): https only through the built-in tunnel; a device on the network
/// naming the tunnel's host still gets http links, and so does a caller
/// through another tunnel.
#[test]
fn https_only_through_the_built_in_tunnel() {
    let host = Some("desk.ngrok-free.app");
    assert_eq!(
        device_facing_base(&tunnel(), host).map(|b| b.0),
        Some("https://desk.ngrok-free.app".to_string())
    );
    assert_eq!(
        device_facing_base(&lan("192.168.1.30"), host).map(|b| b.0),
        Some("http://desk.ngrok-free.app".to_string())
    );
    let foreign = Peer::new(Source::Tunnel, false);
    assert_eq!(
        device_facing_base(&foreign, host).map(|b| b.0),
        Some("http://desk.ngrok-free.app".to_string())
    );
}

/// Web test/test_device_auth_public_base.py::test_lan_address,
/// ::test_lan_address_with_a_loopback_feed_is_not_reachable,
/// ::test_custom_websocket_port and ::test_https_base_gives_wss_on_another_host;
/// design revision m5: a tunnel caller is never told the feed is reachable.
#[tokio::test]
async fn the_feed_hint_follows_the_device_and_the_bind() {
    let fx = Fx::new();
    let lan_doc = |fx: &Fx| document(fx.ctx(), &lan("192.168.1.30"), Some("192.168.1.20:5000"));
    let ws = lan_doc(&fx).unwrap()["websocket"].clone();
    let port = fx.ctx().server_config().ws_port;
    assert_eq!(ws["url"], format!("ws://192.168.1.20:{}", port));
    assert_eq!(ws["auth_field"], "access_token");
    assert_eq!(
        ws["reachable_from_network"], false,
        "bound to loopback: not reachable from the network"
    );
    save_config(
        &fx,
        crate::config::ServerConfigUpdate {
            bind_host: Some("0.0.0.0".into()),
            ..Default::default()
        },
    );
    let ws = lan_doc(&fx).unwrap()["websocket"].clone();
    assert_eq!(ws["reachable_from_network"], true);
    let through = document(fx.ctx(), &tunnel(), Some("desk.ngrok-free.app")).unwrap();
    assert_eq!(
        through["websocket"]["url"],
        format!("wss://desk.ngrok-free.app:{}", port)
    );
    assert_eq!(through["websocket"]["reachable_from_network"], false);
    assert_eq!(
        through["verification_uri"],
        "https://desk.ngrok-free.app/device"
    );
}

/// Web test/test_device_oauth_endpoints.py::test_discovery_on_a_domain_install_uses_the_configured_websocket;
/// design revision m5: the configured feed address is used only when its
/// host is the one the device used, and never for a tunnel caller.
#[tokio::test]
async fn a_configured_feed_address_is_used_for_its_own_host_only() {
    let fx = Fx::new();
    save_config(
        &fx,
        crate::config::ServerConfigUpdate {
            websocket_url: Some("wss://feed.example.in/ws".into()),
            ..Default::default()
        },
    );
    let mine = document(fx.ctx(), &lan("192.168.1.30"), Some("feed.example.in")).unwrap();
    assert_eq!(mine["websocket"]["url"], "wss://feed.example.in/ws");
    assert_eq!(mine["websocket"]["reachable_from_network"], true);
    let other = document(fx.ctx(), &lan("192.168.1.30"), Some("192.168.1.20:5000")).unwrap();
    assert_ne!(other["websocket"]["url"], "wss://feed.example.in/ws");
    let tunnelled = document(fx.ctx(), &tunnel(), Some("feed.example.in")).unwrap();
    assert_eq!(tunnelled["websocket"]["reachable_from_network"], false);
}

/// Web test/test_device_oauth_endpoints.py::test_discovery_lists_every_field_with_urls_from_the_request_host,
/// ::test_discovery_with_writes_off_leaves_trading_out and
/// test_device_watchlists.py::test_discovery_names_the_watchlists_endpoint_from_the_address_used
#[tokio::test]
async fn discovery_lists_every_field() {
    let fx = Fx::new();
    let doc = document(fx.ctx(), &lan("192.168.1.30"), Some("192.168.1.20:5000")).unwrap();
    assert_eq!(doc["device_sign_in"], true);
    assert_eq!(doc["device_auth_version"], 1);
    assert_eq!(doc["product"], "desktop");
    let version = env!("CARGO_PKG_VERSION");
    assert!(version.starts_with(doc["openalgo_version"].as_str().unwrap()));
    assert_eq!(
        doc["openalgo_version"]
            .as_str()
            .unwrap()
            .matches('.')
            .count(),
        1
    );
    let base = "http://192.168.1.20:5000";
    assert_eq!(
        doc["device_authorization_endpoint"],
        format!("{}/oauth/device/code", base)
    );
    assert_eq!(
        doc["token_endpoint"],
        format!("{}/oauth/device/token", base)
    );
    assert_eq!(
        doc["revocation_endpoint"],
        format!("{}/oauth/device/revoke", base)
    );
    assert_eq!(doc["verification_uri"], format!("{}/device", base));
    assert_eq!(
        doc["grant_types_supported"],
        json!([
            "urn:ietf:params:oauth:grant-type:device_code",
            "refresh_token"
        ])
    );
    assert_eq!(
        doc["token_endpoint_auth_methods_supported"],
        json!(["none"])
    );
    assert_eq!(
        doc["clients_supported"],
        json!(["openalgo-mobile", "openalgo-tv"])
    );
    assert_eq!(
        doc["scopes_supported"],
        json!(["read:market", "read:account", "write:orders", "read:charts"]),
        "read:charts, since chart sync serves devices"
    );
    assert_eq!(doc["scopes_reserved"], json!([]));
    assert_eq!(doc["api_bearer"], true);
    assert_eq!(
        doc["chart_sync"],
        json!({"version": 1,
               "state_endpoint": format!("{}/chart-sync/api/state", base),
               "module_endpoint": format!("{}/chart-sync/api/modules/", base),
               "instrument_endpoint": format!("{}/chart-sync/api/instrument", base)})
    );
    assert_eq!(
        doc["watchlists"],
        json!({"version": 1, "lists_endpoint": format!("{}/watchlist/api/device/lists", base)})
    );
    crate::device_auth::settings::change(fx.ctx(), &json!({"write_enabled": false}), "trader")
        .unwrap();
    let doc = document(fx.ctx(), &local(), Some("127.0.0.1:5000")).unwrap();
    assert_eq!(
        doc["scopes_supported"],
        json!(["read:market", "read:account", "read:charts"])
    );
}

/// Web test/test_device_oauth_endpoints.py::test_discovery_with_the_switch_off_says_turned_off;
/// design 6.1: locked is `server_not_ready`, and the switch wins.
#[tokio::test]
async fn off_or_locked_says_why() {
    let fx = Fx::off();
    let doc = document(fx.ctx(), &local(), Some("127.0.0.1:5000")).unwrap();
    assert_eq!(
        doc,
        json!({"device_sign_in": false, "device_auth_version": 1, "reason": "turned_off",
               "product": "desktop", "edition": crate::edition::EDITION})
    );
    crate::device_auth::settings::change(fx.ctx(), &json!({"enabled": true}), "trader").unwrap();
    fx.ctx().security.lock();
    let doc = document(fx.ctx(), &local(), Some("bad host")).unwrap();
    assert_eq!(doc["reason"], "server_not_ready", "{}", doc);
}

/// Web test/test_device_oauth_endpoints.py::test_discovery_with_a_bad_host_is_invalid_request_and_echoes_nothing
#[tokio::test]
async fn a_bad_host_is_invalid_request_and_echoes_nothing() {
    let fx = Fx::new();
    let e = document(fx.ctx(), &local(), Some("evil.example/<script>")).unwrap_err();
    assert_eq!((e.error, e.description), ("invalid_request", BAD_HOST));
    assert_eq!(e.status, 400);
}
