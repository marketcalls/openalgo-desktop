//! A run is told how to use the tools it is offered, and nothing of the
//! others (the web's `for_toolkits`, openalgo#2602).
//!
//! A section names the toolkits whose tools it teaches. A bot with the market
//! data tools alone is not taught to write a view: that is a few thousand
//! characters with every message, and it has the model call what it was never
//! given. What is offered is one answer, the run's scope
//! ([`BotScope::may_use`]), for the tools and for the prompt.
//!
//! What another part adds to a prompt (memory, skills, connectors, check-backs,
//! watches, web sources) goes by the same scope where it is made, before
//! anything is read for it.
//!
//! [`BotScope::may_use`]: crate::agent::contract::tool::BotScope::may_use

use super::PromptSection;

/// `sections` without those that teach only toolkits the run is not offered.
/// What stands in for one takes its place.
pub(super) fn taught(
    sections: Vec<PromptSection>,
    offered: impl Fn(&str) -> bool,
) -> Vec<PromptSection> {
    let told = |mut section: PromptSection| {
        while !section.toolkits.is_empty() && !section.toolkits.iter().any(|key| offered(key)) {
            section = *section.fallback?;
        }
        Some(section)
    };
    sections.into_iter().filter_map(told).collect()
}

/// The web's own answer to which sections a run is told, for the tests that
/// look at whole runs.
#[cfg(test)]
pub(in crate::agent) mod testing {
    use super::super::{sections_for, PromptSection};
    use crate::agent::contract::tool::Surface;
    use serde_json::Value;

    /// Of the sections that teach a toolkit, those the web keeps for a run with
    /// one toolkit alone, by surface and toolkit: 0 for the section, 1 for what
    /// stands in for it.
    pub fn recorded() -> Value {
        let path = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/fixtures/agent/prompts.json"
        );
        let whole: Value = serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
        whole["taught"].clone()
    }

    /// What `down` fallbacks from `section` say.
    pub fn standing_in(mut section: PromptSection, down: u64) -> PromptSection {
        for _ in 0..down {
            section = *section.fallback.expect("the web has one there");
        }
        section
    }

    /// The prompt's own sections (no run's state, no other part's) as the web
    /// tells them to a run with `toolkits` on `surface`.
    pub fn web_tells(surface: Surface, toolkits: &[String]) -> String {
        let recorded = recorded();
        let by_toolkit = &recorded[surface.as_str()];
        let kept = |section: PromptSection| {
            if section.toolkits.is_empty() {
                return Some(section.render());
            }
            let of = toolkits
                .iter()
                .map(|toolkit| &by_toolkit[toolkit][&section.key]);
            let down = of.filter_map(Value::as_u64).min()?;
            Some(standing_in(section, down).render())
        };
        let sections = sections_for(surface, &[], None, None);
        let told: Vec<String> = sections.into_iter().filter_map(kept).collect();
        told.join("\n\n")
    }
}

#[cfg(test)]
mod tests {
    use super::super::{sections_for, Recorded, RECORDED};
    use super::testing::{recorded, standing_in};
    use super::*;
    use crate::agent::contract::tool::{BotScope, Surface};
    use crate::agent::prompts::{build_system_prompt, SystemPrompt};
    use crate::agent::tools::TOOLKITS;
    use std::collections::BTreeSet;

    const SURFACES: [Surface; 3] = [Surface::Chat, Surface::Chart, Surface::Voice];

    fn of(key: &str, toolkits: &[&str], fallback: Option<PromptSection>) -> PromptSection {
        PromptSection {
            toolkits: toolkits.iter().map(|t| t.to_string()).collect(),
            fallback: fallback.map(Box::new),
            ..PromptSection::new(key, "", key, 50)
        }
    }

    fn told(sections: Vec<PromptSection>, offered: &[&str]) -> Vec<String> {
        let kept = taught(sections, |key| offered.contains(&key));
        kept.into_iter().map(|section| section.body).collect()
    }

    /// The web's `test_a_bot_without_a_sections_toolkits_is_not_taught_it`, and
    /// what stands in for a section.
    #[test]
    fn a_section_is_told_where_one_of_its_toolkits_is_offered() {
        let all = || {
            vec![
                of("always", &[], None),
                of("either", &["market", "viz"], None),
                of("views", &["openui"], None),
                of(
                    "guide",
                    &["sdk_guide"],
                    Some(of("short", &["ask"], Some(of("whole", &[], None)))),
                ),
            ]
        };
        assert_eq!(told(all(), &["viz"]), ["always", "either", "whole"]);
        assert_eq!(
            told(all(), &["openui", "ask"]),
            ["always", "views", "short"]
        );
        assert_eq!(told(all(), &["sdk_guide"]), ["always", "guide"]);
        assert_eq!(told(all(), &[]), ["always", "whole"]);
        assert_eq!(taught(all(), |_| true), all());
    }

    /// The web's own answer for every surface and each of its toolkits alone.
    #[test]
    fn each_toolkit_alone_is_taught_what_the_web_teaches_it() {
        let recorded = recorded();
        let mut asked = 0;
        for surface in SURFACES {
            let by_toolkit = recorded[surface.as_str()].as_object().unwrap();
            for (toolkit, web) in by_toolkit {
                for section in sections_for(surface, &[], None, None) {
                    if section.toolkits.is_empty() {
                        continue;
                    }
                    let ours = taught(vec![section.clone()], |key| key == toolkit);
                    let down = web.get(&section.key).map(|down| down.as_u64().unwrap());
                    let (key, web) = (section.key.clone(), down.map(|n| standing_in(section, n)));
                    assert_eq!(ours.first(), web.as_ref(), "{surface:?}, {toolkit}: {key}");
                    asked += 1;
                }
            }
        }
        assert!(asked > 500, "{asked}");
    }

    /// Every toolkit that a recorded section names, what stands in for it and
    /// the guides included.
    fn named(recorded: &Recorded) -> BTreeSet<(String, String)> {
        let surfaces = [&recorded.chat, &recorded.chart, &recorded.voice];
        let sections = surfaces
            .into_iter()
            .chain([&recorded.base, &recorded.guides]);
        let mut named = BTreeSet::new();
        for section in sections.flatten().chain([&recorded.view]) {
            let mut next = Some(section);
            while let Some(told) = next {
                let keys = told.toolkits.iter();
                named.extend(keys.map(|toolkit| (told.key.clone(), toolkit.clone())));
                next = told.fallback.as_deref();
            }
        }
        named
    }

    /// A key that no toolkit of ours has would take its section from every bot
    /// with a list of tools, and nobody would be told.
    #[test]
    fn every_toolkit_a_section_teaches_is_one_of_ours() {
        let ours: BTreeSet<&str> = TOOLKITS.iter().map(|group| group.key).collect();
        let named = named(&RECORDED);
        assert!(named.len() >= 14, "{named:?}");
        for (section, toolkit) in named {
            assert!(
                ours.contains(toolkit.as_str()),
                "the section {section} teaches {toolkit}, which is no toolkit here"
            );
        }
    }

    /// A bot with every tool is told all there is, whatever the keys are.
    #[test]
    fn a_run_that_is_offered_everything_is_told_everything() {
        for surface in SURFACES {
            let prompt = |scope: Option<&BotScope>| {
                build_system_prompt(&SystemPrompt {
                    surface: Some(surface),
                    scope,
                    ..Default::default()
                })
            };
            assert_eq!(prompt(Some(&BotScope::default())), prompt(None));
            for heading in [
                "DRAWING A VIEW\n",
                "TECHNICAL INDICATORS\n",
                "WHEN TO OPEN A LIVE CARD\n",
            ] {
                assert!(prompt(None).contains(heading), "{surface:?}: {heading}");
            }
        }
    }
}
