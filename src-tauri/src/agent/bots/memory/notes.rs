//! What one request makes of a memory. Nothing here reads a database or a
//! clock: the memory, the day and the chat are arguments.

use super::imported::FROM_FILE;
use super::text::{clean, filled_lines, first_chars, lines, one_spaced, quoted, unescaped, Phrase};
use super::{Refused, State, MAX_BYTES, MAX_LINES};
use crate::agent::bots::lasting;
use chrono::NaiveDate;
use serde::Serialize;
use serde_json::Value;

pub const MAX_ENTRY_CHARS: usize = 1_000;
pub const MAX_ARCHIVE_BYTES: usize = 200_000;
/// Phrases one bot can be told to forget, and how long one may be.
const MAX_FORGOTTEN: usize = 100;
const MAX_FORGOTTEN_CHARS: usize = 100;
/// Characters of a chat's title an entry names it by.
const TITLE_CHARS: usize = 80;

pub(super) const SEP: &str = " \u{b7} ";
pub(super) const FROM_CHAT: &str = "from chat \"";
/// The source of an entry a noticing pass kept.
pub(super) const NOTICED: &str = "noticed";
/// A chat without a name, or whose name is not told.
const UNTITLED: &str = "Untitled";

/// What to do with the memory.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    Append,
    Supersede,
    Remove,
    Forget,
}

impl Action {
    pub const NAMES: &'static str = "append, supersede, remove, forget";

    pub fn parse(raw: &str) -> Option<Action> {
        match raw {
            "append" => Some(Action::Append),
            "supersede" => Some(Action::Supersede),
            "remove" => Some(Action::Remove),
            "forget" => Some(Action::Forget),
            _ => None,
        }
    }
}

/// One `memory_update` call of the model's, or one fact a noticing pass
/// keeps.
#[derive(Debug, Clone)]
pub struct Request {
    pub action: Action,
    pub text: String,
    pub old_text: String,
    pub until: String,
    pub noticed: bool,
}

impl Request {
    /// What to remove or to forget, in whichever argument the model gave it.
    fn named(&self) -> &str {
        let (first, second) = match self.action {
            Action::Forget => (&self.text, &self.old_text),
            _ => (&self.old_text, &self.text),
        };
        if first.is_empty() {
            second
        } else {
            first
        }
    }
}

/// What a request makes of the memory, and what the model is told.
#[derive(Debug, Clone, PartialEq)]
pub struct Written {
    pub reply: String,
    /// None when nothing needs storing, such as a fact already there.
    pub state: Option<State>,
    /// The line of the change in the memory's history.
    pub summary: String,
    pub effect: Effect,
}

/// What a change comes to, as the trader approves it: each text as it is
/// stored, each entry as it stands.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize)]
pub struct Effect {
    /// The fact kept, and the last day it holds.
    pub keeps: Option<String>,
    pub until: Option<String>,
    /// The phrase no search finds any more.
    pub forgets: Option<String>,
    /// The entries struck through, removed or forgotten.
    pub goes: Vec<String>,
}

impl Effect {
    /// Whether the trader can read what is kept: no character of it goes
    /// unseen.
    pub fn legible(&self) -> Result<(), Refused> {
        lasting::legible([&self.keeps, &self.forgets].into_iter().flatten())
    }
}

impl Written {
    fn nothing(reply: impl Into<String>) -> Written {
        Written {
            reply: reply.into(),
            state: None,
            summary: String::new(),
            effect: Effect::default(),
        }
    }
}

/// The day and the chat a request is made on.
#[derive(Debug, Clone, Copy)]
pub struct When<'a> {
    pub today: NaiveDate,
    /// The chat's title.
    pub chat: Option<&'a str>,
}

/// What `request` makes of `state`.
pub fn applied(state: &State, request: &Request, when: When<'_>) -> Result<Written, Refused> {
    match request.action {
        Action::Append => append(state, request, when),
        Action::Supersede => supersede(state, request, when),
        Action::Remove => remove(state, request.named()),
        Action::Forget => forget(state, request.named()),
    }
}

/// `YYYY-MM-DD`, by its shape.
fn is_day(text: &str) -> bool {
    text.len() == 10
        && text.bytes().enumerate().all(|(i, b)| match i {
            4 | 7 => b == b'-',
            _ => b.is_ascii_digit(),
        })
}

/// The day at the start of `text`, when a separator follows it, and where
/// the rest begins.
pub(super) fn leading_day(text: &str) -> Option<(&str, usize)> {
    let day = text.get(..10).filter(|d| is_day(d))?;
    text[10..].starts_with(SEP).then_some((day, 10 + SEP.len()))
}

/// Whether the line is a dated entry rather than one written by hand.
pub(super) fn is_entry(line: &str) -> bool {
    line.strip_prefix("- ")
        .map(|rest| rest.strip_prefix("~~").unwrap_or(rest))
        .is_some_and(|rest| leading_day(rest).is_some())
}

/// The last field of an entry when it is `word` and a day.
fn closing_day<'a>(line: &'a str, word: &str) -> Option<(&'a str, &'a str)> {
    let (rest, last) = line.trim_end().rsplit_once(SEP)?;
    let day = last.strip_prefix(word)?.strip_prefix(' ')?;
    is_day(day).then_some((rest, day))
}

/// Whether the entry was replaced by a later one.
fn is_struck(line: &str) -> bool {
    line.strip_prefix("- ~~")
        .and_then(|rest| closing_day(rest, "superseded"))
        .is_some_and(|(rest, _)| rest.ends_with("~~"))
}

fn is_expired(line: &str, today: NaiveDate) -> bool {
    closing_day(line, "until").is_some_and(|(_, day)| day < today.to_string().as_str())
}

/// What an answer is shown: every line but expired and struck entries.
pub fn visible(notes: &str, today: NaiveDate) -> String {
    let shown: Vec<String> = filled_lines(notes)
        .into_iter()
        .filter(|line| !is_struck(line) && !is_expired(line, today))
        .collect();
    shown.join("\n")
}

/// The entries the prompt does not show: the struck and expired ones of the
/// notes, then the archive's.
pub fn hidden(state: &State, today: NaiveDate) -> Vec<String> {
    let mut out: Vec<String> = filled_lines(&state.notes)
        .into_iter()
        .filter(|line| is_struck(line) || is_expired(line, today))
        .collect();
    out.extend(filled_lines(&state.archive));
    out
}

/// The words of an entry without its date, its source and its closing
/// fields.
fn fact(line: &str) -> String {
    let mut body = line.get(2..).unwrap_or_default().trim();
    if let Some(struck) = body.strip_prefix("~~") {
        body = struck.split("~~").next().unwrap_or(struck);
    }
    let mut fields: Vec<&str> = body.split(SEP).collect();
    if fields.first().is_some_and(|f| is_day(f)) {
        fields.remove(0);
    }
    if fields
        .first()
        .is_some_and(|f| f.starts_with(FROM_CHAT) || f.starts_with(FROM_FILE) || *f == NOTICED)
    {
        fields.remove(0);
    }
    let closes = |f: &str| {
        f.split_once(' ').is_some_and(|(word, day)| {
            matches!(word, "until" | "superseded" | "moved") && is_day(day)
        })
    };
    while fields.len() > 1 && fields.last().is_some_and(|f| closes(f)) {
        fields.pop();
    }
    fields.join(SEP)
}

/// The fact of an entry, or the whole of a line written by hand.
pub fn fact_of(line: &str) -> String {
    if is_entry(line) {
        fact(line)
    } else {
        line.trim().to_string()
    }
}

/// A fact as it is compared: without spacing that differs and a closing full
/// stop.
pub fn fact_key(fact: &str) -> String {
    one_spaced(fact).trim_end_matches('.').to_string()
}

/// Whether two facts say the same.
pub fn same_fact(left: &str, right: &str) -> bool {
    fact_key(left) == fact_key(right)
}

/// A chat's name as an entry or a passage gives it: one line that neither
/// ends its quotes nor begins another field, and never one that names
/// something forgotten.
pub fn chat_name(title: &str, forgotten: &Forgotten) -> String {
    let title = clean(title).replace('"', "'").replace('\u{b7}', "-");
    if title.is_empty() || forgotten.named_in(&title) {
        return UNTITLED.to_string();
    }
    first_chars(&title, TITLE_CHARS).to_string()
}

/// `line` with its chat's name left out when that names something
/// forgotten, as it does where the chat was named, or the phrase forgotten,
/// after the entry was kept.
pub fn without_forgotten_name(line: &str, forgotten: &Forgotten) -> String {
    let fields: Vec<String> = line
        .split(SEP)
        .map(|field| match field.strip_prefix(FROM_CHAT) {
            Some(name) if forgotten.named_in(name) => {
                let noticed = name.ends_with(&format!("({})", NOTICED));
                let mark = if noticed { " (noticed)" } else { "" };
                format!("{}{}\"{}", FROM_CHAT, UNTITLED, mark)
            }
            _ => field.to_string(),
        })
        .collect();
    fields.join(SEP)
}

fn entry_line(
    text: &str,
    when: When<'_>,
    until: Option<NaiveDate>,
    noticed: bool,
    forgotten: &Forgotten,
) -> String {
    let mut source = when.chat.map_or(String::new(), |title| {
        format!("{}{}\"", FROM_CHAT, chat_name(title, forgotten))
    });
    if noticed {
        source = match source.is_empty() {
            true => NOTICED.to_string(),
            false => format!("{} ({})", source, NOTICED),
        };
    }
    let mut parts = vec![format!("- {}", when.today)];
    if !source.is_empty() {
        parts.push(source);
    }
    parts.push(text.to_string());
    parts.extend(until.map(|day| format!("until {}", day)));
    parts.join(SEP)
}

pub fn fits(lines: &[String]) -> bool {
    lines.len() <= MAX_LINES && joined_bytes(lines) <= MAX_BYTES
}

/// The size of the lines with a line break between each two.
pub fn joined_bytes(lines: &[String]) -> usize {
    lines.iter().map(String::len).sum::<usize>() + lines.len().saturating_sub(1)
}

/// Move entries to the archive until the notes fit: the struck ones first,
/// then the expired, then the oldest. `keep`, the entry just written, and
/// lines written by hand never move. None when that is not enough.
fn make_room(
    mut notes: Vec<String>,
    archive: &str,
    today: NaiveDate,
    keep: &str,
) -> Option<(String, String)> {
    let mut moved: Vec<String> = Vec::new();
    let movable: [&dyn Fn(&str) -> bool; 3] =
        [&is_struck, &|line: &str| is_expired(line, today), &is_entry];
    for may_move in movable {
        let mut at = 0;
        while !fits(&notes) && at < notes.len() {
            if notes[at] != keep && may_move(&notes[at]) {
                moved.push(format!("{}{}moved {}", notes.remove(at), SEP, today));
            } else {
                at += 1;
            }
        }
    }
    if !fits(&notes) {
        return None;
    }
    let mut archive = filled_lines(archive);
    archive.append(&mut moved);
    let mut size = joined_bytes(&archive);
    let mut dropped = 0;
    while size > MAX_ARCHIVE_BYTES && dropped < archive.len() {
        size = size.saturating_sub(archive[dropped].len() + 1);
        dropped += 1;
    }
    Some((notes.join("\n"), archive[dropped..].join("\n")))
}

fn until_day(raw: &str, today: NaiveDate) -> Result<Option<NaiveDate>, Refused> {
    let text = raw.trim();
    if text.is_empty() {
        return Ok(None);
    }
    let day = Some(text)
        .filter(|t| is_day(t))
        .and_then(|t| t.parse::<NaiveDate>().ok())
        .ok_or_else(|| {
            Refused::new(format!(
                "until must be a day as YYYY-MM-DD, not {}.",
                quoted(text)
            ))
        })?;
    if day < today {
        return Err(Refused::new(format!(
            "until {} has already passed: leave it out, or give a later day.",
            text
        )));
    }
    Ok(Some(day))
}

fn fact_text(raw: &str) -> Result<String, Refused> {
    let text = clean(raw);
    let chars = text.chars().count();
    if text.is_empty() {
        return Err(Refused::new(
            "text is empty: say the fact to keep, as a plain statement.",
        ));
    }
    if chars > MAX_ENTRY_CHARS {
        return Err(Refused::new(format!(
            "text is {} characters and an entry holds {}: save one fact per call.",
            chars, MAX_ENTRY_CHARS
        )));
    }
    Ok(text)
}

/// The one line that is not struck and contains `old_text`.
fn one_live_entry(lines: &[String], old_text: &str) -> Result<usize, Refused> {
    let wanted = clean(old_text).to_lowercase();
    if wanted.is_empty() {
        return Err(Refused::new(
            "old_text is empty: quote a few words of the entry as it is written.",
        ));
    }
    let found: Vec<usize> = lines
        .iter()
        .enumerate()
        .filter(|(_, line)| !is_struck(line) && one_spaced(line).to_lowercase().contains(&wanted))
        .map(|(at, _)| at)
        .collect();
    match found.as_slice() {
        [one] => Ok(*one),
        [] => Err(Refused::new(format!(
            "No entry in your memory contains {}. Quote a few words of the entry exactly as it is written in YOUR MEMORY.",
            quoted(old_text)
        ))),
        many => Err(Refused::new(format!(
            "{} entries contain {}: quote more of the one you mean.",
            many.len(),
            quoted(old_text)
        ))),
    }
}

/// `state` with `line` added to `notes`, older entries moved out to make
/// room.
fn with_entry(
    state: &State,
    mut notes: Vec<String>,
    line: String,
    today: NaiveDate,
) -> Result<State, Refused> {
    notes.push(line.clone());
    let (notes, archive) = make_room(notes, &state.archive, today, &line).ok_or_else(|| {
        Refused::new(
            "Your memory is full of lines the trader wrote by hand. Ask them to make room in the bot's memory, or supersede or remove an entry first.",
        )
    })?;
    Ok(State {
        notes,
        archive,
        ..state.clone()
    })
}

fn append(state: &State, request: &Request, when: When<'_>) -> Result<Written, Refused> {
    let fact_kept = fact_text(&request.text)?;
    let until = until_day(&request.until, when.today)?;
    let notes = filled_lines(&state.notes);
    if notes
        .iter()
        .any(|line| !is_struck(line) && same_fact(&fact_of(line), &fact_kept))
    {
        return Ok(Written::nothing(
            "That is already in your memory; nothing was saved.",
        ));
    }
    let forgotten = Forgotten::of(state);
    let line = entry_line(&fact_kept, when, until, request.noticed, &forgotten);
    let word = if request.noticed { "Noticed" } else { "Saved" };
    Ok(Written {
        reply: format!("Saved to your memory: {}", fact_kept),
        state: Some(with_entry(state, notes, line, when.today)?),
        summary: format!("{}: {}", word, fact_kept),
        effect: Effect {
            keeps: Some(fact_kept),
            until: until.map(|day| day.to_string()),
            ..Effect::default()
        },
    })
}

fn supersede(state: &State, request: &Request, when: When<'_>) -> Result<Written, Refused> {
    let fact_kept = fact_text(&request.text)?;
    let until = until_day(&request.until, when.today)?;
    let mut notes = filled_lines(&state.notes);
    let at = one_live_entry(&notes, &request.old_text)?;
    let old = notes[at].clone();
    if is_entry(&old) {
        let body = old.get(2..).unwrap_or_default().trim();
        notes[at] = format!("- ~~{}~~{}superseded {}", body, SEP, when.today);
    } else {
        notes.remove(at);
    }
    let line = entry_line(&fact_kept, when, until, false, &Forgotten::of(state));
    Ok(Written {
        reply: format!("Replaced in your memory. Now: {}", fact_kept),
        state: Some(with_entry(state, notes, line, when.today)?),
        summary: format!("Replaced: {} -> {}", fact_of(&old), fact_kept),
        effect: Effect {
            keeps: Some(fact_kept),
            until: until.map(|day| day.to_string()),
            goes: vec![old],
            ..Effect::default()
        },
    })
}

fn remove(state: &State, old_text: &str) -> Result<Written, Refused> {
    let mut notes = filled_lines(&state.notes);
    let at = one_live_entry(&notes, old_text)?;
    let old = notes.remove(at);
    Ok(Written {
        reply: "Removed from your memory.".into(),
        state: Some(State {
            notes: notes.join("\n"),
            ..state.clone()
        }),
        summary: format!("Removed: {}", fact_of(&old)),
        effect: Effect {
            goes: vec![old],
            ..Effect::default()
        },
    })
}

/// The phrases the trader asked the bot to forget, oldest first.
pub fn forgotten(state: &State) -> Vec<String> {
    filled_lines(&state.forgotten)
}

/// The forgotten phrases of a bot with those of `left`, a bot whose chats
/// become its own; none when it has them all. [`MAX_FORGOTTEN`] is for what
/// is asked of a bot, so it drops none of them.
pub fn forgotten_with(state: &State, left: &State) -> Option<(String, Vec<String>)> {
    let mut all = forgotten(state);
    let known = |all: &[String], phrase: &String| {
        all.iter()
            .any(|old| old == phrase || Phrase::new(old).is_some_and(|old| old.is_all_of(phrase)))
    };
    let mut added = Vec::new();
    for phrase in forgotten(left) {
        if !known(&all, &phrase) {
            all.push(phrase.clone());
            added.push(phrase);
        }
    }
    (!added.is_empty()).then(|| (all.join("\n"), added))
}

/// How deep JSON text is read inside JSON text: a result that was cut holds
/// its beginning as a text (`contract::json`), and that may hold JSON from a
/// server.
const NESTED_JSON: usize = 3;

/// The forgotten phrases, ready to look for in a passage.
pub struct Forgotten(Vec<Option<Phrase>>);

impl Forgotten {
    pub fn of(state: &State) -> Forgotten {
        Forgotten(forgotten(state).iter().map(|p| Phrase::new(p)).collect())
    }

    /// Whether `text` names one of them, as it stands or with its escapes
    /// read: a tool's result is kept as JSON text, in which a line break is a
    /// backslash and an `n`, so the word after it would begin with that `n`.
    /// A phrase that cannot be looked for counts as named: what was forgotten
    /// is never shown by mistake.
    pub fn named_in(&self, text: &str) -> bool {
        let named = |text: &str| {
            let mut phrases = self.0.iter();
            phrases.any(|phrase| phrase.as_ref().is_none_or(|p| p.find(text).is_some()))
        };
        let read = || std::iter::successors(unescaped(text), |last| unescaped(last));
        !self.0.is_empty() && (named(text) || read().take(NESTED_JSON).any(|text| named(&text)))
    }

    /// Whether a text, a number or a field's name anywhere in `value` names
    /// one, each looked at by itself.
    pub fn named_in_value(&self, value: &Value) -> bool {
        match value {
            Value::String(text) => self.named_in(text),
            Value::Number(number) => self.named_in(&number.to_string()),
            Value::Array(items) => items.iter().any(|item| self.named_in_value(item)),
            Value::Object(fields) => fields
                .iter()
                .any(|(key, item)| self.named_in(key) || self.named_in_value(item)),
            Value::Null | Value::Bool(_) => false,
        }
    }
}

fn forget(state: &State, words: &str) -> Result<Written, Refused> {
    let phrase = clean(words);
    let chars = phrase.chars().count();
    let Some(found) = Phrase::new(&phrase).filter(|_| chars >= 2) else {
        return Err(Refused::new(
            "text is empty: give a few words that name what to forget.",
        ));
    };
    if chars > MAX_FORGOTTEN_CHARS {
        return Err(Refused::new(format!(
            "text is {} characters: name what to forget in at most {}, a few words.",
            chars, MAX_FORGOTTEN_CHARS
        )));
    }
    let mut goes: Vec<String> = Vec::new();
    let mut without = |text: &str| {
        let (named, kept): (Vec<String>, Vec<String>) = filled_lines(text)
            .into_iter()
            .partition(|line| found.find(line).is_some());
        goes.extend(named);
        kept.join("\n")
    };
    let (notes, archive) = (without(&state.notes), without(&state.archive));
    let mut phrases = forgotten(state);
    let known = phrases.iter().any(|old| found.is_all_of(old));
    let named = quoted(&phrase);
    if goes.is_empty() && known {
        return Ok(Written::nothing(format!(
            "{} is already forgotten; nothing was changed.",
            named
        )));
    }
    if !known {
        if phrases.len() >= MAX_FORGOTTEN {
            return Err(Refused::new(format!(
                "The bot already keeps {} forgotten phrases. Ask the trader to remove an older one in the bot's memory sheet first.",
                phrases.len()
            )));
        }
        phrases.push(phrase.clone());
    }
    let entries = match goes.len() {
        0 => "no entries".to_string(),
        1 => "1 entry".to_string(),
        n => format!("{} entries", n),
    };
    Ok(Written {
        reply: format!(
            "Forgot {} naming {}. A search of past chats leaves out every passage that names it from now on.",
            entries, named
        ),
        state: Some(State {
            notes,
            archive,
            forgotten: phrases.join("\n"),
            revision: state.revision,
        }),
        summary: format!("Forgot {} naming {}", entries, named),
        effect: Effect {
            forgets: Some(phrase),
            goes,
            ..Effect::default()
        },
    })
}

/// The notes as the trader typed them, each line whole, with their size
/// checked.
pub fn person_edit(typed: &str) -> Result<String, Refused> {
    let all: Vec<String> = lines(typed).iter().map(|l| super::text::mask(l)).collect();
    let text = all.join("\n").trim_matches('\n').to_string();
    if filled_lines(&text).len() > MAX_LINES {
        return Err(Refused::new(format!(
            "Memory holds at most {} lines.",
            MAX_LINES
        )));
    }
    if text.len() > MAX_BYTES {
        return Err(Refused::new("Memory holds at most 24,000 bytes."));
    }
    Ok(text)
}

/// The forgotten phrases the trader kept, and the ones they dropped. Only
/// the bot adds to the list, when the trader asks it to forget: that also
/// takes the lines out of its memory.
pub fn person_forgotten(state: &State, kept: &[String]) -> Result<(String, Vec<String>), Refused> {
    let current = forgotten(state);
    let wanted: Vec<String> = kept.iter().map(|phrase| clean(phrase)).collect();
    if wanted.iter().any(|phrase| !current.contains(phrase)) {
        return Err(Refused::new(
            "forgotten can only drop phrases already forgotten. Ask the bot to forget something new.",
        ));
    }
    let (stay, dropped): (Vec<String>, Vec<String>) =
        current.into_iter().partition(|p| wanted.contains(p));
    Ok((stay.join("\n"), dropped))
}
