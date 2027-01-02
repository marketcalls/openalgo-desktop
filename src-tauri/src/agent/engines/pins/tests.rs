use super::*;
use crate::agent::contract::frames::{Requirement, WireId};
use crate::agent::conversations::store as chats;
use crate::agent::run::calls::PendingCall;
use genai::chat::{MessageContent, ToolCall, ToolResponse};
use serde_json::json;

fn now() -> DateTime<Utc> {
    "2027-01-02T04:00:00Z".parse().unwrap()
}

/// A migrated database with one chat.
fn open() -> (Connection, i64) {
    let conn = Connection::open_in_memory().unwrap();
    conn.execute_batch("PRAGMA foreign_keys=ON;").unwrap();
    crate::db::sqlite::migrations::run_migrations(&conn).unwrap();
    let chat = chats::create_conversation(&conn, "trader", None, "chat", now()).unwrap();
    (conn, chat.id)
}

fn says(conn: &Connection, chat: i64, role: &str, notices: Option<&serde_json::Value>) -> i64 {
    let message = chats::NewMessage {
        role,
        content: "Hello",
        tools: None,
        notices,
        sent_mid_turn: false,
        origin: None,
    };
    let stored = chats::insert_message(conn, chat, &message, now()).unwrap();
    stored.unwrap().id
}

#[test]
fn a_chat_stays_with_what_it_began_on() {
    let (conn, chat) = open();
    for wanted in [None, Some("claude_code")] {
        assert_eq!(refusal(&conn, chat, wanted).unwrap(), None);
    }
    // A report is no turn.
    let report = json!([{"type": "report"}]);
    says(&conn, chat, "assistant", Some(&report));
    assert_eq!(refusal(&conn, chat, Some("claude_code")).unwrap(), None);

    pin(&conn, chat, "claude_code", now()).unwrap();
    pin(&conn, chat, "codex", now()).unwrap();
    assert_eq!(refusal(&conn, chat, Some("claude_code")).unwrap(), None);
    assert_eq!(
        refusal(&conn, chat, None).unwrap().unwrap(),
        "This conversation runs on Claude Code. Start a new conversation to use API models."
    );
    assert!(refusal(&conn, chat, Some("codex")).unwrap().is_some());

    let other = chats::create_conversation(&conn, "trader", None, "chat", now()).unwrap();
    says(&conn, other.id, "user", None);
    assert_eq!(refusal(&conn, other.id, None).unwrap(), None);
    assert_eq!(
        refusal(&conn, other.id, Some("claude_code"))
            .unwrap()
            .unwrap(),
        "This conversation runs on API models. Start a new conversation to use Claude Code."
    );
}

/// What the engine remembers of messages that are gone is not gone on with,
/// also when the answer that is running reports it afterwards.
#[test]
fn removed_messages_take_the_engines_record_with_them() {
    let (conn, chat) = open();
    pin(&conn, chat, "claude_code", now()).unwrap();
    keep_session(&conn, chat, 0, "s-1", now()).unwrap();
    owe(&conn, chat, "run-1", now()).unwrap();
    let first = says(&conn, chat, "user", None);
    chats::truncate_from(&conn, chat, first, now()).unwrap();
    let pinned = of(&conn, chat).unwrap().unwrap();
    assert_eq!((pinned.session, pinned.generation), (None, 1));
    assert_eq!(pinned.owed_run, None);
    keep_session(&conn, chat, 0, "s-1", now()).unwrap();
    assert_eq!(of(&conn, chat).unwrap().unwrap().session, None);
    keep_session(&conn, chat, 1, "s-2", now()).unwrap();
    assert_eq!(
        of(&conn, chat).unwrap().unwrap().session.as_deref(),
        Some("s-2")
    );
    chats::delete_conversation(&conn, chat, "trader").unwrap();
    assert_eq!(of(&conn, chat).unwrap(), None);
}

fn waiting(id: &str) -> PendingCall {
    PendingCall {
        call: ToolCall {
            call_id: id.into(),
            fn_name: "place_order".into(),
            fn_arguments: json!({}),
            thought_signatures: None,
        },
        args: Default::default(),
        requirement: Requirement {
            id: id.into(),
            tool_call_id: id.into(),
            tool_name: "place_order".into(),
            args: Default::default(),
            missing: Vec::new(),
            kind: "confirmation".into(),
            reason: None,
        },
        mark: None,
        on_record: None,
    }
}

/// From OpenAlgo's own record, whatever became of the answer: carried out,
/// refused, never answered, or cut off in between.
#[test]
fn what_became_of_an_approval_is_read_from_our_record() {
    let (conn, chat) = open();
    let paused = json!({
        "calls": [waiting("c1"), waiting("c2")],
        "calls_made": 2,
        "user_message_id": WireId::Number(1),
    });
    let answer = ChatMessage::tool(MessageContent::from_tool_responses(vec![
        ToolResponse::new("c1", "Order 42 placed"),
    ]));
    chats::insert_run(&conn, "run-1", chat, "s", now()).unwrap();
    conn.execute(
        "INSERT INTO ag_paused_run
            (run_id, conversation_id, session_id, user_id, state, pending, paused_at, expires_at)
         VALUES ('run-1', ?1, 's', 'trader', 'paused', ?2, '', '')",
        params![chat, paused.to_string()],
    )
    .unwrap();
    let told = |state: &str, messages: &[&ChatMessage]| -> Vec<String> {
        conn.execute("UPDATE ag_paused_run SET state = ?1", [state])
            .unwrap();
        let messages = serde_json::to_string(messages).unwrap();
        chats::save_run(&conn, "run-1", "completed", &messages, now()).unwrap();
        owed(&conn, "run-1")
            .unwrap()
            .into_iter()
            .map(|o| o.text)
            .collect()
    };
    for state in ["paused", "expired"] {
        assert_eq!(
            told(state, &[]),
            [owed::NOT_APPROVED, owed::NOT_APPROVED],
            "{state}"
        );
    }
    for state in ["resuming", "done"] {
        assert_eq!(
            told(state, &[&answer]),
            ["Order 42 placed", owed::NOT_KNOWN],
            "{state}"
        );
    }
    assert_eq!(owed(&conn, "another").unwrap()[0].text, owed::NOT_APPROVED);

    pin(&conn, chat, "claude_code", now()).unwrap();
    owe(&conn, chat, "run-1", now()).unwrap();
    super::told(&conn, chat, "run-0", now()).unwrap();
    assert!(of(&conn, chat).unwrap().unwrap().owed_run.is_some());
    super::told(&conn, chat, "run-1", now()).unwrap();
    assert!(of(&conn, chat).unwrap().unwrap().owed_run.is_none());
}
