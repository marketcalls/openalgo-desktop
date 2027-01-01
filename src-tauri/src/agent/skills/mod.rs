//! Skills: written guidance the Agent reads on demand (the web's
//! `services/agent/skills`). Some ship with OpenAlgo, the trader uploads
//! others, and each is off for every bot until they turn it on for it.
//!
//! - [`registry`]: the skills that ship, and where each is offered.
//! - [`embedded`]: their folders, compiled into the app.
//! - [`uploads`]: what is checked of an uploaded pack before it is kept.
//!   [`store`]: the table they are kept in. [`renamed`]: what happens when a
//!   later version ships a skill under the name of one.
//! - [`frontmatter`]: a `SKILL.md`'s frontmatter and body. [`loader`]: one
//!   skill read, its references listed and served.
//! - [`run`]: the skills one answer has on and off. [`prompt`]: what its
//!   prompt says of them.
//! - [`service`]: what the Skills settings of a bot show and change.
//!
//! The tools that serve them are `agent::tools::skills`, and
//! `agent::tools::skill_card` shows the way to turn one on; the tool that
//! saves what the OpenScript skill teaches is `agent::tools::openscript_gen`.
//! What a bot learns itself is something else: `bots::learned_skills`.
//!
//! The web reads its own skill folders live from disk so an edited `SKILL.md`
//! applies on the next message. The desktop embeds them when it is built, so
//! an edit applies with the next build, and a test pins the embedded files to
//! the repository's folders. They are loaded once, on first use.

pub mod embedded;
pub mod frontmatter;
pub mod loader;
pub mod prompt;
pub mod registry;
pub mod renamed;
pub mod run;
pub mod service;
pub mod store;
pub mod uploads;

#[cfg(test)]
mod flow_builder;
#[cfg(test)]
pub(crate) mod tests;

use loader::{load_skill, Library, LoadedSkill};
use registry::SkillSpec;
use std::sync::{Arc, LazyLock};

/// The registered skills, each loaded once (or `None`: skipped, logged).
pub struct SkillSet(Vec<(SkillSpec, Option<Arc<LoadedSkill>>)>);

impl SkillSet {
    /// Load every spec from `library`; a skill that cannot be read is
    /// skipped with one warning.
    pub fn new(specs: &[SkillSpec], library: &Library) -> SkillSet {
        let load = |spec: &SkillSpec| (spec.clone(), load_skill(spec, library).map(Arc::new));
        SkillSet(specs.iter().map(load).collect())
    }

    /// Every skill, in registry order, and what it says where it loaded.
    pub fn iter(&self) -> impl Iterator<Item = (&SkillSpec, Option<&Arc<LoadedSkill>>)> {
        self.0.iter().map(|(spec, skill)| (spec, skill.as_ref()))
    }
}

static SHIPPED: LazyLock<SkillSet> =
    LazyLock::new(|| SkillSet::new(registry::SKILLS, &Library::shipped()));

/// The skills the app ships, loaded once.
pub fn shipped() -> &'static SkillSet {
    &SHIPPED
}
