//! The one place that talks HTTP to CoinDCX: signed private calls and
//! public reads (web `api/baseurl.py`, `api/client.py`).
//!
//! A signed call is an HMAC-SHA256 over the exact JSON body that is sent:
//! the body carries a millisecond `timestamp`, the signature goes in
//! `X-AUTH-SIGNATURE` and the key in `X-AUTH-APIKEY`. The signature is
//! rebuilt on each attempt so a retried body carries a current timestamp.
//!
//! A throttle answer (HTTP 429, or the Cloudflare page CoinDCX's hosts
//! answer a burst with: a 403 or 503 whose body is HTML) cools the host
//! down (`ratelimit::Pacing::penalize`) and a read is sent again at most
//! twice while the cool-down is short.
//!
//! A write ([`Effect::Write`]: an order, a change, a cancel, an exit) is
//! sent again only after a plain HTTP 429, which says it was not taken. A
//! 503 is CoinDCX being down, perhaps after it took the order, and a web
//! page does not say who answered: either may stand for a placed order, so
//! neither is repeated and an order stays unconfirmed (the web repeats
//! both). A timeout or a dropped send is never repeated.

use super::ratelimit::{Clock, Pacing, LIMITED_MESSAGE, MAX_COOLDOWN_WAIT, MAX_RETRIES};
use crate::brokers::common::outcome;
use crate::error::{AppError, Result};
use hmac::{Hmac, Mac};
use reqwest::Method;
use serde_json::{Map, Value};
use sha2::Sha256;
use std::time::Duration;

pub const API_URL: &str = "https://api.coindcx.com";
pub const PUBLIC_URL: &str = "https://public.coindcx.com";

const PRIVATE_TIMEOUT: Duration = Duration::from_secs(30);
const PUBLIC_TIMEOUT: Duration = Duration::from_secs(20);

/// Wall clock in epoch milliseconds (signing timestamps, "today").
pub type ClockMs = fn() -> i64;

fn system_clock_ms() -> i64 {
    chrono::Utc::now().timestamp_millis()
}

/// Whether a call only reads, or may change an order, a position or a
/// setting at CoinDCX.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Effect {
    Read,
    Write,
}

/// One answer: the status, the parsed JSON (`None` for an empty or
/// non-JSON body) and the raw text.
#[derive(Debug, Clone)]
pub struct Reply {
    pub status: u16,
    pub data: Option<Value>,
    pub text: String,
}

impl Reply {
    pub fn ok(&self) -> bool {
        self.status == 200
    }

    /// The broker's own words for a failure (web `error_message`).
    pub fn message(&self) -> String {
        error_message(self.data.as_ref(), Some(self.status), &self.text)
    }

    /// An answer that says nothing about what CoinDCX did with the call: a
    /// server error, or a web page instead of its JSON.
    pub fn inconclusive(&self) -> bool {
        self.status >= 500 || is_html(&self.text)
    }

    /// The body as a list, when it is one.
    pub fn list(&self) -> Option<&Vec<Value>> {
        self.data.as_ref().and_then(Value::as_array)
    }

    /// The body as an object, when it is one.
    pub fn object(&self) -> Option<&Map<String, Value>> {
        self.data.as_ref().and_then(Value::as_object)
    }
}

/// Hex HMAC-SHA256 of `body` under `secret`.
pub fn sign(secret: &str, body: &str) -> String {
    // HMAC takes a key of any length; `new_from_slice` cannot fail for it.
    let Ok(mut mac) = Hmac::<Sha256>::new_from_slice(secret.as_bytes()) else {
        return String::new();
    };
    mac.update(body.as_bytes());
    hex::encode(mac.finalize().into_bytes())
}

/// The body that is signed and sent: `body` plus a millisecond
/// `timestamp`, as compact JSON (web `build_signed_request`).
pub fn signed_body(body: &Value, timestamp_ms: i64) -> String {
    let mut map = body.as_object().cloned().unwrap_or_default();
    map.insert("timestamp".into(), Value::from(timestamp_ms));
    Value::Object(map).to_string()
}

fn is_html(text: &str) -> bool {
    let head: String = text.trim_start().chars().take(15).collect();
    let head = head.to_ascii_lowercase();
    head.starts_with("<!doctype") || head.starts_with("<html")
}

/// A throttle answer: HTTP 429, or the Cloudflare block page (web
/// `_is_limited`).
pub fn is_limited(status: u16, text: &str) -> bool {
    status == 429 || (matches!(status, 403 | 503) && is_html(text))
}

fn value_text(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        other => other.to_string(),
    }
}

fn truthy(v: &Value) -> bool {
    match v {
        Value::Null => false,
        Value::Bool(b) => *b,
        Value::String(s) => !s.is_empty(),
        Value::Array(a) => !a.is_empty(),
        Value::Object(o) => !o.is_empty(),
        Value::Number(n) => n.as_f64().is_some_and(|x| x != 0.0),
    }
}

/// The broker's words for a failure (web `error_message`): a throttle or
/// a Cloudflare page reads as [`LIMITED_MESSAGE`], never as the page's
/// HTML; else `message`, `error` or `msg`, the first row of a list, the
/// first 200 characters of the body, or the status.
pub fn error_message(data: Option<&Value>, status: Option<u16>, text: &str) -> String {
    if status == Some(429) || is_html(text) {
        return LIMITED_MESSAGE.into();
    }
    match data {
        Some(Value::Object(o)) => {
            if let Some(v) = ["message", "error", "msg"]
                .iter()
                .find_map(|k| o.get(*k).filter(|v| truthy(v)))
            {
                return value_text(v);
            }
        }
        Some(Value::Array(a)) => {
            if let Some(first @ Value::Object(_)) = a.first() {
                return error_message(Some(first), status, text);
            }
        }
        _ => {}
    }
    if !text.is_empty() {
        return text.chars().take(200).collect();
    }
    match status {
        Some(s) => format!("HTTP {}", s),
        None => "Unknown CoinDCX error".into(),
    }
}

/// The CoinDCX transport of one adapter: hosts, pacing and the clock.
pub struct Rest {
    http: reqwest::Client,
    api_url: String,
    public_url: String,
    pub(crate) pacing: Pacing,
    clock: ClockMs,
}

impl Rest {
    pub fn new(http: reqwest::Client, api_url: String, public_url: String) -> Self {
        Self {
            http,
            api_url,
            public_url,
            pacing: Pacing::default(),
            clock: system_clock_ms,
        }
    }

    pub fn with_clock(mut self, clock: ClockMs) -> Self {
        self.clock = clock;
        self
    }

    pub fn with_pacing(mut self, pacing: Pacing) -> Self {
        self.pacing = pacing;
        self
    }

    pub fn now_ms(&self) -> i64 {
        (self.clock)()
    }

    /// Send one request through `clock`, repeating it while the cool-down
    /// is short when `effect` allows it after this answer (module doc).
    /// `build` makes the request afresh for each attempt.
    async fn send(
        &self,
        clock: Clock,
        effect: Effect,
        what: &str,
        build: impl Fn() -> reqwest::RequestBuilder,
    ) -> Result<Reply> {
        let mut attempt = 0;
        loop {
            self.pacing.consume(clock).await?;
            let resp = build().send().await?;
            let status = resp.status().as_u16();
            let text = resp.text().await?;
            outcome::note_answer(status, text.as_bytes());
            let limited = is_limited(status, &text);
            let not_taken = status == 429 || (limited && effect == Effect::Read);
            if !not_taken {
                if limited {
                    self.pacing.penalize(clock);
                } else {
                    self.pacing.reset_strikes(clock);
                }
                if limited && effect == Effect::Write {
                    outcome::note_server_error();
                }
                let data = serde_json::from_str::<Value>(&text).ok();
                if status != 200 {
                    tracing::warn!(
                        status,
                        "CoinDCX {} answered: {}",
                        what,
                        error_message(data.as_ref(), Some(status), &text)
                    );
                }
                return Ok(Reply { status, data, text });
            }
            let delay = self.pacing.penalize(clock);
            if attempt >= MAX_RETRIES || delay > MAX_COOLDOWN_WAIT {
                tracing::warn!("CoinDCX kept limiting {}", what);
                return Err(outcome::busy(LIMITED_MESSAGE));
            }
            tracing::warn!("CoinDCX limited {}; retrying in {}s", what, delay.as_secs());
            attempt += 1;
        }
    }

    /// One signed call (web `private_request`). Every signed call carries
    /// a JSON body, GETs included (the futures wallet call).
    pub async fn private(
        &self,
        creds: (&str, &str),
        (method, path): (Method, &str),
        body: &Value,
        clock: Clock,
        effect: Effect,
    ) -> Result<Reply> {
        let (key, secret) = creds;
        let url = format!("{}{}", self.api_url, path);
        self.send(clock, effect, path, || {
            let text = signed_body(body, self.now_ms());
            self.http
                .request(method.clone(), &url)
                .header("Content-Type", "application/json")
                .header("X-AUTH-APIKEY", key)
                .header("X-AUTH-SIGNATURE", sign(secret, &text))
                .timeout(PRIVATE_TIMEOUT)
                .body(text)
        })
        .await
    }

    /// One unsigned GET on the api host, paced with the signed reads (web
    /// `public_get(host="api")`).
    pub async fn api_get(
        &self,
        path: &str,
        params: &[(&str, String)],
        timeout: Option<Duration>,
    ) -> Result<Reply> {
        let url = format!("{}{}", self.api_url, path);
        self.get(Clock::Private, &url, path, params, timeout).await
    }

    /// One unsigned GET on `public.coindcx.com` (web
    /// `public_get(host="public")`).
    pub async fn public_get(
        &self,
        path: &str,
        params: &[(&str, String)],
        timeout: Option<Duration>,
    ) -> Result<Reply> {
        let url = format!("{}{}", self.public_url, path);
        self.get(Clock::Public, &url, path, params, timeout).await
    }

    async fn get(
        &self,
        clock: Clock,
        url: &str,
        path: &str,
        params: &[(&str, String)],
        timeout: Option<Duration>,
    ) -> Result<Reply> {
        self.send(clock, Effect::Read, path, || {
            let mut req = self
                .http
                .get(url)
                .timeout(timeout.unwrap_or(PUBLIC_TIMEOUT));
            if !params.is_empty() {
                req = req.query(params);
            }
            req
        })
        .await
    }
}

/// A failed read as a trader-facing error (web `CoinDCXError`).
pub fn failure(reply: &Reply) -> AppError {
    if reply.status >= 500 {
        outcome::note_server_error();
    }
    AppError::Broker(reply.message())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn the_signature_covers_the_exact_compact_body() {
        let body = signed_body(&json!({"market": "BTCINR"}), 1_791_000_000_000);
        assert_eq!(body, r#"{"market":"BTCINR","timestamp":1791000000000}"#);
        assert_eq!(
            sign("secret", &body),
            hex::encode({
                let mut m = Hmac::<Sha256>::new_from_slice(b"secret").unwrap();
                m.update(body.as_bytes());
                m.finalize().into_bytes()
            })
        );
        assert_eq!(
            sign("Jefe", "what do ya want for nothing?"),
            "5bdcc146bf60754e6a042426089575c75a003f089d2739839dec58b964ec3843"
        );
    }

    #[test]
    fn a_cloudflare_page_reads_as_a_limit_not_as_html() {
        let page = "<!DOCTYPE html><html><body>Attention Required</body></html>";
        assert!(is_limited(403, page));
        assert!(is_limited(503, page));
        assert!(is_limited(429, ""));
        assert!(!is_limited(403, r#"{"message":"forbidden"}"#));
        assert_eq!(error_message(None, Some(403), page), LIMITED_MESSAGE);
        assert_eq!(error_message(None, Some(429), ""), LIMITED_MESSAGE);
    }

    #[test]
    fn the_brokers_words_come_from_message_error_msg_or_the_first_row() {
        let m = |v: Value| error_message(Some(&v), Some(400), "");
        assert_eq!(
            m(json!({"message": "Insufficient funds"})),
            "Insufficient funds"
        );
        assert_eq!(m(json!({"message": "", "error": "bad pair"})), "bad pair");
        assert_eq!(m(json!({"msg": "nope"})), "nope");
        assert_eq!(m(json!([{"message": "first"}])), "first");
        assert_eq!(error_message(None, Some(400), &"x".repeat(300)).len(), 200);
        assert_eq!(error_message(None, Some(502), ""), "HTTP 502");
    }
}
