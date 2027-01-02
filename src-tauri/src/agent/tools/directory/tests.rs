//! The web's `test/test_agent_tool_directory.py`, over the tools this
//! version ships, and the web's own words for them
//! (`tests/fixtures/agent/tool_directory.json`). How a call goes through the
//! directory in a chat is in `chat/tests/directory.rs`.

use super::*;
use crate::agent::bots::{self, Bot};
use crate::agent::contract::tool::{BotScope, Capabilities};
use crate::agent::prompts::{build_system_prompt, SystemPrompt};
use crate::agent::tools::testing::{ctx, Echo};
use crate::agent::tools::{build_tools, specs, TOOLKITS};
use crate::state::testing::{build, TestCtx};

const ALL: Capabilities = Capabilities {
    trading_enabled: true,
    web_search_enabled: true,
    mcp_enabled: true,
};

fn fixture() -> Value {
    serde_json::from_str(include_str!(
        "../../../../tests/fixtures/agent/tool_directory.json"
    ))
    .unwrap()
}

fn app() -> TestCtx {
    build(crate::brokers::BrokerRegistry::new(), chrono::Utc::now())
}

fn names(specs: &[&ToolSpec]) -> Vec<&'static str> {
    specs.iter().map(|s| s.name).collect()
}

/// What the model is sent of a tool, in characters.
fn size(specs: &[&ToolSpec]) -> usize {
    let sent = |s: &&ToolSpec| {
        json!({"name": s.name, "description": s.description, "parameters": s.parameters})
            .to_string()
            .len()
    };
    specs.iter().map(sent).sum()
}

fn called(name: &str, arguments: Value) -> ToolCall {
    ToolCall {
        call_id: "c1".into(),
        fn_name: name.into(),
        fn_arguments: arguments,
        thought_signatures: None,
    }
}

fn refusal(meant: Option<Result<Meant, String>>) -> String {
    match meant {
        Some(Err(why)) => why,
        Some(Ok((tool, _))) => panic!("{} would run", tool.spec().name),
        None => panic!("not the directory's"),
    }
}

/// The two tools the fixture was recorded with.
fn recorded(f: &Value) -> Directory {
    let echo = |name: &Value| -> Arc<dyn AgentTool> {
        Arc::new(Echo(specs::web(name.as_str().unwrap()).unwrap()))
    };
    let tools: Vec<Arc<dyn AgentTool>> = f["behind"].as_array().unwrap().iter().map(echo).collect();
    Directory::of(Surface::Chat, &tools)
}

#[test]
fn the_model_reads_the_webs_words() {
    let f = fixture();
    assert_eq!(json!(SENT_WHOLE), f["sent_whole"]);
    let directory = recorded(&f);
    for (ours, web) in directory
        .offered(&[])
        .iter()
        .zip(["describe_tools", "call_tool"])
    {
        assert_eq!(ours.name, web);
        assert_eq!(json!(ours.description), f[web]["description"]);
        assert_eq!(ours.parameters, f[web]["parameters"], "{}", web);
    }
    // No routine of the desktop places an order on its own.
    let desktops = json!({"routine_resume": "Resume a paused routine that may offer orders."});
    for (name, web) in f["lines"].as_object().unwrap() {
        let spec = specs::web(name).unwrap();
        let said = desktops.get(name).unwrap_or(web);
        assert_eq!(json!(line(&spec.description)), *said, "{}", name);
    }
    assert_eq!(
        json!(refusal(
            directory.meant(&called(CALL_TOOL, json!({"name": "buy_everything"})))
        )),
        f["called_unknown"]
    );
    let depth = specs::web("get_depth").unwrap();
    let guess = [Refusal::Missing("symbol".into())];
    let read = |text: &str| -> Value { serde_json::from_str(text).unwrap() };
    let details = directory.details(&depth, &guess, "The refusal.").unwrap();
    assert_eq!(read(&details), read(f["details"].as_str().unwrap()));
    let failed = directory.answered(&depth, ToolOutcome::Retry("It failed.".into()));
    assert_eq!(
        failed.text(),
        format!("It failed. {}", f["through"].as_str().unwrap())
    );
}

/// The web cuts a long first sentence, and its full stop counts.
#[test]
fn a_line_is_the_first_sentence_or_as_much_of_it_as_fits() {
    assert_eq!(line("One.\n  Two.  Three."), "One.");
    assert_eq!(line("No full stop"), "No full stop");
    let long = "\u{20b9}".repeat(139);
    assert_eq!(line(&format!("{}. More.", long)), format!("{}.", long));
    let longer = "\u{20b9}".repeat(141);
    assert_eq!(
        line(&format!("{}. More.", longer)),
        format!("{}...", "\u{20b9}".repeat(137))
    );
}

#[tokio::test]
async fn describe_tools_answers_the_schemas_asked_for() {
    let f = fixture();
    let directory = recorded(&f);
    let t = app();
    let run = &ctx(t.ctx.clone(), Surface::Chat, ALL);
    let ask = |names: Value| {
        let (tool, args) = directory
            .meant(&called(DESCRIBE_TOOL, json!({"names": names})))
            .unwrap()
            .unwrap();
        async move { tool.call(run, args).await }
    };
    let unknown = ask(json!(["buy_everything"])).await;
    assert!(!unknown.is_ok());
    assert_eq!(json!(unknown.text()), f["described_unknown"]);
    assert!(ask(json!([])).await.text().contains("named (none)"));

    let depth = specs::web("get_depth").unwrap();
    let guess = [Refusal::Missing("symbol".into())];
    let answer = ask(json!(["get_depth", "buy_everything"])).await;
    let read = |text: &str| -> Value { serde_json::from_str(text).unwrap() };
    assert!(answer.is_ok());
    assert_eq!(read(answer.text()), read(f["described"].as_str().unwrap()));
    // It has been read, so a wrong call is a failed one.
    assert_eq!(directory.details(&depth, &guess, "w"), None);
    let many = ask(json!(vec!["get_depth"; 9])).await;
    let many = read(many.text());
    assert_eq!(many["tools"].as_array().unwrap().len(), MAX_DESCRIBED);
}

/// A wrong value is not a schema the model never read, and is not answered
/// with one.
#[test]
fn the_schema_answers_a_guessed_name_once_and_never_a_wrong_value() {
    let directory = recorded(&fixture());
    let depth = specs::web("get_depth").unwrap();
    let missing = Refusal::Missing("symbol".into());
    let wrong = Refusal::Wrong {
        field: "exchange".into(),
        reason: "Input should be a valid string".into(),
    };
    assert_eq!(
        directory.details(&depth, &[missing.clone(), wrong], "w"),
        None
    );
    let quote = specs::web("get_quote").unwrap();
    assert_eq!(
        directory.details(&quote, std::slice::from_ref(&missing), "w"),
        None
    );
    let guess = [missing];
    assert!(directory.details(&depth, &guess, "w").is_some());
    assert_eq!(directory.details(&depth, &guess, "w"), None);
}

/// The web's `TestListing`: what stands for itself and what has a line, on
/// each surface, with every switch on.
#[tokio::test]
async fn a_typed_chat_lists_the_core_and_names_the_rest() {
    let t = app();
    for surface in [Surface::Chat, Surface::Chart, Surface::Voice] {
        let tools = build_tools(TOOLKITS, &ctx(t.ctx.clone(), surface, ALL));
        let whole: Vec<&ToolSpec> = tools.iter().map(|t| t.spec()).collect();
        let directory = Directory::of(surface, &tools);
        let offered = directory.offered(&tools);
        if surface == Surface::Voice {
            assert_eq!(names(&offered), names(&whole));
            continue;
        }
        let sent = names(&offered);
        for tool in &tools {
            let name = tool.spec().name;
            let asks = tool.spec().needs_approval || tool.may_ask();
            let listed = sent.contains(&name);
            assert!(listed || !(asks || tool.ends_answer()), "{}", name);
            let own_line = offered[offered.len() - 2]
                .description
                .contains(&format!("- {}: ", name));
            assert_eq!(own_line, !listed, "{}", name);
        }
        assert!(sent.contains(&"place_order") && sent.contains(&"ask_trader"));
        assert!(!sent.contains(&"get_depth"));
        assert_eq!(sent[sent.len() - 2..], [DESCRIBE_TOOL, CALL_TOOL]);
        let (less, all) = (size(&offered), size(&whole));
        assert!(less * 100 < all * 80, "{} of {}", less, all);
    }
}

/// An order, an approval and a question to the trader are never behind it:
/// `call_tool` finds none of them, however it is asked.
#[tokio::test]
async fn nothing_that_asks_the_trader_first_can_be_called_through_it() {
    let t = app();
    for surface in [Surface::Chat, Surface::Chart] {
        let tools = build_tools(TOOLKITS, &ctx(t.ctx.clone(), surface, ALL));
        let directory = Directory::of(surface, &tools);
        let gated: Vec<&str> = tools
            .iter()
            .filter(|t| t.spec().needs_approval || t.may_ask() || t.ends_answer())
            .map(|t| t.spec().name)
            .collect();
        for asks in ["place_order", "ask_trader", "memory_update", "skill_manage"] {
            assert!(gated.contains(&asks), "{}", asks);
        }
        for name in gated.into_iter().chain([CALL_TOOL, DESCRIBE_TOOL]) {
            let call = called(CALL_TOOL, json!({"name": name, "arguments": {}}));
            let why = refusal(directory.meant(&call));
            assert!(why.starts_with(&format!("There is no tool named {} ", name)));
        }
    }
}

/// A tool that stops for the trader: it asks them only sometimes, or its
/// question ends the answer. Under a name the web keeps behind its directory.
struct Stops {
    spec: ToolSpec,
    may_ask: bool,
    ends_answer: bool,
}

#[async_trait]
impl AgentTool for Stops {
    fn spec(&self) -> &ToolSpec {
        &self.spec
    }
    fn may_ask(&self) -> bool {
        self.may_ask
    }
    fn ends_answer(&self) -> bool {
        self.ends_answer
    }
    async fn call(&self, _: &ToolCtx, _: Map<String, Value>) -> ToolOutcome {
        ToolOutcome::Ok("It ran.".into())
    }
}

/// What stops for the trader is sent whole by what it is, not for its name
/// alone: behind the directory it would be run as a step among others.
#[test]
fn a_tool_that_stops_for_the_trader_is_sent_whole_whatever_its_name() {
    for (may_ask, ends_answer, offered) in [
        (true, false, vec!["get_depth"]),
        (false, true, vec!["get_depth"]),
        (false, false, vec![DESCRIBE_TOOL, CALL_TOOL]),
    ] {
        let tools: [Arc<dyn AgentTool>; 1] = [Arc::new(Stops {
            spec: specs::web("get_depth").unwrap(),
            may_ask,
            ends_answer,
        })];
        let directory = Directory::of(Surface::Chat, &tools);
        assert_eq!(names(&directory.offered(&tools)), offered);
    }
}

/// A toolkit switched off for the bot is out of the directory as well: its
/// tools are in neither list, and `call_tool` finds none of them. Whichever
/// toolkit it is, `ask_trader` and the cards included.
#[tokio::test]
async fn a_toolkit_its_bot_may_not_use_is_neither_named_nor_found() {
    let t = app();
    let every: Vec<&str> = bots::choices(TOOLKITS).map(|g| g.key).collect();
    let (mut whole, mut behind) = (0, 0);
    for off in &every {
        let mut ctx = ctx(t.ctx.clone(), Surface::Chat, ALL);
        let names_of = |ctx: &ToolCtx| -> HashSet<&'static str> {
            let tools = build_tools(TOOLKITS, ctx);
            tools.iter().map(|t| t.spec().name).collect()
        };
        let all = names_of(&ctx);
        let bot = Bot {
            toolkits: Some(
                every
                    .iter()
                    .filter(|key| *key != off)
                    .map(|key| key.to_string())
                    .collect(),
            ),
            ..Bot::default()
        };
        ctx.scope = bot.scope(TOOLKITS, false);
        let gone: Vec<&str> = all.difference(&names_of(&ctx)).copied().collect();
        let tools = build_tools(TOOLKITS, &ctx);
        let directory = Directory::of(Surface::Chat, &tools);
        let offered = directory.offered(&tools);
        let list = &offered[offered.len() - 2].description;
        for name in gone {
            assert!(!names(&offered).contains(&name), "{}: {}", off, name);
            assert!(
                !list.contains(&format!("- {}: ", name)),
                "{}: {}",
                off,
                name
            );
            let call = called(CALL_TOOL, json!({"name": name, "arguments": {}}));
            let why = refusal(directory.meant(&call));
            assert!(why.starts_with("There is no tool named "), "{}", why);
            match SENT_WHOLE.contains(&name) {
                true => whole += 1,
                false => behind += 1,
            }
        }
        // What no bot is set up with, every bot has.
        assert!(names(&offered).contains(&"show_data"), "{}", off);
    }
    assert!(whole > 10 && behind > 10, "{} and {}", whole, behind);
}

/// The web's `test_every_tool_the_prompt_names_is_listed_whole`.
#[tokio::test]
async fn every_tool_the_prompt_names_is_sent_whole() {
    let t = app();
    for surface in [Surface::Chat, Surface::Chart] {
        let tools = build_tools(TOOLKITS, &ctx(t.ctx.clone(), surface, ALL));
        let directory = Directory::of(surface, &tools);
        let sent = names(&directory.offered(&tools));
        let mut named = 0;
        for (trading, analyzer) in [(false, false), (false, true), (true, false), (true, true)] {
            let prompt = build_system_prompt(&SystemPrompt {
                surface: Some(surface),
                trading_enabled: trading,
                analyzer_mode: analyzer,
                extra_sections: t
                    .ctx
                    .agent
                    .section_sources()
                    .iter()
                    .flat_map(|s| s.sections(&t.ctx, surface, &ALL, &BotScope::default()))
                    .collect(),
                ..Default::default()
            });
            let words: HashSet<&str> = prompt
                .split(|c: char| !c.is_ascii_alphanumeric() && c != '_')
                .collect();
            for tool in tools.iter().map(|t| t.spec().name) {
                if words.contains(tool) {
                    named += 1;
                    assert!(sent.contains(&tool), "the prompt names {}", tool);
                }
            }
        }
        assert!(named > 0, "the prompt names no tool");
    }
}

/// What the model is told of views as well: the guides it reads in the middle
/// of an answer, and the view tools' own words. Those tools are sent whole,
/// so a view is never asked for through `call_tool`.
#[tokio::test]
async fn every_tool_the_view_guides_name_is_sent_whole() {
    use crate::agent::prompts::openui::guide;
    let t = app();
    for surface in [Surface::Chat, Surface::Chart] {
        let tools = build_tools(TOOLKITS, &ctx(t.ctx.clone(), surface, ALL));
        let directory = Directory::of(surface, &tools);
        let offered = directory.offered(&tools);
        let mut words: Vec<String> = ["openui", "dashboard"]
            .iter()
            .map(|topic| guide(topic).unwrap().to_string())
            .collect();
        for name in ["render_ui", "read_ui_guide", "show_data"] {
            let spec = offered.iter().find(|s| s.name == name).unwrap();
            words.push(spec.description.to_string());
            let call = called(CALL_TOOL, json!({"name": name, "arguments": {}}));
            assert!(refusal(directory.meant(&call)).starts_with("There is no tool named "));
        }
        let sent = names(&offered);
        for text in words {
            let named: HashSet<&str> = text
                .split(|c: char| !c.is_ascii_alphanumeric() && c != '_')
                .collect();
            for tool in tools.iter().map(|t| t.spec().name) {
                assert!(
                    !named.contains(tool) || sent.contains(&tool),
                    "{} is named",
                    tool
                );
            }
        }
    }
}

#[test]
fn a_call_is_read_as_the_tool_it_names() {
    let directory = recorded(&fixture());
    let meant = |arguments: Value| directory.meant(&called(CALL_TOOL, arguments));
    let args = json!({"symbol": "SBIN", "exchange": "NSE"});
    let (tool, sent) = meant(json!({"name": "get_depth", "arguments": args}))
        .unwrap()
        .unwrap();
    assert_eq!((tool.spec().name, Value::Object(sent)), ("get_depth", args));
    let (_, none) = meant(json!({"name": "get_depth"})).unwrap().unwrap();
    assert!(none.is_empty());
    for (arguments, says) in [
        (json!({}), "Missing: name."),
        (
            json!({"name": "get_depth", "symbol": "SBIN"}),
            "Not arguments of this tool: symbol.",
        ),
        (
            json!({"name": "get_depth", "arguments": "SBIN"}),
            "Wrong type or value: arguments",
        ),
    ] {
        let why = refusal(meant(arguments));
        assert!(why.contains(says), "{}", why);
    }
    assert!(directory.meant(&called("get_quote", json!({}))).is_none());
}
