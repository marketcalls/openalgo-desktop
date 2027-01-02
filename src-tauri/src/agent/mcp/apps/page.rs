//! A connector's page as its server sends it, and what one call of its tool
//! gives it (the web's `read_view` and `view_data` in `mcp/apps.py`). Nothing
//! here asks the server: `client::pages` does.

use super::{ui, APP_MIME};
use crate::agent::redact::mask;
use base64::Engine;
use serde_json::{json, Map, Value};

/// The most bytes of a page.
pub const MAX_HTML_BYTES: usize = 1_500_000;
/// The most bytes of a call's input and result together.
pub const MAX_CALL_BYTES: usize = 900 * 1024;
/// The most hosts a page may name in each of its two lists, and how much of
/// each and of how many is read at all.
pub const MAX_DOMAINS: usize = 64;
const MAX_DOMAIN_CHARS: usize = 253;

/// Why there is no page to show.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Unreadable {
    /// The server sent none.
    Unavailable,
    TooLarge,
}

/// A page as its server sent it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Page {
    pub uri: String,
    pub html: String,
    /// What it says about itself, where it says anything.
    pub declared: Option<Declared>,
}

/// What a page says it reaches, unchecked, and how it is framed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Declared {
    /// The hosts it talks to.
    pub connect: Vec<String>,
    /// The hosts it loads from.
    pub resources: Vec<String>,
    /// It wants a border round it.
    pub border: bool,
}

impl Default for Declared {
    fn default() -> Declared {
        Declared {
            connect: Vec::new(),
            resources: Vec::new(),
            border: true,
        }
    }
}

impl Declared {
    /// What an item of a `resources/read` or `resources/list` answer declares;
    /// none when it says nothing.
    fn of(item: &Map<String, Value>) -> Option<Declared> {
        let ui = ui(item).filter(|ui| !ui.is_empty())?;
        let domains = |name: &str| -> Vec<String> {
            let listed = ui.get("csp").and_then(|csp| csp.get(name)?.as_array());
            let named = listed.into_iter().flatten().take(MAX_DOMAINS * 2);
            let named = named.filter_map(Value::as_str);
            named
                .map(|host| host.trim().chars().take(MAX_DOMAIN_CHARS).collect())
                .collect()
        };
        Some(Declared {
            connect: domains("connectDomains"),
            resources: domains("resourceDomains"),
            border: ui.get("prefersBorder") != Some(&Value::Bool(false)),
        })
    }
}

/// The page at `uri` in a `resources/read` answer: the item of that address,
/// else the first.
pub fn read(answer: &Value, uri: &str) -> Result<Page, Unreadable> {
    let items = answer.get("contents").and_then(Value::as_array);
    let mut items = items.into_iter().flatten().filter_map(Value::as_object);
    let first = items.clone().next();
    let named = items.find(|item| item.get("uri").is_some_and(|is| is == uri));
    let item = named.or(first).ok_or(Unreadable::Unavailable)?;
    if item.get("mimeType").is_none_or(|mime| mime != APP_MIME) {
        return Err(Unreadable::Unavailable);
    }
    Ok(Page {
        uri: uri.to_string(),
        html: html(item)?,
        declared: Declared::of(item),
    })
}

/// What the entry of `uri` in a `resources/list` answer declares.
pub fn listed(answer: &Value, uri: &str) -> Option<Declared> {
    let items = answer.get("resources").and_then(Value::as_array);
    let mut items = items.into_iter().flatten().filter_map(Value::as_object);
    Declared::of(items.find(|item| item.get("uri").is_some_and(|is| is == uri))?)
}

fn html(item: &Map<String, Value>) -> Result<String, Unreadable> {
    if let Some(text) = item.get("text").and_then(Value::as_str) {
        return match text.len() <= MAX_HTML_BYTES {
            true => Ok(text.to_string()),
            false => Err(Unreadable::TooLarge),
        };
    }
    let blob = item.get("blob").and_then(Value::as_str);
    let blob = blob.ok_or(Unreadable::Unavailable)?;
    // Base64 is four characters for three bytes.
    if blob.len() > MAX_HTML_BYTES.div_ceil(3) * 4 {
        return Err(Unreadable::TooLarge);
    }
    let bytes = base64::engine::general_purpose::STANDARD.decode(blob);
    let html = bytes.ok().and_then(|bytes| String::from_utf8(bytes).ok());
    let html = html.ok_or(Unreadable::Unavailable)?;
    match html.len() <= MAX_HTML_BYTES {
        true => Ok(html),
        false => Err(Unreadable::TooLarge),
    }
}

/// What one call of its tool gives a page, as `{"input", "result"}` with
/// every secret hidden; none when it cannot fit. Past [`MAX_CALL_BYTES`] the
/// `structuredContent` goes first, then every block that is not text.
///
/// SECURITY: masked before it is kept or sent. The model is told the same
/// answer with the connector's header values hidden; what stays on the disk
/// hides everything shaped like a key as well, as the stored answer does.
pub fn call_data(arguments: &Map<String, Value>, result: &Map<String, Value>) -> Option<Value> {
    let blocks = result.get("content").and_then(Value::as_array);
    let blocks: Vec<Value> = blocks.into_iter().flatten().map(masked_block).collect();
    let mut kept = Map::from_iter([("content".to_string(), Value::Array(blocks))]);
    for field in ["structuredContent", "_meta"] {
        let sent = result.get(field);
        if let Some(sent) = sent.filter(|v| field != "_meta" || v.is_object()) {
            kept.insert(field.into(), mask(sent));
        }
    }
    let mut data = json!({"input": mask(&Value::Object(arguments.clone())), "result": kept});
    let fits = |data: &Value| data.to_string().len() <= MAX_CALL_BYTES;
    if fits(&data) {
        return Some(data);
    }
    let result = data.get_mut("result")?.as_object_mut()?;
    result.remove("structuredContent");
    if fits(&data) {
        return Some(data);
    }
    let blocks = data.get_mut("result")?.get_mut("content")?.as_array_mut()?;
    blocks.retain(|block| block.get("type").is_some_and(|t| t == "text"));
    fits(&data).then_some(data)
}

/// A block of an answer, masked. The bytes of an image or of sound are no
/// text to look for a key in, and would be spoilt.
fn masked_block(block: &Value) -> Value {
    let mut masked = mask(block);
    let place = match block.get("type").and_then(Value::as_str) {
        Some("image" | "audio") => "/data",
        Some("resource") => "/resource/blob",
        _ => return masked,
    };
    if let (Some(bytes), Some(to)) = (block.pointer(place), masked.pointer_mut(place)) {
        if bytes.is_string() {
            *to = bytes.clone();
        }
    }
    masked
}
