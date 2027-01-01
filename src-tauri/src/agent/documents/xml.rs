//! One XML part read as a stream.
//!
//! Nothing is expanded: a part that declares a DOCTYPE or an entity is
//! refused, which Office never writes, and a reference to an entity that is
//! not one of XML's own five is damage. What an XML parser on the web
//! refuses is refused here too: text outside the root, a second root, a
//! part that ends early, a character XML does not know.

use super::archive::{refusal_in, Part};
use super::{Halt, Refusal};
use quick_xml::escape::resolve_predefined_entity;
use quick_xml::events::{BytesRef, BytesStart, Event};
use quick_xml::XmlVersion;
use std::borrow::Cow;

/// Attributes one element may have; Word's own root has about forty.
const MOST_ATTRIBUTES: usize = 256;

/// An element's attributes by local name: `r:id` arrives as `id`.
pub(super) type Attributes<'e> = [(&'e str, Cow<'e, str>)];

/// What a part is read by. Elements arrive by local name: `w:p` as `p`.
pub(super) trait Reader {
    /// An element opened.
    fn start(&mut self, _name: &str, _attributes: &Attributes<'_>) -> Result<(), Halt> {
        Ok(())
    }

    /// An element closed.
    fn end(&mut self, _name: &str) -> Result<(), Halt> {
        Ok(())
    }

    /// Text inside the element open now; it may come in several pieces.
    fn text(&mut self, _text: &str) -> Result<(), Halt> {
        Ok(())
    }
}

pub(super) fn attribute<'a>(attributes: &'a Attributes<'_>, name: &str) -> Option<&'a str> {
    attributes
        .iter()
        .rev()
        .find(|(key, _)| *key == name)
        .map(|(_, value)| value.as_ref())
}

/// Feed `part` to `reader` until its end or until the reader has enough.
/// `deepest` is how many elements may be open at once.
pub(super) fn parse(
    part: Part<'_>,
    deepest: usize,
    reader: &mut dyn Reader,
) -> Result<(), Refusal> {
    let walk = Walk {
        reader,
        open: 0,
        deepest,
        begun: false,
    };
    match walk.through(part) {
        Ok(()) | Err(Halt::Enough) => Ok(()),
        Err(Halt::Refused(refusal)) => Err(refusal),
    }
}

struct Walk<'r> {
    reader: &'r mut dyn Reader,
    /// Elements open now.
    open: usize,
    deepest: usize,
    /// The root was seen.
    begun: bool,
}

impl Walk<'_> {
    fn through(mut self, part: Part<'_>) -> Result<(), Halt> {
        let mut xml = quick_xml::Reader::from_reader(part);
        let mut held = Vec::new();
        loop {
            held.clear();
            match xml.read_event_into(&mut held).map_err(|e| unread(&e))? {
                Event::Start(tag) => self.start(&tag)?,
                Event::End(tag) => self.end(tag.local_name().into_inner())?,
                Event::Empty(tag) => {
                    self.start(&tag)?;
                    self.end(tag.local_name().into_inner())?;
                }
                Event::Text(text) => self.text(&text.xml10_content())?,
                Event::CData(text) => self.text(&text.xml10_content())?,
                Event::GeneralRef(named) => self.text(&character(&named)?)?,
                Event::DocType(_) => return Err(Refusal::Declaration.into()),
                Event::Comment(_) | Event::Decl(_) | Event::PI(_) => {}
                Event::Eof if self.begun && self.open == 0 => return Ok(()),
                Event::Eof => return Err(Refusal::Damaged.into()),
            }
        }
    }

    fn start(&mut self, tag: &BytesStart<'_>) -> Result<(), Halt> {
        if self.begun && self.open == 0 {
            return Err(Refusal::Damaged.into());
        }
        self.begun = true;
        self.open += 1;
        if self.open > self.deepest {
            return Err(Refusal::TooIntricate.into());
        }
        let attributes = attributes_of(tag)?;
        self.reader
            .start(tag.local_name().into_inner(), &attributes)
    }

    fn end(&mut self, name: &str) -> Result<(), Halt> {
        self.open = self.open.saturating_sub(1);
        self.reader.end(name)
    }

    fn text(&mut self, text: &str) -> Result<(), Halt> {
        if text.chars().any(unknown_to_xml) {
            return Err(Refusal::Damaged.into());
        }
        if self.open > 0 {
            return self.reader.text(text);
        }
        if text.trim().is_empty() {
            return Ok(());
        }
        Err(Refusal::Damaged.into())
    }
}

fn attributes_of<'t>(tag: &'t BytesStart<'_>) -> Result<Vec<(&'t str, Cow<'t, str>)>, Refusal> {
    let mut all = tag.attributes();
    // Looking for a repeated name costs the square of their number.
    all.with_checks(false);
    let mut read = Vec::new();
    for attribute in all {
        let attribute = attribute.map_err(|_| Refusal::Damaged)?;
        if read.len() == MOST_ATTRIBUTES {
            return Err(Refusal::TooIntricate);
        }
        // `xmlns:r` names a prefix, not an attribute `r`.
        if attribute.key.into_inner().starts_with("xmlns") {
            continue;
        }
        let value = attribute
            .normalized_value(XmlVersion::Implicit1_0)
            .map_err(|_| Refusal::Damaged)?;
        read.push((attribute.key.local_name().into_inner(), value));
    }
    Ok(read)
}

/// `&amp;` and `&#8377;`, the only references there are without a DOCTYPE.
fn character(named: &BytesRef<'_>) -> Result<String, Refusal> {
    match named.resolve_char_ref() {
        Ok(Some(c)) => Ok(c.to_string()),
        Ok(None) => resolve_predefined_entity(named)
            .map(str::to_string)
            .ok_or(Refusal::Damaged),
        Err(_) => Err(Refusal::Damaged),
    }
}

fn unknown_to_xml(c: char) -> bool {
    matches!(
        c,
        '\0'..='\u{8}' | '\u{b}' | '\u{c}' | '\u{e}'..='\u{1f}' | '\u{fffe}' | '\u{ffff}'
    )
}

fn unread(error: &quick_xml::Error) -> Refusal {
    match error {
        quick_xml::Error::Io(cause) => refusal_in(cause),
        quick_xml::Error::Encoding(_) => Refusal::NotUtf8,
        _ => Refusal::Damaged,
    }
}
