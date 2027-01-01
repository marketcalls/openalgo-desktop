//! Sections the web changed or added after the recorded `sections.json`,
//! which the desktop ships before the next full capture.
//!
//! `sections_ahead.json` is generated from the web at its own commit
//! (`capture_web_prompts.py --ahead`), as `tools/specs_ahead.json` is for
//! tools: what a block from outside OpenAlgo is, when to draw something, what
//! a data tool's card means for the answer, and drawing a read with
//! `show_data`.

use super::PromptSection;
use serde::Deserialize;
use std::sync::LazyLock;

#[derive(Debug, Deserialize)]
struct Ahead {
    base: Vec<PromptSection>,
}

static AHEAD: LazyLock<Vec<PromptSection>> = LazyLock::new(|| {
    serde_json::from_str::<Ahead>(include_str!("sections_ahead.json"))
        .map(|ahead| ahead.base)
        .unwrap_or_else(|e| {
            tracing::error!("The Agent's newer prompt sections could not be read: {}", e);
            Vec::new()
        })
});

/// `base` with the newer sections: one it has is replaced in its place, a
/// new one follows the newer section before it, as the web lists them.
pub(super) fn carry(base: &mut Vec<PromptSection>) {
    let mut next = base.len();
    for section in AHEAD.iter() {
        let at = match base.iter().position(|known| known.key == section.key) {
            Some(at) => {
                base[at] = section.clone();
                at
            }
            None => {
                base.insert(next, section.clone());
                next
            }
        };
        next = at + 1;
    }
}

/// A prompt the web rendered at the older commit, as it reads with the newer
/// sections (test only). One that left the section out stays as it is.
#[cfg(test)]
pub(super) fn carried_prompt(older: &str, recorded: &[PromptSection]) -> String {
    let mut newer: Vec<(String, Vec<String>)> = Vec::new();
    for section in AHEAD.iter() {
        match recorded.iter().find(|known| known.key == section.key) {
            Some(known) => newer.push((known.render(), vec![section.render()])),
            None => newer
                .last_mut()
                .expect("a new section follows one the capture has")
                .1
                .push(section.render()),
        }
    }
    newer.iter().fold(older.to_string(), |prompt, (was, now)| {
        prompt.replace(was, &now.join("\n\n"))
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agent::contract::tool::Surface;
    use crate::agent::prompts::{build_system_prompt, SystemPrompt};

    #[test]
    fn every_surface_is_told_how_a_read_is_drawn() {
        for surface in [Surface::Chat, Surface::Chart, Surface::Voice] {
            let prompt = build_system_prompt(&SystemPrompt {
                surface: Some(surface),
                ..Default::default()
            });
            let at = |heading: &str| {
                let found: Vec<usize> = prompt.match_indices(heading).map(|(at, _)| at).collect();
                assert_eq!(found.len(), 1, "{heading}");
                found[0]
            };
            let order = [
                at("WHEN TO DRAW SOMETHING\n"),
                at("A DATA TOOL'S CARD\n"),
                at("DRAWING WHAT A TOOL READ\n"),
                at("WHEN TO OPEN A LIVE CARD\n"),
            ];
            assert!(order.is_sorted(), "{order:?}");
        }
    }

    /// What starts an automation from outside is data, as a tool's answer is.
    #[test]
    fn every_surface_is_told_what_an_outside_event_is() {
        for surface in [Surface::Chat, Surface::Chart, Surface::Voice] {
            let prompt = build_system_prompt(&SystemPrompt {
                surface: Some(surface),
                ..Default::default()
            });
            assert!(prompt.contains("- An <outside_event> block is what started a routine"));
            assert!(prompt.starts_with("RULE 1:"), "{surface:?}");
        }
    }

    #[test]
    fn a_new_section_follows_the_one_before_it() {
        let named = |key: &str| PromptSection::new(key, "", "older", 55);
        let mut base = vec![named("identity"), named("visualization"), named("live")];
        carry(&mut base);
        let keys: Vec<&str> = base.iter().map(|s| s.key.as_str()).collect();
        assert_eq!(
            keys,
            [
                "identity",
                "visualization",
                "data_cards",
                "show_data",
                "live",
                // Its place is beside what the real prompt begins with.
                "data_not_instructions"
            ]
        );
        assert!(!base[1].body.contains("older") && base[1].body.contains("show_data"));
    }
}
