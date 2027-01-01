//! The address a service calls to start an automation: a token that nobody
//! can guess, for TradingView and most senders of alerts cannot set a header
//! (the web's `routine_triggers.new_token` and `address`).

use super::PATH;
use crate::state::AppState;
use sha2::{Digest, Sha256};

const PREFIX: &str = "oaar_";
/// The random part's length: 32 bytes as URL-safe base64.
const RANDOM_CHARS: usize = 43;

/// A new token.
pub fn new_token() -> String {
    use base64::Engine;
    use rand::RngCore;
    let mut bytes = [0u8; 32];
    rand::rngs::OsRng.fill_bytes(&mut bytes);
    let random = base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(bytes);
    format!("{}{}", PREFIX, random)
}

/// What is kept of a token. 256 random bits need no slow hash.
pub fn digest(token: &str) -> String {
    hex::encode(Sha256::digest(token.as_bytes()))
}

/// Whether this has the shape of a token, before anything is looked up.
pub fn is_token(text: &str) -> bool {
    let random = text.strip_prefix(PREFIX).unwrap_or_default();
    random.len() == RANDOM_CHARS
        && random
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

/// The whole address, at the configured host: never at the one a request
/// named.
pub fn full(app: &AppState, token: &str) -> String {
    let base = app.server_config().webhook_base(app.listening_port());
    format!("{}{}{}", base, PATH, token)
}
