//! Which of a file's uploaded skills are added, and under which name.

use super::names::free_name;
use crate::agent::skills::loader::SKILL_FILE;
use crate::agent::skills::registry::is_shipped;
use crate::agent::skills::store::Uploaded;
use crate::agent::skills::uploads::{Files, Pack};
use crate::agent::transfer::package::Checked;
use crate::agent::transfer::skill_packs::renamed;
use serde_json::{json, Value};
use std::borrow::Cow;
use std::collections::BTreeSet;

/// What comes of the file's uploaded skills.
#[derive(Debug, Default)]
pub struct Packs<'p> {
    pub added: Vec<Cow<'p, Pack>>,
    /// Here already, by the name the file has for each.
    skipped: Vec<&'p str>,
    renamed: Vec<Value>,
}

impl Packs<'_> {
    pub fn to_json(&self) -> Value {
        json!({
            "added": self.added.iter().map(|pack| &pack.name).collect::<Vec<_>>(),
            "skipped": self.skipped,
            "renamed": self.renamed,
        })
    }
}

/// A skill's digest as if it had no name, which finds one that was imported
/// before under another.
fn content(files: &Files) -> String {
    let mut files = files.clone();
    if let Some(text) = files.get_mut(SKILL_FILE) {
        let mut found = false;
        let lines = text.split('\n').map(|line| {
            let names = !found && line.starts_with("name:");
            found |= names;
            if names {
                "name:"
            } else {
                line
            }
        });
        *text = lines.collect::<Vec<_>>().join("\n");
    }
    Pack::of(String::new(), String::new(), files).sha256
}

/// Plan the file's skills beside `stored`, the ones there are. Each arrives
/// off for every bot.
pub fn planned<'p>(listed: &'p [Pack], stored: &[Uploaded]) -> Checked<Packs<'p>> {
    let mut names: BTreeSet<String> = stored.iter().map(|skill| skill.name.clone()).collect();
    let mut contents: BTreeSet<String> = stored.iter().map(|s| content(&s.files)).collect();
    let mut plan = Packs::default();
    for pack in listed {
        if !contents.insert(content(&pack.files)) {
            plan.skipped.push(&pack.name);
            continue;
        }
        let is_free = |name: &str| !names.contains(name) && !is_shipped(name);
        let name = free_name(&pack.name, is_free)?;
        names.insert(name.clone());
        if name == pack.name {
            plan.added.push(Cow::Borrowed(pack));
            continue;
        }
        plan.added.push(Cow::Owned(renamed(pack, &name)?));
        plan.renamed
            .push(json!({"what": "uploaded skill", "from": pack.name, "to": name}));
    }
    Ok(plan)
}
