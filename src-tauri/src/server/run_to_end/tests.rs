//! The layer on a real connection, over handlers a test can hold. The
//! orders, starts, stops and kill switches it is there for are in
//! `tests/it/strategy/request_end.rs`.

use super::*;
use crate::brokers::BrokerRegistry;
use crate::state::testing::{build, TestCtx};
use axum::{body::Body, routing::any, Router};
use std::net::SocketAddr;
use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::sync::Notify;

/// What became of the handler.
#[derive(Default)]
struct Handler {
    entered: Notify,
    release: Notify,
    finished: AtomicBool,
    ended: Notify,
}

/// Tells when the handler, or the body it streams, is gone.
struct Ended(Arc<Handler>);

impl Drop for Ended {
    fn drop(&mut self) {
        self.0.ended.notify_one();
    }
}

async fn within<F: std::future::Future>(what: &str, f: F) -> F::Output {
    match tokio::time::timeout(Duration::from_secs(10), f).await {
        Ok(v) => v,
        Err(_) => panic!("{what} did not happen"),
    }
}

struct Served {
    t: TestCtx,
    h: Arc<Handler>,
    addr: SocketAddr,
}

/// `/hold...` waits for `release`; `/stream` answers a body without an end;
/// `/fail` and a device sign-in address panic.
async fn serve() -> Served {
    let t = build(BrokerRegistry::with(vec![]), chrono::Utc::now());
    let h = Arc::new(Handler::default());
    let held = h.clone();
    let hold = any(move || async move {
        let _gone = Ended(held.clone());
        held.entered.notify_one();
        held.release.notified().await;
        held.finished.store(true, SeqCst);
        "done"
    });
    let streamed = h.clone();
    let stream = any(move || async move {
        let gone = Ended(streamed);
        Body::from_stream(futures_util::stream::unfold(Some(gone), |gone| async {
            let gone = gone?;
            tokio::time::sleep(Duration::from_millis(5)).await;
            Some((Ok::<_, std::convert::Infallible>("row\n"), Some(gone)))
        }))
    });
    let fail = any(|| async {
        if true {
            panic!("a handler that fails");
        }
    });
    let app = Router::new()
        .route("/hold", hold.clone())
        .route("/socket.io/", hold)
        .route("/stream", stream)
        .route("/fail", fail.clone())
        .route("/oauth/device/token", fail)
        .layer(axum::middleware::from_fn_with_state(t.ctx.clone(), layer));
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = l.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(l, app).await });
    Served { t, h, addr }
}

async fn call(s: &Served, method: &str, path: &str) -> TcpStream {
    let mut c = TcpStream::connect(s.addr).await.unwrap();
    let req = format!(
        "{method} {path} HTTP/1.1\r\nhost: x\r\ncontent-length: 0\r\nconnection: close\r\n\r\n"
    );
    c.write_all(req.as_bytes()).await.unwrap();
    c
}

async fn answer(mut c: TcpStream) -> String {
    let mut all = Vec::new();
    within("the answer", c.read_to_end(&mut all)).await.unwrap();
    String::from_utf8(all).unwrap()
}

/// A caller that leaves ends its wait and nothing else, whatever the
/// method: a broker's sign-in comes back on a `GET`.
#[tokio::test]
async fn a_request_is_finished_after_its_caller_left() {
    for method in ["POST", "PUT", "DELETE", "GET"] {
        let s = serve().await;
        let c = call(&s, method, "/hold").await;
        within("the handler", s.h.entered.notified()).await;
        drop(c);
        tokio::time::sleep(Duration::from_millis(200)).await;
        s.h.release.notify_one();
        within("the end", s.h.ended.notified()).await;
        assert!(s.h.finished.load(SeqCst), "{method} was cut off");
    }
}

/// A live-update connection is the caller's own, and `HEAD` changes
/// nothing: both end with their caller, as they did.
#[tokio::test]
async fn live_updates_and_head_requests_end_with_their_caller() {
    for (method, path) in [
        ("GET", "/socket.io/"),
        ("POST", "/socket.io/"),
        ("HEAD", "/hold"),
    ] {
        let s = serve().await;
        let c = call(&s, method, path).await;
        within("the handler", s.h.entered.notified()).await;
        drop(c);
        within("the end", s.h.ended.notified()).await;
        assert!(!s.h.finished.load(SeqCst), "{method} {path} was kept");
    }
}

/// An export or an event stream is not read to its end for a reader that
/// is gone.
#[tokio::test]
async fn a_streamed_answer_ends_with_its_reader() {
    let s = serve().await;
    let mut c = call(&s, "GET", "/stream").await;
    let mut some = [0u8; 256];
    let n = within("the first rows", c.read(&mut some)).await.unwrap();
    assert!(n > 0);
    drop(c);
    within("the end of the stream", s.h.ended.notified()).await;
}

/// A handler that fails after it sent an order answers what to do about
/// it, in the words and shape of its path; it used to close the connection.
#[tokio::test]
async fn a_failed_request_is_answered() {
    let s = serve().await;
    let r = answer(call(&s, "POST", "/fail").await).await;
    assert!(r.starts_with("HTTP/1.1 500"), "{r}");
    assert!(r.contains(r#""status":"error""#), "{r}");
    assert!(
        r.contains("check the order book before sending it again"),
        "{r}"
    );
    let r = answer(call(&s, "POST", "/oauth/device/token").await).await;
    assert!(r.starts_with("HTTP/1.1 500"), "{r}");
    assert!(r.contains(r#""error":"server_error""#), "{r}");
}

/// A quit waits for a request that may change something and not for one
/// that only reads; the wait has an end.
#[tokio::test]
async fn a_quit_waits_for_requests_that_may_change_something() {
    let s = serve().await;
    let _reading = call(&s, "GET", "/hold").await;
    within("the handler", s.h.entered.notified()).await;
    assert_eq!(s.t.ctx.requests.0.len(), 0, "a GET holds the quit up");
    let _changing = call(&s, "POST", "/hold").await;
    within("the handler", s.h.entered.notified()).await;
    assert_eq!(s.t.ctx.requests.0.len(), 1, "a POST is not waited for");
}

#[tokio::test(start_paused = true)]
async fn the_wait_at_a_quit_is_bounded_and_takes_no_time_when_nothing_runs() {
    let r = Requests::default();
    let limit = Duration::from_secs(9);
    let start = tokio::time::Instant::now();
    r.finish(start + limit).await;
    assert_eq!(start.elapsed(), Duration::ZERO);

    let one = r.count();
    r.finish(start + limit).await;
    assert_eq!(start.elapsed(), limit);

    // Its end ends the wait; and a later quit counts again.
    let start = tokio::time::Instant::now();
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_secs(3)).await;
        drop(one);
    });
    r.finish(start + limit).await;
    assert_eq!(start.elapsed().as_secs(), 3);
}

/// Work a quit ended is answered as unfinished, never "send it again".
#[tokio::test]
async fn a_request_ended_by_a_quit_says_so() {
    let s = serve().await;
    let c = call(&s, "GET", "/hold").await;
    within("the handler", s.h.entered.notified()).await;
    s.t.ctx.shutdown().await;
    let r = answer(c).await;
    assert!(r.starts_with("HTTP/1.1 503"), "{r}");
    assert!(
        r.contains("OpenAlgo stopped before this request was finished"),
        "{r}"
    );
}
