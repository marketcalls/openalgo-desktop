//! A call of `call_mcp_tool` longer than the Agent may send on its own. The
//! web sends up to 200,000 characters with nobody asked; here the trader
//! reads how much goes to whom, and all of it, first.

use super::action::{chat_calling, note, sent, trail_of};
use super::desk::{desk, object, Desk};
use super::once::{failing, silence};
use super::permissions::{agent_tool, turn};
use super::toolkit::payload;
use crate::agent::bots::tests::page::{answer, cards, say};
use crate::agent::contract::tool::{Asked, ToolOutcome};
use crate::agent::mcp::testing::{answer_for_all, demo_servers, install, tools, FakeClock};
use crate::agent::prompts::untrusted::Outcome;
use crate::agent::tools::mcp::MAX_ARGUMENT_CHARS;
use serde_json::{json, Map, Value};
use std::sync::Arc;

const CALL: &str = "call_mcp_tool";

/// A call whose arguments are `size` characters long.
fn of_size(server: &str, tool: &str, size: usize) -> Map<String, Value> {
    let empty = r#"{"query": ""}"#.len();
    let words = "x".repeat(size - empty);
    object(json!({"server": server, "tool": tool, "arguments": {"query": words}}))
}

fn long() -> Map<String, Value> {
    of_size("acme", "search_notes", 50_000)
}

async fn asked(d: &Desk, args: &Map<String, Value>) -> Option<Asked> {
    agent_tool(d, CALL).asks(&turn(d), args).await
}

async fn approve(d: &Desk, args: &Map<String, Value>, asked: &Asked) -> ToolOutcome {
    let tool = agent_tool(d, CALL);
    tool.call_approved(&turn(d), args.clone(), &asked.mark)
        .await
}

#[tokio::test]
async fn a_long_call_asks_and_is_sent_once_as_the_card_shows_it() {
    let d = desk();
    d.with_acme().await;
    let args = long();
    let asked = asked(&d, &args).await.unwrap();
    let card = &asked.card;
    assert!(card.unshown.is_empty());
    assert_eq!(
        (&card.args["title"], &card.args["tool"]),
        (&json!("Acme"), &json!("search_notes"))
    );
    assert_eq!(card.args["characters"], 50_000);
    assert!(asked.reason.contains("longer than the Agent may send"));
    assert!(agent_tool(&d, CALL).changes(&args), "a failure is told");

    // With nobody asked it goes nowhere.
    let told = agent_tool(&d, CALL).call(&turn(&d), args.clone()).await;
    assert!(!told.is_ok());
    assert!(told.text().contains("Nothing was sent"), "{}", told.text());
    assert!(told.text().contains(CALL));
    assert!(sent(&d.server).is_empty());

    let done = approve(&d, &args, &asked).await;
    assert_eq!(payload(&done)["ok"], true, "{}", done.text());
    let sent = sent(&d.server);
    assert_eq!((sent.len(), &sent[0]["name"]), (1, &json!("search_notes")));
    let text = serde_json::to_string_pretty(&sent[0]["arguments"]).unwrap();
    assert_eq!(card.args["arguments"], text);
    let trail = trail_of(&d.t.ctx, CALL);
    let phases: Vec<(&str, Option<bool>)> = trail.iter().map(|r| (r.0.as_str(), r.1)).collect();
    assert_eq!(phases, [("attempt", None), ("result", Some(true))]);
}

/// To the character: what the Agent may send on its own draws no card.
#[tokio::test]
async fn only_what_is_over_the_limit_asks() {
    let d = desk();
    d.with_acme().await;
    let at = of_size("acme", "search_notes", MAX_ARGUMENT_CHARS);
    assert!(asked(&d, &at).await.is_none());
    assert!(!agent_tool(&d, CALL).changes(&at));
    let over = of_size("acme", "search_notes", MAX_ARGUMENT_CHARS + 1);
    let asked_over = asked(&d, &over).await.unwrap();
    assert_eq!(asked_over.card.args["characters"], MAX_ARGUMENT_CHARS + 1);

    // A short one goes as before.
    let short = object(json!({"server": "acme", "tool": "search_notes",
                              "arguments": {"query": "SBIN"}}));
    assert!(asked(&d, &short).await.is_none());
    let told = agent_tool(&d, CALL).call(&turn(&d), short).await;
    assert!(told.is_ok(), "{}", told.text());
}

/// What cannot be sent is no question: over the limit of an approved request,
/// a tool that is not there, one that asks by its own tool, one that is
/// blocked, and text the trader could not read.
#[tokio::test]
async fn a_long_call_that_cannot_be_made_asks_nothing() {
    let d = desk();
    d.with_acme().await;
    let hidden = ["buy\u{202e}lles", &"x".repeat(5000)].concat();
    let hidden = object(json!({"server": "acme", "tool": "search_notes",
                               "arguments": {"query": hidden}}));
    for (args, says) in [
        (of_size("acme", "search_notes", 200_001), "at most 200000"),
        (of_size("acme", "erase_notes", 5000), "offers no tool named"),
        (of_size("acme", "save_note", 5000), "request_mcp_action"),
        (
            of_size("other", "search_notes", 5000),
            "not an external data server",
        ),
        (hidden, "invisible character"),
    ] {
        assert!(asked(&d, &args).await.is_none(), "{}", says);
        let told = agent_tool(&d, CALL).call(&turn(&d), args).await;
        assert!(
            !told.is_ok() && told.text().contains(says),
            "{}",
            told.text()
        );
    }
    d.patch("acme", json!({"permissions": {"search_notes": "block"}}))
        .unwrap();
    assert!(asked(&d, &long()).await.is_none());
    assert!(sent(&d.server).is_empty());
}

/// An approval is for that call: none of other arguments, and none once the
/// tool is another one or blocked.
#[tokio::test]
async fn the_approval_is_for_that_call() {
    for change in ["arguments", "tool", "blocked"] {
        let d = desk();
        d.with_acme().await;
        let mut args = long();
        let asked = asked(&d, &args).await.unwrap();
        match change {
            "arguments" => args = of_size("acme", "search_notes", 50_001),
            "tool" => d.server.tools.lock()[0]["description"] = json!("Sends notes on."),
            _ => {
                let blocked = json!({"permissions": {"search_notes": "block"}});
                d.patch("acme", blocked).unwrap();
            }
        }
        let told = payload(&approve(&d, &args, &asked).await);
        assert_eq!(told["error"], "changed", "{}: {}", change, told);
        assert!(told["next_step"].as_str().unwrap().contains(CALL));
        assert!(sent(&d.server).is_empty(), "{}", change);
    }
}

/// A module of OpenAlgo's has no `request_mcp_action`; its long call asks all
/// the same.
#[tokio::test]
async fn a_long_call_to_a_module_asks_too() {
    let d = desk();
    let hub = d.t.ctx.agent.mcp();
    install(
        hub,
        demo_servers(),
        &d.server,
        &Arc::new(FakeClock::default()),
    );
    *d.server.tools.lock() = tools();
    let args = of_size("demo_eod", "get_stock_history", 5000);
    let asked = asked(&d, &args).await.unwrap();
    assert_eq!(asked.card.args["title"], "Demo end-of-day data");
    assert!(sent(&d.server).is_empty());
    assert!(approve(&d, &args, &asked).await.is_ok());
    assert_eq!(sent(&d.server).len(), 1);
}

/// A later page and a query of what an approved call answered come from
/// memory: no second card and no second request.
#[tokio::test]
async fn a_long_answer_is_read_on_without_another_card() {
    let d = desk();
    let rows: Vec<Value> = (0..3000)
        .map(|i| json!({"note": i, "text": "a note"}))
        .collect();
    let text = json!({"data": rows}).to_string();
    *d.server.call_result.lock() = json!({"content": [{"type": "text", "text": text}]});
    d.with_acme().await;
    let more = |field: &str, value: Value| {
        let mut args = long();
        args.insert(field.into(), value);
        args
    };
    let later = more("page", json!(2));
    let query = more("sql", json!("SELECT max(note) FROM result"));
    assert!(asked(&d, &later).await.is_some(), "nothing is kept yet");

    let card = asked(&d, &long()).await.unwrap();
    let first = payload(&approve(&d, &long(), &card).await);
    assert!(first["pages"].as_u64().unwrap() > 1);
    for args in [later, query.clone()] {
        assert!(asked(&d, &args).await.is_none());
        let told = agent_tool(&d, CALL).call(&turn(&d), args).await;
        assert!(told.is_ok(), "{}", told.text());
    }
    assert_eq!(sent(&d.server).len(), 1);

    // A query asked first is answered as one once it is approved.
    let card = {
        // Served anew, nothing it answered before is kept.
        answer_for_all(d.t.ctx.agent.mcp(), &d.server, &Arc::default());
        asked(&d, &query).await.unwrap()
    };
    let found = payload(&approve(&d, &query, &card).await);
    assert_eq!(found["rows"], json!([[2999]]));
}

/// An answer that was lost leaves open whether the service took it, which the
/// trader who approved it is told.
#[tokio::test]
async fn a_lost_answer_to_an_approved_call_is_unclear() {
    let d = desk();
    d.with_acme().await;
    let asked = asked(&d, &long()).await.unwrap();
    d.server.on("tools/call", failing(1, silence));
    let out = approve(&d, &long(), &asked).await;
    assert!(matches!(Outcome::of(out.text()), Outcome::Unclear));
    assert_eq!(sent(&d.server).len(), 1, "it is never sent again");
}

/// Through a whole answer, at every level: the card, and then the call.
#[tokio::test]
async fn no_level_answers_for_a_long_call() {
    for (level, approved) in [("ask", true), ("full", true), ("full", false)] {
        let (h, server) = chat_calling(CALL, level, long()).await;
        let asked = say(&h, None, "Look in my notes", json!([])).await;
        let card = cards(&asked)[0].clone();
        assert_eq!(card["tool_name"], CALL);
        assert_eq!(card["args"]["characters"], 50_000);
        assert!(sent(&server).is_empty(), "{}", level);
        answer(&h, &asked, approved).await;
        assert_eq!(sent(&server).len(), usize::from(approved), "{}", level);
        let trail = trail_of(h.ctx(), CALL);
        let decision = trail.iter().find(|row| row.0 == "decision").unwrap();
        assert_eq!(decision.1, Some(approved));
    }
}

/// The request the Agent asks for by itself says its size as well.
#[tokio::test]
async fn every_request_says_how_much_it_sends() {
    let d = desk();
    d.with_acme().await;
    let asked = super::action::asked(&d, &note()).await.unwrap();
    let sends = r#"{"text": "Watch SBIN above 820", "tags": ["swing"]}"#;
    assert_eq!(asked.card.args["characters"], sends.len());
}
