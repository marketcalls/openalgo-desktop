//! A sign-in made on the trader's own computer and brought to a server.
//!
//! OpenAI's page can only hand a sign-in back to the computer the browser
//! runs on. A server reached from another computer therefore offers the
//! sign-in tool (`chatgpt_sign_in.py`, the web's file) and a code to send
//! its result with (the web's `chatgpt_transfer.py`).
//!
//! The code is the upload's only credential, so it carries 100 random bits,
//! lives ten minutes and is spent by the first upload that names it, whether
//! or not the sign-in then verifies. A wrong code spends nothing, so nobody
//! can void the trader's by guessing. Only its digest is kept, in memory,
//! and the app's sign-out drops it.

use super::oauth::MAX_TEXT;
use super::record::{issued_client_id, scope_list, split_scopes, Tokens};
use super::words::{self, Refused};
use crate::security::Secret;
use chrono::{DateTime, Duration, Utc};
use parking_lot::Mutex;
use rand::Rng;
use serde_json::{Map, Value};
use sha2::{Digest, Sha256};
use subtle::ConstantTimeEq;

const LIFETIME_MINUTES: i64 = 10;
/// Letters and digits nobody mistakes for one another.
const ALPHABET: &[u8; 32] = b"ABCDEFGHJKLMNPQRSTUVWXYZ23456789";
const GROUPS: usize = 4;
const GROUP: usize = 5;

struct Issued {
    digest: [u8; 32],
    expires_at: DateTime<Utc>,
}

/// The one import code that is valid now.
#[derive(Default)]
pub struct ImportCode(Mutex<Option<Issued>>);

fn digest(symbols: &str) -> [u8; 32] {
    Sha256::digest(symbols.as_bytes()).into()
}

/// A code as typed: case, spaces and dashes do not matter.
fn symbols(typed: &str) -> Option<String> {
    if typed.len() > 64 {
        return None;
    }
    let text: String = typed
        .chars()
        .filter(|c| !c.is_whitespace() && *c != '-')
        .map(|c| c.to_ascii_uppercase())
        .collect();
    let known = text.bytes().all(|b| ALPHABET.contains(&b));
    (known && text.len() == GROUPS * GROUP).then_some(text)
}

impl ImportCode {
    /// Make a code, replacing any earlier one: the code to show once, and
    /// when it stops working.
    pub fn issue(&self, now: DateTime<Utc>) -> (Secret, DateTime<Utc>) {
        let groups: Vec<String> = (0..GROUPS)
            .map(|_| {
                (0..GROUP)
                    .map(|_| ALPHABET[rand::rngs::OsRng.gen_range(0..ALPHABET.len())] as char)
                    .collect()
            })
            .collect();
        let expires_at = now + Duration::minutes(LIFETIME_MINUTES);
        *self.0.lock() = Some(Issued {
            digest: digest(&groups.concat()),
            expires_at,
        });
        (Secret::new(groups.join("-")), expires_at)
    }

    /// Spend the code; true when `typed` was it and it was still valid.
    pub fn claim(&self, typed: &str, now: DateTime<Utc>) -> bool {
        let Some(symbols) = symbols(typed) else {
            return false;
        };
        let presented = digest(&symbols);
        let mut slot = self.0.lock();
        let ours = |i: &Issued| bool::from(i.digest.ct_eq(&presented));
        if !slot.as_ref().is_some_and(ours) {
            return false;
        }
        slot.take().is_some_and(|i| i.expires_at > now)
    }

    pub fn drop_code(&self) {
        *self.0.lock() = None;
    }
}

/// A sign-in as the tool sends it, read once into its parts. No `Debug`.
pub struct Upload {
    pub client_id: String,
    /// The account the file claims; the ID token has to agree.
    pub subject: Option<String>,
    pub tokens: Tokens,
}

impl Upload {
    pub fn parse(record: &Map<String, Value>, issuer: &str) -> Result<Upload, Refused> {
        let upload = Upload::read(record, issuer).ok_or(words::IMPORT_INVALID)?;
        match upload.tokens.plan_allowed() {
            true => Ok(upload),
            false => Err(words::IMPORT_NO_PLAN),
        }
    }

    fn read(record: &Map<String, Value>, issuer: &str) -> Option<Upload> {
        let text = |name: &str| {
            record
                .get(name)
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty() && s.len() <= MAX_TEXT)
        };
        let given = |name: &str| record.get(name).is_some_and(|v| !v.is_null());
        // What the file may say about itself has to be right when it does.
        let bearer = text("token_type").is_some_and(|t| t.eq_ignore_ascii_case("bearer"));
        if (given("token_type") && !bearer)
            || (given("issuer") && text("issuer") != Some(issuer))
            || (given("subject") && text("subject").is_none())
        {
            return None;
        }
        let scopes = match record.get("scopes") {
            Some(list) if !list.is_null() => scope_list(list),
            _ => split_scopes(text("scope")),
        };
        Some(Upload {
            client_id: text("client_id")
                .filter(|id| issued_client_id(id))?
                .to_string(),
            subject: text("subject").map(str::to_string),
            tokens: Tokens {
                access: Secret::new(text("access_token")?),
                refresh: Secret::new(text("refresh_token")?),
                id: Secret::new(text("id_token")?),
                scopes: scopes?,
                expires_at: expiry(record),
                earliest_refresh_at: None,
            },
        })
    }
}

/// When the access token expires: said outright, or as a lifetime from when
/// the file was saved. Unknown counts as expired, so it is renewed first.
fn expiry(record: &Map<String, Value>) -> f64 {
    let number = |name: &str| record.get(name).and_then(Value::as_f64);
    let saved_at = || {
        let text = record.get("saved_at")?.as_str()?;
        let at = DateTime::parse_from_rfc3339(text).ok()?;
        Some(at.timestamp() as f64 + number("expires_in")?)
    };
    number("expires_at").or_else(saved_at).unwrap_or(0.0)
}
