//! The real `openalgo-server serve` process (docs/server-build.md, W2): it
//! opens a data folder of its own, listens on the ports its command line
//! names, keeps the keys locked until a sign-in, refuses a second copy on
//! the same folder, and stops cleanly when asked.
//!
//! As in `mcp_subcommand`, every child runs with an empty environment whose
//! home and app-data variables point at a fresh temporary folder, on
//! ephemeral ports, held by a [`Guard`] that kills and reaps it on every
//! path, with a timeout on every wait. A child that logs the desktop app's
//! start line is another checkout's build and is stopped at once.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant};

const DESKTOP_START_LINE: &str = "Starting OpenAlgo Desktop";
const SERVER_START_LINE: &str = "Starting OpenAlgo server";
const LISTENING: &str = "OpenAlgo server listening on http://";
/// macOS examines a freshly linked binary before its first run (CLAUDE.md:
/// up to 9 s on a loaded Mac), and the first open creates every database.
const FIRST_START: Duration = Duration::from_secs(120);

struct Guard {
    child: Child,
    _home: tempfile::TempDir,
    lines: mpsc::Receiver<String>,
    seen: Vec<String>,
}

impl Drop for Guard {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl Guard {
    /// `openalgo-server serve` on `data` with ephemeral ports.
    fn serve(data: &Path) -> Guard {
        let home = tempfile::tempdir().unwrap();
        let h = home.path();
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_openalgo-server"));
        cmd.arg("serve")
            .arg("--data")
            .arg(data)
            .args(["--http", "127.0.0.1:0", "--ws", "127.0.0.1:0"])
            .env_clear()
            .env("HOME", h)
            .env("USERPROFILE", h)
            .env("APPDATA", h)
            .env("LOCALAPPDATA", h)
            .env("XDG_DATA_HOME", h)
            .env("XDG_CONFIG_HOME", h)
            .env("TMPDIR", h)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        // Windows sockets do not initialise without SystemRoot.
        #[cfg(windows)]
        for var in ["SystemRoot", "windir"] {
            if let Some(v) = std::env::var_os(var) {
                cmd.env(var, v);
            }
        }
        let mut child = cmd.spawn().unwrap();
        let (tx, rx) = mpsc::channel();
        let out = child.stdout.take().unwrap();
        let tx_out = tx.clone();
        std::thread::spawn(move || {
            for l in BufReader::new(out).lines().map_while(Result::ok) {
                let _ = tx_out.send(l);
            }
        });
        let err = child.stderr.take().unwrap();
        std::thread::spawn(move || {
            for l in BufReader::new(err).lines().map_while(Result::ok) {
                let _ = tx.send(l);
            }
        });
        Guard {
            child,
            _home: home,
            lines: rx,
            seen: Vec::new(),
        }
    }

    fn collect(&mut self) {
        while let Ok(l) = self.lines.try_recv() {
            if l.contains(DESKTOP_START_LINE) {
                let _ = self.child.kill();
                panic!(
                    "{} started the desktop app; it was stopped at once. The shared target \
                     directory probably holds another checkout's build: rebuild and rerun.",
                    env!("CARGO_BIN_EXE_openalgo-server")
                );
            }
            self.seen.push(l);
        }
    }

    /// The HTTP address the server logged, within `limit`.
    fn listening(&mut self, limit: Duration) -> SocketAddr {
        let end = Instant::now() + limit;
        while Instant::now() < end {
            self.collect();
            if let Some(addr) = self.seen.iter().find_map(|l| {
                let rest = &l[l.find(LISTENING)? + LISTENING.len()..];
                rest.split_whitespace().next()?.parse().ok()
            }) {
                return addr;
            }
            if let Ok(Some(s)) = self.child.try_wait() {
                self.collect();
                panic!(
                    "the server exited ({}) before listening: {:#?}",
                    s, self.seen
                );
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        panic!(
            "the server did not listen within {:?}: {:#?}",
            limit, self.seen
        );
    }

    /// Wait for exit; `None` after `limit` (the guard then kills it).
    fn wait(&mut self, limit: Duration) -> Option<ExitStatus> {
        let end = Instant::now() + limit;
        while Instant::now() < end {
            if let Ok(Some(s)) = self.child.try_wait() {
                // The reader threads end with the pipes; take what is left.
                std::thread::sleep(Duration::from_millis(100));
                self.collect();
                return Some(s);
            }
            self.collect();
            std::thread::sleep(Duration::from_millis(20));
        }
        None
    }

    fn said(&self, text: &str) -> bool {
        self.seen.iter().any(|l| l.contains(text))
    }
}

/// Status and body of a `POST` of `body` to `path`.
fn post(addr: SocketAddr, path: &str, body: &str) -> (u16, String) {
    let mut s = TcpStream::connect_timeout(&addr, Duration::from_secs(10)).unwrap();
    s.set_read_timeout(Some(Duration::from_secs(30))).unwrap();
    write!(
        s,
        "POST {} HTTP/1.1\r\nHost: {}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\
         Connection: close\r\n\r\n{}",
        path,
        addr,
        body.len(),
        body
    )
    .unwrap();
    let mut reply = String::new();
    s.read_to_string(&mut reply).unwrap();
    let status = reply
        .split(' ')
        .nth(1)
        .and_then(|c| c.parse().ok())
        .unwrap_or(0);
    let body = reply
        .split_once("\r\n\r\n")
        .map(|(_, b)| b.to_string())
        .unwrap_or_default();
    (status, body)
}

fn data_folder(root: &tempfile::TempDir) -> PathBuf {
    root.path().join("instance")
}

/// Ask the server to stop as a service manager does.
#[cfg(unix)]
fn request_stop(g: &Guard) {
    let pid = libc::pid_t::try_from(g.child.id()).unwrap();
    assert_eq!(unsafe { libc::kill(pid, libc::SIGTERM) }, 0);
}

#[test]
fn serves_locked_refuses_a_second_copy_and_stops_on_request() {
    let root = tempfile::tempdir().unwrap();
    let data = data_folder(&root);
    let mut g = Guard::serve(&data);
    let http = g.listening(FIRST_START);
    assert!(g.said(SERVER_START_LINE));
    assert_ne!(http.port(), 5000);

    // Locked until the trader signs in: the web's 503 envelope, with or
    // without a key.
    let (status, body) = post(http, "/api/v1/ping", "{}");
    assert_eq!(status, 503, "{}", body);
    let v: serde_json::Value = serde_json::from_str(&body).unwrap();
    assert_eq!(v["status"], "error", "{}", body);
    let (status, _) = post(http, "/api/v1/funds", r#"{"apikey":"not-a-real-key"}"#);
    assert_eq!(status, 503);
    // The image's healthcheck counts a locked server as healthy.
    assert!(healthy(http), "status --health failed on a locked server");

    // A second copy on the same folder is refused, and says why.
    let mut second = Guard::serve(&data);
    let st = second
        .wait(FIRST_START)
        .expect("a second server on the same folder kept running");
    assert!(!st.success());
    assert!(
        second.said("already running with the data folder"),
        "{:#?}",
        second.seen
    );

    stop_and_check(&mut g, &data);
}

#[cfg(unix)]
fn stop_and_check(g: &mut Guard, data: &Path) {
    request_stop(g);
    // Inside Docker's 45 s grace period.
    let st = g
        .wait(Duration::from_secs(45))
        .expect("the server did not stop within 45 s of SIGTERM");
    assert!(st.success(), "{}: {:#?}", st, g.seen);
    assert!(
        g.said("Stopping OpenAlgo server (SIGTERM)"),
        "{:#?}",
        g.seen
    );
    assert!(g.said("OpenAlgo server stopped"), "{:#?}", g.seen);
    // The folder is free again for the next start.
    let lock = openalgo_desktop_lib::db::upgrade::DataFolderLock::acquire(data);
    assert!(lock.is_ok());
}

/// Whether `openalgo-server status --health --http <http>` exits 0.
fn healthy(http: SocketAddr) -> bool {
    Command::new(env!("CARGO_BIN_EXE_openalgo-server"))
        .args(["status", "--health", "--http", &http.to_string()])
        .env_clear()
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .expect("openalgo-server status --health did not run")
        .success()
}

/// Windows: a console control event cannot be sent to one child alone
/// from a test; the guard stops it.
#[cfg(not(unix))]
fn stop_and_check(_: &mut Guard, _: &Path) {}

// ------------------------------------------------- W6: the account on the command line

/// A request with the session cookie and CSRF token when given: status,
/// the session cookie it set, and the JSON body.
fn call(
    addr: SocketAddr,
    method: &str,
    path: &str,
    session: Option<(&str, &str)>,
    body: &str,
) -> (u16, Option<String>, serde_json::Value) {
    let mut s = TcpStream::connect_timeout(&addr, Duration::from_secs(10)).unwrap();
    s.set_read_timeout(Some(Duration::from_secs(60))).unwrap();
    let extra = session
        .map(|(cookie, csrf)| format!("Cookie: {}\r\nX-CSRFToken: {}\r\n", cookie, csrf))
        .unwrap_or_default();
    // Sent as the app's own page sends it: in the server build a caller
    // from the trusted proxy's address with no forwarding header is the
    // tunnel identity, never this computer, so a sign-in needs its Origin.
    write!(
        s,
        "{} {} HTTP/1.1\r\nHost: {}\r\nOrigin: http://{}\r\nContent-Type: application/json\r\n\
         Content-Length: {}\r\n{}Connection: close\r\n\r\n{}",
        method,
        path,
        addr,
        addr,
        body.len(),
        extra,
        body
    )
    .unwrap();
    let mut reply = String::new();
    s.read_to_string(&mut reply).unwrap();
    let (head, body) = reply.split_once("\r\n\r\n").unwrap_or((&reply, ""));
    let status = head
        .split(' ')
        .nth(1)
        .and_then(|c| c.parse().ok())
        .unwrap_or(0);
    let cookie = head
        .lines()
        .filter_map(|l| {
            l.strip_prefix("set-cookie: ")
                .or_else(|| l.strip_prefix("Set-Cookie: "))
        })
        .find(|c| c.starts_with("session=") && !c.contains("Max-Age=0"))
        .map(|c| c.split(';').next().unwrap_or_default().to_string());
    (
        status,
        cookie,
        serde_json::from_str(body).unwrap_or_default(),
    )
}

/// `openalgo-server <command> --data <data>` with no terminal on standard
/// input: its exit status and what it said.
fn run_without_terminal(command: &str, data: &Path) -> (ExitStatus, String) {
    let home = tempfile::tempdir().unwrap();
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_openalgo-server"));
    cmd.arg(command);
    if command == "two-factor" {
        cmd.arg("off");
    }
    let out = cmd
        .arg("--data")
        .arg(data)
        .env_clear()
        .env("HOME", home.path())
        .stdin(Stdio::null())
        .output()
        .unwrap();
    let said = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    (out.status, said)
}

/// W6: `setup`, `reset` and `two-factor` read the password from a
/// terminal only: with standard input from anywhere else (a pipe, a file,
/// nothing) they refuse with a sentence and touch nothing. (A scripted
/// setup reads it from standard input on purpose: `--password-stdin`.)
#[test]
fn setup_and_reset_refuse_without_a_terminal() {
    let root = tempfile::tempdir().unwrap();
    let data = data_folder(&root);
    for command in ["setup", "reset", "two-factor"] {
        let (status, said) = run_without_terminal(command, &data);
        assert!(!status.success(), "{}: {}", command, said);
        assert!(
            said.contains(&format!(
                "openalgo-server {} asks for the password on the terminal",
                command
            )),
            "{}: {}",
            command,
            said
        );
        assert!(said.contains("Nothing was changed."), "{}", said);
        assert!(!data.exists(), "{} created the data folder", command);
    }
}

/// L6 (pre-release review 2026-12-22): a command that cannot open the data
/// folder says why on standard error, not only that it could not; the
/// cause was logged where nothing listened. A command that works prints
/// its answer alone, which the installers read.
#[test]
fn a_command_that_fails_shows_the_cause() {
    let root = tempfile::tempdir().unwrap();
    let data = data_folder(&root);
    let arg = data.to_str().unwrap();
    let (status, said) = run_with_input(&["config", "--data", arg, "show"], "");
    assert!(status.success(), "{}", said);
    assert_eq!(
        said.trim(),
        "host_server   (not set)\nwebsocket_url (not set)"
    );
    for entry in std::fs::read_dir(&data).unwrap().flatten() {
        if entry
            .file_name()
            .to_string_lossy()
            .starts_with("openalgo.db")
        {
            std::fs::remove_file(entry.path()).unwrap();
        }
    }
    std::fs::write(data.join("openalgo.db"), "not a database, ".repeat(512)).unwrap();
    let (status, said) = run_with_input(&["config", "--data", arg, "show"], "");
    assert!(!status.success(), "{}", said);
    assert!(
        said.contains("OpenAlgo could not open your data in "),
        "{}",
        said
    );
    assert!(
        said.contains("openalgo.db is damaged. Nothing was deleted."),
        "{}",
        said
    );
    assert!(
        said.contains("ERROR Could not open the data folder"),
        "{}",
        said
    );
    assert!(said.contains("not a database"), "{}", said);
}

/// The account `openalgo-server setup` makes when two-factor sign-in is
/// turned on there, with the authenticator of `totp_secret` (the command
/// itself needs a real terminal for that, so its result is written through
/// the same service): the app opened with the server's keystore (none),
/// then closed.
fn account_in(data: &Path, totp_secret: &str) {
    use openalgo_desktop_lib::brokers::BrokerRegistry;
    use openalgo_desktop_lib::services::auth_service::AuthService;
    use openalgo_desktop_lib::state::{AppState, OpenOptions};
    use std::sync::Arc;
    let rt = tokio::runtime::Runtime::new().unwrap();
    rt.block_on(async {
        let ctx = AppState::open(
            data,
            OpenOptions {
                keystore: Arc::new(openalgo_desktop_lib::security::keystore::NoKeyStore),
                clock: Arc::new(openalgo_desktop_lib::clock::SystemClock),
                brokers: Arc::new(BrokerRegistry::with(vec![])),
            },
        )
        .unwrap();
        AuthService::setup_with_authenticator(
            &ctx,
            "trader",
            "trader@example.com",
            "Secret@123",
            totp_secret,
        )
        .unwrap();
        ctx.shutdown().await;
        let weak = Arc::downgrade(&ctx);
        drop(ctx);
        for _ in 0..1000 {
            if weak.upgrade().is_none() {
                return;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        panic!("the app context was still held after shutdown");
    });
}

/// `openalgo-server <args..>` with `input` on standard input: its exit
/// status and what it said.
fn run_with_input(args: &[&str], input: &str) -> (ExitStatus, String) {
    let home = tempfile::tempdir().unwrap();
    let mut child = Command::new(env!("CARGO_BIN_EXE_openalgo-server"))
        .args(args)
        .env_clear()
        .env("HOME", home.path())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(input.as_bytes())
        .unwrap();
    let out = child.wait_with_output().unwrap();
    let said = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    (out.status, said)
}

/// W6, the real server: the setup page takes the form alone until the
/// instance asks for its link. `openalgo-server setup-link`, run while the
/// server runs, turns the link on at once: without it `POST /setup` is
/// refused and names the command; with it the account is created, once,
/// and setup is closed. Two-factor sign-in is off, so the password alone
/// signs in and opens the keys.
#[test]
fn the_setup_link_creates_the_account_and_the_password_signs_in() {
    let root = tempfile::tempdir().unwrap();
    let data = data_folder(&root);
    let mut g = Guard::serve(&data);
    let http = g.listening(FIRST_START);
    let body = r#"{"username":"trader","email":"trader@example.com","password":"Secret@123","confirm_password":"Secret@123","setup_token":"TOKEN"}"#;
    let (_, cookie, v) = call(http, "GET", "/auth/csrf-token", None, "");
    let (cookie, csrf) = (
        cookie.unwrap(),
        v["csrf_token"].as_str().unwrap().to_string(),
    );
    let (_, _, v) = call(http, "GET", "/auth/check-setup", None, "");
    assert_eq!(v["needs_setup_link"], false, "{}", v);

    let data_arg = data.to_str().unwrap();
    let (status, said) = run_with_input(
        &[
            "setup-link",
            "--data",
            data_arg,
            "--site",
            "https://algo.example.com",
        ],
        "",
    );
    assert!(status.success(), "{}", said);
    let (_, _, v) = call(http, "GET", "/auth/check-setup", None, "");
    assert_eq!(v["needs_setup_link"], true, "{}", v);
    let (status, _, v) = call(
        http,
        "POST",
        "/setup",
        Some((&cookie, &csrf)),
        &body.replace("TOKEN", ""),
    );
    assert_eq!(status, 403, "{}", v);
    assert!(
        v["message"]
            .as_str()
            .unwrap()
            .contains("sudo openalgo-ctl setup-link"),
        "{}",
        v
    );
    let token = said
        .split_once("https://algo.example.com/setup#")
        .and_then(|(_, rest)| rest.split_whitespace().next())
        .unwrap_or_else(|| panic!("no link in {}", said))
        .to_string();
    let (status, _, v) = call(
        http,
        "POST",
        "/setup",
        Some((&cookie, &csrf)),
        &body.replace("TOKEN", &token),
    );
    assert_eq!(status, 200, "{}", v);
    let (status, _, v) = call(
        http,
        "POST",
        "/setup",
        Some((&cookie, &csrf)),
        &body.replace("TOKEN", &token),
    );
    assert_eq!(status, 400, "the link a second time: {}", v);
    assert_eq!(v["redirect"], "/login", "{}", v);
    let (status, said) = run_with_input(&["setup-link", "--data", data_arg], "");
    // The installers read this code, never the text.
    assert_eq!(status.code(), Some(3), "a link with an account: {}", said);

    let (status, _, v) = call(
        http,
        "POST",
        "/auth/login",
        None,
        r#"{"username":"trader","password":"Secret@123"}"#,
    );
    assert_eq!(
        (status, v["status"].as_str()),
        (200, Some("success")),
        "{}",
        v
    );
    let (status, _) = post(http, "/api/v1/ping", r#"{"apikey":"not-a-real-key"}"#);
    assert_ne!(status, 503, "the keys stayed locked after the sign-in");
    stop_and_check(&mut g, &data);
}

/// A scripted install's setup: the password read once from standard input
/// (never an argument), two-factor sign-in off; run again it changes
/// nothing and succeeds, so an installer can run twice.
#[test]
fn a_scripted_setup_reads_the_password_from_standard_input() {
    let root = tempfile::tempdir().unwrap();
    let data = data_folder(&root);
    let data_arg = data.to_str().unwrap();
    let args = [
        "setup",
        "--data",
        data_arg,
        "--user",
        "trader",
        "--email",
        "trader@example.com",
        "--password-stdin",
    ];
    let (status, said) = run_with_input(&args, "Secret@123\n");
    assert!(status.success(), "{}", said);
    assert!(said.contains("The account trader was created."), "{}", said);
    assert!(!said.contains("Secret@123"), "{}", said);
    let (status, said) = run_with_input(&args, "Other@1234\n");
    assert!(status.success(), "{}", said);
    assert!(said.contains("Nothing was changed."), "{}", said);
    let (status, said) = run_with_input(&args[..6], "Secret@123\n");
    assert!(!status.success(), "{}", said);
}

/// W6, the real server, with two-factor sign-in on (set up on the terminal
/// or on Profile): a sign-in asks for the code; the keys stay locked until
/// the code, which completes the sign-in.
#[test]
fn the_server_asks_for_the_code_once_two_factor_is_on() {
    let root = tempfile::tempdir().unwrap();
    let data = data_folder(&root);
    let secret = openalgo_desktop_lib::security::totp::generate_secret();
    account_in(&data, &secret);
    let mut g = Guard::serve(&data);
    let http = g.listening(FIRST_START);

    let (_, cookie, v) = call(http, "GET", "/auth/csrf-token", None, "");
    let (cookie, csrf) = (
        cookie.unwrap(),
        v["csrf_token"].as_str().unwrap().to_string(),
    );
    let (status, _, v) = call(
        http,
        "POST",
        "/setup",
        Some((&cookie, &csrf)),
        r#"{"username":"other","email":"other@example.com","password":"Other@1234"}"#,
    );
    assert_eq!(
        status, 400,
        "setup is closed once the account exists: {}",
        v
    );
    assert!(
        v["message"]
            .as_str()
            .unwrap()
            .starts_with("An account already exists"),
        "{}",
        v
    );

    let (status, cookie, v) = call(
        http,
        "POST",
        "/auth/login",
        None,
        r#"{"username":"trader","password":"Secret@123"}"#,
    );
    assert_eq!(
        (status, v["status"].as_str()),
        (200, Some("totp_required")),
        "{}",
        v
    );
    let cookie = cookie.unwrap();
    let (status, _) = post(http, "/api/v1/ping", r#"{"apikey":"not-a-real-key"}"#);
    assert_eq!(status, 503, "the keys opened before the code");
    let (_, _, v) = call(http, "GET", "/auth/csrf-token", Some((&cookie, "")), "");
    let csrf = v["csrf_token"].as_str().unwrap().to_string();
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs();
    let code = openalgo_desktop_lib::security::totp::generate(&secret, now).unwrap();
    let (status, _, v) = call(
        http,
        "POST",
        "/auth/login/totp",
        Some((&cookie, &csrf)),
        &format!(r#"{{"totp_code":"{}"}}"#, code),
    );
    assert_eq!(status, 200, "{}", v);
    let (status, _) = post(http, "/api/v1/ping", r#"{"apikey":"not-a-real-key"}"#);
    assert_ne!(status, 503, "the keys stayed locked after the sign-in");

    stop_and_check(&mut g, &data);
}

/// AI engines are for the desktop app: this build does not only refuse to
/// start one, it has no code that could. The names below are in every build
/// that has it (`agent::engines::programs`).
#[test]
fn the_server_has_no_code_that_starts_an_engine() {
    let program = std::fs::read(env!("CARGO_BIN_EXE_openalgo-server")).unwrap();
    let has = |text: &str| {
        let finder = regex::bytes::Regex::new(&regex::escape(text)).unwrap();
        finder.is_match(&program)
    };
    for name in ["engine-guard", "engine-bridge", "OPENALGO_ENGINE_MARK"] {
        assert!(!has(name), "{name} is in the server build");
    }
    // The look itself works.
    assert!(has(SERVER_START_LINE));
}
