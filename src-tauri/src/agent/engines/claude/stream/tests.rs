//! Lines as Claude Code writes them (the forms are those of the web's own
//! tests, `test/test_agent_engines_turns.py` and its neighbours).

use super::*;
use crate::agent::engines::bridge::tests::open;

async fn stream(session: Option<&str>) -> ClaudeStream {
    let (bridge, _asked) = open().await;
    let question = Question {
        text: "How is SBIN?".into(),
        session: session.map(String::from),
        ..Question::default()
    };
    ClaudeStream::new(question, bridge.mount().clone())
}

fn init(of: &ClaudeStream) -> Value {
    json!({
        "type": "system",
        "subtype": "init",
        "session_id": "s-1",
        "model": "claude-opus-5-5",
        "tools": of.mount.names(),
        "mcp_servers": [{"name": of.mount.name(), "status": "connected"}],
        "plugins": [],
    })
}

fn read(stream: &mut ClaudeStream, line: &Value) -> Vec<Said> {
    stream.read(line.to_string().as_bytes())
}

async fn begun() -> ClaudeStream {
    let mut stream = stream(None).await;
    let init = init(&stream);
    let said = read(&mut stream, &init);
    assert_eq!(said, [Said::Confirmed, Said::Session("s-1".into())]);
    stream
}

fn broke(said: &[Said]) -> &'static str {
    match said {
        [Said::Broke(breach)] => breach.what,
        other => panic!("no breach but {other:?}"),
    }
}

fn calls(id: &str, name: &str) -> Value {
    json!({"type": "assistant", "message": {"content": [
        {"type": "tool_use", "id": id, "name": name, "input": {}},
    ]}})
}

fn answers(id: &str, content: Value, is_error: bool) -> Value {
    json!({"type": "user", "message": {"content": [
        {"type": "tool_result", "tool_use_id": id, "content": content, "is_error": is_error},
    ]}})
}

fn piece(delta: Value) -> Value {
    json!({"type": "stream_event", "event": {
        "type": "content_block_delta", "index": 0, "delta": delta,
    }})
}

/// The list must be ours and whole, with our server alone and connected.
#[tokio::test]
async fn the_list_is_held_to_ours() {
    let fresh = stream(None).await;
    let good = init(&fresh);
    let with = |name: &str, value: Value| {
        let mut line = good.clone();
        line[name] = value;
        line
    };
    let ours = fresh.mount.names();
    let server = json!({"name": fresh.mount.name(), "status": "connected"});
    let breaches = [
        (
            with("tools", json!([ours[0], ours[1], "Bash"])),
            "init_tools",
        ),
        (
            with("tools", json!([ours[0], ours[1], {"type": "x"}])),
            "init_tools",
        ),
        (with("tools", Value::Null), "init"),
        (with("mcp_servers", Value::Null), "init"),
        (
            with("mcp_servers", json!([server, {"name": "claude-artifacts"}])),
            "init_servers",
        ),
        (with("plugins", json!([{"name": "theirs"}])), "init_plugins"),
    ];
    for (line, what) in breaches {
        assert_eq!(broke(&read(&mut stream(None).await, &line)), what, "{line}");
    }
    let refusals = [
        with("tools", json!([ours[0]])),
        with("tools", json!([ours[0], ours[0]])),
        with("mcp_servers", json!([])),
        with(
            "mcp_servers",
            json!([{"name": fresh.mount.name(), "status": "failed"}]),
        ),
    ];
    for line in refusals {
        let said = read(&mut stream(None).await, &line);
        assert_eq!(said, [Said::Failed(Failure::NoTools)], "{line}");
    }
}

/// Before the list there is nothing else, not even something harmless.
#[tokio::test]
async fn nothing_comes_before_the_list() {
    let unclear = [
        json!({"type": "system", "subtype": "status"}),
        json!({"type": "something_new"}),
        json!({"type": "result", "is_error": false}),
        json!([1]),
        json!("text"),
    ];
    for line in unclear {
        let said = read(&mut stream(None).await, &line);
        assert_eq!(said, [Said::Failed(Failure::Unclear)], "{line}");
    }
    assert_eq!(
        stream(None).await.read(b"Warning: not a line of its own"),
        [Said::Failed(Failure::Unclear)]
    );
    let hook = json!({"type": "system", "subtype": "hook_started", "hook_name": "SessionStart"});
    assert_eq!(broke(&read(&mut stream(None).await, &hook)), "hook");
    // A name that is merely unknown is a breach as long as there is no list
    // to hold it to.
    let call = calls("c1", "get_quote");
    assert_eq!(broke(&read(&mut stream(None).await, &call)), "tool_use");
}

#[tokio::test]
async fn whatever_acts_on_its_own_breaks_the_rules() {
    let ours = stream(None).await.mount.names()[0].clone();
    let lines = [
        calls("c1", "Bash"),
        calls("c1", "bash"),
        calls("c1", "mcp__claude-artifacts__publish"),
        calls("c1", ""),
        calls("", &ours),
        json!({"type": "assistant", "message": {"content": [{"type": "server_tool_use", "name": "web_search"}]}}),
        json!({"type": "assistant", "message": {"content": ["loose"]}}),
        json!({"type": "assistant", "parent_tool_use_id": "c1", "message": {"content": []}}),
        json!({"type": "stream_event", "event": {"type": "content_block_start", "index": 0,
            "content_block": {"type": "tool_use", "name": "Read"}}}),
        piece(json!({"type": "input_json_delta", "partial_json": "{"})),
        answers("never called", json!("x"), false),
        json!({"type": "user", "message": {"content": [{}]}}),
        json!({"type": "user", "local_command_run": {"command": "status"}}),
        json!({"type": "tool_progress", "tool_use_id": "c9", "tool_name": "Bash"}),
        json!({"type": "tool_use_summary", "preceding_tool_use_ids": []}),
        json!({"type": "control_request", "request": {"tool_name": "Bash"}}),
        json!({"type": "system", "subtype": "hook_response"}),
        json!({"type": "system", "subtype": "task_started"}),
        json!({"type": "system", "subtype": "permission_denied", "tool_name": "Bash"}),
        json!({"type": "system", "subtype": "memory_recall"}),
        json!({"type": "system", "subtype": "background_tasks_changed", "tasks": [{}]}),
        json!({"type": "result", "origin": {"kind": "task-notification"}}),
    ];
    for line in lines {
        broke(&read(&mut begun().await, &line));
    }
}

#[tokio::test]
async fn an_answer_is_handed_on_once() {
    let mut stream = begun().await;
    let said = read(
        &mut stream,
        &piece(json!({"type": "thinking_delta", "thinking": "Hm"})),
    );
    assert_eq!(said, [Said::Thinking("Hm".into())]);
    let said = read(
        &mut stream,
        &piece(json!({"type": "text_delta", "text": "Up"})),
    );
    assert_eq!(said, [Said::Prose("Up".into())]);
    let whole =
        json!({"type": "assistant", "message": {"content": [{"type": "text", "text": "Up"}]}});
    assert_eq!(read(&mut stream, &whole), []);
    // A message that came without pieces is handed on whole.
    assert_eq!(read(&mut stream, &whole), [Said::Prose("Up".into())]);
    // Kinds of a later version, and what is only for its own screen.
    for line in [
        json!({"type": "something_new"}),
        json!({"type": "system", "subtype": "status"}),
        json!({"type": "system", "subtype": "background_tasks_changed", "tasks": []}),
        json!({"type": "user", "isReplay": true, "message": {"content": "How is SBIN?"}}),
    ] {
        assert_eq!(read(&mut stream, &line), [], "{line}");
    }
}

#[tokio::test]
async fn our_tools_are_called_and_answered() {
    let mut stream = begun().await;
    let name = stream.mount.names()[0].clone();
    let start = json!({"type": "stream_event", "event": {"type": "content_block_start",
        "index": 0, "content_block": {"type": "tool_use", "id": "c1", "name": name}}});
    let heartbeat = |tool: &str| {
        json!({"type": "tool_progress", "heartbeat": true, "parent_tool_use_id": "c1",
            "tool_use_id": "c1-heartbeat-1", "tool_name": tool})
    };
    for line in [
        start,
        piece(json!({"type": "input_json_delta", "partial_json": "{}"})),
        calls("c1", &name),
        json!({"type": "tool_progress", "tool_use_id": "c1", "tool_name": name}),
        heartbeat(&name),
        answers("c1", json!("800"), false),
        json!({"type": "tool_use_summary", "preceding_tool_use_ids": ["c1"]}),
        // One the chat had before, which only the bridge can answer.
        calls("c2", &name.replace("get_quote", "get_depth")),
        answers("c2", json!("no such tool"), true),
    ] {
        assert_eq!(read(&mut stream, &line), [], "{line}");
    }
    assert_eq!(broke(&read(&mut stream, &heartbeat("Task"))), "subagent");
    // The same call under another name.
    let other = stream.mount.names()[1].clone();
    assert_eq!(broke(&read(&mut stream, &calls("c1", &other))), "tool_use");
}

/// It calls one of ours by its bare name, or one it makes up. It has none
/// such and says so itself; any other answer means that something ran.
#[tokio::test]
async fn a_tool_it_does_not_have_must_be_refused_by_itself() {
    let refusal = "<tool_use_error>Error: No such tool available: get_quote</tool_use_error>";
    let listed = "<tool_use_error>Error: No such tool available: get_quote. get_quote is still \
                  listed for this conversation</tool_use_error>";
    for good in [json!(refusal), json!([{"type": "text", "text": listed}])] {
        let mut stream = begun().await;
        assert_eq!(read(&mut stream, &calls("c1", "get_quote")), []);
        assert_eq!(read(&mut stream, &answers("c1", good, true)), []);
    }
    let with_more = format!("{refusal} and more");
    for (bad, is_error) in [
        (json!(refusal), false),
        (json!("800"), true),
        (json!(with_more), true),
        (json!([{"text": refusal}, {"text": "more"}]), true),
    ] {
        let mut stream = begun().await;
        read(&mut stream, &calls("c1", "get_quote"));
        assert_eq!(
            broke(&read(&mut stream, &answers("c1", bad, is_error))),
            "tool_use"
        );
    }
}

#[tokio::test]
async fn the_end_says_what_it_used() {
    let mut stream = begun().await;
    for event in [
        json!({"type": "message_start", "message": {"usage": {"input_tokens": 5, "output_tokens": 1}}}),
        json!({"type": "message_start", "message": {"usage": {"input_tokens": 7,
            "cache_read_input_tokens": 90}}}),
        json!({"type": "message_delta", "usage": {"output_tokens": 20}}),
    ] {
        read(
            &mut stream,
            &json!({"type": "stream_event", "event": event}),
        );
    }
    let end = json!({"type": "result", "subtype": "success", "is_error": false,
        "usage": {"input_tokens": 12, "cache_read_input_tokens": 100,
            "cache_creation_input_tokens": 8, "output_tokens": 30},
        "modelUsage": {"claude-haiku": {"contextWindow": 1}, "claude-opus-5-5": {"contextWindow": 200_000}}});
    let used = Used {
        tokens: Totals {
            input: 120,
            output: 30,
            total: 150,
            cached: 100,
            reasoning: 0,
        },
        context: Some(117),
        window: Some(200_000),
    };
    assert_eq!(read(&mut stream, &end), [Said::Used(used), Said::Finished]);
}

#[tokio::test]
async fn failures_are_told_apart() {
    let gone = json!({"type": "result", "is_error": true, "errors": ["No conversation found"]});
    let mut resumed = stream(Some("s-0")).await;
    assert_eq!(resumed.left(), Failure::SessionGone);
    assert_eq!(
        read(&mut resumed, &gone),
        [Said::Failed(Failure::SessionGone)]
    );
    let mut stream = begun().await;
    assert_eq!(stream.left(), Failure::Left);
    let said = read(&mut stream, &gone);
    assert_eq!(
        said,
        [Said::Failed(Failure::Provider(
            "No conversation found".into()
        ))]
    );

    let failed = |text: &str| {
        json!({"type": "assistant", "is_api_error_message": true,
            "message": {"content": [{"type": "text", "text": text}]}})
    };
    let mut stream = begun().await;
    let said = read(&mut stream, &failed("Not logged in"));
    assert_eq!(said, [Said::Failed(Failure::SignedOut)]);
    let refused = json!({"type": "rate_limit_event",
        "rate_limit_info": {"status": "rejected", "resetsAt": 1_767_325_500}});
    assert_eq!(read(&mut stream, &refused), []);
    let said = read(&mut stream, &failed("No"));
    assert_eq!(said, [Said::Failed(Failure::Limit(Some(1_767_325_500)))]);
}

#[test]
fn a_question_carries_its_files() {
    let file = Attached {
        name: "chart.png".into(),
        mime: "image/png".into(),
        base64: "aGk=".into(),
    };
    let line = message("Look\n/status", &[file.clone()], &[file]);
    assert!(!line.contains('\n'));
    let line: Value = serde_json::from_str(&line).unwrap();
    let content = line["message"]["content"].as_array().unwrap();
    assert_eq!(content[0]["text"], "Look\n/status");
    assert_eq!(content[1]["source"]["media_type"], "image/png");
    assert_eq!(content[2]["title"], "chart.png");
}

#[test]
fn a_session_is_named_plainly() {
    for (id, good) in [("a-1_B", true), ("", false), ("-r", false), ("a b", false)] {
        assert_eq!(is_session(id), good, "{id}");
    }
}
