use super::*;
use crate::server::source::ClientIpHeader;

fn args(s: &str) -> Vec<String> {
    s.split_whitespace().map(String::from).collect()
}

fn parsed(s: &str) -> Result<Command, String> {
    parse(&args(s))
}

#[test]
fn serve_defaults_to_the_shipped_ports_on_loopback() {
    let Command::Serve(a) = parsed("serve --data /srv/openalgo").unwrap() else {
        panic!("not serve");
    };
    assert_eq!(a.data, PathBuf::from("/srv/openalgo"));
    assert_eq!(a.bind, Ipv4Addr::LOCALHOST);
    assert_eq!((a.http_port, a.ws_port), (5000, 8765));
    assert_eq!(a.trusted_proxy.address, IpAddr::V4(Ipv4Addr::LOCALHOST));
    assert_eq!(a.trusted_proxy.header, ClientIpHeader::RealIp);
}

#[test]
fn serve_trusts_the_one_proxy_it_is_given() {
    let Command::Serve(a) = parsed("serve --data d --trusted-proxy 172.30.0.1").unwrap() else {
        panic!("not serve");
    };
    assert_eq!(
        a.trusted_proxy.address,
        "172.30.0.1".parse::<IpAddr>().unwrap()
    );
    // An IPv4 address written in IPv6 is the IPv4 address, as peers are
    // compared.
    let Command::Serve(a) = parsed("serve --data d --trusted-proxy ::ffff:127.0.0.1").unwrap()
    else {
        panic!("not serve");
    };
    assert_eq!(a.trusted_proxy.address, IpAddr::V4(Ipv4Addr::LOCALHOST));
}

#[test]
fn serve_reads_the_visitor_from_the_one_header_it_is_told() {
    for (flag, header) in [
        ("x-real-ip", ClientIpHeader::RealIp),
        ("X-Forwarded-For", ClientIpHeader::ForwardedFor),
    ] {
        let line = format!("serve --data d --client-ip-header {}", flag);
        let Command::Serve(a) = parsed(&line).unwrap() else {
            panic!("not serve");
        };
        assert_eq!(a.trusted_proxy.header, header, "{}", flag);
    }
    for bad in [
        "forwarded",
        "cf-connecting-ip",
        "x-real-ip,x-forwarded-for",
        "",
    ] {
        let line = format!("serve --data d --client-ip-header {}", bad);
        assert!(parsed(&line).is_err(), "{:?}", bad);
    }
}

#[test]
fn serve_takes_both_listeners_on_one_address() {
    let Command::Serve(a) = parsed(
        "serve --http 0.0.0.0:5001 --ws 0.0.0.0:8766 --data d --trusted-proxy 172.30.0.1 \
         --proxy-secret-file /run/secrets/proxy_secret",
    )
    .unwrap() else {
        panic!("not serve");
    };
    assert_eq!(a.bind, Ipv4Addr::UNSPECIFIED);
    assert_eq!((a.http_port, a.ws_port), (5001, 8766));
    assert_eq!(
        a.proxy_secret_file,
        Some(PathBuf::from("/run/secrets/proxy_secret"))
    );
    // The secret is read when the server starts, never on the command line.
    assert_eq!(a.trusted_proxy.secret, None);
    // Ephemeral ports for both (tests).
    let Command::Serve(a) = parsed("serve --data d --http 127.0.0.1:0 --ws 127.0.0.1:0").unwrap()
    else {
        panic!("not serve");
    };
    assert_eq!((a.http_port, a.ws_port), (0, 0));
}

#[test]
fn serve_refuses_what_the_app_cannot_bind() {
    for bad in [
        "serve",
        "serve --data",
        "serve --data d --http 127.0.0.1:5000 --ws 0.0.0.0:8765",
        "serve --data d --http [::1]:5000 --ws [::1]:8765",
        "serve --data d --http 127.0.0.1:5000 --ws 127.0.0.1:5000",
        "serve --data d --http localhost:5000",
        "serve --data d --http 127.0.0.1",
        "serve --data d --trusted-proxy 0.0.0.0",
        "serve --data d --trusted-proxy 172.30.0.0/16",
        "serve --data d --trusted-proxy nginx",
        "serve --data d --trusted-proxy",
        "serve --data d --data e",
        "serve --data d extra",
    ] {
        let e = parsed(bad).unwrap_err();
        assert!(!e.is_empty(), "{}", bad);
    }
}

#[test]
fn every_command_needs_its_data_folder() {
    for c in [
        "serve",
        "status",
        "setup",
        "reset",
        "config show",
        "setup-link",
        "two-factor off",
    ] {
        assert_eq!(
            parsed(c).unwrap_err(),
            "Give the data folder with --data <folder>.",
            "{}",
            c
        );
    }
}

#[test]
fn config_sets_only_the_public_addresses() {
    assert_eq!(
        parsed("config --data d set host_server https://algo.example.com").unwrap(),
        Command::Config {
            data: PathBuf::from("d"),
            change: ConfigChange::Set {
                key: PublicAddress::HostServer,
                value: "https://algo.example.com".into()
            }
        }
    );
    assert_eq!(
        parsed("config show --data d").unwrap(),
        Command::Config {
            data: PathBuf::from("d"),
            change: ConfigChange::Show
        }
    );
    // An empty value clears the address.
    let mut a = args("config --data d set websocket_url");
    a.push(String::new());
    assert!(matches!(
        parse(&a).unwrap(),
        Command::Config {
            change: ConfigChange::Set {
                key: PublicAddress::WebsocketUrl,
                ..
            },
            ..
        }
    ));
    for bad in [
        "config --data d",
        "config --data d set bind_host 0.0.0.0",
        "config --data d set api_key x",
        "config --data d set host_server",
    ] {
        assert!(parsed(bad).is_err(), "{}", bad);
    }
}

#[test]
fn status_reads_the_server_address() {
    assert_eq!(
        parsed("status --data d").unwrap(),
        Command::Status {
            data: PathBuf::from("d"),
            http: "127.0.0.1:5000".parse().unwrap()
        }
    );
    assert_eq!(
        parsed("status --data d --http 127.0.0.1:5001").unwrap(),
        Command::Status {
            data: PathBuf::from("d"),
            http: "127.0.0.1:5001".parse().unwrap()
        }
    );
}

#[test]
fn the_healthcheck_needs_no_data_folder() {
    assert_eq!(
        parsed("status --health").unwrap(),
        Command::Health {
            http: "127.0.0.1:5000".parse().unwrap()
        }
    );
    assert_eq!(
        parsed("status --http 127.0.0.1:5001 --health").unwrap(),
        Command::Health {
            http: "127.0.0.1:5001".parse().unwrap()
        }
    );
    // It opens no folder, so it takes none.
    assert!(parsed("status --health --data d").is_err());
    assert!(parsed("status --health now").is_err());
}

#[test]
fn mcp_passes_its_own_arguments_through() {
    assert_eq!(
        parsed("mcp --port 5500").unwrap(),
        Command::Mcp(args("--port 5500"))
    );
}

#[test]
fn help_version_and_unknown_commands() {
    assert_eq!(parse(&[]).unwrap(), Command::Help);
    assert_eq!(parsed("--help").unwrap(), Command::Help);
    assert_eq!(parsed("--version").unwrap(), Command::Version);
    assert!(parsed("start").is_err());
}

/// W6: `setup` and `reset` take no secret on the command line: a password
/// is typed at the terminal, or read from standard input by a scripted
/// setup, which needs all three of its flags.
#[test]
fn setup_and_reset_take_no_password_argument() {
    for c in [
        "setup --data d --password Secret@123",
        "reset --data d --password Secret@123",
        "setup --data d --username trader",
        "setup --data d Secret@123",
        "setup --data d --user trader --email t@example.com",
        "setup --data d --user trader --password-stdin",
        "setup --data d --password-stdin",
        "reset --data d --password-stdin",
    ] {
        assert!(parsed(c).is_err(), "{}", c);
    }
    assert_eq!(
        parsed("setup --data d").unwrap(),
        Command::Setup {
            data: "d".into(),
            scripted: None
        }
    );
    assert_eq!(
        parsed("setup --data d --user trader --email t@example.com --password-stdin").unwrap(),
        Command::Setup {
            data: "d".into(),
            scripted: Some(ScriptedAccount {
                username: "trader".into(),
                email: "t@example.com".into(),
            })
        }
    );
    assert_eq!(
        parsed("reset --data d").unwrap(),
        Command::Reset { data: "d".into() }
    );
}

/// Security audit 2026-12-21, L1: listening beyond loopback without naming
/// the proxy in front and its secret would let any peer reach the app
/// directly; the command says what to add. Loopback needs neither.
#[test]
fn serve_beyond_loopback_needs_the_proxy_and_its_secret() {
    for line in [
        "serve --data d --http 0.0.0.0:5000 --ws 0.0.0.0:8765",
        "serve --data d --http 0.0.0.0:5000 --ws 0.0.0.0:8765 --trusted-proxy 172.30.0.1",
        "serve --data d --http 0.0.0.0:5000 --ws 0.0.0.0:8765 --proxy-secret-file s",
        "serve --data d --http 192.168.1.5:5000 --ws 192.168.1.5:8765 --proxy-secret-file s",
    ] {
        let refused = parsed(line).unwrap_err();
        assert!(refused.contains("--trusted-proxy"), "{}: {}", line, refused);
        assert!(
            refused.contains("--proxy-secret-file"),
            "{}: {}",
            line,
            refused
        );
    }
    assert!(parsed(
        "serve --data d --http 0.0.0.0:5000 --ws 0.0.0.0:8765 --trusted-proxy 172.30.0.1 \
         --proxy-secret-file s"
    )
    .is_ok());
    let Command::Serve(a) = parsed("serve --data d").unwrap() else {
        panic!("not serve");
    };
    assert_eq!(a.proxy_secret_file, None);
    assert!(parsed("serve --data d --proxy-secret-file s").is_ok());
}

/// `setup-link` takes the site's address the link starts with, and nothing
/// that could carry a path or a fragment of its own.
#[test]
fn setup_link_takes_the_site_address() {
    assert_eq!(
        parsed("setup-link --data d --site https://algo.example.com/").unwrap(),
        Command::SetupLink {
            data: "d".into(),
            site: Some("https://algo.example.com".into())
        }
    );
    assert_eq!(
        parsed("setup-link --data d").unwrap(),
        Command::SetupLink {
            data: "d".into(),
            site: None
        }
    );
    for bad in [
        "setup-link --data d --site algo.example.com",
        "setup-link --data d --site https://",
        "setup-link --data d --site https://a.example.com/x",
        "setup-link --data d --site https://a.example.com#x",
        "setup-link --data d extra",
    ] {
        assert!(parsed(bad).is_err(), "{}", bad);
    }
}

/// `two-factor` is turned on or off, nothing else.
#[test]
fn two_factor_is_on_or_off() {
    assert_eq!(
        parsed("two-factor off --data d").unwrap(),
        Command::TwoFactor {
            data: "d".into(),
            on: false
        }
    );
    assert_eq!(
        parsed("two-factor on --data d").unwrap(),
        Command::TwoFactor {
            data: "d".into(),
            on: true
        }
    );
    for bad in [
        "two-factor --data d",
        "two-factor reset --data d",
        "two-factor on off --data d",
    ] {
        assert!(parsed(bad).is_err(), "{}", bad);
    }
}
