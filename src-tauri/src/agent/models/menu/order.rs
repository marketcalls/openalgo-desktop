//! The order a vendor's models are offered in (the web's `_listing_order`):
//! the catalogue lists them in none a trader can use.

use std::cmp::Reverse;

/// What a name holds that is not for a conversation, or not for long.
const SPECIAL: &[&str] = &[
    "audio",
    "realtime",
    "search",
    "transcribe",
    "tts",
    "image",
    "embed",
    "moderation",
    "guard",
    "computer-use",
    "robotics",
    "customtools",
    "preview",
    "-exp",
    "instruct",
];

/// One part of a name. A newer version comes first, a name that ends before
/// one that goes on in letters: gpt-5-2, gpt-5-1, gpt-5, gpt-5-mini, gpt-4.1.
#[derive(Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Part {
    Version(Reverse<u64>),
    End,
    Word(String),
}

/// A vendor's `-latest` names first, then its general models, the newest
/// first, then the dated ones and those for a special use.
pub(super) fn key(label: &str) -> (u8, Vec<Part>) {
    (shelf(label), newest_first(label))
}

fn shelf(label: &str) -> u8 {
    if label.starts_with("ft:") || is_dated(label) || SPECIAL.iter().any(|s| label.contains(s)) {
        2
    } else if label.ends_with("-latest") {
        0
    } else {
        1
    }
}

/// A name that ends in a date: `-2024-11-20`, `-20241022`, `-0613`, `-09-2025`.
fn is_dated(label: &str) -> bool {
    let digits = |part: &str| {
        part.bytes()
            .all(|b| b.is_ascii_digit())
            .then_some(part.len())
    };
    let parts: Vec<&str> = label.split('-').collect();
    let (_, tail) = parts.split_at(1);
    let sizes: Vec<Option<usize>> = tail.iter().map(|p| digits(p)).collect();
    sizes.ends_with(&[Some(4), Some(2), Some(2)])
        || sizes.ends_with(&[Some(8)])
        || sizes.ends_with(&[Some(4)])
}

fn newest_first(label: &str) -> Vec<Part> {
    let mut parts = Vec::new();
    let text = label.to_ascii_lowercase();
    let mut rest = text.as_str();
    while let Some(first) = rest.chars().next() {
        let same = |c: char| {
            if first.is_ascii_digit() {
                c.is_ascii_digit()
            } else {
                c.is_ascii_lowercase()
            }
        };
        let end = rest.find(|c: char| !same(c)).unwrap_or(rest.len());
        let (part, after) = rest.split_at(end.max(first.len_utf8()));
        if first.is_ascii_digit() {
            parts.push(Part::Version(Reverse(part.parse().unwrap_or(u64::MAX))));
        } else if first.is_ascii_lowercase() {
            parts.push(Part::Word(part.to_string()));
        }
        rest = after;
    }
    parts.push(Part::End);
    parts
}
