//! The skills of one answer, read once when it starts (the web's
//! `catalog.for_run`): those its bot has on and the surface offers, and the
//! names of those it offers that are off.
//!
//! The prompt lists only the first and the tools read only those, so a skill
//! that is off costs an answer nothing beyond its name, and what it says
//! reaches no model.

use super::loader::{uploaded_skill, LoadedSkill};
use super::{registry, shipped, store, SkillSet};
use crate::agent::contract::tool::{Surface, Surfaces};
use rusqlite::Connection;
use std::sync::Arc;

/// Where an uploaded skill is offered: where the skill tools are.
pub const UPLOADED_ON: Surfaces = Surfaces::CHAT_AND_CHART;

/// A skill that is on, with what it says where that could be read.
#[derive(Debug, Clone, PartialEq, Eq)]
struct On {
    name: String,
    /// The trader uploaded it.
    uploaded: bool,
    skill: Option<Arc<LoadedSkill>>,
}

/// A skill that is off.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Off {
    pub name: String,
    pub title: String,
}

/// The skills of one answer. None at all by default.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RunSkills {
    on: Vec<On>,
    off: Vec<Off>,
}

/// What the name of a skill comes to in an answer.
#[derive(Debug, PartialEq, Eq)]
pub enum Named<'a> {
    On(&'a LoadedSkill),
    /// On, and it cannot be read.
    Unreadable,
    Off(&'a Off),
    Unknown,
}

impl RunSkills {
    /// The skills of `set` that `surface` offers, the ones in `names` on.
    pub fn of(set: &SkillSet, names: &[String], surface: Surface) -> RunSkills {
        let mut found = RunSkills::default();
        for (spec, skill) in set.iter().filter(|(spec, _)| spec.offered_on(surface)) {
            found.add((spec.name, spec.title), false, names, || skill.cloned());
        }
        found
    }

    /// What `surface` offers now, the trader's uploaded skills among them.
    /// Those that cannot be read cost the answer only themselves.
    pub fn read(conn: &Connection, names: &[String], surface: Surface) -> RunSkills {
        let mut found = RunSkills::of(shipped(), names, surface);
        if !UPLOADED_ON.contains(surface) {
            return found;
        }
        let uploaded = store::names(conn).unwrap_or_else(|e| {
            tracing::error!("The uploaded skills are off for this answer: {}", e);
            Vec::new()
        });
        let uploaded = uploaded.iter().map(String::as_str);
        for name in uploaded.filter(|name| !registry::is_shipped(name)) {
            found.add((name, name), true, names, || uploaded_one(conn, name));
        }
        found
    }

    fn add(
        &mut self,
        (name, title): (&str, &str),
        uploaded: bool,
        wanted: &[String],
        load: impl FnOnce() -> Option<Arc<LoadedSkill>>,
    ) {
        let name = name.to_string();
        if wanted.contains(&name) {
            self.on.push(On {
                name,
                uploaded,
                skill: load(),
            });
        } else {
            self.off.push(Off {
                name,
                title: title.to_string(),
            });
        }
    }

    /// Whether the bot has any skill on here.
    pub fn any_on(&self) -> bool {
        !self.on.is_empty()
    }

    /// Whether one that is on was uploaded: text of somebody's the trader
    /// chose, which the prompt of this answer describes.
    pub fn any_uploaded_on(&self) -> bool {
        self.on.iter().any(|on| on.uploaded)
    }

    /// The names of the skills that are on, the shipped ones first.
    pub fn names_on(&self) -> Vec<&str> {
        self.on.iter().map(|on| on.name.as_str()).collect()
    }

    /// The skills that are on and can be read.
    pub fn readable(&self) -> impl Iterator<Item = &LoadedSkill> {
        self.on.iter().filter_map(|on| on.skill.as_deref())
    }

    pub fn off(&self) -> &[Off] {
        &self.off
    }

    /// The skill a model names, its case and the space around it ignored.
    pub fn named(&self, raw: &str) -> Named<'_> {
        let wanted = raw.trim().to_lowercase();
        if let Some(on) = self.on.iter().find(|on| on.name == wanted) {
            return on.skill.as_deref().map_or(Named::Unreadable, Named::On);
        }
        let off = self.off.iter().find(|off| off.name == wanted);
        off.map_or(Named::Unknown, Named::Off)
    }
}

fn uploaded_one(conn: &Connection, name: &str) -> Option<Arc<LoadedSkill>> {
    let told = |e: &dyn std::fmt::Display| {
        tracing::warn!("The uploaded skill {} cannot be read: {}", name, e);
    };
    let stored = store::get(conn, name).inspect_err(|e| told(e)).ok()??;
    uploaded_skill(name, &stored.description, stored.files)
        .inspect_err(|e| told(e))
        .map(Arc::new)
        .ok()
}
