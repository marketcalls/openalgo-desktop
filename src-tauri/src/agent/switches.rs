//! The switches a trader sets that keep an ability of the Agent off, and the
//! page each is on (the web's `services/agent/switches.py`).
//!
//! A run with an ability off names the switch and its page instead of saying
//! the ability does not exist, and the settings card
//! ([`crate::agent::tools::settings_card`]) opens that page. Nothing here
//! turns a switch on: one changes only on its own page, by the trader's hand.
//!
//! Desktop: the web also has a bot's, a chat app's and the commands' switches.
//! Each joins [`Switch`] with the part it belongs to.

use serde_json::{json, Map, Value};

/// The tool that shows a switch's card.
pub const SETTING_TOOL: &str = "show_setting";

/// The kind of that card.
pub const SETTING_CARD: &str = "setting_off";

/// One switch the trader sets, by the ability it keeps off.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Switch {
    Trading,
    VoiceTrading,
    Connectors,
}

/// Where a switch is, in the words of its own page.
pub struct Place {
    /// What it turns on, as the start of a sentence.
    pub ability: &'static str,
    /// The switch as its page labels it.
    pub name: &'static str,
    /// The page, as the trader finds it.
    pub page: &'static str,
    pub path: &'static str,
}

impl Switch {
    /// The name the model gives [`SETTING_TOOL`].
    pub fn key(self) -> &'static str {
        match self {
            Switch::Trading => "trading",
            Switch::VoiceTrading => "voice_trading",
            Switch::Connectors => "connectors",
        }
    }

    /// Whether it is enough on its own to keep every order off.
    fn keeps_orders_off(self) -> bool {
        match self {
            Switch::Trading | Switch::VoiceTrading => true,
            Switch::Connectors => false,
        }
    }

    pub fn place(self) -> Place {
        match self {
            Switch::Trading => Place {
                ability: "Placing orders",
                name: "Let the agent place orders",
                page: "Agent settings, Trading",
                path: "/agent/config/trading",
            },
            Switch::VoiceTrading => Place {
                ability: "Placing orders by voice",
                name: "Let a spoken request reach the order tools",
                page: "Agent settings, Voice",
                path: "/agent/config/voice",
            },
            Switch::Connectors => Place {
                ability: "Connectors",
                name: "Let the agent use connectors",
                page: "Agent settings, Connectors",
                path: "/agent/config/connectors",
            },
        }
    }

    /// The spec of the switch's card.
    pub fn card(self) -> Map<String, Value> {
        let place = self.place();
        Map::from_iter([
            ("switch".into(), json!(self.key())),
            ("ability".into(), json!(place.ability)),
            ("name".into(), json!(place.name)),
            ("where".into(), json!(place.page)),
            ("path".into(), json!(place.path)),
        ])
    }
}

/// Whether one of `off` keeps orders off.
pub fn orders_named(off: &[Switch]) -> bool {
    off.iter().any(|s| s.keeps_orders_off())
}

/// The keys of `off`, as the model reads them.
pub fn keys(off: &[Switch]) -> String {
    off.iter().map(|s| s.key()).collect::<Vec<_>>().join(", ")
}

/// The one line that tells a run which switches are off and how to answer a
/// request one of them keeps off; none when none is off. `card`: the run is
/// offered [`SETTING_TOOL`].
pub fn prompt_line(off: &[Switch], card: bool) -> Option<String> {
    if off.is_empty() {
        return None;
    }
    let named: Vec<String> = off
        .iter()
        .map(|switch| {
            let place = switch.place();
            let tag = match card {
                true => format!(" [{}]", switch.key()),
                false => String::new(),
            };
            format!("\"{}\"{} in {}", place.name, tag, place.page)
        })
        .collect();
    let show = match card {
        true => format!(", call {SETTING_TOOL} with its [name]"),
        false => String::new(),
    };
    Some(format!(
        "- Switches off: {}. If one blocks a request, name it and its page in one line{} and offer the closest thing; never turn one on or say it was done.",
        named.join("; "),
        show
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Each card's button opens a page the Agent's settings have, and the
    /// switch is named as that page labels it (read from the page itself).
    #[test]
    fn each_switch_is_named_as_its_own_page_names_it() {
        let root = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../src/components/agent/config/"
        );
        let read = |file: &str| {
            std::fs::read_to_string(format!("{root}{file}"))
                .unwrap_or_else(|e| panic!("{file}: {e}"))
        };
        let sections = read("sections.ts");
        for (switch, file) in [
            (Switch::Trading, "TradingRow.tsx"),
            (Switch::VoiceTrading, "VoicePanel.tsx"),
            (Switch::Connectors, "McpPanel.tsx"),
        ] {
            let place = switch.place();
            assert!(read(file).contains(place.name), "{}", place.name);
            let slug = place.path.strip_prefix("/agent/config/").unwrap();
            assert!(sections.contains(&format!("slug: '{slug}'")), "{slug}");
            let title = place.page.strip_prefix("Agent settings, ").unwrap();
            assert!(sections.contains(&format!("title: '{title}'")), "{title}");
        }
    }

    /// The web's own line for the same switches (`switches.prompt_lines`).
    #[test]
    fn a_run_is_told_the_switch_and_its_page_in_the_webs_words() {
        assert_eq!(
            prompt_line(&[Switch::Trading, Switch::Connectors], true).unwrap(),
            "- Switches off: \"Let the agent place orders\" [trading] in Agent settings, Trading; \"Let the agent use connectors\" [connectors] in Agent settings, Connectors. If one blocks a request, name it and its page in one line, call show_setting with its [name] and offer the closest thing; never turn one on or say it was done."
        );
        assert_eq!(
            prompt_line(&[Switch::VoiceTrading], false).unwrap(),
            "- Switches off: \"Let a spoken request reach the order tools\" in Agent settings, Voice. If one blocks a request, name it and its page in one line and offer the closest thing; never turn one on or say it was done."
        );
        assert_eq!(prompt_line(&[], true), None);
    }
}
