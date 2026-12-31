//! What a connector's server says about itself, cleaned for the settings
//! page (the web's `services/agent/mcp/server_info.py`).
//!
//! A server's `initialize` answer may name it in `serverInfo`, and a tool may
//! carry a `title`. All of it is third-party text: the page shows it as
//! plain text and never as markup.
//!
//! - Text is one short line: control and direction-override characters go,
//!   white space collapses, each field is capped.
//! - A website is kept only as an `http` or `https` address with a host and
//!   no user name or password.
//! - An icon is kept only as a `data:` URI of a PNG, JPEG or WebP whose bytes
//!   are that type, at most [`MAX_ICON_BYTES`]. An icon's address is never
//!   fetched: fetching it would tell the server where the trader is.
//! - The `instructions` an answer may carry are not read at all.

use base64::{engine::general_purpose::STANDARD, Engine};
use serde_json::{Map, Value};

pub const MAX_ICON_BYTES: usize = 32 * 1024;
const MAX_NAME_CHARS: usize = 100;
const MAX_VERSION_CHARS: usize = 40;
const MAX_DESCRIPTION_CHARS: usize = 400;
const MAX_URL_CHARS: usize = 300;
const MAX_TOOL_TITLE_CHARS: usize = 80;
/// The most icons looked at for one that may be shown.
const MAX_ICONS: usize = 8;

/// A character that hides or reorders text: controls, zero-width marks,
/// direction marks and overrides, the byte order mark.
fn is_unsafe(c: char) -> bool {
    c.is_control()
        || matches!(c, '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}' | '\u{feff}')
}

/// `text` as one line of plain text of at most `limit` characters.
pub fn plain(text: &str, limit: usize) -> String {
    let spaced: String = text
        .chars()
        .map(|c| if is_unsafe(c) { ' ' } else { c })
        .collect();
    let line = spaced.split_whitespace().collect::<Vec<_>>().join(" ");
    let capped: String = line.chars().take(limit).collect();
    capped.trim_end().to_string()
}

/// A website address that may be linked, else nothing.
fn website(raw: &str) -> String {
    let text = plain(raw, MAX_URL_CHARS);
    let linkable = text == raw.trim()
        && !text.contains('@')
        && url::Url::parse(&text)
            .is_ok_and(|u| matches!(u.scheme(), "http" | "https") && u.host_str().is_some());
    if linkable {
        text
    } else {
        String::new()
    }
}

/// The host a kept website names, shown beside its link.
pub fn website_host(address: &str) -> Option<String> {
    let parsed = url::Url::parse(address).ok()?;
    parsed.host_str().map(str::to_string)
}

/// The kind and bytes of an inline image that may be shown.
fn inline_image(source: &str) -> Option<(&'static str, Vec<u8>)> {
    if source.len() > MAX_ICON_BYTES * 2 {
        return None;
    }
    let (kind, encoded) = source
        .trim()
        .strip_prefix("data:")?
        .split_once(";base64,")?;
    let encoded: String = encoded.split_whitespace().collect();
    let data = STANDARD.decode(encoded).ok()?;
    if data.is_empty() || data.len() > MAX_ICON_BYTES {
        return None;
    }
    let kind = match kind {
        "image/png" if data.starts_with(b"\x89PNG\r\n\x1a\n") => "image/png",
        "image/jpeg" if data.starts_with(b"\xff\xd8\xff") => "image/jpeg",
        "image/webp" if data.starts_with(b"RIFF") && data.get(8..12) == Some(b"WEBP") => {
            "image/webp"
        }
        _ => return None,
    };
    Some((kind, data))
}

/// The first icon listed that may be shown, as a `data:` URI.
fn icon(raw: Option<&Value>) -> String {
    raw.and_then(Value::as_array)
        .into_iter()
        .flatten()
        .take(MAX_ICONS)
        .filter_map(|entry| inline_image(entry.get("src")?.as_str()?))
        .map(|(kind, data)| format!("data:{};base64,{}", kind, STANDARD.encode(data)))
        .next()
        .unwrap_or_default()
}

/// The fields of a `serverInfo` that may be shown: any of `name`, `title`,
/// `version`, `website_url`, `description` and `icon`. A field that is
/// missing or unsafe is left out.
pub fn clean(raw: Option<&Value>) -> Map<String, Value> {
    let text = |key: &str| raw.and_then(|i| i.get(key)).and_then(Value::as_str);
    let line = |key: &str, limit: usize| text(key).map_or_else(String::new, |t| plain(t, limit));
    [
        ("name", line("name", MAX_NAME_CHARS)),
        ("title", line("title", MAX_NAME_CHARS)),
        ("version", line("version", MAX_VERSION_CHARS)),
        (
            "website_url",
            text("websiteUrl").map_or_else(String::new, website),
        ),
        ("description", line("description", MAX_DESCRIPTION_CHARS)),
        ("icon", icon(raw.and_then(|i| i.get("icons")))),
    ]
    .into_iter()
    .filter(|(_, value)| !value.is_empty())
    .map(|(key, value)| (key.to_string(), Value::String(value)))
    .collect()
}

/// A kept icon's kind and bytes, checked again.
pub fn icon_of(info: &Map<String, Value>) -> Option<(&'static str, Vec<u8>)> {
    inline_image(info.get("icon")?.as_str()?)
}

/// A tool's display title: its own, else its annotations'; empty without
/// one.
pub fn tool_title(tool: &Map<String, Value>) -> String {
    let own = tool.get("title").and_then(Value::as_str);
    let noted = || tool.get("annotations")?.get("title")?.as_str();
    own.map(|t| plain(t, MAX_TOOL_TITLE_CHARS))
        .filter(|t| !t.is_empty())
        .or_else(|| noted().map(|t| plain(t, MAX_TOOL_TITLE_CHARS)))
        .unwrap_or_default()
}
