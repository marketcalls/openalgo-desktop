//! What the model is told about each tool, exactly as the web tells it.
//!
//! `specs.json` beside this file is generated from the web by
//! `scripts/agent/capture_web_tools.py`: agno builds every web toolkit as a
//! web run does, and the file keeps, per tool of the toolkits this version
//! builds, the description and the JSON-schema arguments the model is sent
//! (agno's shape and order) and whether the run pauses for the trader's
//! approval. A tool takes its [`ToolSpec`] from here with [`web`], so the
//! wording is never retyped, and `spec_contract` pins every registered tool
//! against the web capture in `tests/fixtures/agent/tools.json`.
//!
//! Both captured files stay what the capture wrote at their `web_commit`.
//! A web change to a description that the desktop ships before the next
//! capture is a hunk in `carried.json` (written by hand), applied here as
//! the specs load and by the contract to the capture it compares with, so
//! a re-capture never loses it and a capture's stamp stays true.
//!
//! A tool whose arguments changed too, or that is new on the web, is in
//! `specs_ahead.json`: the same script records it alone from a later web
//! commit (`--ahead`), and it stands in place of the older entry until a
//! full capture has it. It is generated as well, so an argument the model is
//! offered is always one the web offers.

use crate::agent::contract::tool::ToolSpec;
use serde::Deserialize;
use serde_json::Value;
use std::borrow::Cow;
use std::sync::LazyLock;

/// One web change carried onto a captured description: `from` becomes
/// `to` in tool `tool`'s text, as web commit `web_commit` changed it.
#[derive(Deserialize)]
struct Hunk {
    tool: String,
    web_commit: String,
    from: String,
    to: String,
}

#[derive(Deserialize)]
struct Carried {
    hunks: Vec<Hunk>,
}

static CARRIED: LazyLock<Vec<Hunk>> = LazyLock::new(|| {
    serde_json::from_str::<Carried>(include_str!("carried.json"))
        .map(|c| c.hunks)
        .unwrap_or_else(|e| {
            tracing::error!("The Agent's carried tool wording could not be read: {}", e);
            Vec::new()
        })
});

/// The web's words that would send the model to something the desktop does
/// not have, and what it reads instead: the tool, the web's words (in its
/// description once), ours. The web's watches read a price every 15 seconds,
/// and the desktop's read each one; the code of its routines is Python, and the
/// desktop's OpenScript, which places no orders.
const DESKTOP_WORDS: [(&str, &str, &str); 5] = [
    (
        "call_mcp_tool",
        "instead of reading\npage after page.",
        "instead of reading\npage after page. It runs in SQLite: true and false are 1 and 0.",
    ),
    (
        "watch_price",
        "code checks it every 15 seconds with no model running",
        "code reads each price as it comes, with no model running",
    ),
    (
        "routine_manage",
        "Pick what runs. An AI routine (this tool) is a turn of yours each run: for\njudgement, reading the news, web research. To watch something, a check\nthen AI routine is cheaper: give ``watch_url`` and you wake, with what changed\non the page, only when it changes; a check written as Python goes through\nroutine_code. For deterministic work (a fixed calculation, a report from the\nAPI, an order rule) write a code routine with routine_code instead: it runs\nno model at all.",
        "Pick what runs. An AI routine (this tool) is a turn of yours each run: for\njudgement, reading the news, web research. To watch a page, a check is cheaper:\ngive ``watch_url`` and you wake, with what changed on the page, only when it\nchanges. Each time it looks is one of the day's web calls. For a rule on price\nbars (an indicator, a crossing, a level) write OpenScript with routine_code\ninstead: it runs no model at all, or wakes you only when its alert fires.",
    ),
    (
        "routine_manage",
        "Resuming a routine that places orders on its own goes through routine_resume,\nwhich the trader approves.",
        "Only the trader lets a routine offer orders, place them on its own or search the\nweb, on the Automations page. In one that may offer orders they approve each,\nunless they let it trade on its own. Resuming one that may offer orders goes\nthrough routine_resume, which the trader approves.",
    ),
    (
        "routine_resume",
        "Resume a paused routine that places orders on its own: code whose Places\norders is on, or an AI routine the trader lets trade on its own. The trader\napproves this call first.",
        "Resume a paused routine that may offer orders. The trader approves this call\nfirst.",
    ),
];

/// The same for what an argument is for: the tool, the argument, the web's
/// words, ours.
const DESKTOP_ARGUMENTS: [(&str, &str, &str, &str); 1] = [(
    "routine_manage",
    "ai_runs_per_day",
    "Changing it turns\noff trading on its own, as a new task or schedule does.",
    "Changing it turns\noff trading on its own, as a new task or schedule does. More than it has\nnow waits for the trader's approval.",
)];

/// The web's description of tool `name` in the desktop's words.
pub(super) fn desktop_words(name: &str, web: &str) -> String {
    let ours = DESKTOP_WORDS.iter().filter(|words| words.0 == name);
    ours.fold(web.to_string(), |text, (_, from, to)| {
        text.replacen(from, to, 1)
    })
}

/// The web's arguments of tool `name` in the desktop's words.
pub(super) fn desktop_arguments(name: &str, mut web: Value) -> Value {
    for (_, argument, from, to) in DESKTOP_ARGUMENTS.iter().filter(|words| words.0 == name) {
        let stands = web.pointer_mut(&format!("/properties/{}/description", argument));
        if let Some(Value::String(text)) = stands {
            *text = text.replacen(from, to, 1);
        }
    }
    web
}

/// The tools recorded from a later web commit than `specs.json`.
static AHEAD: LazyLock<Value> = LazyLock::new(|| {
    serde_json::from_str(include_str!("specs_ahead.json")).unwrap_or_else(|e| {
        tracing::error!("The Agent's newer tool specs could not be read: {}", e);
        Value::Null
    })
});

static SPECS: LazyLock<Value> = LazyLock::new(|| {
    let mut specs = serde_json::from_str(include_str!("specs.json")).unwrap_or_else(|e| {
        tracing::error!("The Agent's tool specs could not be read: {}", e);
        Value::Null
    });
    if let Some(tools) = specs.get_mut("tools").and_then(Value::as_object_mut) {
        for (name, entry) in tools.iter_mut() {
            if let Some(Value::String(text)) = entry.get_mut("description") {
                *text = carry(name, text);
            }
        }
        if let Some(newer) = AHEAD.get("tools").and_then(Value::as_object) {
            tools.extend(newer.clone());
        }
        for (name, entry) in tools.iter_mut() {
            if let Some(Value::String(text)) = entry.get_mut("description") {
                *text = desktop_words(name, text);
            }
            if let Some(arguments) = entry.get_mut("parameters") {
                *arguments = desktop_arguments(name, arguments.take());
            }
        }
    }
    specs
});

/// The captures taken ahead of the full one (the contract test reads its
/// tools and toolkits first).
#[cfg(test)]
pub(super) fn ahead() -> &'static Value {
    &AHEAD
}

/// `captured`, the capture's description of tool `name`, with the hunks
/// `carried.json` holds for it.
pub(super) fn carry(name: &str, captured: &str) -> String {
    apply(&CARRIED, name, captured)
}

/// `captured` with each of `hunks` for tool `name`. A hunk whose `from` is
/// not in the text exactly once is left out and logged: the capture changed
/// under it, and `a_carried_hunk_applies_once_to_the_untouched_capture`
/// fails.
fn apply(hunks: &[Hunk], name: &str, captured: &str) -> String {
    let mut text = captured.to_string();
    for hunk in hunks.iter().filter(|h| h.tool == name) {
        if text.matches(hunk.from.as_str()).count() == 1 {
            text = text.replacen(hunk.from.as_str(), &hunk.to, 1);
        } else {
            tracing::error!(
                "Agent tool {}: the wording carried from web {} no longer fits its capture",
                name,
                hunk.web_commit
            );
        }
    }
    text
}

/// The web's spec for tool `name`, or `None` when the web has no such tool
/// (a programming error the contract test catches; the toolkit logs it and
/// offers the tool's siblings).
pub fn web(name: &str) -> Option<ToolSpec> {
    let (key, entry) = SPECS.get("tools")?.as_object()?.get_key_value(name)?;
    Some(ToolSpec {
        name: key.as_str(),
        description: Cow::Borrowed(entry.get("description")?.as_str()?),
        parameters: entry.get("parameters")?.clone(),
        needs_approval: entry.get("needs_approval")?.as_bool()?,
    })
}

/// The name of every tool that has a spec.
#[cfg(test)]
pub(super) fn names() -> Vec<String> {
    let tools = SPECS.get("tools").and_then(Value::as_object);
    tools.into_iter().flat_map(|t| t.keys().cloned()).collect()
}

/// [`web`], logging the miss: the form a toolkit's `build` uses.
pub fn web_or_log(toolkit: &str, name: &str) -> Option<ToolSpec> {
    let spec = web(name);
    if spec.is_none() {
        tracing::error!(
            "Agent toolkit {} has no web spec for {}; the tool is not offered",
            toolkit,
            name
        );
    }
    spec
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agent::tools::spec_contract;

    /// The shipped specs are the capture's, tool for tool, for every toolkit
    /// of this version (Python strategy generation left out; Flow's two
    /// tools in since 1.0.5).
    #[test]
    fn the_shipped_specs_are_the_web_capture() {
        let fixture = spec_contract::fixture();
        let mut expected = Vec::new();
        for t in fixture["tools"].as_array().into_iter().flatten() {
            let toolkit = t["toolkit"].as_str().unwrap_or_default();
            if toolkit == "strategy_gen" {
                assert!(web(t["name"].as_str().unwrap_or_default()).is_none());
                continue;
            }
            let name = t["name"].as_str().unwrap_or_default();
            let spec = web(name).unwrap_or_else(|| panic!("no shipped spec for {}", name));
            spec_contract::assert_tool(&spec);
            expected.push(name);
        }
        assert_eq!(expected.len(), 62);
        let newer = ahead()["tools"].as_object();
        let new_tools = newer
            .into_iter()
            .flat_map(|m| m.keys())
            .filter(|n| !expected.contains(&n.as_str()))
            .count();
        assert_eq!(
            SPECS["tools"].as_object().map(|m| m.len()),
            Some(62 + new_tools)
        );
        assert!(web("validate_flow").is_some_and(|s| !s.needs_approval));
        assert!(web("save_flow").is_some_and(|s| s.needs_approval));
        assert_eq!(SPECS["web_commit"], fixture["web_commit"]);
    }

    /// The captured files keep the web's words at their stamp, and what the
    /// desktop carries is declared: every hunk's `from` is in the captured
    /// description exactly once and its `to` is not, in the fixture and in
    /// `specs.json` alike, it comes from a web commit other than the stamp,
    /// and the shipped spec says `to`. A capture from a web commit that
    /// already has a hunk fails here until its entry leaves `carried.json`.
    /// Review of the openalgo-charts 2.7.5 bump: its count hunk had been
    /// typed into both captured files, which then matched no web commit.
    #[test]
    fn a_carried_hunk_applies_once_to_the_untouched_capture() {
        let fixture = spec_contract::fixture();
        let generated: Value = serde_json::from_str(include_str!("specs.json")).unwrap_or_default();
        let mut carried = Vec::new();
        for hunk in CARRIED.iter() {
            let name = hunk.tool.as_str();
            let captured = [
                spec_contract::tool(name)["description"].as_str(),
                generated["tools"][name]["description"].as_str(),
            ];
            for text in captured.map(Option::unwrap_or_default) {
                assert_eq!(
                    text.matches(hunk.from.as_str()).count(),
                    1,
                    "{}: {:?}",
                    name,
                    hunk.from
                );
                assert!(!text.contains(hunk.to.as_str()), "{}: {:?}", name, hunk.to);
            }
            assert_ne!(fixture["web_commit"], hunk.web_commit.as_str());
            let shipped = web(name).unwrap_or_else(|| panic!("no shipped spec for {}", name));
            assert!(shipped.description.contains(hunk.to.as_str()), "{}", name);
            // A hunk that only adds keeps what it is added to.
            let adds = hunk.to.contains(hunk.from.as_str());
            let left = shipped.description.contains(hunk.from.as_str());
            assert_eq!(left, adds, "{}", name);
            carried.push((name, hunk.web_commit.as_str()));
        }
        carried.dedup();
        assert_eq!(
            carried,
            [
                ("list_chart_indicators", "501198289"),
                ("save_openscript", "08a402652"),
                ("read_chart", "cfe9d8d70")
            ]
        );
    }

    /// A tool recorded from a later web commit is sent as that commit has it,
    /// arguments included, and no hand-written hunk is laid over it.
    #[test]
    fn a_tool_recorded_ahead_replaces_the_older_entry() {
        let fixture = spec_contract::fixture();
        assert_ne!(ahead()["web_commit"], fixture["web_commit"]);
        let newer = ahead()["tools"].as_object().cloned().unwrap_or_default();
        assert!(newer.contains_key("get_quote"));
        for name in newer.keys() {
            assert!(!CARRIED.iter().any(|h| h.tool == *name), "{}", name);
        }
        let quote = web("get_quote").unwrap_or_else(|| panic!("get_quote"));
        assert_eq!(quote.parameters["properties"]["display"]["type"], "boolean");
        assert_eq!(quote.required(), vec!["symbol", "exchange"]);
    }

    /// The desktop's words stand where the web's were, once.
    #[test]
    fn the_desktops_words_replace_the_webs_once() {
        for (name, from, to) in DESKTOP_WORDS {
            let newer = ahead()["tools"][name]["description"].as_str();
            let captured = newer.unwrap_or_else(|| {
                let older = spec_contract::tool(name)["description"].as_str();
                older.unwrap_or_default()
            });
            assert_eq!(captured.matches(from).count(), 1, "{name}: {from:?}");
            let shipped = web(name).unwrap_or_else(|| panic!("no shipped spec for {name}"));
            assert!(shipped.description.contains(to), "{name}");
        }
        for (name, argument, from, to) in DESKTOP_ARGUMENTS {
            let told = |tool: &Value| {
                let argument = &tool["parameters"]["properties"][argument];
                argument["description"]
                    .as_str()
                    .unwrap_or_default()
                    .to_string()
            };
            let captured = told(&ahead()["tools"][name]);
            assert_eq!(captured.matches(from).count(), 1, "{name}: {from:?}");
            assert!(told(&SPECS["tools"][name]).contains(to), "{name}");
        }
        for (name, entry) in SPECS["tools"].as_object().into_iter().flatten() {
            let text = entry.to_string();
            for theirs in ["check written as Python", "on its own goes"] {
                assert!(!text.contains(theirs), "{name}: {theirs}");
            }
        }
    }

    /// A hunk applies to its own tool where its `from` stands once; one the
    /// capture no longer has room for (gone, or there twice) is left out,
    /// never forced, and the others still apply.
    #[test]
    fn a_hunk_that_no_longer_fits_leaves_the_capture_as_it_is() {
        let hunk = |from: &str, to: &str| Hunk {
            tool: "list_chart_indicators".into(),
            web_commit: "501198289".into(),
            from: from.into(),
            to: to.into(),
        };
        let hunks = [hunk("of 112", "of 113"), hunk("four of", "five of")];
        let name = "list_chart_indicators";
        let both = "a library of 112, and four of them";
        assert_eq!(
            apply(&hunks, name, both),
            "a library of 113, and five of them"
        );
        assert_eq!(apply(&hunks, "get_quote", both), both);
        let gone = "a library of 128, and four of them";
        assert_eq!(
            apply(&hunks, name, gone),
            "a library of 128, and five of them"
        );
        let twice = "of 112 here, of 112 there";
        assert_eq!(apply(&hunks, name, twice), twice);
    }

    #[test]
    fn an_unknown_tool_has_no_spec() {
        assert!(web("get_quote_of_the_day").is_none());
        assert!(web_or_log("market", "nope").is_none());
        let q = web("get_quote").unwrap_or_else(|| panic!("get_quote"));
        assert_eq!(q.name, "get_quote");
        assert!(!q.needs_approval);
        assert_eq!(q.required(), vec!["symbol", "exchange"]);
        assert!(web("place_order").is_some_and(|s| s.needs_approval));
    }
}
