//! `openalgo-server status`: whether a server has the data folder open and,
//! if so, whether it answers and is waiting for the trader to sign in.
//! Read-only: it never opens or migrates the folder, and asks the running
//! server only what any caller may ask (`/api/v1/ping` without a key, which
//! answers 503 while the keys are locked, as the web's envelope says).

use super::account::check_owner;
use super::{refuse, say};
use crate::db::upgrade::{DataFolderLock, Refusal};
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::path::Path;
use std::process::ExitCode;
use std::time::Duration;

const PROBE_TIMEOUT: Duration = Duration::from_secs(5);

pub(super) fn run(data: &Path, http: SocketAddr) -> ExitCode {
    let mut lines = vec![
        format!("OpenAlgo server {}", env!("CARGO_PKG_VERSION")),
        format!("Data folder:  {}", data.display()),
    ];
    if !data.is_dir() {
        lines.push("Running:      no (the folder does not exist yet)".into());
        return say(&lines.join("\n"));
    }
    // Asking for the lock writes its file: never as another user.
    if let Err(message) = check_owner(data, "status") {
        refuse(&message);
        return ExitCode::FAILURE;
    }
    match DataFolderLock::acquire_or_refuse(data) {
        Ok(_free) => {
            lines.push("Running:      no".into());
            say(&lines.join("\n"))
        }
        Err(Refusal::InUse) => {
            lines.push("Running:      yes".into());
            lines.push(format!("Server:       {}", answer(http)));
            say(&lines.join("\n"))
        }
        Err(other) => {
            refuse(&other.message());
            ExitCode::FAILURE
        }
    }
}

/// `status --health`, the image's `HEALTHCHECK` (no `curl` in the image):
/// 0 when the server at `http` answers at all, the locked 503 included (a
/// locked server is healthy: it waits for the trader), 1 otherwise.
pub(super) fn health(http: SocketAddr) -> ExitCode {
    match ping_status(http) {
        Ok(code) => say(&format!("healthy: {}", answered(http, code))),
        Err(_) => {
            refuse(&format!(
                "unhealthy: the server is not answering on {}",
                http
            ));
            ExitCode::FAILURE
        }
    }
}

/// What the server at `http` says, in the operator's words.
fn answer(http: SocketAddr) -> String {
    match ping_status(http) {
        Ok(code) => answered(http, code),
        Err(e) => {
            tracing::debug!("Status probe of {} failed: {}", http, e);
            format!(
                "not answering on {} (give the server's address with --http)",
                http
            )
        }
    }
}

/// A server that answered `/api/v1/ping` with `code`.
fn answered(http: SocketAddr, code: u16) -> String {
    if code == 503 {
        format!("answering on {}, locked until you sign in", http)
    } else {
        format!("answering on {}, signed in", http)
    }
}

/// The HTTP status of an empty `POST /api/v1/ping` to the local server.
fn ping_status(http: SocketAddr) -> std::io::Result<u16> {
    let mut s = TcpStream::connect_timeout(&probe_address(http), PROBE_TIMEOUT)?;
    s.set_read_timeout(Some(PROBE_TIMEOUT))?;
    s.set_write_timeout(Some(PROBE_TIMEOUT))?;
    let addr = probe_address(http);
    write!(
        s,
        "POST /api/v1/ping HTTP/1.1\r\nHost: {}\r\nContent-Type: application/json\r\n\
         Content-Length: 2\r\nConnection: close\r\n\r\n{{}}",
        addr
    )?;
    let mut head = [0u8; 64];
    let n = s.read(&mut head)?;
    status_code(&head[..n]).ok_or_else(|| std::io::Error::other("not an HTTP answer"))
}

/// A server listening on every interface is asked on this computer's own.
fn probe_address(http: SocketAddr) -> SocketAddr {
    if http.ip().is_unspecified() {
        SocketAddr::from(([127, 0, 0, 1], http.port()))
    } else {
        http
    }
}

/// The status code of an HTTP/1.1 status line.
fn status_code(head: &[u8]) -> Option<u16> {
    let line = std::str::from_utf8(head).ok()?.lines().next()?;
    let mut parts = line.split(' ');
    parts.next().filter(|v| v.starts_with("HTTP/1."))?;
    parts.next()?.parse().ok()
}

#[cfg(test)]
mod tests;
