//! A request body read as Flask's `request.get_json(silent=True)` reads it:
//! the JSON value, or nothing for a body that is empty or not JSON.
//!
//! The body is parsed here, in the extractor, straight after axum's `Bytes`
//! extractor has read it within the route's body limit (`DefaultBodyLimit`:
//! `config::BODY_LIMIT_BYTES` unless the route sets its own, axum's 2 MB
//! where no layer sets one), so no route deserializes a body that skipped
//! the size check, and the routes that take an optional body share one
//! reading of it. A body over the limit is refused exactly as a route that
//! takes `Bytes` refuses it.
//!
//! The content type is not checked, as it was not by the routes this
//! replaced (Flask's `get_json` would also require `application/json`;
//! `routes::alert_channels` reads its body that way).

use axum::{
    body::Bytes,
    extract::{rejection::BytesRejection, FromRequest, Request},
};
use serde_json::{Map, Value};

/// The web's two sentences for a body that a route requires.
pub const BODY_REQUIRED: &str = "A JSON body is required";
pub const BODY_NOT_AN_OBJECT: &str = "The request body must be a JSON object";

/// The request body, parsed once, within the route's size limit.
pub struct SilentJson {
    value: Option<Value>,
    empty: bool,
}

impl<S: Send + Sync> FromRequest<S> for SilentJson {
    type Rejection = BytesRejection;

    async fn from_request(req: Request, state: &S) -> Result<Self, Self::Rejection> {
        let bytes = Bytes::from_request(req, state).await?;
        Ok(SilentJson {
            value: serde_json::from_slice(&bytes).ok(),
            empty: bytes.is_empty(),
        })
    }
}

impl SilentJson {
    /// The parsed body, `None` when it was empty or not JSON.
    pub fn value(&self) -> Option<&Value> {
        self.value.as_ref()
    }

    pub fn into_value(self) -> Option<Value> {
        self.value
    }

    /// The body when it is a JSON object.
    pub fn into_object(self) -> Option<Map<String, Value>> {
        match self.value {
            Some(Value::Object(m)) => Some(m),
            _ => None,
        }
    }

    /// The object a route requires, or the web's sentence refusing the
    /// body: none or not JSON, or JSON that is not an object.
    pub fn required_object(self) -> Result<Map<String, Value>, &'static str> {
        match self.value {
            Some(Value::Object(m)) => Ok(m),
            Some(_) => Err(BODY_NOT_AN_OBJECT),
            None => Err(BODY_REQUIRED),
        }
    }

    /// True when the request carried no body bytes at all.
    pub fn is_empty(&self) -> bool {
        self.empty
    }
}

#[cfg(test)]
mod tests;
