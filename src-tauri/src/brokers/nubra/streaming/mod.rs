//! Nubra's live sockets (web `broker/nubra/streaming/`, openalgo#2928).
//!
//! * `market`: prices from Market Data V2, one binary protobuf batch per frame
//!   (`market_frames`), merged for each symbol (`stream`), and the previous
//!   close no channel carries, read over REST (`closes`).
//! * `orders`: order updates (`order_frames`).
//!
//! `GET /userinfo` names both sockets, in `env_info`. The answer belongs to the
//! session and its environment, so it is read before every connection and there
//! is no address to fall back to: the session token goes to the socket Nubra
//! named or nowhere. The token is in the address, which is therefore a secret.

mod closes;
mod market;
mod market_frames;
mod order_frames;
mod orders;
mod stream;

pub(super) use market::NubraFeed;
pub(super) use orders::NubraOrderFeed;

use super::{Api, SESSION_EXPIRED_STATUS};
use crate::brokers::common::redact::{redact, REDACTED};
use crate::brokers::common::streaming::{PrepareError, WsRequest};
use crate::brokers::types::AuthToken;
use crate::error::{AppError, Result};
use crate::security::Secret;
use reqwest::Method;
use serde_json::Value;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;

/// Characters of a text frame that reach the log.
const LOGGED_TEXT: usize = 500;

/// Refusals (401, 403) of the address in a row that mean the login is over:
/// about a minute of the feed's backoff. Nubra answers an ended session with
/// 440, which means it at once, so one of these may be of the moment. The web
/// asks again after every one of them, for good.
const REFUSALS_BEFORE_LOGIN: u32 = 8;

/// Whether a refused upgrade means the login is over: Nubra gave its address
/// for this session just before.
fn login_refused(http_status: Option<u16>) -> bool {
    matches!(http_status, Some(401 | 403 | SESSION_EXPIRED_STATUS))
}

/// The socket one feed connects to.
struct SocketAddress {
    api: Api,
    auth: AuthToken,
    /// The field of `env_info` that names it.
    name: &'static str,
    /// What the trader reads when Nubra does not accept the session.
    refused: &'static str,
    /// This connection's address, with the session token.
    address: Option<Secret>,
    /// Reads of the address refused since the last one that was not.
    refusals: u32,
}

impl SocketAddress {
    fn new(api: Api, auth: AuthToken, name: &'static str, refused: &'static str) -> Self {
        Self {
            api,
            auth,
            name,
            refused,
            address: None,
            refusals: 0,
        }
    }

    /// Ask Nubra for the address of the next connection.
    async fn read(&mut self) -> std::result::Result<(), PrepareError> {
        self.address = None;
        let answer = self.api.call(Method::GET, "/userinfo", &self.auth, None);
        let (status, info) = match answer.await {
            Ok(answer) => answer,
            Err(AppError::Auth(_)) => return Err(PrepareError::AuthFailed(self.refused.into())),
            Err(e) => {
                tracing::warn!("Nubra's socket addresses could not be read: {}", redact(e));
                return Err(PrepareError::Unavailable);
            }
        };
        let refused = matches!(status, 401 | 403);
        self.refusals = if refused { self.refusals + 1 } else { 0 };
        if self.refusals >= REFUSALS_BEFORE_LOGIN {
            return Err(PrepareError::AuthFailed(self.refused.into()));
        }
        if !(200..=299).contains(&status) {
            tracing::warn!(status, "Nubra did not give its socket addresses");
            return Err(PrepareError::Unavailable);
        }
        let address = info
            .get("env_info")
            .and_then(|env| env.get(self.name))
            .and_then(Value::as_str)
            .filter(|address| !address.is_empty());
        let Some(address) = address else {
            tracing::warn!("Nubra gave no {} for this session", self.name);
            return Err(PrepareError::Unavailable);
        };
        let token = in_address(&self.auth);
        self.address = Some(Secret::new(format!("{}?token={}", address, token)));
        Ok(())
    }

    /// The handshake for the address [`Self::read`] read. No header goes with
    /// it.
    fn handshake(&self) -> Result<WsRequest> {
        self.address
            .as_ref()
            .and_then(|address| address.expose().into_client_request().ok())
            .ok_or_else(|| AppError::Broker("Nubra's live feed address could not be used.".into()))
    }
}

/// The session token as an address holds it.
fn in_address(auth: &AuthToken) -> String {
    url::form_urlencoded::byte_serialize(auth.raw().as_bytes()).collect()
}

/// What a text frame says, as it may be logged: shortened, control characters
/// escaped, and without the session token, also as our address held it: Nubra
/// may name the address it refuses.
fn loggable(text: &str, auth: &AuthToken) -> String {
    let start: String = text
        .replace(&in_address(auth), REDACTED)
        .replace(auth.raw(), REDACTED)
        .chars()
        .take(LOGGED_TEXT)
        .collect();
    format!("{:?}", start)
}
