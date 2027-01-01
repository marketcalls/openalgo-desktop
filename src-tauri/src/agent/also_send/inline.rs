//! One line of the Agent's markdown in a chat app's own marks (the inline
//! half of the web's `services/agent/chat_markdown.py`).
//!
//! The web does it with one regular expression that looks back and repeats
//! what it matched, which the `regex` crate has not; here each mark is looked
//! for at each place in the web's order, and the first that fits is taken.

/// The marks a chat app draws bold, italic, struck-through and code text
/// with. An empty mark draws nothing: the words are shown as they are.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Markup {
    bold: &'static str,
    italic: &'static str,
    strike: &'static str,
    code: &'static str,
    /// What opens and closes a monospace block; empty where there is none.
    pub(super) fence: &'static str,
    /// Its fences stand on lines of their own.
    pub(super) fence_alone: bool,
}

/// Slack's own formatting, which WhatsApp shares.
pub const SLACK: Markup = Markup {
    bold: "*",
    italic: "_",
    strike: "~",
    code: "`",
    fence: "```",
    fence_alone: false,
};
/// Discord reads words right after an opening fence as the block's language.
pub const DISCORD: Markup = Markup {
    bold: "**",
    italic: "_",
    strike: "~~",
    code: "`",
    fence: "```",
    fence_alone: true,
};
pub const PLAIN: Markup = Markup {
    bold: "",
    italic: "",
    strike: "",
    code: "",
    fence: "",
    fence_alone: false,
};

/// `words` between two `mark`s, or as they are where the mark would not hold.
fn marked(words: &str, mark: &str) -> String {
    if mark.is_empty() || words.is_empty() || words.contains(mark) {
        return words.to_string();
    }
    format!("{mark}{words}{mark}")
}

impl Markup {
    pub(super) fn bold(&self, words: &str) -> String {
        marked(words, self.bold)
    }
}

/// What can follow a backslash and lose its meaning.
const ESCAPABLE: &str = "\\`*_{}[]()#+-.!|~<>";

/// A mark that words stand between.
struct Pair {
    mark: &'static [char],
    /// The mark's own sign may not stand right inside it.
    sign: Option<char>,
    /// It opens and closes only at the edge of a word, and not beside its
    /// own sign.
    at_word_edge: bool,
    draw: fn(&Markup, &str) -> String,
}

/// In the order they are looked for: the longer mark of a sign first.
const PAIRS: [Pair; 6] = [
    Pair {
        mark: &['*', '*', '*'],
        sign: Some('*'),
        at_word_edge: false,
        draw: |m, words| marked(&marked(words, m.italic), m.bold),
    },
    Pair {
        mark: &['*', '*'],
        sign: Some('*'),
        at_word_edge: false,
        draw: |m, words| marked(words, m.bold),
    },
    Pair {
        mark: &['_', '_'],
        sign: Some('_'),
        at_word_edge: true,
        draw: |m, words| marked(words, m.bold),
    },
    Pair {
        mark: &['~', '~'],
        sign: None,
        at_word_edge: false,
        draw: |m, words| marked(words, m.strike),
    },
    Pair {
        mark: &['*'],
        sign: Some('*'),
        at_word_edge: true,
        draw: |m, words| marked(words, m.italic),
    },
    Pair {
        mark: &['_'],
        sign: Some('_'),
        at_word_edge: true,
        draw: |m, words| marked(words, m.italic),
    },
];

/// One line's inline markdown in `markup`; a link's address and a bare one
/// are kept whole.
pub fn inline(line: &str, markup: &Markup) -> String {
    let text: Vec<char> = line.chars().collect();
    let mut out = String::with_capacity(line.len());
    let mut at = 0;
    while at < text.len() {
        match token(&text, at, markup) {
            Some((end, shown)) => {
                out.push_str(&shown);
                at = end;
            }
            None => {
                out.push(text[at]);
                at += 1;
            }
        }
    }
    out
}

fn words(text: &[char]) -> String {
    text.iter().collect()
}

/// What starts at `at`, if anything does: where it ends, and how it is shown.
fn token(text: &[char], at: usize, markup: &Markup) -> Option<(usize, String)> {
    match text[at] {
        '`' => code(text, at, markup),
        '\\' => text
            .get(at + 1)
            .filter(|c| ESCAPABLE.contains(**c))
            .map(|c| (at + 2, c.to_string())),
        '!' => image(text, at),
        '[' => link(text, at, markup),
        '<' => in_brackets(text, at),
        'h' => address(text, at),
        '*' | '_' | '~' => PAIRS
            .iter()
            .find_map(|pair| between(text, at, pair, markup)),
        _ => None,
    }
}

/// Code between two runs of as many backticks.
fn code(text: &[char], at: usize, markup: &Markup) -> Option<(usize, String)> {
    let run = text[at..].iter().take_while(|c| **c == '`').count();
    (1..=run).rev().find_map(|ticks| {
        let from = at + ticks;
        let close = (from + 1..=text.len().checked_sub(ticks)?)
            .find(|end| text[*end..*end + ticks].iter().all(|c| *c == '`'))?;
        let inside = words(&text[from..close]);
        Some((close + ticks, marked(inside.trim(), markup.code)))
    })
}

/// The place of the first `end` at or after `from`, where nothing in `stops`
/// comes before it.
fn up_to(text: &[char], from: usize, end: char, stops: &[char]) -> Option<usize> {
    let found = text
        .get(from..)?
        .iter()
        .position(|c| *c == end || stops.contains(c))?;
    (text[from + found] == end).then_some(from + found)
}

/// `![words](address)`: its words.
fn image(text: &[char], at: usize) -> Option<(usize, String)> {
    if text.get(at + 1) != Some(&'[') {
        return None;
    }
    let close = up_to(text, at + 2, ']', &[])?;
    if text.get(close + 1) != Some(&'(') {
        return None;
    }
    let end = up_to(text, close + 2, ')', &[])?;
    Some((end + 1, words(&text[at + 2..close])))
}

/// `[words](address "title")`: "words (address)".
fn link(text: &[char], at: usize, markup: &Markup) -> Option<(usize, String)> {
    let close = up_to(text, at + 1, ']', &[]).filter(|close| *close > at + 1)?;
    if text.get(close + 1) != Some(&'(') {
        return None;
    }
    let from = close + 2;
    let length = text
        .get(from..)?
        .iter()
        .take_while(|c| **c != ')' && !c.is_whitespace())
        .count();
    let stop = from + length;
    let end = match text.get(stop) {
        Some(')') => stop,
        Some(_) => titled(text, stop)?,
        None => return None,
    };
    if length == 0 {
        return None;
    }
    let address = words(&text[from..stop]);
    let said = inline(&words(&text[at + 1..close]), markup);
    let said = said.trim();
    let shown = if said == address {
        address
    } else {
        format!("{} ({})", said, address)
    };
    Some((end + 1, shown))
}

/// Where a link with a title after its address closes.
fn titled(text: &[char], from: usize) -> Option<usize> {
    let quote = from
        + text[from..]
            .iter()
            .take_while(|c| c.is_whitespace())
            .count();
    if text.get(quote) != Some(&'"') {
        return None;
    }
    let end = up_to(text, quote + 1, '"', &[])? + 1;
    (text.get(end) == Some(&')')).then_some(end)
}

fn starts(text: &[char], at: usize, with: &str) -> bool {
    let mut rest = text[at..].iter();
    with.chars().all(|c| rest.next() == Some(&c))
}

fn is_web_address(text: &[char], at: usize) -> bool {
    starts(text, at, "http://") || starts(text, at, "https://")
}

/// `<https://...>` or `<mailto:...>`: the address.
fn in_brackets(text: &[char], at: usize) -> Option<(usize, String)> {
    let from = at + 1;
    let scheme = ["https:", "http:", "mailto:"]
        .into_iter()
        .find(|scheme| starts(text, from, scheme))?;
    let end = up_to(text, from, '>', &[])?;
    let address = &text[from..end];
    if address.len() == scheme.len() || address.iter().any(|c| c.is_whitespace()) {
        return None;
    }
    Some((end + 1, words(address)))
}

/// An address on its own.
fn address(text: &[char], at: usize) -> Option<(usize, String)> {
    if !is_web_address(text, at) {
        return None;
    }
    let length = text[at..]
        .iter()
        .take_while(|c| !c.is_whitespace() && !"<>".contains(**c))
        .count();
    let address = words(&text[at..at + length]);
    (!address.ends_with("://")).then_some((at + length, address))
}

/// Words between two of `pair`'s marks: the nearest that closes.
fn between(text: &[char], at: usize, pair: &Pair, markup: &Markup) -> Option<(usize, String)> {
    let long = pair.mark.len();
    let is_mark = |place: usize| text.get(place..place + long) == Some(pair.mark);
    let inside = |place: usize| {
        text.get(place)
            .is_some_and(|c| !c.is_whitespace() && Some(*c) != pair.sign)
    };
    let edge = |place: Option<usize>| {
        let beside = place.and_then(|place| text.get(place));
        !pair.at_word_edge
            || beside.is_none_or(|c| !c.is_alphanumeric() && *c != '_' && Some(*c) != pair.sign)
    };
    let from = at + long;
    if !is_mark(at) || !inside(from) || !edge(at.checked_sub(1)) {
        return None;
    }
    let close = (from + 1..text.len())
        .find(|end| is_mark(*end) && inside(end - 1) && edge(Some(end + long)))?;
    let said = inline(&words(&text[from..close]), markup);
    Some((close + long, (pair.draw)(markup, &said)))
}
