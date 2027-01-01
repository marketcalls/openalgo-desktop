//! What a running answer is doing now, for the line under it and for the
//! list of chats (the web's `services/agent/live_status.py`, openalgo#2779).
//!
//! One [`TurnStatus`] reads an answer's frames as they pass and says it in
//! plain words, from the first of these that has something to say:
//!
//! 1. the model's own words for its reasoning: a summary's heading, or the
//!    first clause of its thinking;
//! 2. the sentence it wrote just before the tool that runs now;
//! 3. the running tool, in the trader's words ([`crate::agent::tools::phrases`]);
//! 4. nothing, for the page to fill with its own words for the step.
//!
//! Each is dropped once what it describes has passed. Every phrase is masked
//! as any text a trader sees. One that names a tool (written with its
//! underscores, without them or with spaces for them) or reads as code is no
//! phrase at all: the page then shows its own words for the step.
//!
//! An answer starts thinking, which the page shows without being told. A
//! status that reasoning or text changed waits at least [`FRAME_GAP`] after
//! the one before; a step that starts or ends goes out at once. The list of
//! chats hears only the kind of step: a tool at once, a return to thinking or
//! writing at most once a [`SIDEBAR_GAP`]. What a gap held back goes out with
//! the next [`TurnStatus::tick`].
//!
//! The web also says "Waiting for your approval" and "Waiting for your
//! answer". Here an answer ends at either, so there is nothing running to say
//! it under.

use crate::agent::contract::frames::{Frame, Step, STATUS_PHRASE_MAX};
use crate::agent::redact::{redact_secrets, REDACTED};
use crate::agent::tools::phrases::{self, Working};
use regex::Regex;
use std::collections::HashSet;
use std::sync::LazyLock;
use std::time::Duration;
use tokio::time::Instant;

/// The least time between two status frames that reasoning or text changed.
pub const FRAME_GAP: Duration = Duration::from_millis(400);
/// The least time between two pushes to the list of chats for one answer.
pub const SIDEBAR_GAP: Duration = Duration::from_secs(1);

/// Characters of reasoning kept to read a title from, the newest.
const REASONING_KEPT: usize = 4000;
/// Characters of the answer kept to read the sentence before a tool from.
const NARRATION_KEPT: usize = 600;
/// The most words a tool's name runs to when a phrase spells it with spaces.
const NAME_WORDS_MAX: usize = 5;

fn pattern(text: &str) -> Option<Regex> {
    Regex::new(text).ok()
}

static BOLD_HEADING: LazyLock<Option<Regex>> =
    LazyLock::new(|| pattern(r"\*\*([^*\n]{2,120})\*\*"));
static CODE: LazyLock<Option<Regex>> =
    LazyLock::new(|| pattern(r#"[{}\[\]`\\]|\w\(|"\s*:|\w\s*=\s*\S|=>|->|://|</?[A-Za-z]"#));
static KEY_VALUE: LazyLock<Option<Regex>> =
    LazyLock::new(|| pattern(r"\b[a-z_]+\s*:\s*-?\d|\b\w+\s*:\s*[^\s,;]+\s*[,;]\s*\w+\s*:\s*\S"));
static CAMEL: LazyLock<Option<Regex>> = LazyLock::new(|| pattern(r"\b[a-z]+[A-Z]\w*\b"));
static WORD: LazyLock<Option<Regex>> = LazyLock::new(|| pattern(r"\w+"));
static TOKEN: LazyLock<Option<Regex>> = LazyLock::new(|| pattern(r"[\w.\-]+"));
static PARAGRAPHS: LazyLock<Option<Regex>> = LazyLock::new(|| pattern(r"\n\s*\n"));

/// Whether `pattern` is in `text`. One that could not be read counts as
/// found: the page's own words are shown then.
fn finds(pattern: &LazyLock<Option<Regex>>, text: &str) -> bool {
    pattern.as_ref().is_none_or(|re| re.is_match(text))
}

/// What `pattern` finds in `text`, in order.
fn found<'a>(pattern: &'a LazyLock<Option<Regex>>, text: &'a str) -> impl Iterator<Item = &'a str> {
    pattern
        .as_ref()
        .into_iter()
        .flat_map(move |re| re.find_iter(text).map(|m| m.as_str()))
}

/// A name in lower case, its letters and digits alone.
fn squashed(name: &str) -> String {
    name.chars()
        .filter(char::is_ascii_alphanumeric)
        .map(|c| c.to_ascii_lowercase())
        .collect()
}

/// The names a phrase may not hold: every tool there is, and those the answer
/// has called. A name of one word is a word a phrase may use in its own sense.
struct ToolNames(HashSet<String>);

static KNOWN: LazyLock<HashSet<String>> = LazyLock::new(|| {
    let names = phrases::names().filter(|n| is_built_of_words(n));
    names.map(squashed).collect()
});

fn is_built_of_words(name: &str) -> bool {
    let camel = |pair: &[u8]| pair[0].is_ascii_lowercase() && pair[1].is_ascii_uppercase();
    name.contains(['_', '.', '-']) || name.as_bytes().windows(2).any(camel)
}

impl ToolNames {
    fn add(&mut self, name: &str) {
        if is_built_of_words(name) {
            self.0.insert(squashed(name));
        }
    }

    fn holds(&self, squashed: &str) -> bool {
        KNOWN.contains(squashed) || self.0.contains(squashed)
    }

    /// Whether `text` names one of them or any identifier, or reads as code.
    fn or_code_in(&self, text: &str) -> bool {
        finds(&CODE, text)
            || finds(&KEY_VALUE, text)
            || finds(&CAMEL, text)
            || found(&WORD, text).any(is_snake)
            || found(&TOKEN, text).any(|t| self.holds(&squashed(t)))
            || self.spelled_in(text)
    }

    /// Whether some run of words is a tool's name with spaces for its parts.
    fn spelled_in(&self, text: &str) -> bool {
        let lower = text.to_lowercase();
        let said: Vec<&str> = lower
            .split(|c: char| !(c.is_ascii_lowercase() || c.is_ascii_digit()))
            .filter(|w| !w.is_empty())
            .collect();
        (2..=NAME_WORDS_MAX).any(|n| said.windows(n).any(|run| self.holds(&run.concat())))
    }
}

/// An identifier such as `order_id`. One in capitals alone is a symbol
/// (`BANK_NIFTY`).
fn is_snake(word: &str) -> bool {
    word.contains('_') && word.contains(|c: char| c.is_ascii_lowercase())
}

/// Whether a phrase names a tool or reads as code.
pub fn names_or_reads_as_code(text: &str) -> bool {
    ToolNames(HashSet::new()).or_code_in(text)
}

/// `text` as a phrase: masked, without markdown, one line, sentence case,
/// short. Empty when it names a tool or reads as code.
fn words(text: &str, tools: &ToolNames) -> String {
    let masked = redact_secrets(text).replace(REDACTED, "redacted");
    if tools.or_code_in(&masked) {
        return String::new();
    }
    let bare = masked.replace(['*', '#', '>'], "");
    let line = bare.split_whitespace().collect::<Vec<_>>().join(" ");
    let line = line.trim_matches([' ', '.', ',', ';', ':']);
    let mut rest = line.chars();
    let Some(first) = rest.next() else {
        return String::new();
    };
    let said: String = first.to_uppercase().chain(rest).collect();
    if said.chars().count() <= STATUS_PHRASE_MAX {
        return said;
    }
    let head: String = said.chars().take(STATUS_PHRASE_MAX - 1).collect();
    let whole = head.rsplit_once(' ').map_or(head.as_str(), |(w, _)| w);
    format!("{}\u{2026}", whole.trim_end_matches([' ', ',', ';', ':']))
}

/// The model's own heading for what it reasons about now, or nothing. A
/// summary opens each part with a bold heading, and the newest one counts.
/// Thinking without one gives the first clause of its newest paragraph that
/// has finished one.
fn reasoning_title(text: &str, tools: &ToolNames) -> String {
    let headings = BOLD_HEADING.as_ref().map(|re| re.captures_iter(text));
    if let Some(newest) = headings.and_then(Iterator::last) {
        return words(newest.get(1).map_or("", |m| m.as_str()), tools);
    }
    let Some(breaks) = PARAGRAPHS.as_ref() else {
        return String::new();
    };
    let paragraphs: Vec<&str> = breaks.split(text).map(str::trim).collect();
    for paragraph in paragraphs.into_iter().rev() {
        let Some(end) = paragraph.find(['.', '!', '?', ';', ':', '\n']) else {
            continue;
        };
        if tools.or_code_in(paragraph) {
            return String::new();
        }
        let phrase = words(&paragraph[..end], tools);
        if phrase.chars().count() >= 3 {
            return phrase;
        }
    }
    String::new()
}

/// The last sentence the model wrote before a tool, or nothing.
fn narration(text: &str, tools: &ToolNames) -> String {
    let last = sentences(text).pop();
    last.map_or_else(String::new, |s| words(s, tools))
}

/// `text` cut after every sentence and at every line, blank ones left out.
/// A full stop inside a figure or a name ends none.
pub(super) fn sentences(text: &str) -> Vec<&str> {
    let mut parts = Vec::new();
    let (mut start, mut before) = (0, ' ');
    for (at, c) in text.char_indices() {
        if c == '\n' || (c.is_whitespace() && matches!(before, '.' | '!' | '?')) {
            parts.push(&text[start..at]);
            start = at;
        }
        before = c;
    }
    parts.push(&text[start..]);
    parts.retain(|p| !p.trim().is_empty());
    parts
}

/// Add to a text and keep its newest `most` characters.
fn append(text: &mut String, more: &str, most: usize) {
    text.push_str(more);
    if let Some((at, c)) = text.char_indices().rev().nth(most) {
        text.drain(..at + c.len_utf8());
    }
}

/// What to tell after a frame or a tick.
#[derive(Debug, Default, PartialEq)]
pub struct Shown {
    /// For the pages that follow the answer.
    pub frame: Option<Frame>,
    /// For the list of chats.
    pub step: Option<Step>,
}

/// The live status of one answer, read from its frames as they pass.
pub struct TurnStatus {
    tools: ToolNames,
    reasoning: String,
    /// From `reasoning`; none while it has not been read since it grew.
    title: Option<String>,
    text: String,
    narration: String,
    /// The calls that run, by id, in the order they began.
    running: Vec<(String, Working)>,
    writing: bool,
    ended: bool,
    sent: (String, Step),
    sent_at: Option<Instant>,
    told: Option<Step>,
    told_at: Option<Instant>,
}

impl Default for TurnStatus {
    fn default() -> Self {
        TurnStatus {
            tools: ToolNames(HashSet::new()),
            reasoning: String::new(),
            title: Some(String::new()),
            text: String::new(),
            narration: String::new(),
            running: Vec::new(),
            writing: false,
            ended: false,
            sent: (String::new(), Step::Thinking),
            sent_at: None,
            told: None,
            told_at: None,
        }
    }
}

impl TurnStatus {
    /// Read one frame; `doing` says what a call that starts with it does.
    pub fn observe(&mut self, frame: &Frame, doing: Option<Working>, now: Instant) -> Shown {
        let at_once = matches!(
            frame,
            Frame::Start { .. } | Frame::ToolStart { .. } | Frame::ToolEnd { .. }
        );
        self.read(frame, doing);
        self.flush(at_once, now)
    }

    /// What a gap held back, once it has passed.
    pub fn tick(&mut self, now: Instant) -> Shown {
        self.flush(false, now)
    }

    fn read(&mut self, frame: &Frame, doing: Option<Working>) {
        match frame {
            Frame::Done { .. } | Frame::Error { .. } => self.ended = true,
            Frame::Reasoning { delta } => {
                append(&mut self.reasoning, delta, REASONING_KEPT);
                self.title = None;
                self.writing = false;
            }
            Frame::Token { delta } => {
                append(&mut self.text, delta, NARRATION_KEPT);
                self.title = Some(String::new());
                self.writing = self.running.is_empty();
            }
            Frame::ToolStart { id, name, args, .. } => {
                self.tools.add(name);
                // A connector's own tool is named in the call's arguments.
                if let Some(inner) = args.get("tool").and_then(serde_json::Value::as_str) {
                    self.tools.add(inner);
                }
                self.narration = narration(&self.text, &self.tools);
                self.text.clear();
                self.writing = false;
                let mut doing = doing.unwrap_or_else(|| phrases::working(name, args));
                if self.tools.or_code_in(&doing.phrase) {
                    doing.phrase.clear();
                }
                self.running.retain(|(running, _)| running != id);
                self.running.push((id.clone(), doing));
            }
            Frame::ToolEnd { id, .. } => {
                self.running.retain(|(running, _)| running != id);
                if self.running.is_empty() {
                    self.forget_words();
                }
            }
            // What follows is a new answer, whose page knows nothing yet.
            Frame::Steered { .. } => {
                self.forget_words();
                self.text.clear();
                self.writing = false;
                self.sent = (String::new(), Step::Thinking);
            }
            _ => {}
        }
    }

    fn forget_words(&mut self) {
        self.reasoning.clear();
        self.title = Some(String::new());
        self.narration.clear();
    }

    /// The phrase and the step now; an empty phrase leaves the words to the
    /// page.
    fn current(&mut self) -> (String, Step) {
        let title = match self.title.take() {
            Some(title) => title,
            None => reasoning_title(&self.reasoning, &self.tools),
        };
        self.title = Some(title.clone());
        let Some((_, doing)) = self.running.last() else {
            let step = if self.writing {
                Step::Writing
            } else {
                Step::Thinking
            };
            return (title, step);
        };
        let said = [&title, &self.narration, &doing.phrase];
        let phrase = said.into_iter().find(|p| !p.is_empty());
        (phrase.cloned().unwrap_or_default(), doing.step)
    }

    fn flush(&mut self, at_once: bool, now: Instant) -> Shown {
        let passed = |since: Option<Instant>, gap| {
            since.is_none_or(|at| now.saturating_duration_since(at) >= gap)
        };
        let mut shown = Shown::default();
        if self.ended {
            return shown;
        }
        if at_once || passed(self.sent_at, FRAME_GAP) {
            let status = self.current();
            if status != self.sent {
                self.sent = status;
                self.sent_at = Some(now);
                shown.frame = Some(Frame::Status {
                    phrase: self.sent.0.clone(),
                    step: self.sent.1,
                });
            }
        }
        let step = self.sent.1;
        let a_tools = at_once && !matches!(step, Step::Thinking | Step::Writing);
        if self.told != Some(step) && (a_tools || passed(self.told_at, SIDEBAR_GAP)) {
            self.told = Some(step);
            self.told_at = Some(now);
            shown.step = Some(step);
        }
        shown
    }
}

#[cfg(test)]
mod tests;
