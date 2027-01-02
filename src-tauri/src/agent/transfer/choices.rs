//! What the trader chose on the review (the `choices` of a check and of an
//! import): where each bot goes, and what was ticked. Nothing that is not
//! named here is chosen.

use super::package::{Checked, Stop};
use crate::agent::bots::BUILTIN_REF;
use serde_json::{Map, Value};
use std::collections::{BTreeMap, BTreeSet};

const NEW: &str = "new";
/// Characters of the choices. All the notes a bot can hold, ticked, fit.
const MAX_CHARS: usize = 30_000;

/// Where a bot of the file goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Target {
    /// A new bot, which never trades.
    New,
    /// One here; the built-in bot for none.
    Here(Option<i64>),
}

impl Target {
    pub fn to_json(self) -> Value {
        match self {
            Target::New => NEW.into(),
            Target::Here(None) => BUILTIN_REF.into(),
            Target::Here(Some(id)) => id.into(),
        }
    }
}

/// The choices, each by a key of the file.
#[derive(Debug, Clone, Default)]
pub struct Choices {
    pub bots: BTreeMap<String, Target>,
    /// Whether the file's job and instructions take the place of the bot's.
    pub take: BTreeMap<String, bool>,
    /// The file's notes that go into the bot's own, as the review showed
    /// them.
    pub notes: BTreeMap<String, BTreeSet<String>>,
    /// The file's connectors for which a new bot is lent the one here.
    pub connectors: BTreeMap<String, bool>,
    pub settings: bool,
}

fn refused<T>(why: &str) -> Checked<T> {
    Err(Stop::refused(why))
}

fn named<'a>(
    raw: &'a Map<String, Value>,
    name: &str,
    wrong: &str,
) -> Checked<Vec<(&'a String, &'a Value)>> {
    match raw.get(name) {
        None | Some(Value::Null) => Ok(Vec::new()),
        Some(Value::Object(found)) => Ok(found.iter().collect()),
        Some(_) => refused(wrong),
    }
}

fn flags(raw: &Map<String, Value>, name: &str, wrong: &str) -> Checked<BTreeMap<String, bool>> {
    let found = named(raw, name, wrong)?;
    let flags = found.into_iter().map(|(key, value)| {
        let flag = value.as_bool().ok_or_else(|| Stop::refused(wrong))?;
        Ok((key.clone(), flag))
    });
    flags.collect()
}

fn target(value: &Value) -> Option<Target> {
    match value {
        Value::String(name) if name == NEW => Some(Target::New),
        Value::String(name) if name == BUILTIN_REF => Some(Target::Here(None)),
        id => id.as_i64().map(|id| Target::Here(Some(id))),
    }
}

pub const NO_SUCH_BOT: &str = "Choose a bot you have, the built-in bot, or a new bot.";

impl Choices {
    /// The choices a request names; none at all when it names none.
    pub fn parse(raw: &str) -> Checked<Choices> {
        if raw.chars().count() > MAX_CHARS {
            return refused("That is more ticked at once than an import takes. Tick fewer notes: the others go to the bot's memory archive, where it can look them up.");
        }
        if raw.trim().is_empty() {
            return Ok(Choices::default());
        }
        let Ok(Value::Object(raw)) = serde_json::from_str::<Value>(raw) else {
            return refused("The choices could not be read.");
        };
        let bots = named(&raw, "bots", "bots is a choice for each bot of the file.")?;
        let chosen = bots.into_iter().filter(|(_, value)| !value.is_null());
        let bots = chosen.map(|(key, value)| {
            let target = target(value).ok_or_else(|| Stop::refused(NO_SUCH_BOT))?;
            Ok((key.clone(), target))
        });
        let lines = "notes is a list of the ticked lines for each bot of the file.";
        let notes = named(&raw, "notes", lines)?
            .into_iter()
            .map(|(key, value)| {
                let ticked = value.as_array().and_then(|ticked| {
                    let texts = ticked.iter().map(|line| line.as_str().map(str::to_string));
                    texts.collect::<Option<BTreeSet<String>>>()
                });
                Ok((key.clone(), ticked.ok_or_else(|| Stop::refused(lines))?))
            });
        let settings = match raw.get("settings") {
            None | Some(Value::Null) => false,
            Some(Value::Bool(apply)) => *apply,
            Some(_) => return refused("settings is true or false."),
        };
        Ok(Choices {
            bots: bots.collect::<Checked<_>>()?,
            take: flags(
                &raw,
                "take",
                "take is true or false for each bot of the file.",
            )?,
            notes: notes.collect::<Checked<_>>()?,
            connectors: flags(
                &raw,
                "connectors",
                "connectors is true or false for each connector of the file.",
            )?,
            settings,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn why(raw: &str) -> String {
        match Choices::parse(raw) {
            Err(Stop::Refused(why)) => why,
            other => panic!("{}: {:?}", raw, other),
        }
    }

    #[test]
    fn nothing_is_chosen_that_is_not_named() {
        for raw in ["", "{}", r#"{"bots": null, "notes": null}"#] {
            let chosen = Choices::parse(raw).unwrap();
            assert!(chosen.bots.is_empty() && chosen.take.is_empty() && chosen.notes.is_empty());
            assert!(chosen.connectors.is_empty() && !chosen.settings);
        }
    }

    #[test]
    fn each_choice_is_read_and_a_wrong_one_is_refused_by_its_name() {
        let chosen = Choices::parse(
            r#"{"bots": {"builtin": "builtin", "bot-1": 7, "bot-2": "new", "bot-3": null},
                "take": {"bot-1": true}, "notes": {"bot-1": ["- a", "- a"]},
                "connectors": {"alpha": true}, "settings": true}"#,
        )
        .unwrap();
        assert_eq!(chosen.bots["builtin"], Target::Here(None));
        assert_eq!(chosen.bots["bot-1"], Target::Here(Some(7)));
        assert_eq!(chosen.bots["bot-2"], Target::New);
        assert!(!chosen.bots.contains_key("bot-3"));
        assert_eq!(chosen.notes["bot-1"].len(), 1);
        assert!(chosen.take["bot-1"] && chosen.connectors["alpha"] && chosen.settings);
        for (raw, named) in [
            (r#"{"bots": {"bot-1": true}}"#, "Choose a bot"),
            (r#"{"bots": {"bot-1": 1.5}}"#, "Choose a bot"),
            (r#"{"bots": []}"#, "bots is"),
            (r#"{"take": {"bot-1": "yes"}}"#, "take is"),
            (r#"{"notes": {"bot-1": "all"}}"#, "notes is"),
            (r#"{"connectors": {"alpha": 1}}"#, "connectors is"),
            (r#"{"settings": 1}"#, "settings is"),
            ("[]", "could not be read"),
            ("{", "could not be read"),
        ] {
            assert!(why(raw).contains(named), "{}", raw);
        }
        assert!(why(&"x".repeat(MAX_CHARS + 1)).contains("Tick fewer notes"));
    }
}
