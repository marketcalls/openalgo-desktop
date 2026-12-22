//! Reading the `openalgo-server` command line into a [`Command`]. Flags
//! only: nothing is read from the environment.

use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::path::PathBuf;

pub(super) const USAGE: &str = "\
Usage:
  openalgo-server serve  --data <folder> [--http <address:port>] [--ws <address:port>]
                         [--trusted-proxy <address>] [--client-ip-header <header>]
                         [--proxy-secret-file <file>]
  openalgo-server config --data <folder> show
  openalgo-server config --data <folder> set host_server <https://your.domain>
  openalgo-server config --data <folder> set websocket_url <wss://your.domain/ws>
  openalgo-server status --data <folder> [--http <address:port>]
  openalgo-server status --health [--http <address:port>]
  openalgo-server setup  --data <folder>
  openalgo-server setup  --data <folder> --user <name> --email <address> --password-stdin
  openalgo-server setup-link --data <folder> [--site <https://your.domain>]
  openalgo-server two-factor on|off --data <folder>
  openalgo-server reset  --data <folder>
  openalgo-server mcp    ...
  openalgo-server --version

--http defaults to 127.0.0.1:5000 and --ws to 127.0.0.1:8765. Both listen on
the same address; use 0.0.0.0 for every network interface. Port 0 lets the
system pick a free port.

--trusted-proxy (default 127.0.0.1) is the address nginx connects from; only
its requests name a visitor. In Docker it is the network's gateway, for
example 172.30.0.1.

--client-ip-header (default x-real-ip) is the one header that names the
visitor: x-real-ip, or x-forwarded-for (its last entry). The other is never
read. The proxy must overwrite the chosen header with the address it saw.

--proxy-secret-file is a file holding the secret the proxy sends in the
X-OpenAlgo-Proxy-Secret header on every request (at least 32 characters).
Only a request that carries it names a visitor; without the file none does.
The installers write it (systemd passes it as a credential; Docker as a
secret).

Listening beyond loopback (--http 0.0.0.0:5000) needs both --trusted-proxy
and --proxy-secret-file, as docker-compose.yaml gives them.

setup asks on the terminal; with --user, --email and --password-stdin it
reads the password from standard input instead (one line, never shown) and
asks nothing, for scripted installs. Two-factor sign-in starts off either
way; setup asks whether to turn it on, Profile can turn it on later, and
two-factor off turns it off after the account's password (a lost phone).

Until the account exists, whoever opens the site first can create it there,
as on OpenAlgo web. setup-link makes this instance ask for a one-time link
instead and prints it (/setup#<token>): it works until the account exists,
for 7 days, and a new link replaces the last one.";

const DEFAULT_HTTP: SocketAddr = SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 5000);
const DEFAULT_WS: SocketAddr = SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 8765);
/// nginx on the same machine (the systemd unit's `--trusted-proxy`).
const DEFAULT_TRUSTED_PROXY: IpAddr = IpAddr::V4(Ipv4Addr::LOCALHOST);

#[derive(Debug, PartialEq)]
pub(super) enum Command {
    Help,
    Version,
    Serve(ServeArgs),
    Config {
        data: PathBuf,
        change: ConfigChange,
    },
    Status {
        data: PathBuf,
        http: SocketAddr,
    },
    /// `status --health`: the container healthcheck. Opens no data folder.
    Health {
        http: SocketAddr,
    },
    Setup {
        data: PathBuf,
        /// The account's name and email from flags, the password from
        /// standard input: nothing is asked.
        scripted: Option<ScriptedAccount>,
    },
    SetupLink {
        data: PathBuf,
        /// The site's address the link starts with.
        site: Option<String>,
    },
    TwoFactor {
        data: PathBuf,
        on: bool,
    },
    Reset {
        data: PathBuf,
    },
    /// The MCP stdio server; its own arguments follow.
    Mcp(Vec<String>),
}

/// `setup --user <name> --email <address> --password-stdin`.
#[derive(Debug, PartialEq)]
pub(super) struct ScriptedAccount {
    pub username: String,
    pub email: String,
}

#[derive(Debug, PartialEq)]
pub(super) struct ServeArgs {
    pub data: PathBuf,
    /// One address for both listeners (the app keeps one bind address).
    pub bind: Ipv4Addr,
    pub http_port: u16,
    pub ws_port: u16,
    /// The reverse proxy whose chosen header names the visitor
    /// (docs/server-build.md, W5). Its secret is read from
    /// [`Self::proxy_secret_file`] when the server starts.
    pub trusted_proxy: crate::server::source::TrustedProxy,
    /// `--proxy-secret-file`: where the proxy's secret is.
    pub proxy_secret_file: Option<PathBuf>,
}

#[derive(Debug, PartialEq)]
pub(super) enum ConfigChange {
    Show,
    Set { key: PublicAddress, value: String },
}

/// The settings `config set` may write: where traders reach this server.
#[derive(Debug, PartialEq, Clone, Copy)]
pub(super) enum PublicAddress {
    HostServer,
    WebsocketUrl,
}

impl PublicAddress {
    fn parse(key: &str) -> Result<Self, String> {
        match key {
            "host_server" => Ok(Self::HostServer),
            "websocket_url" => Ok(Self::WebsocketUrl),
            other => Err(format!(
                "\"{}\" is not a setting this command changes. Use host_server or websocket_url.",
                other
            )),
        }
    }

    pub(super) fn name(self) -> &'static str {
        match self {
            Self::HostServer => "host_server",
            Self::WebsocketUrl => "websocket_url",
        }
    }
}

/// The flags of one command: `--name value` pairs, the rest positional.
struct Flags {
    named: Vec<(String, String)>,
    positional: Vec<String>,
}

impl Flags {
    fn read(args: &[String], known: &[&str]) -> Result<Self, String> {
        let mut named = Vec::new();
        let mut positional = Vec::new();
        let mut it = args.iter();
        while let Some(a) = it.next() {
            if let Some(name) = a.strip_prefix("--") {
                if !known.contains(&name) {
                    return Err(format!("Unknown option --{}.", name));
                }
                let value = it
                    .next()
                    .ok_or_else(|| format!("--{} needs a value.", name))?;
                if named.iter().any(|(n, _)| n == name) {
                    return Err(format!("--{} is given twice.", name));
                }
                named.push((name.to_string(), value.clone()));
            } else {
                positional.push(a.clone());
            }
        }
        Ok(Self { named, positional })
    }

    fn get(&self, name: &str) -> Option<&str> {
        self.named
            .iter()
            .find(|(n, _)| n == name)
            .map(|(_, v)| v.as_str())
    }

    /// `--data`, which every command needs: the server never guesses a
    /// folder.
    fn data(&self) -> Result<PathBuf, String> {
        match self.get("data") {
            Some(d) if !d.is_empty() => Ok(PathBuf::from(d)),
            _ => Err("Give the data folder with --data <folder>.".into()),
        }
    }

    fn address(&self, name: &str, default: SocketAddr) -> Result<SocketAddr, String> {
        match self.get(name) {
            None => Ok(default),
            Some(v) => v.parse().map_err(|_| {
                format!(
                    "--{} must be an address and port such as 127.0.0.1:{}.",
                    name,
                    default.port()
                )
            }),
        }
    }

    fn no_positional(&self) -> Result<(), String> {
        match self.positional.first() {
            None => Ok(()),
            Some(p) => Err(format!("Unexpected argument \"{}\".", p)),
        }
    }
}

/// The command `args` (without the program name) ask for.
pub(super) fn parse(args: &[String]) -> Result<Command, String> {
    let Some((command, rest)) = args.split_first() else {
        return Ok(Command::Help);
    };
    match command.as_str() {
        "help" | "--help" | "-h" => Ok(Command::Help),
        "--version" | "-V" => Ok(Command::Version),
        "mcp" => Ok(Command::Mcp(rest.to_vec())),
        "serve" => serve(rest),
        "config" => config(rest),
        "status" => status(rest),
        "setup" => setup(rest),
        "setup-link" => {
            let f = Flags::read(rest, &["data", "site"])?;
            f.no_positional()?;
            Ok(Command::SetupLink {
                data: f.data()?,
                site: f.get("site").map(site).transpose()?,
            })
        }
        "two-factor" => {
            let f = Flags::read(rest, &["data"])?;
            let on = match f.positional.as_slice() {
                [w] if w == "on" => true,
                [w] if w == "off" => false,
                _ => return Err("Use two-factor on, or two-factor off.".into()),
            };
            Ok(Command::TwoFactor {
                data: f.data()?,
                on,
            })
        }
        "reset" => {
            let f = Flags::read(rest, &["data"])?;
            f.no_positional()?;
            Ok(Command::Reset { data: f.data()? })
        }
        other => Err(format!("Unknown command \"{}\".", other)),
    }
}

fn serve(rest: &[String]) -> Result<Command, String> {
    let f = Flags::read(
        rest,
        &[
            "data",
            "http",
            "ws",
            "trusted-proxy",
            "client-ip-header",
            "proxy-secret-file",
        ],
    )?;
    f.no_positional()?;
    let http = f.address("http", DEFAULT_HTTP)?;
    let ws = f.address("ws", DEFAULT_WS)?;
    let bind = match (http.ip(), ws.ip()) {
        (IpAddr::V4(h), IpAddr::V4(w)) if h == w => h,
        (IpAddr::V4(_), IpAddr::V4(_)) => {
            return Err(
                "--http and --ws must use the same address (only their ports may differ).".into(),
            )
        }
        _ => {
            return Err(
                "Use an IPv4 address such as 127.0.0.1, or 0.0.0.0 for every network interface."
                    .into(),
            )
        }
    };
    if http.port() != 0 && http.port() == ws.port() {
        return Err("--http and --ws need different ports.".into());
    }
    let proxy_secret_file = match f.get("proxy-secret-file") {
        None => None,
        Some(p) if !p.is_empty() => Some(PathBuf::from(p)),
        Some(_) => return Err("--proxy-secret-file needs a file.".into()),
    };
    // Beyond loopback every peer could otherwise reach the app directly:
    // the proxy in front of it is named, and proves itself (L1).
    if !bind.is_loopback() && (f.get("trusted-proxy").is_none() || proxy_secret_file.is_none()) {
        return Err(format!(
            "--http {} listens beyond this computer, so name the reverse proxy in front of it \
             with --trusted-proxy <the address it connects from> and give the secret it sends \
             with --proxy-secret-file <file>. docker-compose.yaml does both; for a server \
             without a proxy, listen on 127.0.0.1.",
            http
        ));
    }
    Ok(Command::Serve(ServeArgs {
        data: f.data()?,
        bind,
        http_port: http.port(),
        ws_port: ws.port(),
        trusted_proxy: crate::server::source::TrustedProxy {
            address: trusted_proxy(f.get("trusted-proxy"))?,
            header: client_ip_header(f.get("client-ip-header"))?,
            secret: None,
        },
        proxy_secret_file,
    }))
}

/// `status`, or with `--health` (a switch, not a `--name value` pair) the
/// healthcheck, which needs no data folder.
fn status(rest: &[String]) -> Result<Command, String> {
    let health = rest.iter().any(|a| a == "--health");
    let rest: Vec<String> = rest.iter().filter(|a| *a != "--health").cloned().collect();
    if health {
        let f = Flags::read(&rest, &["http"])?;
        f.no_positional()?;
        return Ok(Command::Health {
            http: f.address("http", DEFAULT_HTTP)?,
        });
    }
    let f = Flags::read(&rest, &["data", "http"])?;
    f.no_positional()?;
    Ok(Command::Status {
        data: f.data()?,
        http: f.address("http", DEFAULT_HTTP)?,
    })
}

/// `--client-ip-header`: `x-real-ip` (the installed nginx site's) unless
/// the proxy names the visitor in `x-forwarded-for` instead.
fn client_ip_header(value: Option<&str>) -> Result<crate::server::source::ClientIpHeader, String> {
    use crate::server::source::ClientIpHeader;
    match value {
        None => Ok(ClientIpHeader::default()),
        Some(v) => ClientIpHeader::parse(v)
            .ok_or_else(|| "--client-ip-header must be x-real-ip or x-forwarded-for.".to_string()),
    }
}

/// `--trusted-proxy`: one address nginx connects from, never a range or
/// "any" (a wildcard would let every peer name itself).
fn trusted_proxy(value: Option<&str>) -> Result<IpAddr, String> {
    let Some(v) = value else {
        return Ok(DEFAULT_TRUSTED_PROXY);
    };
    match v.parse::<IpAddr>().map(crate::server::addr::canonical) {
        Ok(ip) if !ip.is_unspecified() && !ip.is_multicast() => Ok(ip),
        _ => Err(
            "--trusted-proxy must be the one address nginx connects from, such as 127.0.0.1."
                .into(),
        ),
    }
}

/// `setup`, asking on the terminal, or scripted with `--user`, `--email`
/// and `--password-stdin` (a switch: the password itself is never a flag).
fn setup(rest: &[String]) -> Result<Command, String> {
    let stdin = rest.iter().any(|a| a == "--password-stdin");
    let rest: Vec<String> = rest
        .iter()
        .filter(|a| *a != "--password-stdin")
        .cloned()
        .collect();
    let f = Flags::read(&rest, &["data", "user", "email"])?;
    f.no_positional()?;
    let data = f.data()?;
    let scripted = match (f.get("user"), f.get("email"), stdin) {
        (None, None, false) => None,
        (Some(u), Some(e), true) => Some(ScriptedAccount {
            username: u.to_string(),
            email: e.to_string(),
        }),
        _ => {
            return Err(
                "A scripted setup needs all of --user, --email and --password-stdin.".into(),
            )
        }
    };
    Ok(Command::Setup { data, scripted })
}

/// `--site`: the address traders open, which the setup link starts with.
fn site(value: &str) -> Result<String, String> {
    let v = value.trim_end_matches('/');
    let rest = v
        .strip_prefix("https://")
        .or_else(|| v.strip_prefix("http://"));
    match rest {
        Some(host) if !host.is_empty() && !host.contains(['/', '#', '?', ' ', '@']) => {
            Ok(v.to_string())
        }
        _ => Err("--site must be the site's address, such as https://algo.example.com.".into()),
    }
}

fn config(rest: &[String]) -> Result<Command, String> {
    let f = Flags::read(rest, &["data"])?;
    let data = f.data()?;
    let change = match f.positional.as_slice() {
        [show] if show == "show" => ConfigChange::Show,
        [set, key, value] if set == "set" => ConfigChange::Set {
            key: PublicAddress::parse(key)?,
            value: value.clone(),
        },
        _ => return Err("Use config show, or config set <setting> <value>.".into()),
    };
    Ok(Command::Config { data, change })
}

#[cfg(test)]
mod tests;
