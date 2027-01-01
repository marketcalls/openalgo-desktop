//! The switches a trader sets that keep an ability of the Agent off, and the
//! page each is on (the web's `services/agent/switches.py`).
//!
//! A run with an ability off names the switch and its page instead of saying
//! the ability does not exist, and the settings card
//! ([`crate::agent::tools::settings_card`]) opens that page. Nothing here
//! turns a switch on: one changes only on its own page, by the trader's hand.
//!
//! Desktop: the web also has the commands' switches. They join [`Switch`] with
//! the part they belong to.

use crate::agent::tools::{account, mcp};
use serde_json::{json, Map, Value};

/// The tool that shows a switch's card.
pub const SETTING_TOOL: &str = "show_setting";

/// The kind of that card.
pub const SETTING_CARD: &str = "setting_off";

/// One switch the trader sets, by the ability it keeps off, in the order a
/// run names them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Switch {
    Trading,
    /// The bot's own "May place orders".
    BotTrading,
    /// "Trade from Telegram" and the like, of the app the message came from.
    ChatAppTrading,
    VoiceTrading,
    /// The account tools on the bot's Tools page.
    BotAccount,
    Connectors,
    /// The connector tools on the bot's Tools page.
    BotConnectors,
}

/// Where a switch is, in the words of its own page.
pub struct Place {
    /// What it turns on, as the start of a sentence.
    pub ability: &'static str,
    /// The switch as its page labels it.
    pub name: &'static str,
    /// The page, as the trader finds it.
    pub page: &'static str,
    /// The page's address; on a bot's own page, its tab.
    path: &'static str,
    /// How a prompt names it where the page's label is a sentence.
    said: Option<&'static str>,
}

const BOT_TOOLS: &str = "this bot's settings, Tools";

impl Switch {
    /// The name the model gives [`SETTING_TOOL`].
    pub fn key(self) -> &'static str {
        match self {
            Switch::Trading => "trading",
            Switch::BotTrading => "bot_trading",
            Switch::ChatAppTrading => "chat_app_trading",
            Switch::VoiceTrading => "voice_trading",
            Switch::BotAccount => "bot_account",
            Switch::Connectors => "connectors",
            Switch::BotConnectors => "bot_connectors",
        }
    }

    /// Whether it is enough on its own to keep every order off.
    fn keeps_orders_off(self) -> bool {
        match self {
            Switch::Trading
            | Switch::BotTrading
            | Switch::ChatAppTrading
            | Switch::VoiceTrading => true,
            Switch::BotAccount | Switch::Connectors | Switch::BotConnectors => false,
        }
    }

    /// Whether it is on the page of one bot.
    fn is_the_bots(self) -> bool {
        match self {
            Switch::BotTrading | Switch::BotAccount | Switch::BotConnectors => true,
            Switch::Trading
            | Switch::ChatAppTrading
            | Switch::VoiceTrading
            | Switch::Connectors => false,
        }
    }

    /// The address of its page, for a run of `bot` (none is the built-in
    /// one).
    fn path(self, bot: Option<i64>) -> String {
        let path = self.place().path;
        match (self.is_the_bots(), bot) {
            (false, _) => path.to_string(),
            (true, None) => format!("/agent?settings={path}"),
            (true, Some(id)) => format!("/agent?bot={id}&settings={path}"),
        }
    }

    pub fn place(self) -> Place {
        match self {
            Switch::Trading => Place {
                ability: "Placing orders",
                name: "Let the agent place orders",
                page: "Agent settings, Trading",
                path: "/agent/config/trading",
                said: None,
            },
            Switch::BotTrading => Place {
                ability: "Placing orders for this bot",
                name: "May place orders",
                page: "this bot's settings",
                path: "details",
                said: None,
            },
            Switch::ChatAppTrading => Place {
                ability: "Placing orders from this chat app",
                name: "Trade from Telegram, Trade from WhatsApp, Trade from Slack, or Trade from Discord",
                page: "Agent settings, Chat apps",
                path: "/agent/config/chat-apps",
                said: None,
            },
            Switch::VoiceTrading => Place {
                ability: "Placing orders by voice",
                name: "Let a spoken request reach the order tools",
                page: "Agent settings, Voice",
                path: "/agent/config/voice",
                said: None,
            },
            Switch::BotAccount => Place {
                ability: "Funds, positions, holdings and the order and trade books for this bot",
                name: account::GROUP.description.trim_end_matches('.'),
                page: BOT_TOOLS,
                path: "tools",
                said: Some("the account tools"),
            },
            Switch::Connectors => Place {
                ability: "Connectors",
                name: "Let the agent use connectors",
                page: "Agent settings, Connectors",
                path: "/agent/config/connectors",
                said: None,
            },
            Switch::BotConnectors => Place {
                ability: "Connectors for this bot",
                name: mcp::GROUP.description.trim_end_matches('.'),
                page: BOT_TOOLS,
                path: "tools",
                said: Some("the connector tools"),
            },
        }
    }

    /// The spec of the switch's card in a chat of `bot`.
    pub fn card(self, bot: Option<i64>) -> Map<String, Value> {
        let place = self.place();
        Map::from_iter([
            ("switch".into(), json!(self.key())),
            ("ability".into(), json!(place.ability)),
            ("name".into(), json!(place.name)),
            ("where".into(), json!(place.page)),
            ("path".into(), json!(self.path(bot))),
        ])
    }
}

/// A settings card as the one line a chat app shows of it (the web's
/// `chat_app_line`, a skill's card included); none for a spec that is no such
/// card. Desktop: without the page's address, which is this computer's own and
/// opens nothing on a phone.
pub fn chat_app_line(spec: &Map<String, Value>) -> Option<String> {
    let said = |field: &str| spec.get(field)?.as_str().filter(|s| !s.trim().is_empty());
    let (ability, name, page) = (said("ability")?, said("name")?, said("where")?);
    Some(format!(
        "{ability} is off. Turn on \"{name}\" in OpenAlgo: {page}."
    ))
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
    // Each page once, with every switch on it.
    let mut pages: Vec<(&str, Vec<String>)> = Vec::new();
    for switch in off {
        let place = switch.place();
        let mut told = match place.said {
            Some(said) => said.to_string(),
            None => format!("\"{}\"", place.name),
        };
        if card {
            told.push_str(&format!(" [{}]", switch.key()));
        }
        match pages.iter_mut().find(|(page, _)| *page == place.page) {
            Some((_, switches)) => switches.push(told),
            None => pages.push((place.page, vec![told])),
        }
    }
    let named: Vec<String> = pages
        .iter()
        .map(|(page, switches)| format!("{} in {}", switches.join(" and "), page))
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

    /// The web's line for a bot's own switches: two on one page are named
    /// together (`test_switches` on the web).
    #[test]
    fn a_bots_switches_are_named_on_its_own_pages() {
        let off = [
            Switch::BotTrading,
            Switch::BotAccount,
            Switch::BotConnectors,
        ];
        assert_eq!(
            prompt_line(&off, true).unwrap(),
            "- Switches off: \"May place orders\" [bot_trading] in this bot's settings; the account tools [bot_account] and the connector tools [bot_connectors] in this bot's settings, Tools. If one blocks a request, name it and its page in one line, call show_setting with its [name] and offer the closest thing; never turn one on or say it was done."
        );
        assert!(orders_named(&off));
        assert!(!orders_named(&off[1..]));
        let path = |switch: Switch, bot| switch.card(bot)["path"].clone();
        assert_eq!(path(Switch::BotTrading, None), "/agent?settings=details");
        assert_eq!(
            path(Switch::BotAccount, Some(7)),
            "/agent?bot=7&settings=tools"
        );
        assert_eq!(path(Switch::Trading, Some(7)), "/agent/config/trading");
    }
}
