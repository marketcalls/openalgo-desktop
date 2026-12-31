//! The listener the browser comes back to, request by request.

use super::*;
use crate::agent::chatgpt::callback::{Callback, Listener};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;

struct Waiting {
    port: u16,
    task: tokio::task::JoinHandle<Callback>,
}

async fn waiting() -> Waiting {
    let listener = Listener::open().await.unwrap();
    let uri = listener.redirect_uri();
    let port = url::Url::parse(&uri).unwrap().port().unwrap();
    assert_eq!(uri, format!("http://127.0.0.1:{port}/auth/callback"));
    let task = tokio::spawn(async move { listener.wait(&Secret::new("state-1")).await });
    Waiting { port, task }
}

impl Waiting {
    /// Send these bytes and read the whole answer.
    async fn send(&self, request: &str) -> String {
        let mut s = TcpStream::connect(("127.0.0.1", self.port)).await.unwrap();
        // An answer may come, and the connection close, before all is sent.
        let _ = s.write_all(request.as_bytes()).await;
        let mut answer = String::new();
        let _ = s.read_to_string(&mut answer).await;
        answer
    }

    async fn get(&self, target: &str) -> String {
        let host = format!("127.0.0.1:{}", self.port);
        self.send(&format!("GET {target} HTTP/1.1\r\nHost: {host}\r\n\r\n"))
            .await
    }
}

#[tokio::test]
async fn the_first_valid_callback_ends_the_listener_and_its_page_is_plain() {
    let w = waiting().await;
    let page = w
        .get("/auth/callback?code=c%201&state=state-1&client_id=app_1&scope=a+b")
        .await;
    assert!(page.starts_with("HTTP/1.1 200 OK\r\n"), "{page}");
    for header in [
        "Cache-Control: no-store",
        "Referrer-Policy: no-referrer",
        "X-Content-Type-Options: nosniff",
        "Content-Security-Policy: default-src 'none'",
        "Connection: close",
    ] {
        assert!(page.contains(header), "{header}");
    }
    assert!(page.contains("return to OpenAlgo"));
    for part in ["state-1", "c 1", "app_1", "<script"] {
        assert!(!page.contains(part), "{part}");
    }
    let callback = w.task.await.unwrap();
    assert_eq!(callback.code.unwrap().expose(), "c 1");
    assert_eq!(callback.client_id.as_deref(), Some("app_1"));
    assert_eq!(callback.scope.as_deref(), Some("a b"));
    assert!(!callback.denied);
    assert!(
        TcpStream::connect(("127.0.0.1", w.port)).await.is_err(),
        "the port is closed"
    );
}

#[tokio::test]
async fn what_is_not_this_sign_ins_callback_is_refused_and_the_wait_goes_on() {
    let w = waiting().await;
    let port = w.port;
    let good = "/auth/callback?code=c&state=state-1";
    for (request, status) in [
        (
            format!("POST {good} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\n\r\n"),
            405,
        ),
        (
            format!("HEAD {good} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\n\r\n"),
            405,
        ),
        (
            format!("GET {good} HTTP/1.1\r\nHost: localhost:{port}\r\n\r\n"),
            400,
        ),
        (
            format!("GET {good} HTTP/1.1\r\nHost: evil.example:{port}\r\n\r\n"),
            400,
        ),
        (
            format!("GET {good} HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n"),
            400,
        ),
        (format!("GET {good} HTTP/1.1\r\nAccept: */*\r\n\r\n"), 400),
        (
            format!("GET {good} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nHost: evil.example\r\n\r\n"),
            400,
        ),
        (
            format!("GET {good} HTTP/1.1\r\nHost : 127.0.0.1:{port}\r\n\r\n"),
            400,
        ),
        (format!("GET {good}\r\nHost: 127.0.0.1:{port}\r\n\r\n"), 400),
    ] {
        let page = w.send(&request).await;
        assert!(
            page.starts_with(&format!("HTTP/1.1 {status} ")),
            "{request}{page}"
        );
    }
    for (target, status) in [
        ("/", 404),
        ("/favicon.ico", 404),
        ("/auth/callback/", 404),
        ("/auth/callback", 400),
        ("/auth/callback?code=c", 400),
        ("/auth/callback?code=c&state=state-2", 400),
        ("/auth/callback?code=c&state=", 400),
        ("/auth/callback?code=c&code=d&state=state-1", 400),
        ("/auth/callback?code=c&state=state-1&state=state-1", 400),
        ("/auth/callback?code=c&state=state-1&loose", 400),
    ] {
        let page = w.get(target).await;
        assert!(
            page.starts_with(&format!("HTTP/1.1 {status} ")),
            "{target} {page}"
        );
        assert!(page.contains("not valid or has expired"), "{target}");
    }
    let more: String = (0..31).map(|n| format!("&a{n}=b")).collect();
    let crowded = format!("{good}{more}");
    assert!(w.get(&crowded).await.starts_with("HTTP/1.1 400 "));
    assert!(!w.task.is_finished(), "still waiting for the real one");
    assert!(w.get(good).await.starts_with("HTTP/1.1 200 "));
    assert_eq!(w.task.await.unwrap().code.unwrap().expose(), "c");
}

/// A browser opens spare connections and may leave them open.
#[tokio::test]
async fn idle_and_oversized_connections_do_not_hold_the_callback_back() {
    let w = waiting().await;
    let mut idle = Vec::new();
    for _ in 0..4 {
        idle.push(TcpStream::connect(("127.0.0.1", w.port)).await.unwrap());
    }
    let mut half = TcpStream::connect(("127.0.0.1", w.port)).await.unwrap();
    half.write_all(b"GET /auth/callback?code=x").await.unwrap();
    let huge = format!("GET /auth/callback?{} HTTP/1.1\r\n", "a".repeat(20_000));
    assert_eq!(w.send(&huge).await, "", "closed without a word");
    let started = std::time::Instant::now();
    assert!(w
        .get("/auth/callback?error=access_denied&state=state-1")
        .await
        .contains("was not approved"));
    assert!(
        started.elapsed() < Duration::from_secs(4),
        "it waited its turn"
    );
    assert!(w.task.await.unwrap().denied);
}
