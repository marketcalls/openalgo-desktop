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

/// Whether a refused upgrade means the login is over.
fn login_refused(http_status: Option<u16>) -> bool {
    matches!(http_status, Some(401 | 403 | SESSION_EXPIRED_STATUS))
}

/// The socket `env_info` names `name`, with this session's token. `refused` is
/// what the trader reads when Nubra does not accept the session.
async fn socket_address(
    api: &Api,
    auth: &AuthToken,
    name: &str,
    refused: &str,
) -> std::result::Result<Secret, PrepareError> {
    let info = match api.call(Method::GET, "/userinfo", auth, None).await {
        Ok((200..=299, info)) => info,
        Ok((401 | 403, _)) | Err(AppError::Auth(_)) => {
            return Err(PrepareError::AuthFailed(refused.into()))
        }
        Ok((status, _)) => {
            tracing::warn!(status, "Nubra did not give its socket addresses");
            return Err(PrepareError::Unavailable);
        }
        Err(e) => {
            tracing::warn!("Nubra's socket addresses could not be read: {}", redact(e));
            return Err(PrepareError::Unavailable);
        }
    };
    let address = info
        .get("env_info")
        .and_then(|env| env.get(name))
        .and_then(Value::as_str)
        .filter(|address| !address.is_empty());
    let Some(address) = address else {
        tracing::warn!("Nubra gave no {} for this session", name);
        return Err(PrepareError::Unavailable);
    };
    Ok(Secret::new(format!("{}?token={}", address, in_address(auth))))
}

/// The session token as an address holds it.
fn in_address(auth: &AuthToken) -> String {
    url::form_urlencoded::byte_serialize(auth.raw().as_bytes()).collect()
}

/// The handshake for the address [`socket_address`] read. No header goes with
/// it.
fn handshake(address: Option<&Secret>) -> Result<WsRequest> {
    address
        .and_then(|address| address.expose().into_client_request().ok())
        .ok_or_else(|| AppError::Broker("Nubra's live feed address could not be used.".into()))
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
