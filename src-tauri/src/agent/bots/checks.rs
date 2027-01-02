//! What a request may set on a bot (the web's `bots.checked`): each field it
//! names is checked and put into the bot, the others stay. A refusal is the
//! web's sentence.

use super::Bot;
use crate::agent::chat::request::text_of;
use crate::agent::models;
use crate::agent::settings::schema::REASONING_EFFORTS;
use crate::agent::skills::service::known_names;
use crate::error::Result;
use rusqlite::Connection;
use serde_json::{Map, Value};

pub const NAME_CHARS: usize = 80;
pub const DESCRIPTION_CHARS: usize = 300;
pub const INSTRUCTIONS_CHARS: usize = 6000;
const COLOR_CHARS: usize = 20;

const FACE_COLORS: &[&str] = &["white", "black"];

/// The mascot's bodies, in the picker's order; the page draws each one.
const BODY_SHAPES: &[&str] = &[
    "candle", "circle", "squircle", "capsule", "blob", "egg", "drop", "cloud", "ghost", "shield",
    "hexagon", "diamond", "star",
];

/// The names a bot's lists may hold, as they stand now.
pub struct Known {
    pub toolkits: Vec<String>,
    pub connectors: Vec<String>,
}

type Checked<T> = std::result::Result<T, String>;

fn text(values: &Map<String, Value>, field: &str, limit: usize) -> Checked<Option<String>> {
    let text = text_of(values, field).trim().to_string();
    if text.chars().count() > limit {
        return Err(format!("{} is longer than {} characters", field, limit));
    }
    Ok(Some(text).filter(|t| !t.is_empty()))
}

fn one_of(value: &Value, field: &str, choices: &[&str]) -> Checked<Option<String>> {
    match value {
        Value::Null => Ok(None),
        Value::String(s) if choices.contains(&s.as_str()) => Ok(Some(s.clone())),
        _ => Err(format!(
            "{} must be one of {}, or null",
            field,
            choices.join(", ")
        )),
    }
}

/// The names of a list, sorted and each once; none for anything else.
fn listed(value: &Value) -> Option<Vec<String>> {
    let names = value.as_array()?.iter();
    let mut names: Vec<String> = names
        .map(|n| n.as_str().map(str::to_string))
        .collect::<Option<_>>()?;
    names.sort();
    names.dedup();
    Some(names)
}

/// A list of known names; null is all of them.
fn names(value: &Value, field: &str, known: &[String]) -> Checked<Option<Vec<String>>> {
    if value.is_null() {
        return Ok(None);
    }
    let names = listed(value)
        .ok_or_else(|| format!("{} must be a list of names, or null for all of them", field))?;
    existing(names, field, known).map(Some)
}

/// The skills to turn on, every other one off; null is none of them.
fn skills(conn: &Connection, value: &Value) -> Result<Checked<Option<Vec<String>>>> {
    let names = if value.is_null() {
        Some(Vec::new())
    } else {
        listed(value)
    };
    let Some(names) = names else {
        return Ok(Err("skills must be a list of skill names".into()));
    };
    let known = known_names(conn)?;
    Ok(existing(names, "skills", &known).map(Some))
}

/// `names`, once every one of them is known.
fn existing(names: Vec<String>, field: &str, known: &[String]) -> Checked<Vec<String>> {
    let unknown: Vec<&str> = names
        .iter()
        .filter(|n| !known.contains(n))
        .map(String::as_str)
        .collect();
    if !unknown.is_empty() {
        return Err(format!(
            "{} names what does not exist: {}",
            field,
            unknown.join(", ")
        ));
    }
    Ok(names)
}

fn flag(value: &Value, field: &str) -> Checked<bool> {
    value
        .as_bool()
        .ok_or_else(|| format!("{} must be true or false", field))
}

/// An enabled model's id; null is the default model.
fn model(conn: &Connection, value: &Value) -> Result<Checked<Option<i64>>> {
    if value.is_null() {
        return Ok(Ok(None));
    }
    let Some(id) = value.as_i64() else {
        return Ok(Err(
            "model_id must be a model's id, or null for the default model".into(),
        ));
    };
    let enabled = models::store::get(conn, id)?.is_some_and(|m| m.enabled);
    Ok(if enabled {
        Ok(Some(id))
    } else {
        Err("model_id names no enabled model".into())
    })
}

/// Put the fields `values` names into `bot`, checked in the web's order. The
/// place and the archive are the trader's own bots' only; what the built-in
/// bot is asked there the caller answers.
pub fn set(
    conn: &Connection,
    bot: &mut Bot,
    values: &Map<String, Value>,
    known: &Known,
) -> Result<Checked<()>> {
    let model_id = match values.get("model_id") {
        Some(named) => model(conn, named)?,
        None => Ok(bot.model_id),
    };
    let skills = match values.get("skills") {
        Some(named) => skills(conn, named)?,
        None => Ok(bot.skills.clone()),
    };
    Ok(words(bot, values)
        .and_then(|()| model_id.map(|id| bot.model_id = id))
        .and_then(|()| skills.map(|on| bot.skills = on))
        .and_then(|()| reach(bot, values, known)))
}

/// A new bot with the words and the look `values` names, and nothing else of
/// them: it may not trade, and it reaches every tool until its lists are set.
pub fn described(values: &Map<String, Value>) -> Checked<Bot> {
    let mut bot = Bot::blank();
    words(&mut bot, values)?;
    Some(bot)
        .filter(|bot| !bot.name.is_empty())
        .ok_or_else(|| "name is required".to_string())
}

/// The words and the look.
fn words(bot: &mut Bot, values: &Map<String, Value>) -> Checked<()> {
    for (field, value) in values {
        match field.as_str() {
            "name" => {
                bot.name = text(values, "name", NAME_CHARS)?.ok_or("name is required")?;
            }
            "description" => bot.description = text(values, "description", DESCRIPTION_CHARS)?,
            "instructions" => bot.instructions = text(values, "instructions", INSTRUCTIONS_CHARS)?,
            "color" => bot.color = text(values, "color", COLOR_CHARS)?,
            "face_color" => bot.face_color = one_of(value, "face_color", FACE_COLORS)?,
            "shape" => bot.shape = one_of(value, "shape", BODY_SHAPES)?,
            _ => {}
        }
    }
    Ok(())
}

/// What it answers with, what it may use and where its orders go.
fn reach(bot: &mut Bot, values: &Map<String, Value>, known: &Known) -> Checked<()> {
    for (field, value) in values {
        match field.as_str() {
            "reasoning_effort" => {
                bot.reasoning_effort = one_of(value, "reasoning_effort", REASONING_EFFORTS)?;
            }
            "toolkits" => bot.toolkits = names(value, "toolkits", &known.toolkits)?,
            "connectors" => bot.connectors = names(value, "connectors", &known.connectors)?,
            "may_trade" => bot.may_trade = flag(value, "may_trade")?,
            "paper" => bot.sandbox = flag(value, "paper")?,
            "archived" => bot.archived = flag(value, "archived")?,
            "position" => {
                bot.position = value.as_i64().ok_or("position must be a whole number")?;
            }
            _ => {}
        }
    }
    Ok(())
}
