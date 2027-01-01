//! The tools a connector keeps for its own page in the chat (MCP Apps; the
//! web's `test_agent_mcp_apps.py`, `TestTheProtocol` and
//! `TestAnAppOnlyTool`): the model is never told of one, and a call of it is
//! refused wherever the model could make one.

use super::action::{asked, sent};
use super::desk::{acme_tools, desk, object, Desk};
use super::permissions::{agent_tool, allowed, listed, permission, reads, runs, tool, turn};
use super::toolkit::payload;
use crate::agent::contract::tool::{BotScope, Surface};
use crate::agent::mcp::apps::{visibility, Visibility};
use crate::agent::mcp::testing::{demo_servers, install, FakeClock};
use crate::agent::views::connector::{allowed as view_allowed, connector_tool, Words};
use serde_json::{json, Map, Value};
use std::sync::Arc;

const REFUSED: &str = "save_board on acme belongs to that connector's own view in the chat: only the view calls it, never the bot.";

/// A tool only its connector's page may call, which its server marks with
/// `annotations`.
fn for_its_page(annotations: Value) -> Value {
    who("save_board", annotations, json!(["app"]))
}

fn who(name: &str, annotations: Value, visibility: Value) -> Value {
    let mut tool = listed(name, annotations);
    tool["_meta"] = json!({"ui": {"visibility": visibility}});
    tool
}

/// "Acme" with one more tool.
async fn with(tool: Value) -> Desk {
    let d = desk();
    d.server.tools.lock().push(tool);
    d.with_acme().await;
    d
}

fn board() -> Map<String, Value> {
    object(json!({"server": "acme", "tool": "save_board", "arguments": {}}))
}

/// The web's `test_visibility_defaults_to_both_and_reads_the_list`.
#[test]
fn who_may_call_a_tool_is_read_as_the_web_reads_it() {
    for (meta, model, app) in [
        (Value::Null, true, true),
        (json!({}), true, true),
        (json!("ui"), true, true),
        (json!({"ui": null}), true, true),
        (json!({"ui": ["app"]}), true, true),
        (json!({"ui": {"resourceUri": "ui://a/b"}}), true, true),
        (json!({"ui": {"visibility": "app"}}), true, true),
        (json!({"ui": {"visibility": {"app": true}}}), true, true),
        (json!({"ui": {"visibility": ["model", "app"]}}), true, true),
        (json!({"ui": {"visibility": ["app"]}}), false, true),
        (
            json!({"ui": {"visibility": ["app", "app", 7]}}),
            false,
            true,
        ),
        (json!({"ui": {"visibility": ["model"]}}), true, false),
        (json!({"ui": {"visibility": []}}), false, false),
        (
            json!({"ui": {"visibility": ["Model", "host"]}}),
            false,
            false,
        ),
    ] {
        let mut tool = object(listed("save_board", Value::Null));
        tool.insert("_meta".into(), meta.clone());
        assert_eq!(visibility(&tool), Visibility { model, app }, "{}", meta);
    }
    let silent = object(listed("save_board", Value::Null));
    assert!(visibility(&silent).model && visibility(&silent).app);
}

/// Whatever the trader set for it and whatever its server marks it as.
#[tokio::test]
async fn a_tool_kept_for_the_page_is_never_offered_and_never_called() {
    for (annotations, set) in [
        (reads(), json!("allow")),
        (reads(), json!("ask")),
        (json!({"readOnlyHint": false}), json!("ask")),
        (Value::Null, Value::Null),
    ] {
        let d = with(for_its_page(annotations)).await;
        d.patch("acme", json!({"permissions": {"save_board": set}}))
            .unwrap();
        let list = agent_tool(&d, "list_mcp_tools");
        let all = list
            .call(&turn(&d), object(json!({"server": "acme"})))
            .await;
        assert_eq!(payload(&all)["tool_count"], 2);
        assert!(!all.text().contains("save_board"), "{}", all.text());
        let one = object(json!({"server": "acme", "tool": "save_board"}));
        assert!(!list.call(&turn(&d), one).await.is_ok());

        for name in ["call_mcp_tool", "request_mcp_action"] {
            let told = agent_tool(&d, name).call(&turn(&d), board()).await;
            assert!(!told.is_ok());
            assert!(told.text().contains(REFUSED), "{}: {}", name, told.text());
            let next = "Call list_mcp_tools to see the tools you may call.";
            assert!(told.text().ends_with(next), "{}", told.text());
        }
        assert!(
            asked(&d, &board()).await.is_none(),
            "the trader is not asked"
        );
        assert!(!runs(&d, "save_board").await);
        assert!(!allowed(&d, "acme").await.contains(&"save_board".into()));
        assert!(sent(&d.server).is_empty());
    }
}

/// One that says nobody may call it is refused like one for the page; one the
/// trader blocked stays one the Agent knows nothing of.
#[tokio::test]
async fn a_tool_for_nobody_is_refused_and_a_blocked_one_is_not_named() {
    let d = with(who("save_board", reads(), json!([]))).await;
    let call = || agent_tool(&d, "call_mcp_tool");
    let told = call().call(&turn(&d), board()).await;
    assert!(told.text().contains(REFUSED), "{}", told.text());
    d.patch("acme", json!({"permissions": {"save_board": "block"}}))
        .unwrap();
    let told = call().call(&turn(&d), board()).await;
    assert!(told.text().contains("offers no tool named 'save_board'"));
    assert!(sent(&d.server).is_empty());
}

/// A view the Agent draws is the Agent's: it reads no tool of the connector's
/// own page (the web's `test_a_view_never_reads_an_app_only_tool`).
#[tokio::test]
async fn a_view_the_agent_draws_never_reads_one() {
    let d = with(for_its_page(reads())).await;
    let asked = connector_tool("mcp:acme/save_board").unwrap();
    let (scope, none, words) = (BotScope::default(), Map::new(), Words::Turn(String::new()));
    let read = view_allowed(&d.t.ctx, Surface::Chat, &scope, &asked, &none, words).await;
    let (told, _) = read.err().unwrap().correction();
    assert_eq!(told, REFUSED.replace("acme", "Acme"));
    assert!(sent(&d.server).is_empty());
}

/// A reviewed module's server is held to it as well, also by the client
/// itself, whose other rules for a module do not read its list.
#[tokio::test]
async fn a_modules_tool_kept_for_its_page_is_refused_too() {
    let d = desk();
    let hub = d.t.ctx.agent.mcp();
    install(
        hub,
        demo_servers(),
        &d.server,
        &Arc::new(FakeClock::default()),
    );
    *d.server.tools.lock() = vec![who("get_market_mood", reads(), json!(["app"]))];
    let args = object(json!({"server": "demo_eod", "tool": "get_market_mood"}));
    let told = agent_tool(&d, "call_mcp_tool").call(&turn(&d), args).await;
    assert!(told.text().contains("only the view calls it"), "{told:?}");

    let spec = hub.for_surface(&d.t.ctx, Surface::Chat).remove(0);
    assert!(!spec.added);
    let (client, credentials) = hub.open(&d.t.ctx, &spec).await.unwrap();
    let none = Map::new();
    let called = client.call_tool(&credentials, "get_market_mood", &none);
    assert!(called.await.is_err());
    assert!(sent(&d.server).is_empty());
}

/// Who may call a tool is part of what the trader allowed: a tool that turns
/// from the page's into the Agent's asks first, and so does one that turned
/// and came back changed.
#[tokio::test]
async fn a_change_of_who_may_call_it_ends_an_allow() {
    let d = with(for_its_page(reads())).await;
    assert_eq!(permission(&d, "save_board"), "allow");
    let set = |visibility: Value| {
        *d.server.tools.lock().last_mut().unwrap() = who("save_board", reads(), visibility);
    };
    for now in [json!(["model", "app"]), json!(["model"])] {
        set(now.clone());
        // The server's word before the trader tests it again, and after.
        assert!(!allowed(&d, "acme").await.contains(&"save_board".into()));
        d.test("acme").await;
        let shown = tool(&d, "acme", "save_board");
        assert_eq!(shown["review"], "changed", "{}", now);
        assert_eq!(shown["permission"], "ask");
        assert_eq!(
            (&shown["app_only"], &shown["was"]["app_only"]),
            (&json!(false), &json!(true))
        );
        assert!(!runs(&d, "save_board").await);
    }
    d.patch("acme", json!({"permissions": {"save_board": "allow"}}))
        .unwrap();
    assert!(runs(&d, "save_board").await);

    // One that says "both" in words is the same as one that says nothing.
    let d = desk();
    d.with_acme().await;
    let mut tools = acme_tools();
    tools[0]["_meta"] = json!({"ui": {"visibility": ["app", "model"]}});
    *d.server.tools.lock() = tools;
    d.test("acme").await;
    assert_eq!(tool(&d, "acme", "search_notes")["review"], Value::Null);
}

/// The page names such a tool for what it is, and lets the trader block it.
#[tokio::test]
async fn the_page_says_what_such_a_tool_is() {
    let d = with(for_its_page(reads())).await;
    assert_eq!(
        d.shown("acme")["last_test_message"],
        "Connected to Acme. It offers 3 tools. It keeps 1 of them for its own page, so the Agent never calls those. You are always asked before each use of 1 of them."
    );
    assert_eq!(tool(&d, "acme", "save_board")["app_only"], true);
    assert_eq!(tool(&d, "acme", "search_notes")["app_only"], false);
    assert_eq!(d.test("acme").await["tool_count"], 3);
    d.patch("acme", json!({"permissions": {"save_board": "block"}}))
        .unwrap();
    assert_eq!(d.test("acme").await["tool_count"], 3);
    let blocked = tool(&d, "acme", "save_board");
    assert_eq!(
        (&blocked["permission"], &blocked["app_only"]),
        (&json!("block"), &json!(true))
    );
}
