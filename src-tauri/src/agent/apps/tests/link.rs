//! Which links a page may have the trader open. OpenAlgo answers at more
//! addresses than the one its window was loaded from, and each is refused.

use super::super::link::{judged, ON_THE_NETWORK, OURS, UNREADABLE};
use super::super::policy::Place;
use crate::config::ServerConfigUpdate;
use crate::state::testing::{build, TestCtx};

const FAR: &str = "https://draw.example.org/mcp";
const LOCAL: &str = "http://127.0.0.1:9000/mcp";
const AT_NAS: &str = "https://192.168.1.50/mcp";
/// What the app's own window is loaded from.
const WINDOW: Option<&str> = Some("127.0.0.1:5000");

/// OpenAlgo with a public host, a feed of its own there, and a broker that
/// sends the trader back to a third.
fn app() -> TestCtx {
    let t = build(crate::brokers::BrokerRegistry::new(), chrono::Utc::now());
    let update = ServerConfigUpdate {
        host_server: Some("https://algo.example.com".into()),
        websocket_url: Some("wss://feed.example.net/ws".into()),
        redirect_url: Some("https://back.example.in/zerodha/callback".into()),
        ..Default::default()
    };
    let conn = t.ctx.sqlite.conn().unwrap();
    crate::config::save(&conn, &update).unwrap();
    conn.execute_batch(
        "INSERT INTO broker_credentials
             (broker_id, api_key_encrypted, api_key_nonce, redirect_url)
         VALUES ('dhan', '', '', 'https://own.example.in/dhan/callback'),
                ('upstox', '', '', 'http://127.0.0.1:5000/upstox/callback')",
    )
    .unwrap();
    drop(conn);
    t.ctx.reload_config().unwrap();
    t
}

fn all_refused(t: &TestCtx, connector: &str, here: bool, links: &[&str], why: &str) {
    let place = Place::of(&t.ctx, connector, here).unwrap();
    for link in links {
        let told = judged(&place, link, WINDOW).map(String::from);
        assert_eq!(told, Err(why), "{} for {} ({})", link, connector, here);
    }
}

fn all_open(t: &TestCtx, connector: &str, here: bool, links: &[&str]) {
    let place = Place::of(&t.ctx, connector, here).unwrap();
    for link in links {
        let told = judged(&place, link, WINDOW);
        assert!(told.is_ok(), "{} for {}: {:?}", link, connector, told);
    }
}

/// The window is at 127.0.0.1, and the link is to one of OpenAlgo's other
/// names: whatever its port, scheme, case or spelling.
#[tokio::test]
async fn no_link_leads_to_openalgo_by_any_of_its_names() {
    let t = app();
    let ours = [
        "https://algo.example.com/auth/logout",
        "http://algo.example.com/auth/logout",
        "https://algo.example.com:8443/",
        "https://ALGO.Example.COM/auth/logout",
        "https://algo.example.com./auth/logout",
        "https://algo%2eexample.com/auth/logout",
        "https://feed.example.net/",
        "https://back.example.in/auth/logout",
        "https://own.example.in/auth/logout",
    ];
    for (connector, here) in [(FAR, true), (FAR, false), (LOCAL, true), (AT_NAS, true)] {
        all_refused(&t, connector, here, &ours, OURS);
    }
    // A name that only begins or ends like one of them is a stranger's.
    all_open(
        &t,
        FAR,
        true,
        &[
            "https://algo.example.com.evil.example/",
            "https://notalgo.example.com/",
            "https://example.com:5000/",
        ],
    );
}

/// The name the trader's browser has OpenAlgo open at, which no setting holds.
#[tokio::test]
async fn no_link_leads_to_where_the_trader_has_openalgo_open() {
    let t = app();
    let place = Place::of(&t.ctx, FAR, false).unwrap();
    for (at, link) in [
        (
            "desk.example.co:8080",
            "https://desk.example.co/auth/logout",
        ),
        ("8.8.4.4", "http://8.8.4.4:5000/auth/logout"),
        ("8.8.4.4", "http://[::ffff:8.8.4.4]/auth/logout"),
        ("[2606:4700::9]:5000", "http://[2606:4700:0::9]/auth/logout"),
    ] {
        assert!(
            judged(&place, link, Some(at)).is_err(),
            "{} at {}",
            link,
            at
        );
    }
}

/// This computer under every name and number, its own on the network too.
#[tokio::test]
async fn this_computer_is_opened_only_for_a_connector_on_it() {
    let t = app();
    let mut here: Vec<String> = [
        "http://127.0.0.1:9100/",
        "http://localhost:9100/",
        "http://LOCALHOST.:9100/",
        "http://app.localhost:9100/",
        "http://127.1:9100/",
        "http://0x7f.1:9100/",
        "http://2130706433:9100/",
        "http://0.0.0.0:9100/",
        "http://[::1]:9100/",
        "http://[::ffff:127.0.0.1]:9100/",
    ]
    .map(String::from)
    .to_vec();
    let own = crate::server::addr::own_addresses();
    let own = own.iter().filter(|ip| ip.is_ipv4() && !ip.is_loopback());
    here.extend(own.map(|ip| format!("http://{ip}:9100/")));
    let links: Vec<&str> = here.iter().map(String::as_str).collect();
    for (connector, seen_here) in [(FAR, true), (FAR, false), (LOCAL, false), (AT_NAS, true)] {
        all_refused(&t, connector, seen_here, &links, OURS);
    }
    let at_our_ports: Vec<String> = [5000, 8765, 5500, 8766]
        .iter()
        .flat_map(|port| {
            links
                .iter()
                .map(move |l| l.replace("9100", &port.to_string()))
        })
        .collect();
    let at_our_ports: Vec<&str> = at_our_ports.iter().map(String::as_str).collect();
    all_refused(&t, LOCAL, true, &at_our_ports, OURS);
    match crate::edition::SERVER {
        // Whoever looks at a server's pages is never at the server itself.
        true => all_refused(&t, LOCAL, true, &links, OURS),
        false => all_open(&t, LOCAL, true, &links),
    }
}

/// A router's page acts on a visit too.
#[tokio::test]
async fn the_network_is_opened_only_for_a_connector_in_reach_of_it() {
    let t = app();
    let devices = [
        "http://192.168.1.1/reboot",
        "http://192.168.001.1/reboot",
        "http://0xC0A80101/reboot",
        "http://[::ffff:192.168.1.1]/reboot",
        "https://10.0.0.4:8443/",
        "http://172.16.9.9/",
        "http://100.64.0.9/",
        "http://[fd12::1]/",
        "http://router/reboot",
        "http://Router./reboot",
        "http://nas.local/",
        "http://nas.home.arpa/",
        "https://desk.tail1234.ts.net/",
    ];
    for here in [true, false] {
        all_refused(&t, FAR, here, &devices, ON_THE_NETWORK);
    }
    // What nobody opens, for anybody.
    for connector in [FAR, LOCAL, AT_NAS] {
        let never = ["http://169.254.169.254/", "http://[fe80::1]/"];
        all_refused(&t, connector, true, &never, ON_THE_NETWORK);
    }
    // One of OpenAlgo's ports there may be OpenAlgo on this very computer.
    let maybe_ours = ["http://192.168.1.9:5000/auth/logout", "http://desk:5000/"];
    all_refused(&t, AT_NAS, true, &maybe_ours, OURS);

    // A connector there reaches its neighbours without the trader. Seen from
    // elsewhere, the same number is another device.
    all_open(&t, AT_NAS, false, &["https://192.168.1.50:8443/"]);
    all_refused(&t, AT_NAS, false, &["http://192.168.1.1/"], ON_THE_NETWORK);
    for connector in [AT_NAS, LOCAL] {
        let links = ["http://192.168.1.1/", "http://nas.local/"];
        match crate::edition::SERVER {
            true => all_refused(&t, connector, true, &links, ON_THE_NETWORK),
            false => all_open(&t, connector, true, &links),
        }
    }
}

#[tokio::test]
async fn a_link_is_opened_as_it_was_judged() {
    let t = app();
    let place = Place::of(&t.ctx, FAR, true).unwrap();
    let opened = |link: &str| judged(&place, link, WINDOW).map(String::from);
    let odd = "HTTPS://Draw.Example.org:443/a b/\u{202e}x?q=1#part";
    assert_eq!(
        opened(odd).unwrap(),
        "https://draw.example.org/a%20b/%E2%80%AEx?q=1#part"
    );
    for bad in [
        "",
        "draw.example.org",
        "javascript:alert(1)",
        "data:text/html,x",
        "file:///etc/passwd",
        "openalgo://x",
        "https://user@draw.example.org/",
        "https://:pass@draw.example.org/",
        "https://",
    ] {
        assert_eq!(opened(bad), Err(UNREADABLE), "{}", bad);
    }
    let long = format!("https://draw.example.org/{}", "a".repeat(2048));
    assert_eq!(opened(&long), Err(UNREADABLE));
}
