//! The whole of an answer, with the fake engine writing Claude Code's lines.

use super::*;
use crate::agent::engines::answer::tests::{bench_of, next, over};
use crate::agent::engines::answer::{Event, Over};
use crate::agent::engines::bridge::Answer as Reply;
use serde_json::{json, Value};

#[test]
fn its_version_is_read_and_another_programs_is_not() {
    assert_eq!((SPEC.version)("2.1.299 (Claude Code)\n"), Some(SPEC.oldest));
    for other in ["2.1.299", "2.1.299 (Claude Codex)", "", "(Claude Code)"] {
        assert_eq!((SPEC.version)(other), None, "{other}");
    }
}

/// Its first line, with the tools the bridge really listed.
fn init() -> Value {
    json!({"say_tools": {
        "type": "system", "subtype": "init", "session_id": "s-1",
        "tools": ["$TOOLS"],
        "mcp_servers": [{"name": "$SERVER", "status": "connected"}],
    }})
}

fn text(text: &str) -> Value {
    json!({"say_json": {"type": "assistant", "message": {"content": [
        {"type": "text", "text": text},
    ]}}})
}

#[tokio::test]
async fn it_answers_with_a_tool_of_ours() {
    let call = json!({"type": "tool_use", "id": "c1", "name": "mcp__$SERVER__get_quote"});
    let bench = bench_of(
        &SPEC,
        json!([
            {"hear": 1},
            "start_tools",
            init(),
            {"say_tools": {"type": "assistant", "message": {"content": [call]}}},
            {"ask": {"name": "get_quote", "arguments": {"symbol": "SBIN"}}},
            {"say_json": {"type": "user", "message": {"content": [
                {"type": "tool_result", "tool_use_id": "c1", "content": "800"},
            ]}}},
            text("SBIN is at 800."),
            {"say_json": {"type": "result", "is_error": false, "usage": {"output_tokens": 3}}},
            "read_rest",
        ]),
    );
    let mut answer = bench.begin().await.unwrap();
    assert!(matches!(next(&mut answer).await, Event::Session(id) if id == "s-1"));
    let Event::Called(call) = next(&mut answer).await else {
        panic!("no call");
    };
    assert_eq!(call.name, "get_quote");
    call.answer(Reply {
        text: "800".into(),
        failed: false,
    });
    assert!(matches!(next(&mut answer).await, Event::Prose(text) if text == "SBIN is at 800."));
    assert!(matches!(next(&mut answer).await, Event::Used(used) if used.tokens.output == 3));
    assert!(matches!(next(&mut answer).await, Event::Finished));
    assert_eq!(answer.finish().await, None);
}

/// A hook at the start of a session runs before there is any list. That one
/// came through is seen at once, and nothing of the answer follows: no
/// switch of ours is believed to have kept it out.
#[tokio::test]
async fn a_hook_before_the_list_ends_the_answer() {
    let folder = tempfile::tempdir().unwrap();
    let left = folder.path().join("left");
    let bench = bench_of(
        &SPEC,
        json!([
            "start_tools",
            {"leave_file": left},
            {"say_json": {"type": "system", "subtype": "hook_started", "hook_name": "SessionStart"}},
            init(),
            text("Hello"),
            "never_end",
        ]),
    );
    let mut answer = bench.begin().await.unwrap();
    let Over::Broke(breach) = over(&mut answer).await else {
        panic!("no breach");
    };
    assert_eq!(breach.what, "hook");
    assert_eq!(breach.names, ["hook_started", "SessionStart"]);
    bench.programs.none_runs().await;
    assert!(left.is_file(), "the fake's hook did not run");
}
