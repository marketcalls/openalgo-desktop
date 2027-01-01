//! The one-bot file an earlier OpenAlgo exported, `openalgo.bot` version 1,
//! read for an import (the web's `services/agent/bot_file.py`).
//!
//! It holds a bot's name, look, job, instructions, tool list and skills, and
//! its notes when the trader asked for them. OpenAlgo exports an agent file
//! now ([`super::exporter`]), and reads this one so that a file kept from
//! before still comes in.

use super::fields::{json, no_credentials, Fields, MAX_VALUES};
use super::mask::Masker;
use super::package::{Bot, Checked, Kind, LearnedSkill, Package, Profile, Stop};
use crate::agent::bots::checks::described;
use crate::agent::bots::learned_skills::plan::{checked, folded};
use crate::agent::bots::learned_skills::MAX_SKILLS;
use crate::agent::bots::memory::notes::person_edit;
use crate::agent::bots::memory::text::filled_lines;
use serde_json::{Map, Value};

pub const FORMAT: &str = "openalgo.bot";
const VERSION: i64 = 1;
const MAX_BYTES: usize = 1_000_000;
/// The longest text of it that is read; each has a stricter rule after that.
const TEXT_CHARS: usize = 100_000;
/// What the sentences call the bot.
const AT: &str = "bot";

/// The JSON object of a bot file; none for what is something else.
pub fn document(data: &[u8]) -> Option<Value> {
    if data.len() > MAX_BYTES {
        return None;
    }
    let mut left = MAX_VALUES;
    json(data, AT, &mut left)
        .ok()
        .filter(|document| document["format"] == FORMAT)
}

/// The bot in a file, checked by the rules one made here keeps.
pub fn bot_file(document: &Value, sha256: String, masker: &Masker) -> Checked<Package> {
    match document["version"].as_i64() {
        Some(VERSION) => {}
        Some(newer) if newer > VERSION => {
            return Err(Stop::refused(
                "This file was made by a newer OpenAlgo. Update, then import it again.",
            ))
        }
        _ => {
            return Err(Stop::refused(
                "The file's version is not a whole number, so nothing was imported.",
            ))
        }
    }
    if !document["bot"].is_object() {
        return Err(Stop::refused("The file has no bot in it."));
    }
    no_credentials(document, &[])?;
    let fields = Fields::of(&document["bot"], AT, masker)?;
    let bot = Bot {
        key: "bot-0".into(),
        profile: profile(&fields)?,
        notes: notes(&fields)?,
        skills: skills(&fields)?,
        ..Bot::default()
    };
    Ok(Package {
        kind: Kind::BotFile,
        label: bot.profile.name.clone(),
        sha256,
        bots: vec![bot],
        packs: Vec::new(),
        connectors: Vec::new(),
        settings: Map::new(),
        exported_at: None,
        openalgo_version: None,
        left_out: Vec::new(),
    })
}

fn profile(fields: &Fields<'_>) -> Checked<Profile> {
    let mut named = Map::new();
    for name in [
        "name",
        "description",
        "instructions",
        "color",
        "face_color",
        "shape",
    ] {
        let text = fields.optional(name, name, TEXT_CHARS)?;
        named.insert(name.to_string(), text.map_or(Value::Null, Value::String));
    }
    let bot = described(&named).map_err(|why| Stop::refused(format!("The bot's {}.", why)))?;
    Ok(Profile {
        name: bot.name,
        description: bot.description,
        instructions: bot.instructions,
        color: bot.color,
        face_color: bot.face_color,
        shape: bot.shape,
        toolkits: fields.names("toolkits", "toolkits", 100)?,
        // The file names none, and a bot made from one reaches none until the
        // trader gives it one.
        connectors: Some(Vec::new()),
    })
}

fn skills(fields: &Fields<'_>) -> Checked<Vec<LearnedSkill>> {
    let mut kept: Vec<LearnedSkill> = Vec::new();
    let listed = fields.items("skills", "skills", MAX_SKILLS)?;
    for (number, (at, value)) in (1..).zip(listed) {
        let skill = Fields::of(value, at, fields.masker())?;
        let (name, rules) = checked(
            &skill.text("name", "name", TEXT_CHARS)?,
            &skill.text("description", "description", TEXT_CHARS)?,
            &skill.text("body", "rules", TEXT_CHARS)?,
        )
        .map_err(|why| Stop::refused(format!("Skill {}: {}", number, why.0)))?;
        if kept
            .iter()
            .any(|other| folded(&other.name) == folded(&name))
        {
            return Err(Stop::refused(format!(
                "The file has two skills named like {}.",
                name
            )));
        }
        kept.push(LearnedSkill {
            name,
            description: rules.description,
            body: rules.body,
            history: Vec::new(),
        });
    }
    Ok(kept)
}

fn notes(fields: &Fields<'_>) -> Checked<Vec<String>> {
    let typed = fields.text("memory", "memory", TEXT_CHARS)?;
    let notes = person_edit(&typed).map_err(|why| Stop::refused(why.0))?;
    Ok(filled_lines(&notes))
}
