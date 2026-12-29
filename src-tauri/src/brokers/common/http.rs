//! The one outbound HTTP client every broker adapter shares.
//!
//! One pooled `reqwest::Client` per process, with explicit connect and
//! request timeouts, so a broker that stops answering ties up neither a
//! descriptor nor a task for longer than the timeout. Adapters keep a clone
//! (cheap: the pool is behind an `Arc`) and never build a client per call.
//!
//! The client offers HTTP/2 and HTTP/1.1 by ALPN, like the web's httpx
//! client in its default mode, and each broker host picks. Zerodha, Dhan,
//! Fyers, Upstox's main host and most others pick HTTP/2; Upstox's order
//! host (`api-hft`), Angel, Motilal, Pocketful and the XTS hosts answer
//! HTTP/1.1 only (measured 2026-10-16). The web turns HTTP/2 off in its
//! Docker mode because of failures in Python's HTTP stack (h11 parse
//! errors, a Windows socket error inside httpcore's HTTP/2 code; web issues
//! #277 and #2067). No broker's server misbehaved over HTTP/2, so every
//! broker shares this one client.
//!
//! What a failed HTTP/2 order request means for the order (RFC 9113
//! section 8.7) is decided in `outcome::after_send`.
//!
//! A read (GET, HEAD, OPTIONS) whose connection broke is sent once more, on
//! a new connection; a timed-out read is not, since that would double an
//! already long wait. A write (an order) is never sent again, unless the
//! broker's HTTP/2 server said it did not process it (a REFUSED_STREAM
//! reset or a graceful GOAWAY), so an order whose answer was lost is never
//! doubled (web `_BrokerTransport`, openalgo#2305).

use crate::error::{AppError, Result};
use serde::de::DeserializeOwned;
use std::sync::OnceLock;
use std::time::Duration;

/// TCP + TLS handshake budget.
pub const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
/// Whole-request budget for ordinary REST calls (orders, books, quotes).
pub const REQUEST_TIMEOUT: Duration = Duration::from_secs(30);
/// Per-read budget: a server that stalls mid-body is dropped.
pub const READ_TIMEOUT: Duration = Duration::from_secs(30);
/// Budget for master-contract downloads (tens of MB on some brokers).
pub const DOWNLOAD_TIMEOUT: Duration = Duration::from_secs(180);
/// A pooled connection unused for this long is not used again, and is
/// closed. Half the shortest idle close measured on a broker order host
/// (Upstox's `api-hft`, 60 s; the XTS hosts, Motilal, Pocketful and
/// Shoonya about 65 s), and the web's `keepalive_expiry`. An order sent on
/// a connection the server is closing at that moment loses its answer, and
/// its outcome is unknown.
pub const POOL_IDLE_TIMEOUT: Duration = Duration::from_secs(30);
/// Idle connections kept per broker host. An HTTP/2 host needs one; on an
/// HTTP/1.1 host, a basket batch (ten legs at once) and the books and quotes
/// read beside it all go out on warm connections.
pub const POOL_MAX_IDLE_PER_HOST: usize = 16;

static CLIENT: OnceLock<Option<reqwest::Client>> = OnceLock::new();

/// What the trader reads when the broker client could not be configured
/// (BR-04).
pub const UNAVAILABLE: &str = "OpenAlgo could not set up secure connections to brokers on this computer, so it is not contacting your broker. Restart OpenAlgo; if this keeps happening, reinstall it.";

/// The shared client's settings (tests build from them too).
pub(super) fn builder() -> reqwest::ClientBuilder {
    reqwest::Client::builder()
        .connect_timeout(CONNECT_TIMEOUT)
        .timeout(REQUEST_TIMEOUT)
        .read_timeout(READ_TIMEOUT)
        .pool_idle_timeout(POOL_IDLE_TIMEOUT)
        .pool_max_idle_per_host(POOL_MAX_IDLE_PER_HOST)
        .tcp_keepalive(Duration::from_secs(60))
        .user_agent(concat!("openalgo-desktop/", env!("CARGO_PKG_VERSION")))
        .retry(retry_policy())
}

/// Every broker host: the retry scope (reqwest scopes a policy by host).
struct AnyHost;

impl PartialEq<&str> for AnyHost {
    fn eq(&self, _: &&str) -> bool {
        true
    }
}

/// One more send, at most, for a request that provably did not reach the
/// broker's processing or that changes nothing there (see the module doc).
/// No retry budget: one extra send per request cannot become a storm.
fn retry_policy() -> reqwest::retry::Builder {
    reqwest::retry::for_host(AnyHost)
        .no_budget()
        .max_retries_per_request(1)
        .classify_fn(|rr| {
            let retry = rr
                .error()
                .is_some_and(|e| protocol_nack(e) || (is_read(rr.method()) && !timed_out(e)));
            if retry {
                rr.retryable()
            } else {
                rr.success()
            }
        })
}

fn is_read(method: &reqwest::Method) -> bool {
    [
        reqwest::Method::GET,
        reqwest::Method::HEAD,
        reqwest::Method::OPTIONS,
    ]
    .contains(method)
}

fn timed_out(e: &(dyn std::error::Error + 'static)) -> bool {
    e.downcast_ref::<reqwest::Error>()
        .is_some_and(reqwest::Error::is_timeout)
}

/// The broker's HTTP/2 server did not process the request: it refused the
/// stream, or closed the connection gracefully before it (RFC 9113 section
/// 8.7), as reqwest's default policy reads it.
fn protocol_nack(e: &(dyn std::error::Error + 'static)) -> bool {
    let mut cause = Some(e);
    while let Some(c) = cause {
        if let Some(h2) = c.downcast_ref::<h2::Error>() {
            return h2.is_remote()
                && ((h2.is_go_away() && h2.reason() == Some(h2::Reason::NO_ERROR))
                    || (h2.is_reset() && h2.reason() == Some(h2::Reason::REFUSED_STREAM)));
        }
        cause = c.source();
    }
    false
}

/// The client `settings` build, or none (BR-04: fail closed). Building
/// fails only when the TLS backend cannot initialise; a client without the
/// timeouts above is never used instead, since no adapter sets its own.
fn configured(settings: reqwest::ClientBuilder) -> Option<reqwest::Client> {
    match settings.build() {
        Ok(c) => Some(c),
        Err(e) => {
            tracing::error!(
                "Broker HTTP client could not be configured; no broker will be contacted: {}",
                e
            );
            None
        }
    }
}

/// The shared broker HTTP client, or the trader-facing refusal when it
/// could not be configured. `BrokerRegistry::new` asks first and builds no
/// adapter on a refusal, so every broker call is refused.
pub fn shared() -> Result<reqwest::Client> {
    CLIENT
        .get_or_init(|| configured(builder()))
        .clone()
        .ok_or_else(|| AppError::Broker(UNAVAILABLE.into()))
}

/// The shared client, for an adapter's constructor. The app builds
/// adapters only in `BrokerRegistry::new`, after [`shared`] answered with
/// a client, so it is there.
pub fn client() -> reqwest::Client {
    shared().unwrap_or_else(|_| unreachable!("broker adapter built without a broker HTTP client"))
}

/// What a trader reads when a broker answered with a server error.
pub const SERVER_ERROR: &str =
    "The broker's servers are not responding normally. Try again shortly.";

/// A server error (5xx) is no answer, whatever its body says (BR-03): a
/// success marker or a book on it is not believed. Inside a placement it
/// leaves the order unknown (`outcome::note_server_error`).
pub fn server_error(broker: &'static str, status: reqwest::StatusCode) -> AppError {
    super::outcome::note_server_error();
    tracing::warn!(
        broker,
        status = status.as_u16(),
        "The broker answered with a server error; its body is not taken as an answer"
    );
    AppError::Broker(SERVER_ERROR.into())
}

/// Read a response body as JSON. A body that is not JSON (an HTML error
/// page, a plain-text rate-limit notice) becomes a trader-facing broker
/// error; the status and a short, secret-free prefix go to the log.
///
/// Inside an order placement (`outcome::placing`) the answers are the same
/// and keep the wire unchanged; what they prove about the order is decided by
/// `outcome`: 5xx, 408, 499 and 3xx are no answer (no later refusal in the
/// placement reads as "not placed"), and a 4xx is a refusal only when its body
/// can be read and does not leave the order open (`outcome::answer`). A body
/// that cannot be read leaves it open on any status, except that a 429 is a
/// refusal unless its text says that the order may exist.
pub async fn read_json<T: DeserializeOwned>(
    broker: &'static str,
    resp: reqwest::Response,
) -> Result<(reqwest::StatusCode, T)> {
    let status = resp.status();
    let bytes = resp.bytes().await?;
    super::outcome::note_answer(status.as_u16(), &bytes);
    if status == reqwest::StatusCode::TOO_MANY_REQUESTS {
        super::session_refusal::note_undecided();
    }
    match serde_json::from_slice::<T>(&bytes) {
        Ok(v) => Ok((status, v)),
        Err(e) => {
            let prefix: String = String::from_utf8_lossy(&bytes[..bytes.len().min(120)])
                .chars()
                .filter(|c| !c.is_control())
                .collect();
            let prefix = super::redact::url_safe(&prefix);
            tracing::warn!(
                broker,
                status = status.as_u16(),
                "Unexpected response from broker ({}): {}",
                e,
                prefix
            );
            if status == reqwest::StatusCode::TOO_MANY_REQUESTS {
                return Err(super::outcome::refusal(
                    "The broker is limiting requests right now. Wait a moment and try again.",
                ));
            }
            if status.is_client_error() {
                return Err(super::outcome::refusal(
                    "The broker sent a response OpenAlgo could not read. Try again shortly.",
                ));
            }
            if status.is_server_error() {
                return Err(AppError::Broker(SERVER_ERROR.into()));
            }
            Err(AppError::Broker(
                "The broker sent a response OpenAlgo could not read. Try again shortly.".into(),
            ))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::batch_order_service::{BASKET_BATCH, BASKET_BATCH_PAUSE};
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    /// The shortest idle close measured on a broker order host (2026-10-16):
    /// Upstox's `api-hft.upstox.com` answers `Keep-Alive: timeout=60` and
    /// closes then.
    const SHORTEST_BROKER_IDLE_CLOSE: Duration = Duration::from_secs(60);

    #[test]
    fn one_client_per_process() {
        // Clones share one pool; calling twice must not build a second.
        let _a = client();
        let _b = client();
        assert!(CLIENT.get().is_some_and(Option::is_some));
    }

    /// BR-04: settings that cannot be built give no client at all, never a
    /// default client without the timeouts.
    #[test]
    fn settings_that_cannot_be_built_give_no_client() {
        assert!(configured(builder().user_agent("openalgo\nbroken")).is_none());
        assert!(configured(builder()).is_some());
    }

    /// BR-04: the shared client gives up on a broker that accepts the
    /// connection and never answers, after `REQUEST_TIMEOUT`.
    #[tokio::test]
    async fn a_broker_that_never_answers_times_out() {
        let l = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}/orders", l.local_addr().unwrap());
        let (accepted, connected) = tokio::sync::oneshot::channel();
        let held = tokio::spawn(async move {
            let (s, _) = l.accept().await.unwrap();
            let _ = accepted.send(());
            std::future::pending::<()>().await;
            drop(s);
        });
        let started = tokio::time::Instant::now();
        let send =
            tokio::spawn(
                async move { builder().no_proxy().build().unwrap().get(url).send().await },
            );
        // The clock runs ahead only once the connection is open: a paused
        // clock would otherwise fire the connect timeout while the real
        // connect is still pending (seen on a macOS runner).
        connected.await.unwrap();
        tokio::time::pause();
        let e = send.await.unwrap().unwrap_err();
        assert!(e.is_timeout(), "{:?}", e);
        assert!(started.elapsed() >= REQUEST_TIMEOUT.min(READ_TIMEOUT));
        held.abort();
    }

    /// What the scripted server does with one connection after reading
    /// its request.
    #[derive(Clone, Copy)]
    enum Then {
        /// Close it without answering.
        Drop,
        /// Answer with bytes that are not HTTP.
        Garbage,
        /// Answer nothing, past the client's read timeout.
        Stall,
        /// Answer 200.
        Answer,
    }

    /// A server that handles its connections in `script` order (the last
    /// entry repeats) and counts the requests that fully arrived.
    async fn scripted(script: Vec<Then>) -> (String, Arc<AtomicUsize>) {
        let l = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}/orders", l.local_addr().unwrap());
        let seen = Arc::new(AtomicUsize::new(0));
        let count = seen.clone();
        tokio::spawn(async move {
            let mut n = 0;
            while let Ok((mut s, _)) = l.accept().await {
                let then = script[n.min(script.len() - 1)];
                n += 1;
                let count = count.clone();
                tokio::spawn(async move {
                    let mut buf = vec![0u8; 4096];
                    let mut got = Vec::new();
                    while !got.windows(4).any(|w| w == b"\r\n\r\n") {
                        match s.read(&mut buf).await {
                            Ok(0) | Err(_) => return,
                            Ok(k) => got.extend_from_slice(&buf[..k]),
                        }
                    }
                    count.fetch_add(1, Ordering::SeqCst);
                    match then {
                        Then::Drop => drop(s),
                        Then::Garbage => {
                            let _ = s.write_all(b"not http at all\r\n\r\n").await;
                        }
                        Then::Stall => std::future::pending::<()>().await,
                        Then::Answer => {
                            let ok = b"HTTP/1.1 200 OK\r\nconnection: close\r\ncontent-length: 2\r\n\r\n{}";
                            let _ = s.write_all(ok).await;
                        }
                    }
                });
            }
        });
        (url, seen)
    }

    fn shared_settings() -> reqwest::Client {
        builder()
            .read_timeout(Duration::from_millis(300))
            .no_proxy()
            .build()
            .unwrap()
    }

    /// Web test_unanswered_order_writes.py::test_a_broken_read_is_sent_again_once
    /// (ReadError, RemoteProtocolError).
    #[tokio::test]
    async fn a_broken_read_is_sent_again_once() {
        for first in [Then::Drop, Then::Garbage] {
            let (url, seen) = scripted(vec![first, Then::Answer]).await;
            let r = shared_settings().get(&url).send().await.unwrap();
            assert_eq!(r.status(), 200);
            assert_eq!(seen.load(Ordering::SeqCst), 2);
        }
    }

    /// Web ...::test_a_read_that_breaks_twice_still_raises.
    #[tokio::test]
    async fn a_read_that_breaks_twice_still_fails() {
        let (url, seen) = scripted(vec![Then::Drop]).await;
        assert!(shared_settings().get(&url).send().await.is_err());
        assert_eq!(seen.load(Ordering::SeqCst), 2);
    }

    /// Web ...::test_a_read_timeout_is_not_retried.
    #[tokio::test]
    async fn a_read_timeout_is_not_retried() {
        let (url, seen) = scripted(vec![Then::Stall]).await;
        let e = shared_settings().get(&url).send().await.unwrap_err();
        assert!(e.is_timeout(), "{:?}", e);
        assert_eq!(seen.load(Ordering::SeqCst), 1);
    }

    /// Web ...::test_a_write_is_never_resent_and_is_recorded: a write whose
    /// answer was lost (dropped, unreadable or timed out) goes out once, and
    /// reads as sent and unanswered.
    #[tokio::test]
    async fn a_write_is_never_resent_and_reads_as_unanswered() {
        use super::super::outcome::unanswered;
        for method in ["POST", "PUT", "DELETE", "PATCH"] {
            for then in [Then::Drop, Then::Garbage, Then::Stall] {
                let (url, seen) = scripted(vec![then]).await;
                let m = reqwest::Method::from_bytes(method.as_bytes()).unwrap();
                let e = shared_settings()
                    .request(m, &url)
                    .body("order")
                    .send()
                    .await
                    .unwrap_err();
                assert_eq!(seen.load(Ordering::SeqCst), 1, "{} sent twice", method);
                assert!(unanswered(&AppError::from(e)), "{}", method);
            }
        }
    }

    /// Web ...::test_a_write_that_never_left_is_not_recorded.
    #[tokio::test]
    async fn a_write_that_never_left_is_not_unanswered() {
        use super::super::outcome::unanswered;
        let l = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}/orders", l.local_addr().unwrap());
        drop(l);
        // No short read timeout: a refused connect takes about 2 s on
        // Windows, which retries it.
        let c = builder().no_proxy().build().unwrap();
        let e = c.post(&url).send().await.unwrap_err();
        assert!(e.is_connect(), "{:?}", e);
        assert!(!unanswered(&AppError::from(e)));
    }

    #[test]
    fn a_pooled_connection_is_retired_well_before_a_broker_closes_it() {
        const {
            assert!(POOL_IDLE_TIMEOUT.as_secs() * 2 <= SHORTEST_BROKER_IDLE_CLOSE.as_secs());
        }
    }

    /// The ALPN protocols named in a TLS ClientHello record.
    fn alpn_offer(hello: &[u8]) -> Vec<String> {
        let u16_at = |i: usize| u16::from_be_bytes([hello[i], hello[i + 1]]) as usize;
        // Record header, handshake header, version, random.
        let mut i = 5 + 4 + 2 + 32;
        i += 1 + hello[i] as usize; // session id
        i += 2 + u16_at(i); // cipher suites
        i += 1 + hello[i] as usize; // compression methods
        let end = i + 2 + u16_at(i);
        i += 2;
        while i + 4 <= end {
            let (kind, len) = (u16_at(i), u16_at(i + 2));
            if kind == 16 {
                let list = &hello[i + 6..i + 4 + len];
                let mut names = Vec::new();
                let mut j = 0;
                while j < list.len() {
                    let n = list[j] as usize;
                    names.push(String::from_utf8_lossy(&list[j + 1..j + 1 + n]).into_owned());
                    j += 1 + n;
                }
                return names;
            }
            i += 4 + len;
        }
        Vec::new()
    }

    #[tokio::test]
    async fn the_shared_client_offers_http2_and_falls_back_to_http1() {
        let l = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("https://{}/", l.local_addr().unwrap());
        let hello = tokio::spawn(async move {
            let (mut s, _) = l.accept().await.unwrap();
            let mut record = vec![0u8; 5];
            s.read_exact(&mut record).await.unwrap();
            let len = u16::from_be_bytes([record[3], record[4]]) as usize;
            record.resize(5 + len, 0);
            s.read_exact(&mut record[5..]).await.unwrap();
            record
        });
        // The handshake goes no further: the server only reads the hello.
        let _ = builder().no_proxy().build().unwrap().get(url).send().await;
        assert_eq!(alpn_offer(&hello.await.unwrap()), ["h2", "http/1.1"]);
    }

    /// A keep-alive HTTP/1.1 server that answers only once `burst` requests
    /// are waiting, so one burst holds `burst` connections at once. Counts
    /// the connections it accepts.
    async fn burst_server(burst: usize) -> (String, Arc<AtomicUsize>) {
        let l = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}/orders", l.local_addr().unwrap());
        let accepted = Arc::new(AtomicUsize::new(0));
        let all_waiting = Arc::new(tokio::sync::Barrier::new(burst));
        let count = accepted.clone();
        tokio::spawn(async move {
            while let Ok((mut s, _)) = l.accept().await {
                count.fetch_add(1, Ordering::SeqCst);
                let all_waiting = all_waiting.clone();
                tokio::spawn(async move {
                    let mut buf = vec![0u8; 4096];
                    // A GET arrives in one read.
                    while matches!(s.read(&mut buf).await, Ok(n) if n > 0) {
                        all_waiting.wait().await;
                        let ok = b"HTTP/1.1 200 OK\r\ncontent-length: 2\r\n\r\n{}";
                        if s.write_all(ok).await.is_err() {
                            break;
                        }
                    }
                });
            }
        });
        (url, accepted)
    }

    #[tokio::test]
    async fn a_basket_batch_goes_out_on_the_previous_batch_connections() {
        // An HTTP/1.1 broker host carries one request per connection at a
        // time: a batch of ten legs holds ten connections.
        let (url, accepted) = burst_server(BASKET_BATCH).await;
        let c = builder().no_proxy().build().unwrap();
        for batch in 0..2 {
            if batch > 0 {
                tokio::time::sleep(BASKET_BATCH_PAUSE).await;
            }
            let legs = (0..BASKET_BATCH).map(|_| async { c.get(&url).send().await?.bytes().await });
            for leg in futures_util::future::join_all(legs).await {
                leg.unwrap();
            }
        }
        assert_eq!(accepted.load(Ordering::SeqCst), BASKET_BATCH);
    }
}
