//! The JSON a save arrives as, read the way the web reads it, and the one
//! text every stored part is written as.
//!
//! **Order.** The web's `json.loads` keeps an object's keys in the order the
//! browser wrote them, and a save's rules depend on it: the first sixteen
//! contexts and the first sixteen panes of a context are taken, and the
//! reply lists entries in body order. serde_json's `Map` sorts (this build
//! leaves `preserve_order` off, see `vendor/genai-0.7.1`), so a save is read
//! into [`Node`], whose objects keep their order; a key written twice keeps
//! its first place and its last value, as a Python dict does.
//!
//! **Lone surrogates.** A browser's `JSON.stringify` writes half an emoji cut
//! in a drawing label as `\ud83d`, which the web accepts and stores escaped.
//! serde_json refuses any unpaired surrogate, which would turn the whole save
//! into a 400 that the page treats as final. [`repair_lone_surrogates`]
//! rewrites each unpaired one to `\ufffd` (the same six bytes) before the
//! parse, so the label shows the replacement character a browser draws for
//! the broken half anyway (a recorded deviation: the web keeps the escape).
//!
//! **Count before allocating.** A 1 MiB body can hold about half a million
//! values. The parse counts every value as it builds it and stops at the
//! design's 250,000 (`limits::NODES`), so a body past it never builds the
//! rest (security review m5). The web counts after private names are
//! removed; a browser's setup holds none (the library strips them before it
//! sends), so the two agree on every save /trading makes.
//!
//! **Depth.** serde_json reads at most 127 levels of nesting; a 128th is a
//! parse error and so a 400. The web skips a part deeper than 64 and refuses
//! only at Python's recursion limit; a body 128 to about 1,000 levels deep is
//! a 400 here and a skipped part there (a recorded deviation; the carried page checks depth
//! 64 before it sends).
//!
//! **Canonical text** ([`canonical`]): keys sorted, compact, ASCII only
//! (every character outside space to `~` as `\uXXXX`, lower-case hex,
//! astral characters as a surrogate pair), the text of the web's
//! `json.dumps(sort_keys=True, separators=(",", ":"), ensure_ascii=True)`.
//! Numbers are serde_json's shortest round-trip forms, Python's in most
//! cases (`1e+16`) but not all (`1e-7` where Python writes `1e-07`; `-0`,
//! which no browser writes, is the float `-0.0` where Python reads the
//! integer `0`), harmless because the text is the server's own: the page's
//! fingerprints are its own FNV over its own text. Floats are parsed
//! without serde_json's `float_roundtrip`, so a rare coordinate can be
//! stored one unit in the last place from what the browser sent (a recorded
//! deviation, design review m11).

use serde::de::{DeserializeSeed, Error as _, MapAccess, SeqAccess, Visitor};
use serde::ser::{SerializeMap, SerializeSeq};
use serde::{Serialize, Serializer};
use std::borrow::Cow;
use std::cell::Cell;
use std::collections::HashMap;
use std::fmt;

/// One JSON value, objects in the order written.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Node {
    Null,
    Bool(bool),
    Number(serde_json::Number),
    String(String),
    Array(Vec<Node>),
    Object(Vec<(String, Node)>),
}

/// Why a body could not be read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ParseError {
    /// Not JSON (or not UTF-8, or nested past serde_json's 127 levels).
    Malformed,
    /// More values than the budget allows.
    TooLarge,
}

impl Node {
    /// The member `key` of an object.
    pub(crate) fn get(&self, key: &str) -> Option<&Node> {
        match self {
            Node::Object(entries) => entries.iter().find(|(k, _)| k == key).map(|(_, v)| v),
            _ => None,
        }
    }

    pub(crate) fn as_str(&self) -> Option<&str> {
        match self {
            Node::String(s) => Some(s),
            _ => None,
        }
    }

    pub(crate) fn as_object(&self) -> Option<&[(String, Node)]> {
        match self {
            Node::Object(entries) => Some(entries),
            _ => None,
        }
    }

    pub(crate) fn as_array(&self) -> Option<&[Node]> {
        match self {
            Node::Array(items) => Some(items),
            _ => None,
        }
    }

    pub(crate) fn is_object(&self) -> bool {
        matches!(self, Node::Object(_))
    }

    pub(crate) fn is_array(&self) -> bool {
        matches!(self, Node::Array(_))
    }

    pub(crate) fn is_container(&self) -> bool {
        self.is_object() || self.is_array()
    }

    /// An integer, as Python's `type(x) is int` sees one (never a bool,
    /// never a number written with a fraction or an exponent).
    pub(crate) fn as_int(&self) -> Option<i64> {
        match self {
            Node::Number(n) if !n.is_f64() => n.as_i64(),
            _ => None,
        }
    }

    /// Members or items of a container; 0 for a scalar.
    pub(crate) fn len(&self) -> usize {
        match self {
            Node::Object(entries) => entries.len(),
            Node::Array(items) => items.len(),
            _ => 0,
        }
    }
}

// ------------------------------------------------------------------ reading

/// Each `\uD800`-`\uDFFF` escape that is not half of a valid high-low pair
/// rewritten to `\ufffd`. An escape preceded by a backslash that is itself
/// escaped (`\\ud83d` is a backslash and the text `ud83d`) is left alone.
pub(crate) fn repair_lone_surrogates(bytes: &[u8]) -> Cow<'_, [u8]> {
    let unit_at = |i: usize| -> Option<u16> {
        let digits = bytes.get(i + 2..i + 6)?;
        if bytes.get(i) != Some(&b'\\') || bytes.get(i + 1) != Some(&b'u') {
            return None;
        }
        let text = std::str::from_utf8(digits).ok()?;
        u16::from_str_radix(text, 16).ok()
    };
    let mut out: Option<Vec<u8>> = None;
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] != b'\\' {
            i += 1;
            continue;
        }
        match unit_at(i) {
            Some(0xD800..=0xDBFF) => {
                if matches!(unit_at(i + 6), Some(0xDC00..=0xDFFF)) {
                    i += 12;
                    continue;
                }
                replace(&mut out, bytes, i);
                i += 6;
            }
            Some(0xDC00..=0xDFFF) => {
                replace(&mut out, bytes, i);
                i += 6;
            }
            // Any other escape, `\\` included, is two bytes or a valid \u.
            _ => i += 2,
        }
    }
    match out {
        Some(fixed) => Cow::Owned(fixed),
        None => Cow::Borrowed(bytes),
    }
}

fn replace(out: &mut Option<Vec<u8>>, bytes: &[u8], at: usize) {
    let buf = out.get_or_insert_with(|| bytes.to_vec());
    buf[at..at + 6].copy_from_slice(b"\\ufffd");
}

/// Parse `bytes` as one JSON value, with at most `budget` values in all
/// (the root counts as one). No budget reads stored texts, which a save
/// already held to it.
pub(crate) fn parse(bytes: &[u8], budget: Option<usize>) -> Result<Node, ParseError> {
    let counted = Cell::new(0usize);
    let over = Cell::new(false);
    let seed = Seed {
        counted: &counted,
        limit: budget.unwrap_or(usize::MAX),
        over: &over,
    };
    let mut de = serde_json::Deserializer::from_slice(bytes);
    let parsed = seed.deserialize(&mut de).and_then(|node| {
        de.end()?;
        Ok(node)
    });
    match parsed {
        Ok(node) => Ok(node),
        Err(_) if over.get() => Err(ParseError::TooLarge),
        Err(_) => Err(ParseError::Malformed),
    }
}

/// Parse a canonical text this server stored.
pub(crate) fn parse_stored(text: &str) -> Result<Node, ParseError> {
    parse(text.as_bytes(), None)
}

#[derive(Clone, Copy)]
struct Seed<'a> {
    counted: &'a Cell<usize>,
    limit: usize,
    over: &'a Cell<bool>,
}

impl<'de> DeserializeSeed<'de> for Seed<'_> {
    type Value = Node;

    fn deserialize<D: serde::Deserializer<'de>>(self, d: D) -> Result<Node, D::Error> {
        let n = self.counted.get() + 1;
        self.counted.set(n);
        if n > self.limit {
            self.over.set(true);
            return Err(D::Error::custom("too many values"));
        }
        d.deserialize_any(self)
    }
}

/// Past this many members an object finds a repeated key through an index,
/// so a crafted object of many keys costs linear time.
const INDEX_FROM: usize = 16;

impl<'de> Visitor<'de> for Seed<'_> {
    type Value = Node;

    fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str("a JSON value")
    }

    fn visit_unit<E>(self) -> Result<Node, E> {
        Ok(Node::Null)
    }

    fn visit_bool<E>(self, v: bool) -> Result<Node, E> {
        Ok(Node::Bool(v))
    }

    fn visit_i64<E>(self, v: i64) -> Result<Node, E> {
        Ok(Node::Number(v.into()))
    }

    fn visit_u64<E>(self, v: u64) -> Result<Node, E> {
        Ok(Node::Number(v.into()))
    }

    fn visit_f64<E: serde::de::Error>(self, v: f64) -> Result<Node, E> {
        serde_json::Number::from_f64(v)
            .map(Node::Number)
            .ok_or_else(|| E::custom("non-finite number"))
    }

    fn visit_str<E>(self, v: &str) -> Result<Node, E> {
        Ok(Node::String(v.to_string()))
    }

    fn visit_string<E>(self, v: String) -> Result<Node, E> {
        Ok(Node::String(v))
    }

    fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Node, A::Error> {
        let mut items = Vec::new();
        while let Some(item) = seq.next_element_seed(self)? {
            items.push(item);
        }
        Ok(Node::Array(items))
    }

    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Node, A::Error> {
        let mut entries: Vec<(String, Node)> = Vec::new();
        let mut index: Option<HashMap<String, usize>> = None;
        while let Some(key) = map.next_key::<String>()? {
            let value = map.next_value_seed(self)?;
            let found = match &index {
                Some(ix) => ix.get(&key).copied(),
                None => entries.iter().position(|(k, _)| *k == key),
            };
            match found {
                Some(at) => entries[at].1 = value,
                None => {
                    if let Some(ix) = index.as_mut() {
                        ix.insert(key.clone(), entries.len());
                    }
                    entries.push((key, value));
                    if index.is_none() && entries.len() >= INDEX_FROM {
                        index = Some(
                            entries
                                .iter()
                                .enumerate()
                                .map(|(i, (k, _))| (k.clone(), i))
                                .collect(),
                        );
                    }
                }
            }
        }
        Ok(Node::Object(entries))
    }
}

// ------------------------------------------------------------------ writing

impl Serialize for Node {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        match self {
            Node::Null => s.serialize_unit(),
            Node::Bool(b) => s.serialize_bool(*b),
            Node::Number(n) => n.serialize(s),
            Node::String(t) => s.serialize_str(t),
            Node::Array(items) => {
                let mut seq = s.serialize_seq(Some(items.len()))?;
                for item in items {
                    seq.serialize_element(item)?;
                }
                seq.end()
            }
            Node::Object(entries) => {
                // Sorted by code point, which UTF-8 byte order is.
                let mut sorted: Vec<&(String, Node)> = entries.iter().collect();
                sorted.sort_by(|a, b| a.0.cmp(&b.0));
                let mut map = s.serialize_map(Some(sorted.len()))?;
                for (k, v) in sorted {
                    map.serialize_entry(k, v)?;
                }
                map.end()
            }
        }
    }
}

/// serde_json's compact writer with Python's `ensure_ascii` escapes.
/// serde_json itself escapes `"`, `\` and the controls below space (short
/// forms and `\u00xx`, as Python does); this escapes the rest outside
/// space to `~`.
struct Ascii;

impl serde_json::ser::Formatter for Ascii {
    fn write_string_fragment<W: ?Sized + std::io::Write>(
        &mut self,
        w: &mut W,
        fragment: &str,
    ) -> std::io::Result<()> {
        let mut start = 0;
        for (i, ch) in fragment.char_indices() {
            if (' '..='~').contains(&ch) {
                continue;
            }
            w.write_all(&fragment.as_bytes()[start..i])?;
            let mut units = [0u16; 2];
            for unit in ch.encode_utf16(&mut units) {
                write!(w, "\\u{:04x}", unit)?;
            }
            start = i + ch.len_utf8();
        }
        w.write_all(&fragment.as_bytes()[start..])
    }
}

/// A value as compact ASCII JSON: canonical (sorted) for a [`Node`] or a
/// `serde_json::Value`, field order for a struct. Writing to memory cannot
/// fail and neither type holds a non-finite number, so the fallback never
/// runs; it is logged if it ever does.
pub(crate) fn canonical<T: Serialize + ?Sized>(value: &T) -> String {
    let mut out = Vec::new();
    let mut ser = serde_json::Serializer::with_formatter(&mut out, Ascii);
    if let Err(e) = value.serialize(&mut ser) {
        tracing::error!("A chart setup value could not be written: {}", e);
        return "null".into();
    }
    // Only ASCII was written.
    String::from_utf8(out).unwrap_or_else(|_| "null".into())
}

/// A string as an ASCII JSON literal, quotes included.
pub(crate) fn text(value: &str) -> String {
    canonical(value)
}

#[cfg(test)]
mod tests;
