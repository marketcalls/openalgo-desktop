//! A name is one skill. When a later version of OpenAlgo ships a skill under
//! the name of one the trader uploaded, the uploaded one is renamed at the
//! next start (the web's `catalog.settle_uploaded_names`): `backtesting`
//! becomes `backtesting-uploaded`, every bot's switch following it, so the
//! shipped skill never takes its place on a bot and starts off like any other.

use super::frontmatter::parse_skill_md;
use super::loader::SKILL_FILE;
use super::registry::{is_shipped, MAX_NAME_CHARS};
use super::store;
use super::uploads::{Files, Pack, Refused};
use crate::error::Result;
use chrono::{DateTime, Utc};
use rusqlite::Connection;

const SUFFIX: &str = "-uploaded";

/// The `number`-th name for an uploaded skill `name` that had to give it up:
/// `name-uploaded`, then `name-uploaded-2`.
fn renamed(name: &str, number: u32) -> String {
    let suffix = match number {
        1 => SUFFIX.to_string(),
        n => format!("{}-{}", SUFFIX, n),
    };
    // A skill's name is ASCII, so no character is cut in two.
    let room = MAX_NAME_CHARS.saturating_sub(suffix.len());
    let kept = name.get(..room).unwrap_or(name).trim_end_matches('-');
    format!("{}{}", kept, suffix)
}

/// Whether `new` is a name [`renamed`] gives the uploaded skill `name`.
pub fn renamed_from(new: &str, name: &str) -> bool {
    let Some((_, number)) = new.rsplit_once(SUFFIX) else {
        return false;
    };
    let number = match number.strip_prefix('-') {
        None if number.is_empty() => Some(1),
        digits => digits.and_then(|d| d.parse().ok()),
    };
    number.is_some_and(|n| renamed(name, n) == new)
}

/// `files` with their `SKILL.md` naming the skill `name`.
pub fn named(mut files: Files, name: &str) -> std::result::Result<Files, Refused> {
    let text = files.get(SKILL_FILE).cloned().unwrap_or_default();
    let mut found = false;
    let lines = text.split('\n').enumerate().map(|(i, line)| {
        if i > 0 && !found && line.starts_with("name:") {
            found = true;
            return format!("name: {}", name);
        }
        line.to_string()
    });
    let text = lines.collect::<Vec<String>>().join("\n");
    let says = parse_skill_md(&text).is_ok_and(|md| md.text("name") == Some(name));
    if !says {
        return Err(Refused(format!(
            "Write the skill's name on one line of the {} frontmatter, as name: {}, and upload it \
             again.",
            SKILL_FILE, name
        )));
    }
    files.insert(SKILL_FILE.to_string(), text);
    Ok(files)
}

/// Rename each uploaded skill whose name a shipped one now has, and answer
/// the new names.
pub fn settle(conn: &Connection, now: DateTime<Utc>) -> Result<Vec<String>> {
    settle_with(conn, now, is_shipped)
}

pub(super) fn settle_with(
    conn: &Connection,
    now: DateTime<Utc>,
    is_taken: impl Fn(&str) -> bool,
) -> Result<Vec<String>> {
    let mut names = store::names(conn)?;
    let mut moved = Vec::new();
    for name in names.clone().iter().filter(|name| is_taken(name)) {
        let free = |new: &String| !is_taken(new) && !names.contains(new);
        let Some(new) = (1..).map(|n| renamed(name, n)).find(free) else {
            continue;
        };
        let Some(stored) = store::get(conn, name)? else {
            continue;
        };
        let files = named(stored.files.clone(), &new).unwrap_or(stored.files);
        store::rename(
            conn,
            name,
            &Pack::of(new.clone(), stored.description, files),
            now,
        )?;
        tracing::warn!(
            "The uploaded skill {} is now {}: a skill that ships with OpenAlgo has its name",
            name,
            new
        );
        names.push(new.clone());
        moved.push(new);
    }
    Ok(moved)
}
