//! Where the API key is looked for, and where the account's key is put for
//! a device (web `api_gate.request_carries_api_key`, `substitute_api_key`,
//! `_params_hash`). The body is parsed on its own, whatever its
//! Content-Type, as the web parses the raw data beside Werkzeug's cache.

use axum::http::{HeaderMap, Uri};
use serde_json::{Map, Value};
use sha2::{Digest, Sha256};

const API_KEY_FIELD: &str = "apikey";
const API_KEY_HEADER: &str = "x-api-key";

/// A request body as the gate reads it.
#[derive(Debug, PartialEq)]
pub enum DeviceBody {
    /// Nothing, or only whitespace: an empty object for a device.
    Empty,
    Object(Map<String, Value>),
    /// A list, a string, a number, or not JSON: nowhere to put the key.
    NotAnObject,
}

impl DeviceBody {
    pub fn parse(bytes: &[u8]) -> DeviceBody {
        if bytes.iter().all(u8::is_ascii_whitespace) {
            return DeviceBody::Empty;
        }
        match serde_json::from_slice::<Value>(bytes) {
            Ok(Value::Object(m)) => DeviceBody::Object(m),
            _ => DeviceBody::NotAnObject,
        }
    }

    /// Whether the body names an API key (`{"apikey": ...}`).
    pub fn names_api_key(&self) -> bool {
        matches!(self, DeviceBody::Object(m) if m.contains_key(API_KEY_FIELD))
    }

    /// The device's own body as an object, or `None` when it is not one.
    pub fn into_object(self) -> Option<Map<String, Value>> {
        match self {
            DeviceBody::Empty => Some(Map::new()),
            DeviceBody::Object(m) => Some(m),
            DeviceBody::NotAnObject => None,
        }
    }
}

/// Whether the request names an API key outside its body: an `X-API-KEY`
/// header or an `apikey` query parameter. Such a request takes the API
/// key's path, and its Bearer header is never verified.
pub fn key_outside_body(headers: &HeaderMap, uri: &Uri) -> bool {
    headers.contains_key(API_KEY_HEADER)
        || uri.query().is_some_and(|q| {
            url::form_urlencoded::parse(q.as_bytes()).any(|(k, _)| k == API_KEY_FIELD)
        })
}

/// A GET's address with `apikey=<key>` first in its query (as the SDK sends
/// it); `None` if it cannot be rebuilt.
pub fn uri_with_key(uri: &Uri, key: &str) -> Option<Uri> {
    let mut query = url::form_urlencoded::Serializer::new(String::new())
        .append_pair(API_KEY_FIELD, key)
        .finish();
    if let Some(rest) = uri.query().filter(|q| !q.is_empty()) {
        query.push('&');
        query.push_str(rest);
    }
    format!("{}?{}", uri.path(), query).parse().ok()
}

/// The device's object with `apikey` added, as JSON bytes.
pub fn body_with_key(mut body: Map<String, Value>, key: &str) -> Vec<u8> {
    body.insert(API_KEY_FIELD.into(), Value::String(key.into()));
    serde_json::to_vec(&Value::Object(body)).unwrap_or_default()
}

/// Which order a device sent, not what it said: the first 16 hex of the
/// SHA-256 of the body without `apikey`, sorted and compact, non-ASCII
/// escaped (Python's `json.dumps(sort_keys=True, separators=(",", ":"))`).
pub fn params_hash(body: &Map<String, Value>) -> String {
    let mut clean = body.clone();
    clean.remove(API_KEY_FIELD);
    let text = Value::Object(clean).to_string();
    let mut canonical = String::with_capacity(text.len());
    for c in text.chars() {
        if c.is_ascii() {
            canonical.push(c);
        } else {
            let mut units = [0u16; 2];
            for u in c.encode_utf16(&mut units) {
                canonical.push_str(&format!("\\u{:04x}", u));
            }
        }
    }
    let digest = Sha256::digest(canonical.as_bytes());
    hex::encode(digest)[..16].to_string()
}

#[cfg(test)]
mod tests;
