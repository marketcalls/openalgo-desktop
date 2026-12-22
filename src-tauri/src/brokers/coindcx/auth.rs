//! The CoinDCX sign-in (web `api/auth_api.py`).
//!
//! CoinDCX has no OAuth and no session token: the API key and secret
//! saved on the broker page sign every request. The sign-in confirms they
//! work with a signed `POST /exchange/v1/users/info`; the stored session is
//! `api_key:api_secret`, encrypted at rest like every broker token.

use super::client::Effect;
use super::ratelimit::Clock;
use super::CoinDcxBroker;
use crate::brokers::types::AuthToken;
use crate::brokers::{AuthResponse, BrokerCredentials};
use crate::error::{AppError, Result};
use reqwest::Method;
use serde_json::{json, Value};

/// What a trader reads when CoinDCX refuses the key or the signature.
pub const REJECTED: &str = "CoinDCX rejected the API key or signature. Check the API key and secret in Broker Configuration and any IP binding on the key.";

/// `(api_key, api_secret)` from the stored session.
pub fn credentials(auth: &AuthToken) -> Result<(&str, &str)> {
    auth.pair().ok_or_else(|| {
        AppError::Auth(
            "Your CoinDCX API key is not available. Log in to CoinDCX again from the broker page."
                .into(),
        )
    })
}

/// Whether the account reply carries a `coindcx_id` (web
/// `_has_account_id`): the docs show a one-item list, the live API has
/// answered with a single object, so both are read, and one level of
/// nesting (a `data` key).
pub fn has_account_id(v: &Value, depth: u8) -> bool {
    match v {
        Value::Array(a) => a.first().is_some_and(|f| has_account_id(f, depth)),
        Value::Object(o) => {
            let truthy = match o.get("coindcx_id") {
                Some(Value::String(s)) => !s.is_empty(),
                Some(Value::Number(n)) => n.as_f64() != Some(0.0),
                Some(Value::Bool(b)) => *b,
                _ => false,
            };
            truthy
                || (depth < 2
                    && o.values().any(|x| {
                        matches!(x, Value::Object(_) | Value::Array(_))
                            && has_account_id(x, depth + 1)
                    }))
        }
        _ => false,
    }
}

/// The shape of an unexpected account reply, for the log: its type and key
/// names, never its values (account data is private).
pub fn reply_shape(v: &Value) -> String {
    match v {
        Value::Object(o) => {
            let mut keys: Vec<&str> = o.keys().map(String::as_str).collect();
            keys.sort_unstable();
            keys.truncate(12);
            format!("dict with keys {:?}", keys)
        }
        Value::Array(_) => "list".into(),
        Value::String(_) => "str".into(),
        Value::Number(_) => "number".into(),
        Value::Bool(_) => "bool".into(),
        Value::Null => "NoneType".into(),
    }
}

pub async fn authenticate(b: &CoinDcxBroker, creds: BrokerCredentials) -> Result<AuthResponse> {
    let key = creds.api_key.trim().to_string();
    let secret = creds
        .api_secret
        .as_deref()
        .map(str::trim)
        .unwrap_or("")
        .to_string();
    if key.is_empty() || secret.is_empty() {
        return Err(AppError::Validation(
            "Enter your CoinDCX API key and API secret on the broker page, then log in again."
                .into(),
        ));
    }
    if key.contains(':') {
        return Err(AppError::Validation(
            "The CoinDCX API key looks wrong. Copy it again from the CoinDCX API dashboard.".into(),
        ));
    }
    let r = b
        .rest()
        .private(
            (&key, &secret),
            (Method::POST, "/exchange/v1/users/info"),
            &json!({}),
            Clock::Private,
            Effect::Read,
        )
        .await?;
    match r.status {
        200 => {
            let data = r.data.unwrap_or(Value::Null);
            if has_account_id(&data, 0) {
                tracing::info!("CoinDCX authentication successful");
                return Ok(AuthResponse {
                    auth_token: format!("{}:{}", key, secret),
                    feed_token: None,
                    user_id: "coindcx".into(),
                    user_name: None,
                });
            }
            let msg = format!(
                "CoinDCX returned an unexpected account reply ({})",
                reply_shape(&data)
            );
            tracing::error!("{}", msg);
            Err(AppError::Auth(msg))
        }
        400 | 401 | 403 => {
            tracing::error!("{} (HTTP {})", REJECTED, r.status);
            Err(AppError::Auth(REJECTED.into()))
        }
        s => Err(AppError::Auth(format!(
            "Unexpected HTTP {} from CoinDCX during login",
            s
        ))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_account_id_is_found_in_every_reply_shape() {
        assert!(has_account_id(&json!([{"coindcx_id": "abc"}]), 0));
        assert!(has_account_id(&json!({"coindcx_id": "abc"}), 0));
        assert!(has_account_id(&json!({"data": {"coindcx_id": "abc"}}), 0));
        assert!(has_account_id(&json!({"data": [{"coindcx_id": "abc"}]}), 0));
        assert!(!has_account_id(
            &json!({"a": {"b": {"c": {"coindcx_id": "x"}}}}),
            0
        ));
        assert!(!has_account_id(&json!({"coindcx_id": ""}), 0));
        assert!(!has_account_id(&json!([]), 0));
        assert!(!has_account_id(&json!("coindcx_id"), 0));
    }

    #[test]
    fn an_unexpected_reply_names_keys_never_values() {
        let shape = reply_shape(&json!({"email": "someone@example.com", "name": "X"}));
        assert_eq!(shape, r#"dict with keys ["email", "name"]"#);
        assert!(!shape.contains("example.com"));
    }

    #[test]
    fn credentials_come_from_the_stored_pair() {
        let a = AuthToken::new("key-1:secret-1");
        assert_eq!(credentials(&a).unwrap(), ("key-1", "secret-1"));
        assert!(credentials(&AuthToken::new("only-key")).is_err());
    }
}
