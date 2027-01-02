//! What an answer is told of its tools is what it is offered, whoever starts
//! it and whatever its bot may use (the web's `TestPromptTies` in
//! `test_agent_bots.py`, over whole answers). The chat apps' answers are
//! looked at the same way in `chat_apps::tests::offered`.

use super::bots::{approval, ask, change, live, made, said, sbin};
use super::live::idle;
use super::quick_model::{with_quick, QUICK};
use super::*;
use crate::agent::bots::{self, Bot};
use crate::agent::contract::tool::{BotScope, Surface};
use crate::agent::prompts::toolkits::testing::web_tells;
use crate::agent::tools::directory::DESCRIBE_TOOL;
use crate::agent::tools::{phrases, TOOLKITS};
use std::collections::BTreeSet;

/// What teaches tools, and the tools it teaches: told where one of them is
/// offered, and nowhere else.
const TEACHES: &[(&str, &[&str])] = &[
    ("TECHNICAL INDICATORS\n", &["compute_indicator"]),
    (
        "WHEN TO DRAW SOMETHING\n",
        &[
            "get_quote",
            "show_instrument",
            "plot_price_chart",
            "render_ui",
            "show_data",
        ],
    ),
    ("A DATA TOOL'S CARD\n", &["get_quote", "get_funds"]),
    ("DRAWING WHAT A TOOL READ\n", &["show_data"]),
    (
        "WHEN TO OPEN A LIVE CARD\n",
        &["show_instrument", "stream_quotes"],
    ),
    ("DRAWING A VIEW\n", &["render_ui"]),
    ("Call `read_ui_guide` with topic", &["read_ui_guide"]),
    ("Call `read_sdk_guide`", &["read_sdk_guide"]),
    ("\nMEMORY\n- You keep a memory", &["memory_update"]),
    ("SKILLS OFF\n", &["show_skill_setting"]),
];

/// The tools a text names.
fn named(text: &str) -> BTreeSet<&str> {
    let tools: BTreeSet<&str> = phrases::names().collect();
    text.split(|c: char| !c.is_ascii_alphanumeric() && c != '_')
        .filter(|word| tools.contains(word))
        .collect()
}

/// The tools a request to the model offers: those sent whole, and those with a
/// line in the directory.
fn offered(request: &Value) -> BTreeSet<String> {
    let mut offered = BTreeSet::new();
    for tool in request["tools"].as_array().into_iter().flatten() {
        let (name, about) = (&tool["function"]["name"], &tool["function"]["description"]);
        offered.insert(name.as_str().unwrap().to_string());
        if name == DESCRIBE_TOOL {
            let lines = about.as_str().unwrap().lines();
            let listed = lines.filter_map(|line| line.strip_prefix("- ")?.split_once(": "));
            offered.extend(listed.map(|(name, _)| name.to_string()));
        }
    }
    offered
}

/// The toolkits of a bot that was given `chosen`, and what every bot has.
pub(crate) fn of_a_bot(chosen: &[&str]) -> BotScope {
    let bot = Bot {
        toolkits: Some(chosen.iter().map(|key| key.to_string()).collect()),
        ..Bot::default()
    };
    bot.scope(TOOLKITS, false)
}

/// The prompt of `request` teaches the tools it offers and names no other,
/// but where the web's own words to such a run do; its prompt and its tools.
pub(crate) fn right(
    request: &Value,
    surface: Surface,
    scope: &BotScope,
) -> (String, BTreeSet<String>) {
    let prompt = request["messages"][0]["content"].as_str().unwrap();
    let offered = offered(request);
    for (told, tools) in TEACHES {
        assert_eq!(
            prompt.contains(told),
            tools.iter().any(|tool| offered.contains(*tool)),
            "{surface:?}, {scope:?}: {told:?} with {offered:?}"
        );
    }
    let toolkits: Vec<String> = TOOLKITS
        .iter()
        .filter(|group| scope.may_use(group.key))
        .map(|group| group.key.to_string())
        .collect();
    let web = web_tells(surface, &toolkits);
    let web = named(&web);
    for tool in named(prompt) {
        assert!(
            offered.contains(tool) || web.contains(tool),
            "{surface:?}, {scope:?}: it is told of {tool}, which it does not have"
        );
    }
    (prompt.to_string(), offered)
}

/// Each toolkit alone, on every surface. The chart's Assistant is the built-in
/// bot, so it is that bot's tools that are chosen here.
#[tokio::test]
async fn a_bot_with_one_toolkit_is_told_of_no_tool_it_does_not_have() {
    let live = live(vec![]).await;
    let h = &live.h;
    let mut asked = 0;
    for toolkit in bots::choices(TOOLKITS).map(|group| group.key) {
        change(h, "builtin", json!({"toolkits": [toolkit]})).await;
        for surface in [Surface::Chat, Surface::Chart, Surface::Voice] {
            h.fake.push(said("Hi."));
            ask(h, json!({"surface": surface.as_str(), "web_search": true})).await;
            let (_, offered) = right(&h.fake.sent()[asked], surface, &of_a_bot(&[toolkit]));
            // Orders follow the trading switch: the list takes none away.
            assert!(offered.contains("place_order"), "{toolkit}");
            asked += 1;
        }
    }
    assert!(asked > 45, "{asked}");
    // And with every toolkit, the built-in bot as it ships.
    change(h, "builtin", json!({"toolkits": null})).await;
    for surface in [Surface::Chat, Surface::Chart, Surface::Voice] {
        h.fake.push(said("Hi."));
        ask(h, json!({"surface": surface.as_str(), "web_search": true})).await;
        let sent = h.fake.sent();
        let (prompt, offered) = right(&sent[asked], surface, &BotScope::default());
        assert!(prompt.contains("DRAWING A VIEW\n"), "{surface:?}");
        assert!(offered.contains("read_ui_guide"), "{surface:?}");
        asked += 1;
    }
}

/// The answer after an approval has the tools and the words its question had,
/// beside the chart as in the chat.
#[tokio::test]
async fn an_approved_answer_is_told_what_its_question_was() {
    let live = live(vec![]).await;
    let h = &live.h;
    change(h, "builtin", json!({"toolkits": ["market", "live"]})).await;
    let scope = of_a_bot(&["market", "live"]);
    for (n, surface) in [Surface::Chat, Surface::Chart].into_iter().enumerate() {
        h.fake.push(sbin());
        h.fake.push(said("Placed."));
        let (_, frames) = ask(h, json!({"surface": surface.as_str()})).await;
        let mut yes = approval(&frames);
        yes["surface"] = json!(surface.as_str());
        let (s, _, raw) = h.chat("/agent/api/chat/confirm", yes).await;
        assert_eq!(s, StatusCode::OK, "{raw}");
        idle(h).await;
        let sent = h.fake.sent();
        let (asked, before) = right(&sent[2 * n], surface, &scope);
        let (approved, after) = right(&sent[2 * n + 1], surface, &scope);
        assert_eq!(before, after, "{surface:?}");
        // When it was approved is all that is new.
        let (start, rest) = approved.split_once("RIGHT NOW\n").unwrap();
        let (_, end) = rest.split_once("\n\n").unwrap();
        assert_eq!(format!("{start}{end}"), asked, "{surface:?}");
    }
}

/// The quick model has the toolkits of its bot, less the orders.
#[tokio::test]
async fn the_quick_model_is_told_what_it_is_offered() {
    let h = with_quick(vec![]).await;
    h.ctx().agent.set_toolkits(TOOLKITS);
    let desk = json!({"name": "Desk", "may_trade": true, "toolkits": ["openui", "ask"]});
    let desk = made(&h, desk).await;
    for (bot, scope) in [
        (json!(desk), of_a_bot(&["openui", "ask"])),
        (Value::Null, BotScope::default()),
    ] {
        h.fake.push(said("A sold call over shares you hold."));
        let body = json!({"message": "What is a covered call?", "bot_id": bot,
            "trading_enabled": true});
        let (s, _, raw) = h.chat("/agent/api/chat/stream", body).await;
        assert_eq!(s, StatusCode::OK, "{raw}");
        idle(&h).await;
        let sent = h.fake.sent();
        let request = sent.last().unwrap();
        assert_eq!(request["model"], QUICK);
        let (prompt, offered) = right(request, Surface::Chat, &scope);
        assert!(prompt.contains("DRAWING A VIEW\n") && !offered.contains("place_order"));
    }
}
