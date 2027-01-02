//! The whole of an answer, with the fake engine writing Claude Code's lines.

use super::*;
use crate::agent::engines::answer::tests::{bench_of, next, over};
use crate::agent::engines::answer::{Event, Over};
use crate::agent::engines::bridge::Answer as Reply;
use crate::agent::engines::testkit::{answer, calls, init, text};
use serde_json::json;

#[test]
fn its_version_is_read_and_another_programs_is_not() {
    assert_eq!((SPEC.version)("2.1.299 (Claude Code)\n"), Some(SPEC.oldest));
    for other in ["2.1.299", "2.1.299 (Claude Codex)", "", "(Claude Code)"] {
        assert_eq!((SPEC.version)(other), None, "{other}");
    }
}

#[tokio::test]
async fn it_answers_with_a_tool_of_ours() {
    let mut steps = calls("get_quote", json!({"symbol": "SBIN"})).to_vec();
    steps.push(text("SBIN is at 800."));
    let bench = bench_of(&SPEC, answer(steps));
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
