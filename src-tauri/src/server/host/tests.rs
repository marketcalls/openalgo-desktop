//! The Host allowlist in both builds (docs/server-build.md, W5).

use super::host_allowed_for;
use crate::config::ServerConfig;

fn docker() -> ServerConfig {
    ServerConfig {
        bind_host: "0.0.0.0".into(),
        http_port: 5000,
        host_server: Some("https://algo.example.com".into()),
        ..ServerConfig::default()
    }
}

#[test]
fn the_server_build_answers_only_its_domain_and_loopback() {
    let cfg = docker();
    for ok in [
        "algo.example.com",
        "ALGO.example.com",
        "algo.example.com:443",
        "127.0.0.1:5000",
        "localhost:5000",
        "[::1]:5000",
    ] {
        assert!(host_allowed_for(&cfg, 5000, ok, true), "{}", ok);
    }
    for refused in [
        // The server's own address, which Docker's 0.0.0.0 bind reaches.
        "203.0.113.10",
        "203.0.113.10:5000",
        "172.30.0.2:5000",
        "[2001:db8::1]:5000",
        "evil.example",
        "algo.example.com.evil.example",
        "127.0.0.1:6000",
        "",
    ] {
        assert!(!host_allowed_for(&cfg, 5000, refused, true), "{}", refused);
    }
}

#[test]
fn the_desktop_still_answers_an_ip_address_with_access_from_other_devices_on() {
    let cfg = docker();
    assert!(host_allowed_for(&cfg, 5000, "192.168.1.10:5000", false));
    let loopback_only = ServerConfig {
        bind_host: "127.0.0.1".into(),
        ..docker()
    };
    assert!(!host_allowed_for(
        &loopback_only,
        5000,
        "192.168.1.10:5000",
        false
    ));
}
