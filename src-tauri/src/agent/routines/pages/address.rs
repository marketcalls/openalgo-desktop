//! The address of a watched page as everybody but the trader gets it: the
//! bot and its provider, the chat, how a run ended, a log.
//!
//! SECURITY: an address may be its own key, and no list of names or looks
//! finds every key. So a value of the query is told only where it is plainly
//! none: letters alone, or a number, a date or a time, and short, under a name
//! that says nothing of a key. Every other one is masked. What was masked is
//! taken out of the page's own text as well ([`Told::taken_out`]), for a page
//! may repeat it. Only the trader's own card and page show the whole address.

use crate::agent::bots::memory::text::mask;
use crate::agent::redact::{is_secret_key, REDACTED};
use crate::agent::reordering::visible;
use regex::Regex;

/// Words of a field's name that say its value is a key, besides what
/// [`is_secret_key`] finds.
const KEY_WORDS: [&str; 12] = [
    "sig", "hmac", "jwt", "otp", "sid", "pass", "oauth", "pin", "passcode", "hash", "ticket",
    "cred",
];
/// What says so wherever it stands in the name.
const KEY_PARTS: [&str; 3] = ["signature", "session", "sessid"];
/// The longest value that is told.
const PLAIN_CHARS: usize = 12;
/// The shortest value that is looked for in the page's text: a shorter one is
/// part of too many words.
const SOUGHT_CHARS: usize = 4;

/// An address as it is told, and what was left out of it.
pub struct Told {
    pub address: String,
    /// The values that were masked, as written and decoded, the longest first.
    masked: Vec<String>,
}

/// The address without a login and a fragment, its values masked.
pub fn told(url: &str) -> Told {
    let page = url.split('#').next().unwrap_or_default();
    let (page, query) = match page.split_once('?') {
        Some((page, query)) => (page, Some(query)),
        None => (page, None),
    };
    let (mut address, mut masked) = (without_login(page), Vec::new());
    if let Some(query) = query {
        let fields: Vec<String> = query.split('&').map(|f| field(f, &mut masked)).collect();
        address = format!("{}?{}", address, fields.join("&"));
    }
    masked.sort_by_key(|value| std::cmp::Reverse(value.chars().count()));
    masked.dedup();
    Told {
        address: mask(&visible(&address)),
        masked,
    }
}

impl Told {
    /// The page's `text` without the values that were masked in its address.
    pub fn taken_out(&self, text: &str) -> String {
        let sought = self.masked.iter();
        let sought: Vec<String> = sought
            .filter(|value| value.chars().count() >= SOUGHT_CHARS)
            .map(|value| regex::escape(value))
            .collect();
        if sought.is_empty() {
            return text.to_string();
        }
        // All at once, so that nothing is looked for in what was put in.
        match Regex::new(&sought.join("|")) {
            Ok(any) => any.replace_all(text, REDACTED).into_owned(),
            Err(_) => REDACTED.to_string(),
        }
    }
}

fn without_login(page: &str) -> String {
    let Some((scheme, rest)) = page.split_once("://") else {
        return page.to_string();
    };
    let end = rest.find('/').unwrap_or(rest.len());
    let (host, path) = rest.split_at(end);
    let host = host.rsplit('@').next().unwrap_or_default();
    format!("{}://{}{}", scheme, host, path)
}

/// One part of the query as it is told. One without a value, also where it
/// ends with `=` signs, is masked whole: what it says may be the key.
fn field(text: &str, masked: &mut Vec<String>) -> String {
    let (name, value) = match text.split_once('=') {
        Some((name, value)) if value.bytes().any(|b| b != b'=') => (Some(name), value),
        _ => (None, text.trim_end_matches('=')),
    };
    let told = name.is_some_and(|name| is_plain(value) && !is_a_key(name));
    if told || value.is_empty() {
        return text.to_string();
    }
    masked.extend([
        value.to_string(),
        decoded(value),
        decoded(&value.replace('+', "%2B")),
    ]);
    match name {
        Some(name) => format!("{}={}", name, REDACTED),
        None => REDACTED.to_string(),
    }
}

/// Whether a value is no key by what it is made of.
fn is_plain(value: &str) -> bool {
    let number = |c: char| c.is_ascii_digit() || "-.:,".contains(c);
    value.len() <= PLAIN_CHARS
        && (value.chars().all(|c| c.is_ascii_alphabetic()) || value.chars().all(number))
}

fn is_a_key(name: &str) -> bool {
    let name = decoded(name);
    let whole = name.trim().to_lowercase();
    is_secret_key(&whole)
        || whole == "code"
        || KEY_PARTS.iter().any(|part| whole.contains(part))
        || words(&name).iter().any(|word| {
            word.ends_with("key")
                || KEY_WORDS.contains(&word.as_str())
                || (word.starts_with("auth") && !word.starts_with("author"))
        })
}

fn decoded(text: &str) -> String {
    let text = text.replace('+', " ");
    let decoded = urlencoding::decode(&text).map(|text| text.into_owned());
    decoded.unwrap_or(text)
}

/// The words of a field's name, in small letters: `X-Api-Key` and `accessKey`
/// have a `key`, `keyword` has none.
fn words(name: &str) -> Vec<String> {
    let (mut words, mut small) = (vec![String::new()], false);
    for c in name.chars() {
        if !c.is_alphabetic() || (small && c.is_uppercase()) {
            words.push(String::new());
        }
        if let (true, Some(word)) = (c.is_alphabetic(), words.last_mut()) {
            word.extend(c.to_lowercase());
        }
        small = c.is_lowercase();
    }
    words
}
