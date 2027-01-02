//! The headers a trader's connector sends: which names and values may be
//! saved, and the values in memory for one operation.
//!
//! **A header value is write-only.** It is sealed in `ag_secret` as
//! `mcp:<key>:header:<Name>` ([`secret_name`]), opened only for the operation
//! that sends it, and never returned, logged or put in an error. A server
//! can echo it: [`Credentials::scrub`] replaces every form of every value in
//! whatever a server sends back before anything else reads it (the web's
//! `_secret_forms` and `_scrub`).

use crate::security::Secret;
use base64::{engine::general_purpose::STANDARD, Engine};
use serde_json::{Map, Value};

/// The most headers one connector sends.
pub const MAX_HEADERS: usize = 10;
const MAX_VALUE_CHARS: usize = 4096;
const MAX_NAME_CHARS: usize = 64;

/// What a header value a server echoes is replaced with.
pub const HIDDEN: &str = "[hidden]";

/// The shortest whole value that is hidden; a shorter one would blank
/// ordinary text.
const MIN_HIDDEN: usize = 4;
/// And the shortest part of one.
const MIN_HIDDEN_PART: usize = 8;

/// Headers the client sets itself, or that change how a request is framed
/// or routed.
const RESERVED: [&str; 19] = [
    "accept",
    "accept-encoding",
    "connection",
    "content-length",
    "content-type",
    "cookie",
    "host",
    "keep-alive",
    "last-event-id",
    "mcp-protocol-version",
    "mcp-session-id",
    "origin",
    "proxy-authorization",
    "referer",
    "te",
    "trailer",
    "transfer-encoding",
    "upgrade",
    "user-agent",
];

/// The sealed row of one header value of one connector.
pub fn secret_name(key: &str, header: &str) -> String {
    format!("mcp:{}:header:{}", key, header)
}

/// What an edit asks for one header: a new value, or the saved one kept.
pub enum Given {
    New(Secret),
    Kept,
}

/// One header of an add or an edit.
pub struct Header {
    pub name: String,
    pub value: Given,
}

fn checked_name(name: &str) -> Result<(), String> {
    let plain = name.len() <= MAX_NAME_CHARS
        && name.starts_with(|c: char| c.is_ascii_alphabetic())
        && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '-');
    if !plain {
        return Err(
            "A header name may hold only letters, digits and '-', and must start with a letter."
                .into(),
        );
    }
    if RESERVED.contains(&name.to_ascii_lowercase().as_str()) {
        return Err(format!(
            "OpenAlgo sets the {} header itself. Use a different header.",
            name
        ));
    }
    Ok(())
}

fn checked_value(name: &str, value: &Value) -> Result<Secret, String> {
    let value = value.as_str().map(str::trim).unwrap_or_default();
    if value.is_empty() {
        return Err(format!("Enter a value for the {} header.", name));
    }
    if value.chars().count() > MAX_VALUE_CHARS {
        return Err(format!(
            "The value of the {} header may be at most {} characters.",
            name, MAX_VALUE_CHARS
        ));
    }
    if !value.chars().all(|c| matches!(c, ' '..='~')) {
        return Err(format!(
            "The value of the {} header may hold only printable characters, with no line breaks.",
            name
        ));
    }
    Ok(Secret::new(value.to_string()))
}

/// The headers of an add or an edit: a map of name to a value, or to `true`
/// for one of the `saved` headers whose value is kept. A kept header goes
/// by the name it was saved under.
pub fn checked(raw: Option<&Value>, saved: &[String]) -> Result<Vec<Header>, String> {
    let given = match raw {
        None | Some(Value::Null) => return Ok(Vec::new()),
        Some(Value::Object(map)) => map,
        Some(_) => return Err("Headers must be a map of header name to value.".into()),
    };
    if given.len() > MAX_HEADERS {
        return Err(format!(
            "A connector may send at most {} headers.",
            MAX_HEADERS
        ));
    }
    let mut headers: Vec<Header> = Vec::with_capacity(given.len());
    for (name, value) in given {
        checked_name(name)?;
        if headers.iter().any(|h| h.name.eq_ignore_ascii_case(name)) {
            return Err(format!("The {} header is listed twice.", name));
        }
        headers.push(if value == &Value::Bool(true) {
            let Some(own) = saved.iter().find(|s| s.eq_ignore_ascii_case(name)) else {
                return Err(format!(
                    "The {} header has no saved value to keep. Enter one.",
                    name
                ));
            };
            Header {
                name: own.clone(),
                value: Given::Kept,
            }
        } else {
            Header {
                name: name.clone(),
                value: Given::New(checked_value(name, value)?),
            }
        });
    }
    Ok(headers)
}

/// The header a sign-in's access is sent in.
pub const AUTHORIZATION: &str = "Authorization";

/// The header values one operation sends, and every form of them to hide.
#[derive(Default)]
pub struct Credentials {
    headers: Vec<(String, Secret)>,
    forms: Vec<Secret>,
    /// The access of the connector's sign-in, sent among them.
    access: Option<Secret>,
}

impl Credentials {
    pub fn new(headers: Vec<(String, Secret)>) -> Credentials {
        let mut forms: Vec<String> = headers
            .iter()
            .flat_map(|(_, value)| forms_of(value.expose()))
            .collect();
        // The longest first: a part must not break up the whole it is in.
        forms.sort_by(|a, b| b.len().cmp(&a.len()).then_with(|| a.cmp(b)));
        forms.dedup();
        Credentials {
            headers,
            forms: forms.into_iter().map(Secret::new).collect(),
            access: None,
        }
    }

    /// These values, and the access of the connector's sign-in as its
    /// `Authorization`.
    pub fn with_access(self, access: Secret) -> Credentials {
        let bearer = Secret::new(format!("Bearer {}", access.expose()));
        let mut headers = self.headers;
        headers.retain(|(name, _)| !name.eq_ignore_ascii_case(AUTHORIZATION));
        headers.push((AUTHORIZATION.into(), bearer));
        Credentials {
            access: Some(access),
            ..Credentials::new(headers)
        }
    }

    pub fn access(&self) -> Option<&Secret> {
        self.access.as_ref()
    }

    /// The name and value of each header, for the request that sends them.
    pub fn headers(&self) -> impl Iterator<Item = (&str, &Secret)> {
        self.headers
            .iter()
            .map(|(name, value)| (name.as_str(), value))
    }

    /// `text` with every form of every value hidden.
    pub fn scrub_text(&self, text: &str) -> String {
        self.forms.iter().fold(text.to_string(), |text, form| {
            text.replace(form.expose(), HIDDEN)
        })
    }

    /// `value` with every form of every header value hidden, keys and values
    /// alike, at any depth.
    fn scrub(&self, value: Value) -> Value {
        match value {
            Value::String(s) => Value::String(self.scrub_text(&s)),
            Value::Array(items) => {
                Value::Array(items.into_iter().map(|item| self.scrub(item)).collect())
            }
            Value::Object(map) => Value::Object(self.scrub_map(map)),
            other => other,
        }
    }

    pub fn scrub_map(&self, map: Map<String, Value>) -> Map<String, Value> {
        if self.forms.is_empty() {
            return map;
        }
        map.into_iter()
            .map(|(key, item)| (self.scrub_text(&key), self.scrub(item)))
            .collect()
    }
}

/// Every form of one header value a server could echo: `Bearer <token>` is
/// saved whole, and a server that echoes only the token must not get it
/// past [`Credentials::scrub`]. So the value, the credential after its
/// scheme, each long part of it, and for `Basic` the decoded text and its
/// password.
fn forms_of(value: &str) -> Vec<String> {
    let long_enough = |s: &&str| s.len() >= MIN_HIDDEN;
    let mut forms: Vec<String> = Vec::new();
    forms.extend(Some(value).filter(long_enough).map(str::to_string));
    if let Some((scheme, credential)) = after_scheme(value) {
        forms.extend(Some(credential).filter(long_enough).map(str::to_string));
        if scheme.eq_ignore_ascii_case("basic") {
            forms.extend(basic_forms(credential));
        }
    }
    for part in value.split(|c: char| c.is_whitespace() || matches!(c, ',' | ';')) {
        let assigned = part.split_once('=').map_or("", |(_, v)| v);
        forms.extend(
            [part, assigned]
                .into_iter()
                .filter(|p| p.len() >= MIN_HIDDEN_PART)
                .map(str::to_string),
        );
    }
    forms
}

/// The scheme an `Authorization` value starts with, and the credential
/// after it.
pub fn after_scheme(value: &str) -> Option<(&str, &str)> {
    const SCHEMES: [&str; 8] = [
        "apikey", "api-key", "basic", "bearer", "digest", "dpop", "key", "token",
    ];
    let (word, credential) = value.split_once(' ')?;
    SCHEMES
        .iter()
        .any(|scheme| word.eq_ignore_ascii_case(scheme))
        .then(|| (word, credential.trim()))
}

fn basic_forms(encoded: &str) -> Vec<String> {
    let decoded = STANDARD
        .decode(encoded)
        .ok()
        .and_then(|bytes| String::from_utf8(bytes).ok())
        .unwrap_or_default();
    let password = decoded.split_once(':').map_or("", |(_, p)| p).to_string();
    [(decoded, MIN_HIDDEN), (password, MIN_HIDDEN_PART)]
        .into_iter()
        .filter(|(form, least)| form.len() >= *least)
        .map(|(form, _)| form)
        .collect()
}
