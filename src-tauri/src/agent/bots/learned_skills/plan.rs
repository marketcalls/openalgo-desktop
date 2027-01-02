//! What one `skill_manage` call makes of a bot's skills, in the web's words.
//! No database: the skills come in, and what to store goes out.

use super::{Rules, Skill, MAX_BODY_CHARS, MAX_DESCRIPTION_CHARS, MAX_SKILLS};
use crate::agent::bots::lasting;
use crate::agent::bots::memory::text::{clean, mask};
use crate::agent::bots::memory::Refused;
use crate::agent::skills::registry::{is_name, MAX_NAME_CHARS};
use serde::Serialize;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    Read,
    Create,
    Patch,
    Delete,
}

impl Action {
    pub const NAMES: &'static str = "read, create, patch, delete";

    pub fn parse(name: &str) -> Option<Action> {
        Some(match name {
            "read" => Action::Read,
            "create" => Action::Create,
            "patch" => Action::Patch,
            "delete" => Action::Delete,
            _ => return None,
        })
    }
}

/// One `skill_manage` call; what it does not use is empty.
#[derive(Debug, Clone)]
pub struct Request {
    pub action: Action,
    pub name: String,
    pub description: String,
    pub body: String,
    pub old_text: String,
    pub new_text: String,
}

/// The change itself, as it is stored: no `before` for a new skill, no
/// `after` for a deleted one.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Effect {
    pub name: String,
    pub before: Option<Rules>,
    pub after: Option<Rules>,
}

impl Effect {
    /// Whether the trader can read all that is kept.
    pub fn legible(&self) -> Result<(), Refused> {
        let kept = self.after.iter();
        lasting::legible(kept.flat_map(|rules| [&rules.description, &rules.body]))
    }
}

/// What a request comes to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Plan {
    /// Nothing to store: the skill that was asked for, or that it says so
    /// already.
    Told(String),
    Change(Planned),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Planned {
    pub effect: Effect,
    /// The revision it was made from; 0 for a new skill.
    pub revision: i64,
    pub summary: String,
    pub reply: String,
}

/// Carry out `request` on `skills`, or say why it cannot be.
pub fn planned(skills: &[Skill], request: &Request) -> Result<Plan, Refused> {
    match request.action {
        Action::Read => read(skills, &request.name).map(Plan::Told),
        Action::Create => created(skills, request).map(Plan::Change),
        Action::Patch => patched(skills, request),
        Action::Delete => deleted(skills, request).map(Plan::Change),
    }
}

/// `raw` as a skill name. `changes` is a path of the skills' own routes, and
/// a key may be spelled like a name, so neither is one.
pub fn checked_name(raw: &str) -> Result<String, Refused> {
    let name = raw.trim().to_lowercase();
    if !is_name(&name) {
        return Err(Refused::new(format!(
            "A skill name is lowercase words joined by hyphens, at most {} characters, such as option-trade-plan.",
            MAX_NAME_CHARS
        )));
    }
    if name == "changes" || mask(&name) != name {
        return Err(Refused::new(
            "That cannot be a skill's name: name it for its task, such as option-trade-plan.",
        ));
    }
    Ok(name)
}

/// A skill from a file, by the rules one made here keeps.
pub fn checked(name: &str, when: &str, rules: &str) -> Result<(String, Rules), Refused> {
    let rules = Rules {
        description: description(when)?,
        body: body(rules)?,
    };
    Ok((checked_name(name)?, rules))
}

/// Words that tell two names apart no better than none.
const FILLER: [&str; 14] = [
    "a", "an", "and", "do", "for", "how", "my", "of", "rule", "rules", "skill", "task", "the", "to",
];

/// The words of `name` without filler or a plural's s, in order, so names
/// that say the same compare equal.
pub fn folded(name: &str) -> Vec<&str> {
    let mut words: Vec<&str> = name
        .split('-')
        .filter(|word| !FILLER.contains(word))
        .map(|word| match word.strip_suffix('s') {
            Some(one) if word.len() > 3 => one,
            _ => word,
        })
        .collect();
    words.sort_unstable();
    words
}

fn description(raw: &str) -> Result<String, Refused> {
    let text = clean(raw);
    if text.is_empty() {
        return Err(Refused::new(
            "A new skill needs a description: one line, Use when ...",
        ));
    }
    if text.chars().count() > MAX_DESCRIPTION_CHARS {
        return Err(Refused::new(format!(
            "A description is at most {} characters.",
            MAX_DESCRIPTION_CHARS
        )));
    }
    Ok(text)
}

fn body(raw: &str) -> Result<String, Refused> {
    let text = mask(&raw.replace("\r\n", "\n")).trim().to_string();
    if text.is_empty() {
        return Err(Refused::new(
            "A skill needs its rules: a short checklist in the trader's words.",
        ));
    }
    if text.chars().count() > MAX_BODY_CHARS {
        return Err(Refused::new(
            "A skill is at most 8,000 characters: keep only the rules.",
        ));
    }
    Ok(text)
}

fn named<'a>(skills: &'a [Skill], raw: &str) -> Result<&'a Skill, Refused> {
    let name = checked_name(raw)?;
    skills.iter().find(|s| s.name == name).ok_or_else(|| {
        let known: Vec<&str> = skills.iter().map(|s| s.name.as_str()).collect();
        let known = match known.is_empty() {
            true => "none yet".to_string(),
            false => known.join(", "),
        };
        Refused::new(format!(
            "There is no skill named {}. Your skills: {}.",
            name, known
        ))
    })
}

fn created(skills: &[Skill], request: &Request) -> Result<Planned, Refused> {
    let name = checked_name(&request.name)?;
    let description = description(&request.description)?;
    let covers = |skill: &&Skill| {
        skill.name == name
            || folded(&skill.name) == folded(&name)
            || skill.rules.description.to_lowercase() == description.to_lowercase()
    };
    if let Some(skill) = skills.iter().find(covers) {
        return Err(Refused::new(match skill.enabled {
            true => format!(
                "Your skill {} already covers this: patch it instead of creating another.",
                skill.name
            ),
            false => format!(
                "Your skill {} covers this, and the trader switched it off. Tell them they can turn it on in your Skills settings.",
                skill.name
            ),
        }));
    }
    if skills.len() >= MAX_SKILLS {
        return Err(Refused::new(format!(
            "You keep {} skills, the most there may be: patch one that covers this task, or ask the trader which to delete.",
            MAX_SKILLS
        )));
    }
    let after = Rules {
        description,
        body: body(&request.body)?,
    };
    Ok(Planned {
        summary: format!("Learned {}", name),
        reply: format!("Saved the skill {}.", name),
        revision: 0,
        effect: Effect {
            name,
            before: None,
            after: Some(after),
        },
    })
}

fn patched(skills: &[Skill], request: &Request) -> Result<Plan, Refused> {
    let skill = named(skills, &request.name)?;
    if request.old_text.trim().is_empty() {
        return Err(Refused::new(
            "A patch needs old_text: exact text from the skill, found once.",
        ));
    }
    let found = skill.rules.body.matches(&request.old_text).count();
    if found != 1 {
        return Err(Refused::new(format!(
            "old_text is in the skill {} times: read it, then copy text found exactly once.",
            found
        )));
    }
    let changed = skill
        .rules
        .body
        .replacen(&request.old_text, &request.new_text, 1);
    let after = Rules {
        body: body(&changed)?,
        description: match request.description.trim().is_empty() {
            true => skill.rules.description.clone(),
            false => description(&request.description)?,
        },
    };
    if after == skill.rules {
        return Ok(Plan::Told(format!(
            "The skill {} already says that.",
            skill.name
        )));
    }
    Ok(Plan::Change(Planned {
        summary: format!("Changed {}", skill.name),
        reply: format!("Changed the skill {}.", skill.name),
        revision: skill.revision,
        effect: Effect {
            name: skill.name.clone(),
            before: Some(skill.rules.clone()),
            after: Some(after),
        },
    }))
}

fn deleted(skills: &[Skill], request: &Request) -> Result<Planned, Refused> {
    let skill = named(skills, &request.name)?;
    Ok(Planned {
        summary: format!("Deleted {}", skill.name),
        reply: format!("Deleted the skill {}.", skill.name),
        revision: skill.revision,
        effect: Effect {
            name: skill.name.clone(),
            before: Some(skill.rules.clone()),
            after: None,
        },
    })
}

/// The skill as the model reads it.
fn read(skills: &[Skill], name: &str) -> Result<String, Refused> {
    let skill = named(skills, name)?;
    if !skill.enabled {
        return Err(Refused::new(format!(
            "The trader switched your skill {} off, so it is not read. Do the task without it, and tell them they can turn it on in your Skills settings.",
            skill.name
        )));
    }
    Ok(format!(
        "Skill {}: {}\nThe trader's rules for this task, in their words. Follow them exactly.\n\n{}",
        skill.name, skill.rules.description, skill.rules.body
    ))
}
