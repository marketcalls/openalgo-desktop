//! Another assistant's export: the prompt that asks for it, and reading its
//! reply (the web's `transfer/assistant.py`).
//!
//! The trader pastes [`prompt`] into any assistant, which answers with one
//! JSON object in the `openalgo.assistant` format. A reply copied out of a
//! chat window is often damaged: a code fence around it, words before or
//! after, curly quotes, a comma before a closing bracket. [`document`]
//! repairs those, one at a time, and stops at the first version that reads.
//!
//! A reply is read loosely, as it is written: a value of a wrong type is
//! skipped and a long text cut, where a file of OpenAlgo's own is refused.
//!
//! SECURITY: a reply that carries a field named like a key is refused whole,
//! and every text is masked. What it brings becomes notes and skills that
//! start off: nothing in it is an instruction anything acts on unread.

use super::fields::{count, credential_field, longer_than, values_in};
use super::mask::Masker;
use super::package::{Bot, Checked, Connector, Kind, LearnedSkill, Package, Profile, Stop};
use super::skill_packs::pack_of;
use crate::agent::bots::checks::{DESCRIPTION_CHARS, INSTRUCTIONS_CHARS, NAME_CHARS};
use crate::agent::bots::learned_skills::plan::{checked, folded};
use crate::agent::bots::learned_skills::{MAX_BODY_CHARS, MAX_DESCRIPTION_CHARS, MAX_SKILLS};
use crate::agent::bots::memory::imported::imported_line;
use crate::agent::bots::memory::notes::{fact_key, fact_of, MAX_ENTRY_CHARS};
use crate::agent::bots::memory::text::{filled_lines, first_chars, one_spaced};
use crate::agent::bots::service::MAX_BOTS;
use crate::agent::reordering::seen;
use crate::agent::skills::loader::SKILL_FILE;
use crate::agent::skills::registry::MAX_NAME_CHARS;
use crate::agent::skills::uploads::Pack;
use chrono::NaiveDate;
use serde_json::{json, Map, Value};
use std::collections::BTreeSet;

pub const FORMAT: &str = "openalgo.assistant";
const VERSION: i64 = 1;
const MAX_REPLY_BYTES: usize = 2 << 20;
/// The most values of a reply: a tenth of the most a file holds.
const MAX_REPLY_VALUES: usize = 300_000;
/// The most items read of any list in it.
const MAX_ITEMS: usize = 500;

/// What the trader asks the other assistant.
pub fn prompt() -> String {
    // A checkout on Windows may have given the file other line ends.
    include_str!("assistant_prompt.txt").replace("\r\n", "\n")
}

const NOT_JSON: &str = "OpenAlgo could not read the reply as the format the prompt asks for. Copy the assistant's whole reply again, or ask it for the JSON only.";

/// The text inside the first code fence that holds an object.
fn fenced(text: &str) -> &str {
    let mut rest = text;
    while let Some((_, after)) = rest.split_once("```") {
        let Some((_, body)) = after.split_once('\n') else {
            break;
        };
        let (inside, later) = body.split_once("```").unwrap_or((body, ""));
        if inside.contains('{') {
            return inside.trim();
        }
        rest = later;
    }
    text
}

/// The first balanced `{...}` of `text`, its texts respected; from the first
/// bracket on when none closes it.
fn first_object(text: &str) -> &str {
    let Some(start) = text.find('{') else {
        return text;
    };
    let text = text.get(start..).unwrap_or(text);
    let (mut depth, mut in_text, mut escaped) = (0usize, false, false);
    for (at, byte) in text.bytes().enumerate() {
        match byte {
            _ if escaped => escaped = false,
            b'\\' if in_text => escaped = true,
            b'"' => in_text = !in_text,
            b'{' if !in_text => depth += 1,
            b'}' if !in_text => {
                depth -= 1;
                if depth == 0 {
                    return text.get(..=at).unwrap_or(text);
                }
            }
            _ => {}
        }
    }
    text
}

fn straight_quotes(text: &str) -> String {
    text.chars()
        .map(|c| match c {
            '\u{201c}' | '\u{201d}' | '\u{201e}' => '"',
            '\u{2018}' | '\u{2019}' => '\'',
            c => c,
        })
        .collect()
}

/// `text` without a comma that stands before a closing bracket.
fn no_trailing_commas(text: &str) -> String {
    let mut kept = String::with_capacity(text.len());
    for (at, part) in text.split(',').enumerate() {
        if at > 0 && !part.trim_start().starts_with(['}', ']']) {
            kept.push(',');
        }
        kept.push_str(part);
    }
    kept
}

/// The reply as a JSON object, the damage of a chat window repaired.
fn document(text: &str) -> Checked<Value> {
    let too_many = || {
        Stop::refused(format!(
            "The reply holds more than {} values. Ask the assistant for a shorter export.",
            count(MAX_REPLY_VALUES)
        ))
    };
    let read = |text: &str| -> Checked<Option<Value>> {
        if values_in(text.as_bytes()) > MAX_REPLY_VALUES {
            return Err(too_many());
        }
        let found = serde_json::from_str(text).ok();
        Ok(found.filter(Value::is_object))
    };
    let text = text.trim_start_matches('\u{feff}').trim();
    let inside = fenced(text);
    let object = first_object(inside);
    for attempt in [text, inside, object] {
        if let Some(found) = read(attempt)? {
            return Ok(found);
        }
    }
    let straight = straight_quotes(object);
    let object = first_object(&straight);
    if let Some(found) = read(object)? {
        return Ok(found);
    }
    read(&no_trailing_commas(object))?.ok_or_else(|| Stop::refused(NOT_JSON))
}

/// Reads a reply, counting what it hides and noting what it leaves out.
struct Reader<'a> {
    source: String,
    today: NaiveDate,
    masker: &'a Masker,
    hidden: usize,
    /// How many connectors it named, which number their keys.
    apps: usize,
    left_out: Vec<String>,
}

fn listed<'a>(raw: &'a Value, name: &str) -> impl Iterator<Item = &'a Value> {
    raw[name].as_array().into_iter().flatten().take(MAX_ITEMS)
}

/// A name of lowercase words joined by hyphens.
fn slug(name: &str) -> String {
    let lower = name.to_lowercase();
    let words: Vec<&str> = lower
        .split(|c: char| !(c.is_ascii_lowercase() || c.is_ascii_digit()))
        .filter(|word| !word.is_empty())
        .collect();
    let joined = words.join("-");
    let cut = joined.get(..MAX_NAME_CHARS).unwrap_or(&joined);
    cut.trim_matches('-').to_string()
}

/// A skill of the reply: one the bot keeps, or an uploaded one where it is
/// longer than that.
enum Skill {
    Learned(LearnedSkill),
    Uploaded(Pack),
}

impl Reader<'_> {
    /// At most `most` characters of a text, masked; empty for what is none.
    fn text(&mut self, value: &Value, most: usize) -> String {
        let raw = match value {
            Value::String(text) => seen(text.trim()),
            Value::Number(number) => number.to_string(),
            _ => return String::new(),
        };
        let shown = self.masker.text(&raw);
        if shown != raw {
            self.hidden += 1;
        }
        first_chars(&shown, most).trim().to_string()
    }

    fn optional(&mut self, value: &Value, most: usize) -> Option<String> {
        Some(self.text(value, most)).filter(|text| !text.is_empty())
    }

    /// The first of `names` that says something.
    fn either(&mut self, raw: &Value, names: [&str; 2], most: usize) -> String {
        let [first, second] = names;
        let text = self.text(&raw[first], most);
        match text.is_empty() {
            true => self.text(&raw[second], most),
            false => text,
        }
    }

    /// The texts of a list, or the one text that stands in its place.
    fn texts(&mut self, value: &Value, most: usize) -> Vec<String> {
        let items = match value {
            Value::Array(items) => items.as_slice(),
            one => std::slice::from_ref(one),
        };
        let texts = items.iter().take(MAX_ITEMS);
        texts.filter_map(|item| self.optional(item, most)).collect()
    }

    /// `fact` as an entry of a memory, from this assistant.
    fn entry(&self, fact: &str) -> String {
        let words = one_spaced(fact);
        imported_line(
            first_chars(&words, MAX_ENTRY_CHARS),
            &self.source,
            self.today,
        )
    }

    fn entries(&self, text: &str) -> Vec<String> {
        let lines = filled_lines(text);
        lines.iter().map(|line| self.entry(line)).collect()
    }

    fn bot(&mut self, raw: &Value, number: usize) -> Checked<(Bot, Vec<Pack>)> {
        let name = match self.optional(&raw["name"], NAME_CHARS) {
            Some(name) => one_spaced(&name),
            None if number == 1 => self.source.clone(),
            None => format!("{} {}", self.source, number),
        };
        let instructions = self.text(&raw["instructions"], 100_000);
        let (notes, mut archive) = self.memory(raw);
        if longer_than(&instructions, INSTRUCTIONS_CHARS) {
            self.left_out.push(format!(
                "The instructions of {} were longer than {} characters; the whole text is in its memory archive.",
                name,
                count(INSTRUCTIONS_CHARS)
            ));
            archive.extend(self.entries(&instructions));
        }
        let (skills, packs) = self.skills(raw)?;
        archive.extend(self.routines(raw));
        let bot = Bot {
            key: format!("bot-{}", number),
            profile: Profile {
                name,
                description: self.optional(&raw["job"], DESCRIPTION_CHARS),
                instructions: Some(first_chars(&instructions, INSTRUCTIONS_CHARS).to_string())
                    .filter(|text| !text.is_empty()),
                connectors: Some(Vec::new()),
                ..Profile::default()
            },
            notes,
            archive,
            skills,
            ..Bot::default()
        };
        Ok((bot, packs))
    }

    /// Its facts as notes, and a long handover note whole for the archive.
    fn memory(&mut self, raw: &Value) -> (Vec<String>, Vec<String>) {
        let mut facts = self.texts(&raw["memories"], 5_000);
        facts.extend(self.texts(&raw["facts"], 5_000));
        let mut told = BTreeSet::new();
        let mut notes: Vec<String> = facts.iter().map(|fact| self.entry(fact)).collect();
        notes.retain(|line| told.insert(fact_key(&fact_of(line))));
        let handover = self.text(&raw["handover"], 50_000);
        let mut archive = Vec::new();
        if !handover.is_empty() {
            let note = format!("Handover note from {}: {}", self.source, handover);
            notes.push(self.entry(&note));
            if longer_than(&one_spaced(&note), MAX_ENTRY_CHARS) {
                archive = self.entries(&handover);
            }
        }
        (notes, archive)
    }

    fn skills(&mut self, raw: &Value) -> Checked<(Vec<LearnedSkill>, Vec<Pack>)> {
        let (mut learned, mut packs) = (Vec::new(), Vec::new());
        for (i, entry) in listed(raw, "skills").enumerate() {
            match self.skill(entry, &learned) {
                Ok(Some(Skill::Learned(skill))) => learned.push(skill),
                Ok(Some(Skill::Uploaded(pack))) => packs.push(pack),
                Ok(None) => {}
                Err(Stop::Refused(why)) => {
                    self.left_out
                        .push(format!("Skill {} was left out: {}", i + 1, why));
                }
                Err(failed) => return Err(failed),
            }
        }
        Ok((learned, packs))
    }

    fn skill(&mut self, raw: &Value, kept: &[LearnedSkill]) -> Checked<Option<Skill>> {
        let name = slug(&self.text(&raw["name"], 200));
        let body = self.either(raw, ["instructions", "body"], 200_000);
        if name.is_empty() || body.is_empty() {
            return Ok(None);
        }
        let when = self
            .optional(&raw["description"], MAX_DESCRIPTION_CHARS)
            .unwrap_or_else(|| format!("Use when {}.", name.replace('-', " ")));
        if longer_than(&body, MAX_BODY_CHARS) || kept.len() >= MAX_SKILLS {
            let text = format!(
                "---\nname: {}\ndescription: {}\n---\n\n{}\n",
                name,
                json!(one_spaced(&when)),
                body
            );
            let files = [(SKILL_FILE.to_string(), text.into_bytes())];
            return pack_of(files.into(), &name, self.masker)
                .map(|pack| Some(Skill::Uploaded(pack)));
        }
        let taken: BTreeSet<Vec<&str>> = kept.iter().map(|skill| folded(&skill.name)).collect();
        let short = name.get(..60).unwrap_or(&name).trim_end_matches('-');
        let free = (1..100)
            .map(|n| match n {
                1 => name.clone(),
                n => format!("{}-{}", short, n),
            })
            .find(|name| !taken.contains(&folded(name)));
        let Some(name) = free else {
            return Ok(None);
        };
        let (name, rules) = checked(&name, &when, &body).map_err(|why| Stop::Refused(why.0))?;
        Ok(Some(Skill::Learned(LearnedSkill {
            name,
            description: rules.description,
            body: rules.body,
            history: Vec::new(),
        })))
    }

    /// Its routines as lines for the archive: this version of the app has
    /// none yet, and no time of theirs is read. When it has, this is where
    /// they are read.
    fn routines(&mut self, raw: &Value) -> Vec<String> {
        let mut lines = Vec::new();
        for entry in listed(raw, "routines") {
            let name = match self.text(&entry["name"], 80) {
                none if none.is_empty() => "Imported routine".to_string(),
                name => name,
            };
            self.left_out.push(format!(
                "The routine \"{}\" was left out: this version of OpenAlgo Desktop cannot take automations yet. It is in the bot's memory archive, to set up again.",
                name
            ));
            let text = self.masker.json(entry).to_string();
            let text = first_chars(&text, 900);
            lines.push(self.entry(&format!("Routine to set up again: {}", text)));
        }
        lines
    }

    fn apps(&mut self, raw: &Value) -> Vec<Connector> {
        let mut found: Vec<Connector> = Vec::new();
        for entry in listed(raw, "apps") {
            let name = self.text(&entry["name"], 80);
            let address = self.either(entry, ["address", "url"], 2_048);
            if !address.starts_with("https://") {
                if !name.is_empty() {
                    self.left_out.push(format!(
                        "{} has no server address: connect it again here.",
                        name
                    ));
                }
                continue;
            }
            let title = match name.is_empty() {
                true => first_chars(&address, 80).to_string(),
                false => name,
            };
            self.apps += 1;
            found.push(Connector {
                key: format!("app_{}", self.apps),
                custom: true,
                title: one_spaced(&title),
                url: address,
                description: format!("Connected in {}.", self.source),
                ..Connector::default()
            });
        }
        found
    }
}

/// The assistants of a reply; one with no list of them is the reply itself.
fn entries(top: &Value) -> Checked<Vec<&Value>> {
    let found: Vec<&Value> = match &top["bots"] {
        Value::Array(bots) => bots.iter().filter(|bot| bot.is_object()).collect(),
        _ => vec![top],
    };
    if found.is_empty() {
        return Err(Stop::refused(
            "The reply holds no assistant to import. Ask it again with the prompt.",
        ));
    }
    if found.len() > MAX_BOTS as usize {
        return Err(Stop::refused(format!(
            "The reply holds {} assistants; at most {} come in.",
            found.len(),
            MAX_BOTS
        )));
    }
    Ok(found)
}

fn checked_top(top: &Value) -> Checked<()> {
    if !top["format"].is_null() && top["format"] != FORMAT {
        return Err(Stop::refused(NOT_JSON));
    }
    if !top["version"].is_null() && top["version"].as_i64() != Some(VERSION) {
        return Err(Stop::refused(
            "The reply says it is a newer format. Update OpenAlgo, then try again.",
        ));
    }
    match credential_field(top, &[]) {
        None => Ok(()),
        Some(name) => Err(Stop::refused(format!(
            "The reply holds a credential (the field \"{}\"), so nothing in it was imported. Ask the assistant again without keys, tokens or passwords, or delete that field from the reply.",
            name
        ))),
    }
}

/// Another assistant's reply: repaired, refused if it holds a credential, and
/// read into the one shape of every file.
pub fn assistant_file(
    data: &[u8],
    sha256: String,
    masker: &Masker,
    today: NaiveDate,
) -> Checked<Package> {
    if data.len() > MAX_REPLY_BYTES {
        return Err(Stop::refused(
            "The reply is over 2 MB. Ask the assistant for a shorter export.",
        ));
    }
    let top = document(&String::from_utf8_lossy(data))?;
    checked_top(&top)?;
    let named = seen(top["assistant"].as_str().unwrap_or_default());
    let source = masker.text(first_chars(&one_spaced(&named), 60));
    let mut reader = Reader {
        source: Some(source)
            .filter(|source| !source.is_empty())
            .unwrap_or_else(|| "another assistant".to_string()),
        today,
        masker,
        hidden: 0,
        apps: 0,
        left_out: Vec::new(),
    };
    let (mut bots, mut packs, mut connectors) = (Vec::new(), Vec::new(), Vec::new());
    for (i, raw) in entries(&top)?.into_iter().enumerate() {
        let (bot, uploaded) = reader.bot(raw, i + 1)?;
        bots.push(bot);
        packs.extend(uploaded);
        connectors.extend(reader.apps(raw));
    }
    if reader.hidden > 0 {
        reader.left_out.push(format!(
            "{} value(s) that looked like keys were hidden.",
            reader.hidden
        ));
    }
    let mut told = BTreeSet::new();
    reader.left_out.retain(|line| told.insert(line.clone()));
    Ok(Package {
        kind: Kind::Assistant,
        label: reader.source,
        sha256,
        bots,
        packs,
        connectors,
        settings: Map::new(),
        exported_at: None,
        openalgo_version: None,
        left_out: reader.left_out,
    })
}
