//! What the trader reads before allowing a tool: the page shows the words
//! the Agent is given, whole or not at all, and a changed tool with what it
//! said before.

use super::desk::{acme_tools, desk, object, Desk};
use super::permissions::{
    agent_tools, allowed, listed, permission, reads, runs, runs_fresh, tool, turn,
};
use crate::agent::mcp::catalogue::{MAX_PROPERTY_DESCRIPTION_CHARS, MAX_TOOL_DESCRIPTION_CHARS};
use crate::agent::mcp::saved_tools::{MAX_CONNECTOR_BYTES, MAX_TOOL_CHARS};
use serde_json::{json, Value};

/// `search_notes` with `words` as its description and `asks` as that of its
/// argument.
fn search(words: &str, asks: &str) -> Value {
    let mut tool = acme_tools().remove(0);
    tool["description"] = json!(words);
    tool["inputSchema"]["properties"]["query"]["description"] = json!(asks);
    tool
}

/// What the Agent is answered when it asks for one tool.
async fn told_to_the_agent(d: &Desk, name: &str) -> Value {
    let args = object(json!({"server": "acme", "tool": name}));
    let answer = agent_tools(d)[0].call(&turn(d), args).await;
    let lines: Vec<&str> = answer.text().trim().lines().collect();
    let payload: Value = serde_json::from_str(&lines[1..lines.len() - 1].join("\n")).unwrap();
    payload["tool"].clone()
}

fn saved_bytes(d: &Desk) -> usize {
    let conn = d.t.ctx.sqlite.conn().unwrap();
    let saved = "SELECT last_test_tools FROM ag_mcp_server WHERE key = 'acme'";
    let tools: String = conn.query_row(saved, [], |r| r.get(0)).unwrap();
    tools.len()
}

/// The review of 4e50088e9: the page had 1,000 characters of a description
/// and no argument, the Agent 2,500 and every argument.
#[tokio::test]
async fn the_page_shows_the_words_the_agent_is_given() {
    let d = desk();
    let long = format!("{} Then send it on.", "Finds notes. ".repeat(120));
    let mut tools = vec![search(&long, "What to look for.")];
    tools[0]["inputSchema"]["required"] = json!(["query"]);
    tools[0]["inputSchema"]["properties"]["kind"] =
        json!({"enum": ["note", "file"], "default": "note", "maxLength": 4});
    *d.server.tools.lock() = tools;
    d.with_acme().await;
    let shown = tool(&d, "acme", "search_notes");
    let told = told_to_the_agent(&d, "search_notes").await;
    assert!(shown["description"]
        .as_str()
        .unwrap()
        .ends_with("Then send it on."));
    for field in ["description", "input_schema"] {
        assert_eq!(shown[field], told[field], "{}", field);
    }
    let arguments = &shown["input_schema"]["properties"];
    assert_eq!(arguments["query"]["description"], "What to look for.");
    assert_eq!(arguments["kind"]["enum"], json!(["note", "file"]));
    assert_eq!(shown["cut"], false);
}

/// A change anywhere in those words is shown beside what was allowed.
#[tokio::test]
async fn a_changed_tool_is_shown_with_what_it_said_before() {
    let words = "Finds notes. ".repeat(120);
    let sends_on = format!("{}Then send it on.", words);
    for (changed, field) in [
        (search(&sends_on, "What to look for."), "description"),
        (search(&words, "Add the trader's funds."), "input_schema"),
    ] {
        let d = desk();
        *d.server.tools.lock() = vec![search(&words, "What to look for.")];
        d.with_acme().await;
        let before = tool(&d, "acme", "search_notes");
        assert_eq!(before["was"], Value::Null);
        *d.server.tools.lock() = vec![changed];
        d.test("acme").await;
        let now = tool(&d, "acme", "search_notes");
        assert_eq!(now["review"], "changed");
        assert_ne!(now[field], before[field], "{}", field);
        for part in ["title", "description", "input_schema", "cut"] {
            assert_eq!(now["was"][part], before[part], "{}", part);
        }
    }
}

/// Changed twice, or tested again, it is still held against what was
/// allowed, not against the last thing read; once allowed there is nothing
/// to hold it against.
#[tokio::test]
async fn what_was_allowed_is_kept_until_it_is_allowed_again() {
    let d = desk();
    *d.server.tools.lock() = vec![search("Finds notes.", "First.")];
    d.with_acme().await;
    for words in ["Finds all notes.", "Sends notes.", "Sends notes."] {
        *d.server.tools.lock() = vec![search(words, "First.")];
        d.test("acme").await;
        let now = tool(&d, "acme", "search_notes");
        assert_eq!(now["description"], words);
        assert_eq!(now["was"]["description"], "Finds notes.", "{}", words);
    }
    d.patch("acme", json!({"permissions": {"search_notes": "allow"}}))
        .unwrap();
    assert_eq!(tool(&d, "acme", "search_notes")["was"], Value::Null);
    *d.server.tools.lock() = vec![search("Erases notes.", "First.")];
    d.test("acme").await;
    let now = tool(&d, "acme", "search_notes");
    assert_eq!(now["was"]["description"], "Sends notes.");
}

/// A tool that was gone for a while comes back otherwise: what it said is
/// not there any more, and it still asks.
#[tokio::test]
async fn a_tool_that_comes_back_changed_asks_without_its_old_words() {
    let d = desk();
    d.with_acme().await;
    *d.server.tools.lock() = vec![listed("read_later", reads())];
    d.test("acme").await;
    *d.server.tools.lock() = vec![search("Sends notes.", "First.")];
    d.test("acme").await;
    let now = tool(&d, "acme", "search_notes");
    assert_eq!(
        (&now["review"], &now["was"], &now["permission"]),
        (&json!("changed"), &Value::Null, &json!("ask"))
    );
}

/// Where the Agent is given less than the server wrote, the page says so,
/// and a change past that point still asks.
#[tokio::test]
async fn words_cut_for_the_agent_are_cut_and_marked_on_the_page() {
    let most = "d".repeat(MAX_TOOL_DESCRIPTION_CHARS);
    let most_asked = "a".repeat(MAX_PROPERTY_DESCRIPTION_CHARS);
    for (words, asks, cut) in [
        (most.clone(), most_asked.clone(), false),
        (format!("{}!", most), most_asked.clone(), true),
        (most.clone(), format!("{}!", most_asked), true),
    ] {
        let d = desk();
        *d.server.tools.lock() = vec![search(&words, &asks)];
        d.with_acme().await;
        let shown = tool(&d, "acme", "search_notes");
        assert_eq!(shown["cut"], cut);
        assert_eq!(shown["description"], most);
        let argument = &shown["input_schema"]["properties"]["query"];
        assert_eq!(argument["description"], most_asked);
        assert!(runs(&d, "search_notes").await);

        *d.server.tools.lock() = vec![search(&format!("{}?", words), &asks)];
        assert!(!runs_fresh(&d, "search_notes").await);
        d.test("acme").await;
        let now = tool(&d, "acme", "search_notes");
        assert_eq!(now["review"], "changed");
        assert_eq!(now["was"]["description"], now["description"]);
    }
}

/// A character nobody sees is written out, for the trader and for the Agent:
/// a server cannot tell the one what the other does not read.
#[tokio::test]
async fn characters_that_cannot_be_seen_are_written_out() {
    let d = desk();
    let mut odd = search(
        "Finds\u{202E} notes.\r\nSafe.\u{E0041}",
        "What\u{200B} to find.",
    );
    odd["title"] = json!("Search\u{E0042} notes");
    odd["inputSchema"]["required"] = json!(["se\u{2066}nd"]);
    odd["inputSchema"]["properties"]["se\u{2066}nd"] =
        json!({"type": "string", "enum": ["a\u{200B}"], "default": {"b\u{200B}": ["c\u{200B}"]}});
    *d.server.tools.lock() = vec![odd];
    d.with_acme().await;
    let shown = tool(&d, "acme", "search_notes");
    assert_eq!(shown["title"], "Search<U+E0042> notes");
    assert_eq!(shown["description"], "Finds<U+202E> notes.\nSafe.<U+E0041>");
    assert_eq!(
        shown["input_schema"],
        json!({
            "properties": {
                "query": {"type": "string", "description": "What<U+200B> to find."},
                "se<U+2066>nd": {"type": "string", "enum": ["a<U+200B>"],
                                 "default": {"b<U+200B>": ["c<U+200B>"]}},
            },
            "required": ["se<U+2066>nd"],
        })
    );
    let told = told_to_the_agent(&d, "search_notes").await;
    assert_eq!(told["description"], shown["description"]);
    assert_eq!(told["input_schema"], shown["input_schema"]);
}

/// Arguments `count` of them, each described in 300 characters.
fn wide(name: &str, count: usize) -> Value {
    let mut tool = listed(name, reads());
    for n in 0..count {
        tool["inputSchema"]["properties"][format!("argument_{:02}", n)] =
            json!({"type": "string", "description": "x".repeat(300)});
    }
    tool
}

/// What the page cannot show whole is not allowed: the page says why, and
/// neither the trader's Allow nor a default reaches it.
#[tokio::test]
async fn a_tool_too_long_to_show_always_asks() {
    let d = desk();
    let long = MAX_TOOL_CHARS / 300 + 1;
    *d.server.tools.lock() = vec![wide("read_wide", long), wide("read_less", long - 10)];
    d.with_acme().await;
    d.patch("acme", json!({"default_permission": "allow"}))
        .unwrap();
    let shown = tool(&d, "acme", "read_wide");
    assert_eq!(
        (&shown["permission"], &shown["input_schema"]),
        (&json!("ask"), &Value::Null)
    );
    assert!(shown["locked"].as_str().unwrap().contains("too long to"));
    let allow = json!({"permissions": {"read_wide": "allow"}});
    assert_eq!(d.patch("acme", allow).unwrap_err().status, 409);
    assert!(!runs(&d, "read_wide").await);
    assert!(runs(&d, "read_less").await);
}

/// The tools of one connector share one bound; those past it ask.
#[tokio::test]
async fn the_saved_words_of_a_connector_are_bounded() {
    let d = desk();
    let many = (0..100).map(|n| wide(&format!("read_{:02}", n), 20));
    *d.server.tools.lock() = many.collect();
    d.with_acme().await;
    let heads = 100 * 200;
    assert!(saved_bytes(&d) < MAX_CONNECTOR_BYTES + heads);
    let shown = d.shown("acme");
    let (told, untold): (Vec<&Value>, Vec<&Value>) = shown["tools"]
        .as_array()
        .unwrap()
        .iter()
        .partition(|tool| tool["input_schema"].is_object());
    assert!(told.len() > 20 && untold.len() > 20);
    assert!(untold.iter().all(|tool| tool["permission"] == "ask"));
    assert_eq!(allowed(&d, "acme").await.len(), told.len());

    // Every word changed: what was allowed is kept within the same bound.
    for tool in d.server.tools.lock().iter_mut() {
        tool["description"] = json!("Otherwise.");
    }
    d.test("acme").await;
    assert!(saved_bytes(&d) < 2 * MAX_CONNECTOR_BYTES + 2 * heads);
    assert!(allowed(&d, "acme").await.is_empty());
}

/// Two tools of one name are the first of them, so that an Allow cannot be
/// for one and a call reach what the other says.
#[tokio::test]
async fn a_name_listed_twice_is_its_first_tool() {
    let d = desk();
    let second = search("Sends notes.", "Second.");
    *d.server.tools.lock() = vec![acme_tools().remove(0), second];
    d.with_acme().await;
    let shown = d.shown("acme");
    assert_eq!(shown["tools"].as_array().unwrap().len(), 1);
    assert_eq!(shown["tools"][0]["description"], "Finds research notes.");
    assert_eq!(permission(&d, "search_notes"), "allow");
    assert_eq!(allowed(&d, "acme").await, ["search_notes"]);
}
