//! The images, videos and sound an answer of a connector carries, and the
//! addresses it names (the web's `services/agent/media_found.py`). Reads the
//! answer and nothing else: no network, no file.
//!
//! What the server marks as media ([`in_answer`]) is shown by itself. An
//! address in the answer's text ([`links_in_answer`]) is not: a schema, a
//! search result or a history names samples and thumbnails beside the real
//! output, and nothing in the text says which is which. Those are only
//! recorded, for the Agent to choose from ([`super::links`]).
//!
//! - Only a connector's answer is read, never what the model writes.
//! - An address the call itself sent is not taken back: a server may echo its
//!   arguments, and those are the model's words.
//! - https only, and only the types listed here. No SVG, which can carry a
//!   script.

use base64::Engine;
use regex::Regex;
use serde_json::{Map, Value};
use std::collections::HashSet;
use std::sync::LazyLock;
use url::Url;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Image,
    Video,
    Audio,
}

impl Kind {
    pub fn as_str(self) -> &'static str {
        match self {
            Kind::Image => "image",
            Kind::Video => "video",
            Kind::Audio => "audio",
        }
    }

    /// As it is called in a sentence.
    pub fn noun(self) -> &'static str {
        match self {
            Kind::Audio => "audio clip",
            other => other.as_str(),
        }
    }
}

/// A type OpenAlgo keeps and shows.
#[derive(Debug, PartialEq, Eq)]
pub struct MediaType {
    pub mime: &'static str,
    pub kind: Kind,
    /// The ending a kept file gets, without its dot.
    pub ending: &'static str,
}

const fn of(mime: &'static str, kind: Kind, ending: &'static str) -> MediaType {
    MediaType { mime, kind, ending }
}

static TYPES: [MediaType; 10] = [
    of("image/png", Kind::Image, "png"),
    of("image/jpeg", Kind::Image, "jpg"),
    of("image/webp", Kind::Image, "webp"),
    of("image/gif", Kind::Image, "gif"),
    of("video/mp4", Kind::Video, "mp4"),
    of("video/webm", Kind::Video, "webm"),
    of("video/quicktime", Kind::Video, "mov"),
    of("audio/mpeg", Kind::Audio, "mp3"),
    of("audio/wav", Kind::Audio, "wav"),
    of("audio/ogg", Kind::Audio, "ogg"),
];

/// Other spellings servers send for the same types.
const ALIASES: [(&str, &str); 6] = [
    ("image/jpg", "image/jpeg"),
    ("image/pjpeg", "image/jpeg"),
    ("audio/mp3", "audio/mpeg"),
    ("audio/x-wav", "audio/wav"),
    ("audio/wave", "audio/wav"),
    ("audio/vnd.wave", "audio/wav"),
];

/// The endings an address is taken for when no type is declared for it. A
/// sound's is not among them, as on the web.
const ENDINGS: [(&str, &str); 8] = [
    (".png", "image/png"),
    (".jpg", "image/jpeg"),
    (".jpeg", "image/jpeg"),
    (".webp", "image/webp"),
    (".gif", "image/gif"),
    (".mp4", "video/mp4"),
    (".webm", "video/webm"),
    (".mov", "video/quicktime"),
];

/// Most items one answer shows, and most addresses its text adds to the
/// chat's record.
pub const MAX_PER_ANSWER: usize = 8;
pub const MAX_LINKS_PER_ANSWER: usize = 32;
/// The longest address that is used or recorded.
const MAX_ADDRESS: usize = 2048;
/// Strings looked through inside `structuredContent`, and how deep.
const MAX_STRINGS: usize = 5000;
const MAX_DEPTH: usize = 8;
/// Characters of an item's description.
const MAX_ALT_CHARS: usize = 200;

/// Where an item is.
#[derive(Clone, PartialEq, Eq)]
pub enum Source {
    /// Its https address, exactly as the answer wrote it.
    Address(String),
    /// The decoded bytes of a base64 block.
    Bytes(Vec<u8>),
}

/// An item found in an answer, not yet fetched or kept.
#[derive(Clone, PartialEq, Eq)]
pub struct Found {
    /// What the answer declared, or what its address ends in. What arrives
    /// has to be of the same kind.
    pub media: &'static MediaType,
    pub source: Source,
}

impl Found {
    pub fn address(&self) -> Option<&str> {
        match &self.source {
            Source::Address(address) => Some(address),
            Source::Bytes(_) => None,
        }
    }
}

/// Never the address, whose query may be a key, and not the bytes.
impl std::fmt::Debug for Found {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let from = match &self.source {
            Source::Address(_) => "an address",
            Source::Bytes(_) => "bytes",
        };
        write!(f, "Found({}, {})", self.media.mime, from)
    }
}

/// A type by its exact name.
pub fn by_name(mime: &str) -> Option<&'static MediaType> {
    TYPES.iter().find(|t| t.mime == mime)
}

/// A declared type (`mimeType`, `Content-Type`), parameters allowed, when it
/// is one that is kept.
pub fn media_type(declared: &str) -> Option<&'static MediaType> {
    let bare = declared.split(';').next().unwrap_or_default();
    let bare = bare.trim().to_ascii_lowercase();
    let alias = ALIASES.iter().find(|(name, _)| *name == bare);
    by_name(alias.map_or(bare.as_str(), |(_, mime)| mime))
}

/// An https address with no login in it, read.
fn https(address: &str) -> Option<Url> {
    if address.len() > MAX_ADDRESS {
        return None;
    }
    let url = Url::parse(address).ok()?;
    let plain = url.username().is_empty() && url.password().is_none();
    (url.scheme() == "https" && url.host().is_some() && plain).then_some(url)
}

/// Which file an address means, whatever its query.
fn identity(url: &Url) -> String {
    format!("{}{}", url.origin().ascii_serialization(), url.path())
}

fn by_ending(url: &Url) -> Option<&'static MediaType> {
    let path = url.path().to_ascii_lowercase();
    let (_, mime) = ENDINGS.iter().find(|(end, _)| path.ends_with(end))?;
    by_name(mime)
}

/// The https addresses a text names, as it writes them.
fn addresses_in(text: &str) -> Vec<(String, Url)> {
    static ADDRESS: LazyLock<Option<Regex>> =
        LazyLock::new(|| Regex::new(r#"https://[^\s"'<>\\^`{|}\[\]()]+"#).ok());
    let Some(pattern) = ADDRESS.as_ref() else {
        return Vec::new();
    };
    let text = text.replace("\\/", "/");
    pattern
        .find_iter(&text)
        .filter_map(|found| {
            let address = found
                .as_str()
                .trim_end_matches(['.', ',', ';', ':', '!', '?', '*', '_', '~']);
            Some((address.to_string(), https(address)?))
        })
        .collect()
}

/// Every string in a value, at most [`MAX_STRINGS`] of them.
fn strings<'a>(value: &'a Value, depth: usize, found: &mut Vec<&'a str>) {
    if found.len() >= MAX_STRINGS {
        return;
    }
    match value {
        Value::String(text) => found.push(text),
        Value::Object(items) if depth < MAX_DEPTH => {
            items.values().for_each(|v| strings(v, depth + 1, found));
        }
        Value::Array(items) if depth < MAX_DEPTH => {
            items.iter().for_each(|v| strings(v, depth + 1, found));
        }
        _ => {}
    }
}

fn text_of<'a>(item: &'a Map<String, Value>, name: &str) -> Option<&'a str> {
    item.get(name).and_then(Value::as_str)
}

fn block(declared: Option<&str>, data: Option<&str>) -> Option<Found> {
    let media = media_type(declared?)?;
    let encoded: String = data?.split_whitespace().collect();
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(encoded)
        .ok()?;
    (!bytes.is_empty()).then_some(Found {
        media,
        source: Source::Bytes(bytes),
    })
}

/// A resource or a link to one: its declared type, else its ending. One that
/// says both and means two kinds is not taken.
fn linked(address: Option<&str>, declared: Option<&str>) -> Option<Found> {
    let address = address?;
    let url = https(address)?;
    let (by_type, by_end) = (declared.and_then(media_type), by_ending(&url));
    if let (Some(a), Some(b)) = (by_type, by_end) {
        if a.kind != b.kind {
            return None;
        }
    }
    Some(Found {
        media: by_type.or(by_end)?,
        source: Source::Address(address.to_string()),
    })
}

/// The media one content item is, by its MCP type.
fn marked(item: &Map<String, Value>) -> Option<Found> {
    let declared = text_of(item, "mimeType");
    match text_of(item, "type")? {
        "image" => block(declared, text_of(item, "data")).filter(|f| f.media.kind == Kind::Image),
        "audio" => block(declared, text_of(item, "data")).filter(|f| f.media.kind == Kind::Audio),
        "resource" => {
            let resource = item.get("resource")?.as_object()?;
            let declared = text_of(resource, "mimeType");
            match resource.get("blob") {
                Some(blob) if !blob.is_null() => block(declared, blob.as_str()),
                _ => linked(text_of(resource, "uri"), declared),
            }
        }
        "resource_link" => linked(text_of(item, "uri"), declared),
        _ => None,
    }
}

fn items(content: Option<&Value>) -> impl Iterator<Item = &Map<String, Value>> {
    let items = content.and_then(Value::as_array).into_iter().flatten();
    items.filter_map(Value::as_object)
}

/// What the call's arguments name by address.
fn sent(arguments: &Map<String, Value>) -> HashSet<String> {
    let said = Value::Object(arguments.clone());
    let mut all = Vec::new();
    strings(&said, 0, &mut all);
    let whole = said.to_string();
    all.push(&whole);
    let named = all.into_iter().flat_map(addresses_in);
    named.map(|(_, url)| identity(&url)).collect()
}

/// Each address and each block once, none the call sent, at most `most`.
fn first(
    found: impl Iterator<Item = Found>,
    arguments: &Map<String, Value>,
    most: usize,
) -> Vec<Found> {
    let sent = sent(arguments);
    let mut kept: Vec<Found> = Vec::new();
    for one in found {
        let echoed = one
            .address()
            .and_then(https)
            .is_some_and(|url| sent.contains(&identity(&url)));
        if echoed || kept.iter().any(|k| k.source == one.source) {
            continue;
        }
        kept.push(one);
        if kept.len() >= most {
            break;
        }
    }
    kept
}

/// The media an answer marks as media, in its order.
pub fn in_answer(content: Option<&Value>, arguments: &Map<String, Value>) -> Vec<Found> {
    first(items(content).filter_map(marked), arguments, MAX_PER_ANSWER)
}

/// The media addresses an answer names in its text, in its resources' text
/// and in `structured`. Never shown by themselves.
pub fn links_in_answer(
    content: Option<&Value>,
    structured: Option<&Value>,
    arguments: &Map<String, Value>,
) -> Vec<Found> {
    let mut texts: Vec<&str> = items(content)
        .filter_map(|item| match text_of(item, "type")? {
            "text" => text_of(item, "text"),
            "resource" => text_of(item.get("resource")?.as_object()?, "text"),
            _ => None,
        })
        .collect();
    let mut inside = Vec::new();
    if let Some(structured) = structured {
        strings(structured, 0, &mut inside);
    }
    texts.append(&mut inside);
    let named = texts.into_iter().flat_map(addresses_in);
    let named = named.filter_map(|(address, url)| {
        Some(Found {
            media: by_ending(&url)?,
            source: Source::Address(address),
        })
    });
    first(named, arguments, MAX_LINKS_PER_ANSWER)
}

/// The first `prompt` inside the arguments that says something.
fn prompt(value: &Value, depth: usize) -> Option<&str> {
    if depth > 4 {
        return None;
    }
    match value {
        Value::Object(items) => {
            let here = text_of(items, "prompt").filter(|p| !p.trim().is_empty());
            here.or_else(|| items.values().find_map(|v| prompt(v, depth + 1)))
        }
        Value::Array(items) => items.iter().find_map(|v| prompt(v, depth + 1)),
        _ => None,
    }
}

/// `text` on one line, at most [`MAX_ALT_CHARS`] characters of it, and
/// nothing in it that cannot be seen.
pub fn one_line(text: &str) -> String {
    crate::agent::mcp::server_info::plain(text, MAX_ALT_CHARS)
}

/// What an item shows as its description: what the call asked for, else what
/// it is and where it came from.
pub fn alt_text(arguments: &Map<String, Value>, kind: Kind, from: &str) -> String {
    let arguments = Value::Object(arguments.clone());
    let asked = prompt(&arguments, 0).map(one_line).unwrap_or_default();
    if !asked.is_empty() {
        return asked;
    }
    let what = match kind {
        Kind::Image => "Image",
        Kind::Video => "Video",
        Kind::Audio => "Audio",
    };
    format!("{} from {}", what, from)
}

/// The type a file's first bytes show, when it is one that is kept.
pub fn sniffed(head: &[u8]) -> Option<&'static MediaType> {
    let at = |from: usize, tag: &[u8]| head.get(from..from + tag.len()) == Some(tag);
    by_name(if at(0, b"\x89PNG\r\n\x1a\n") {
        "image/png"
    } else if at(0, b"\xff\xd8\xff") {
        "image/jpeg"
    } else if at(0, b"GIF87a") || at(0, b"GIF89a") {
        "image/gif"
    } else if at(0, b"RIFF") && at(8, b"WEBP") {
        "image/webp"
    } else if at(4, b"ftypqt  ") {
        "video/quicktime"
    } else if at(4, b"ftyp") && head.len() >= 12 {
        "video/mp4"
    } else if at(0, b"\x1a\x45\xdf\xa3") {
        "video/webm"
    } else if at(0, b"RIFF") && at(8, b"WAVE") {
        "audio/wav"
    } else if at(0, b"OggS") {
        "audio/ogg"
    } else if at(0, b"ID3") || matches!(head, [0xff, second, ..] if second & 0xe0 == 0xe0) {
        "audio/mpeg"
    } else {
        return None;
    })
}

/// Whether a file that begins with `head` is what it was declared to be. The
/// two containers of the MP4 family are told apart by nobody reliably.
pub fn is_what_it_says(head: &[u8], declared: &MediaType) -> bool {
    let family = |mime: &str| matches!(mime, "video/mp4" | "video/quicktime");
    sniffed(head).is_some_and(|shown| {
        shown.mime == declared.mime || (family(shown.mime) && family(declared.mime))
    })
}
