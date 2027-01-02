//! What a page's policy may name (the web's `csp.test.ts` and `FRAME_POLICY`),
//! and the addresses of OpenAlgo's own it never may.

use super::super::policy::{Network, Place};
use super::{page, viewer, URL, WINDOW};
use crate::config::ServerConfigUpdate;
use crate::state::testing::{build, TestCtx};
use crate::state::AppState;

const LOCAL: &str = "http://127.0.0.1:9000/mcp";

fn app() -> TestCtx {
    build(crate::brokers::BrokerRegistry::new(), chrono::Utc::now())
}

/// The hosts of `named` a page of the connector at `url` may talk to.
fn talks(app: &AppState, url: &str, here: bool, named: &[&str]) -> Vec<String> {
    given(&Place::of(app, url, &viewer(here, WINDOW)).unwrap(), named)
}

fn given(place: &Place, named: &[&str]) -> Vec<String> {
    let network = Network::of(&page(named, &[]), place);
    let told = network.connect.len() + network.refused.len();
    assert_eq!(
        told,
        named.len(),
        "every host is given or said to be refused"
    );
    network.connect
}

#[tokio::test]
async fn a_plain_https_host_is_named_and_what_would_break_the_policy_is_not() {
    let t = app();
    let good = [
        "https://api.example.com",
        "https://API.example.com:8443/",
        "https://*.example.com",
        "wss://live.example.com",
        "https://8.8.8.8",
    ];
    assert_eq!(
        talks(&t.ctx, URL, true, &good),
        [
            "https://api.example.com",
            "https://api.example.com:8443",
            "https://*.example.com",
            "wss://live.example.com",
            "https://8.8.8.8",
        ]
    );
    for bad in [
        "*",
        "https://*",
        "https:",
        "https://*.com",
        "https://com",
        "https://a.*.example.com",
        "https://example.com/path",
        "https://example.com?x",
        "https://example.com#x",
        "https://user@example.com",
        "https://example.com; script-src *",
        "https://example.com script-src",
        "https://example.com\nconnect-src *",
        "https://example.com,https://other.example",
        "https://'self'",
        "'self'",
        "'unsafe-inline'",
        "https://example.com:0",
        "https://example.com:99999",
        "https://example.com:*",
        "https://exam_ple.com",
        "https://-example.com",
        "https://example.com.",
        "http://api.example.com",
        "ws://live.example.com",
        "data:",
        "blob:",
        "file:///etc/passwd",
        "ipc://localhost",
        "tauri://localhost",
        "javascript://example.com",
        "",
    ] {
        let named = talks(&t.ctx, URL, true, &[bad]);
        assert!(named.is_empty(), "{:?} became {:?}", bad, named);
    }
}

/// Every way to write this computer, at every port OpenAlgo answers at, for
/// every connector and everybody who looks.
#[tokio::test]
async fn no_page_is_ever_given_an_address_of_openalgos() {
    let t = app();
    let conn = t.ctx.sqlite.conn().unwrap();
    let update = ServerConfigUpdate {
        http_port: Some(5611),
        ws_port: Some(8777),
        host_server: Some("https://algo.example.com".into()),
        websocket_url: Some("wss://feed.example.net/ws".into()),
        ..Default::default()
    };
    crate::config::save(&conn, &update).unwrap();
    drop(conn);
    t.ctx.reload_config().unwrap();
    let config = t.ctx.server_config();
    let ports = [
        5000,
        8765,
        5500,
        8766,
        config.http_port,
        config.ws_port,
        t.ctx.listening_port(),
    ];
    let hosts = [
        "127.0.0.1",
        "localhost",
        "127.1",
        "0x7f.1",
        "2130706433",
        "0.0.0.0",
        "[::1]",
    ];
    for (url, here) in [(URL, true), (URL, false), (LOCAL, true), (LOCAL, false)] {
        for (host, port) in hosts.iter().flat_map(|h| ports.map(|p| (h, p))) {
            for scheme in ["http", "https", "ws", "wss"] {
                let named = format!("{scheme}://{host}:{port}");
                let given = talks(&t.ctx, url, here, &[&named]);
                assert!(given.is_empty(), "{} for {} (here: {})", named, url, here);
            }
        }
        for named in [
            "https://algo.example.com",
            "https://algo.example.com:8443",
            "wss://algo.example.com",
            "https://*.example.com",
            "wss://feed.example.net",
            "wss://*.example.net",
            "http://127.0.0.1",
            "http://localhost",
            "http://127.0.0.1:*",
            "http://*.localhost:9100",
            "http://ipc.localhost",
            "http://ipc.localhost:9100",
            "http://tauri.localhost",
        ] {
            let given = talks(&t.ctx, url, here, &[named]);
            assert!(given.is_empty(), "{} for {} (here: {})", named, url, here);
        }
    }
}

/// A port of this computer's own is given to the page of a connector on this
/// computer, and only while the trader looks at it here: on a phone the same
/// name is the phone.
#[tokio::test]
async fn this_computer_is_given_only_to_a_connector_on_it_seen_from_it() {
    let t = app();
    let named = [
        "http://127.0.0.1:9000",
        "ws://localhost:9001",
        "http://localhost:9002",
    ];
    let given = talks(&t.ctx, LOCAL, true, &named);
    assert_eq!(
        given,
        if crate::edition::SERVER {
            &[][..]
        } else {
            &named[..]
        }
    );
    for (url, here) in [(LOCAL, false), (URL, true), (URL, false)] {
        assert!(
            talks(&t.ctx, url, here, &named).is_empty(),
            "{} {}",
            url,
            here
        );
    }
}

/// A number of the trader's network only for the connector at it.
#[tokio::test]
async fn a_device_on_the_network_is_given_only_to_its_own_page() {
    let t = app();
    let router = "https://192.168.1.1";
    let nas = "https://192.168.1.50:8443";
    for named in [router, nas, "https://10.0.0.4", "https://169.254.169.254"] {
        assert!(talks(&t.ctx, URL, true, &[named]).is_empty(), "{}", named);
    }
    let at_nas = "https://192.168.1.50/mcp";
    assert_eq!(talks(&t.ctx, at_nas, true, &[router, nas]), [nas]);
    assert!(talks(&t.ctx, at_nas, true, &["http://192.168.1.50"]).is_empty());
}

/// A name only the trader's network answers to, like a number of it: for the
/// connector at it alone, and never with every other device beside it.
#[tokio::test]
async fn a_name_of_the_network_is_given_only_to_its_own_page() {
    let t = app();
    for named in [
        "https://nas.local",
        "wss://NAS.local:8443",
        "https://printer.lan",
        "https://vault.corp.internal",
        "https://nas.home.arpa",
        "https://*.home.arpa",
        "https://desk.tail1234.ts.net",
        "https://*.tail1234.ts.net",
        "https://*.ts.net",
    ] {
        for (url, here) in [(URL, true), (URL, false), (LOCAL, true)] {
            let given = talks(&t.ctx, url, here, &[named]);
            assert!(given.is_empty(), "{} for {} (here: {})", named, url, here);
        }
    }
    let own = "https://nas.home.arpa:8443";
    let beside = ["https://tv.home.arpa", "https://*.home.arpa", own];
    for at_nas in ["https://nas.home.arpa/mcp", "https://NAS.home.arpa./mcp"] {
        assert_eq!(talks(&t.ctx, at_nas, false, &beside), [own], "{}", at_nas);
    }
    // Names on the internet that only look like one.
    let public = [
        "https://nas.local.example.com",
        "https://notts.net",
        "https://*.mylan.example",
    ];
    assert_eq!(talks(&t.ctx, URL, true, &public), public);
}

/// The host the trader has OpenAlgo open at, which no setting holds.
#[tokio::test]
async fn no_page_is_given_the_host_openalgo_is_open_at() {
    let t = app();
    for (at, named) in [
        ("desk.example.co:8080", "https://desk.example.co"),
        ("Desk.example.co", "wss://desk.example.co:8443"),
        ("desk.example.co", "https://*.example.co"),
        ("8.8.4.4:5000", "https://8.8.4.4"),
    ] {
        let elsewhere = Place::of(&t.ctx, URL, &viewer(false, WINDOW)).unwrap();
        assert_eq!(given(&elsewhere, &[named]), [named], "{}", named);
        let there = Place::of(&t.ctx, URL, &viewer(false, at)).unwrap();
        assert!(given(&there, &[named]).is_empty(), "{} at {}", named, at);
    }
}

#[tokio::test]
async fn the_policy_closes_what_the_page_does_not_name() {
    let t = app();
    let place = Place::of(&t.ctx, URL, &viewer(true, WINDOW)).unwrap();
    let none = Network::of(&page(&[], &[]), &place).header();
    for rule in [
        "sandbox allow-scripts allow-forms",
        "default-src 'none'",
        "connect-src 'none'",
        "img-src data: blob:",
        "worker-src blob:",
        "frame-src 'none'",
        "form-action 'none'",
        "frame-ancestors 'self'",
    ] {
        assert!(
            none.split("; ").any(|r| r == rule),
            "{} not in {}",
            rule,
            none
        );
    }
    for loose in [
        "allow-same-origin",
        "allow-popups",
        "allow-top-navigation",
        "allow-downloads",
        "allow-modals",
        "allow-pointer-lock",
        "*",
        "http:",
    ] {
        assert!(!none.contains(loose), "{} in {}", loose, none);
    }
    // A socket is for talking, not for loading from.
    let named = page(
        &["wss://live.example.com"],
        &["https://esm.sh", "wss://live.example.com"],
    );
    let network = Network::of(&named, &place);
    assert_eq!(network.resources, ["https://esm.sh"]);
    assert_eq!(network.refused, ["wss://live.example.com"]);
    let header = network.header();
    for rule in [
        "connect-src wss://live.example.com",
        "img-src data: blob: https://esm.sh",
        "style-src 'unsafe-inline' https://esm.sh",
    ] {
        assert!(
            header.split("; ").any(|r| r == rule),
            "{} not in {}",
            rule,
            header
        );
    }
}

/// A header has room for so much, and the trader is told what was left out.
#[tokio::test]
async fn too_many_hosts_are_refused_and_not_cut_out_in_silence() {
    let t = app();
    let place = Place::of(&t.ctx, URL, &viewer(true, WINDOW)).unwrap();
    let many: Vec<String> = (0..128)
        .map(|n| format!("https://h{n}.example.com"))
        .collect();
    let many: Vec<&str> = many.iter().map(String::as_str).collect();
    let network = Network::of(&page(&many, &many), &place);
    assert_eq!((network.connect.len(), network.resources.len()), (64, 64));
    assert_eq!(network.refused.len(), 128);

    let long: Vec<String> = (0..64)
        .map(|n| {
            format!(
                "https://{}{n}.{}.example.com",
                "a".repeat(50),
                "b".repeat(60)
            )
        })
        .collect();
    let long: Vec<&str> = long.iter().map(String::as_str).collect();
    let network = Network::of(&page(&long, &long), &place);
    assert!(!network.refused.is_empty());
    assert!(
        network.header().len() < 13_000,
        "{}",
        network.header().len()
    );
    // The same host twice is one.
    let twice = Network::of(&page(&["https://esm.sh", "https://esm.sh/"], &[]), &place);
    assert_eq!((twice.connect.len(), twice.refused.len()), (1, 0));
    // A refused host is one short line.
    let odd = format!("https://x\n{}", "y".repeat(400));
    let told = Network::of(&page(&[&odd], &[]), &place).refused;
    assert!(told[0].chars().count() == 120 && !told[0].contains('\n'));
}
