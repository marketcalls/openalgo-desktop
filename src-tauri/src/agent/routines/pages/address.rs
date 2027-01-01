//! The address of a watched page as everybody but the trader gets it: the
//! bot and its provider, the chat, how a run ended, a log.
//!
//! SECURITY: an address may be its own key. What looks like one is masked
//! wherever it stands ([`mask`]), but a short key has no such look, so the
//! value of every field of the query goes whose name says what it is. The
//! others stay, for they say which page it is. Only the trader's own card and
//! page show the whole address.

use crate::agent::bots::memory::text::mask;
use crate::agent::redact::{is_secret_key, REDACTED};
use crate::agent::reordering::visible;

/// Words of a field's name that say its value is a key, besides what
/// [`is_secret_key`] finds.
const KEY_WORDS: [&str; 7] = ["sig", "hmac", "jwt", "otp", "sid", "pass", "oauth"];
/// What says so wherever it stands in the name.
const KEY_PARTS: [&str; 3] = ["signature", "session", "sessid"];

/// The address without a login and a fragment, its keys masked.
pub fn shown(url: &str) -> String {
    let page = url.split('#').next().unwrap_or_default();
    let (page, query) = match page.split_once('?') {
        Some((page, query)) => (page, Some(query)),
        None => (page, None),
    };
    let mut shown = without_login(page);
    if let Some(query) = query {
        let fields: Vec<String> = query.split('&').map(field).collect();
        shown = format!("{}?{}", shown, fields.join("&"));
    }
    mask(&visible(&shown))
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

fn field(text: &str) -> String {
    match text.split_once('=') {
        Some((name, value)) if !value.is_empty() && (is_a_key(name) || carries_one(value)) => {
            format!("{}={}", name, REDACTED)
        }
        _ => text.to_string(),
    }
}

/// Whether a value is an address, or a list of fields, with a key in it.
fn carries_one(value: &str) -> bool {
    decoded(value)
        .split(['?', '&', ';', '#'])
        .filter_map(|field| field.split_once('='))
        .any(|(name, value)| !value.is_empty() && is_a_key(name))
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
