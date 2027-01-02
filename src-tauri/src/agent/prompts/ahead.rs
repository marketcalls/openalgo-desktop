//! Sections the web changed or added after the recorded `sections.json`,
//! which the desktop ships before the next full capture.
//!
//! `sections_ahead.json` is generated from the web at its own commit
//! (`capture_web_prompts.py --ahead`), as `tools/specs_ahead.json` is for
//! tools: what a block from outside OpenAlgo is, how to use the tools, what a
//! file of code looks like, when to draw something, what a data tool's card
//! means for the answer, drawing a read with `show_data`, each surface's own
//! section, the guide to writing Python that `read_sdk_guide` answers, and the
//! words around the guides to a view (`openui`).

use super::{PromptSection, Recorded};
use serde::Deserialize;
use std::sync::LazyLock;

#[derive(Debug, Deserialize)]
struct Ahead {
    base: Vec<PromptSection>,
    surfaces: SurfaceSections,
    sdk_guide: String,
    view: PromptSection,
    guides: Vec<PromptSection>,
}

/// What each surface adds. A section with no text takes a base one out.
#[derive(Debug, Deserialize)]
struct SurfaceSections {
    chat: Vec<PromptSection>,
    chart: Vec<PromptSection>,
    voice: Vec<PromptSection>,
}

static AHEAD: LazyLock<Option<Ahead>> = LazyLock::new(|| {
    serde_json::from_str(include_str!("sections_ahead.json"))
        .inspect_err(|e| {
            tracing::error!("The Agent's newer prompt sections could not be read: {}", e);
        })
        .ok()
});

/// The section on views, `{core}` where the generated core goes.
pub(super) fn view() -> Option<&'static PromptSection> {
    AHEAD.as_ref().map(|ahead| &ahead.view)
}

/// The guides in the web's order, `{guide}` where the generated one goes.
pub(super) fn guides() -> &'static [PromptSection] {
    AHEAD.as_ref().map_or(&[], |ahead| &ahead.guides)
}

/// The guide to writing Python against OpenAlgo, in the web's words.
pub(super) fn sdk_guide() -> Option<&'static str> {
    AHEAD.as_ref().map(|ahead| ahead.sdk_guide.as_str())
}

/// The recorded sections with the newer ones in their place.
pub(super) fn carry(recorded: &mut Recorded) {
    let Some(ahead) = AHEAD.as_ref() else { return };
    carry_base(&mut recorded.base, &ahead.base);
    recorded.chat = ahead.surfaces.chat.clone();
    recorded.chart = ahead.surfaces.chart.clone();
    recorded.voice = ahead.surfaces.voice.clone();
}

/// `base` with the newer sections: one it has is replaced in its place, a
/// new one follows the newer section before it, as the web lists them.
fn carry_base(base: &mut Vec<PromptSection>, newer: &[PromptSection]) {
    let mut next = base.len();
    for section in newer {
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

/// A prompt the web rendered for `surface` at the older commit, as it reads
/// with the newer sections (test only). One that left a section out stays
/// without it.
#[cfg(test)]
pub(super) fn carried_prompt(
    older: &str,
    surface: crate::agent::contract::tool::Surface,
    recorded: &Recorded,
) -> String {
    use crate::agent::contract::tool::Surface;
    let ahead = AHEAD.as_ref().expect("the newer sections parse");
    let named = |section: &PromptSection| {
        let text = section.render();
        text.replace("{agent_name}", &recorded.voice_agent_name)
    };
    let rendered = |sections: &[PromptSection], key: &str| {
        let found = sections.iter().find(|section| section.key == key);
        found.map(named).unwrap_or_default()
    };
    // Each newer section with those that are new after it.
    let mut newer: Vec<(String, Vec<String>)> = Vec::new();
    for section in &ahead.base {
        match rendered(&recorded.base, &section.key) {
            new if new.is_empty() => {
                let before = newer.last_mut().expect("a new section follows a known one");
                before.1.push(section.render());
            }
            known => newer.push((known, vec![section.render()])),
        }
    }
    let (was, now) = match surface {
        Surface::Chat => (&recorded.chat, &ahead.surfaces.chat),
        Surface::Chart => (&recorded.chart, &ahead.surfaces.chart),
        Surface::Voice => (&recorded.voice, &ahead.surfaces.voice),
    };
    let own = now.iter().map(named).filter(|text| !text.is_empty());
    newer.push((rendered(was, "surface"), own.collect()));
    let mut prompt = newer.iter().fold(older.to_string(), |prompt, (was, now)| {
        prompt.replace(was, &now.join("\n\n"))
    });
    for gone in now.iter().filter(|section| section.render().is_empty()) {
        let was = rendered(&ahead.base, &gone.key);
        prompt = prompt.replace(&format!("{was}\n\n"), "");
    }

    let view = super::openui::section().map(|section| section.render());
    let view = view.unwrap_or_default();
    let guide = rendered(&recorded.chat, "openui_lang");
    assert!(!view.is_empty() && !guide.is_empty());
    if prompt.contains(&guide) {
        return prompt.replace(&guide, &view);
    }
    // The chart panel had no section on views: it comes after the live cards.
    let live = rendered(&recorded.base, "live");
    prompt.replace(&live, &format!("{live}\n\n{view}"))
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
        let newer = ["visualization", "data_cards", "show_data"].map(|key| PromptSection {
            body: "newer".into(),
            ..named(key)
        });
        carry_base(&mut base, &newer);
        let kept: Vec<(&str, &str)> = base
            .iter()
            .map(|s| (s.key.as_str(), s.body.as_str()))
            .collect();
        assert_eq!(
            kept,
            [
                ("identity", "older"),
                ("visualization", "newer"),
                ("data_cards", "newer"),
                ("show_data", "newer"),
                ("live", "older")
            ]
        );
    }
}
