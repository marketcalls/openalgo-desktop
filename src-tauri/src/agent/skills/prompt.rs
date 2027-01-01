//! What a prompt says of skills (the web's `services/agent/skills/prompt.py`):
//! the ones its bot can read, and the names of those that are off.
//!
//! Progressive disclosure: the prompt carries only each skill's name, its
//! description and the notes on how to apply it here. The instructions and
//! the reference pages are fetched with the skill tools when a job calls
//! for them, so a 34k-character reference costs nothing on a turn that does
//! not need it.

use super::loader::LoadedSkill;
use super::run::RunSkills;
use crate::agent::contract::policy::SectionSource;
use crate::agent::contract::tool::{BotScope, Capabilities, Surface};
use crate::agent::prompts::untrusted::wrap_attachment;
use crate::agent::prompts::PromptSection;
use crate::agent::tools::skill_card::SHOW_SKILL_SETTING;
use crate::state::AppState;

/// Sort weight: after the code-writing rules (50), before the drawing rules
/// (55).
pub const SKILLS_SECTION_ORDER: i64 = 52;

/// What the section costs a message beside its skills, with any skill on.
pub const PREAMBLE: &str =
    "Some authoring jobs have a skill: written guidance you read on demand. Before
writing anything a skill below covers, call get_skill_instructions for it, then
get_skill_reference for each page those instructions tell you to read. Never
write it from memory. Instructions already read in this conversation need not be
fetched again.

The skills were written for a reader that can run commands and write files. You
cannot, so where a skill says to run something, do what its \"Here\" note says
instead.";

/// The section for the skills an answer has on, or `None` when none of them
/// can be read, so a run is never taught tools it does not have.
pub fn skills_section(skills: &RunSkills) -> Option<PromptSection> {
    let entries: Vec<String> = skills.readable().map(entry).collect();
    if entries.is_empty() {
        return None;
    }
    Some(PromptSection::new(
        "skills",
        "SKILLS",
        &format!("{}\n\n{}", PREAMBLE, entries.join("\n")),
        SKILLS_SECTION_ORDER,
    ))
}

/// One skill's lines in the section: what it costs a message while it is on.
///
/// SECURITY: an uploaded skill's description is fenced as an attachment, so
/// its words carry no more authority than a file the trader attached.
pub fn entry(skill: &LoadedSkill) -> String {
    let about = if skill.uploaded {
        wrap_attachment(&skill.name, &skill.description, &[])
    } else {
        skill.description.clone()
    };
    let notes: Vec<&str> = skill.agent_notes.split_whitespace().collect();
    format!("- {}: {}\n  Here: {}", skill.name, about, notes.join(" "))
}

/// The names of the skills that are off, so a request for one is not a dead
/// end. What a skill says comes only with it on.
pub fn off_section(skills: &RunSkills) -> Option<PromptSection> {
    if skills.off().is_empty() {
        return None;
    }
    let names: Vec<&str> = skills.off().iter().map(|off| off.name.as_str()).collect();
    Some(PromptSection::new(
        "skills_off",
        "SKILLS OFF",
        &format!(
            "Off for you: {}. Asked for one, call {} with its name. Only the trader turns skills on.",
            names.join(", "),
            SHOW_SKILL_SETTING
        ),
        SKILLS_SECTION_ORDER,
    ))
}

/// The two sections on every run, registered with the Agent at startup.
pub struct SkillsSection;

impl SectionSource for SkillsSection {
    fn sections(
        &self,
        _app: &AppState,
        _surface: Surface,
        _caps: &Capabilities,
        scope: &BotScope,
    ) -> Vec<PromptSection> {
        [skills_section(&scope.skills), off_section(&scope.skills)]
            .into_iter()
            .flatten()
            .collect()
    }
}
