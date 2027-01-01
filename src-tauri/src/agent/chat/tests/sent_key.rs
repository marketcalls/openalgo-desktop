//! A provider that quotes the key it was sent: no part of the key reaches
//! the log, the stored answer or the page.

use super::live::idle;
use super::*;
use crate::agent::contract::model::{ModelError, ProviderAuth, ProviderCredentials};
use crate::agent::run::sent_key::QUOTES_KEY;
use crate::services::tunnel::fake::capture_app_log;
use rusqlite::types::ValueRef;

/// No pattern knows this key: only the key itself can be looked for.
const KEY: &str = "plum-cart-77";

struct Saved(&'static str);

#[async_trait]
impl ProviderCredentials for Saved {
    async fn fetch(&self) -> Result<ProviderAuth, ModelError> {
        Ok(ProviderAuth {
            key: Some(self.0.into()),
            headers: Vec::new(),
        })
    }
}

/// Every place an answer's words end up.
struct Seen {
    frames: Vec<Value>,
    page: String,
    stored: String,
    log: String,
}

impl Seen {
    fn nowhere(&self, part: &str) {
        for (place, text) in [
            ("page", &self.page),
            ("database", &self.stored),
            ("log", &self.log),
        ] {
            assert!(!text.contains(part), "in the {}: {}", place, text);
        }
    }

    /// The words of one kind, joined.
    fn said(&self, kind: &str) -> String {
        self.frames
            .iter()
            .filter(|f| f["type"] == kind)
            .filter_map(|f| f["delta"].as_str())
            .collect()
    }
}

/// Every text the Agent keeps, of all its tables.
fn stored(h: &Harness) -> String {
    let conn = h.ctx().sqlite.conn().unwrap();
    let mut names = conn
        .prepare("SELECT name FROM sqlite_master WHERE type = 'table' AND name LIKE 'ag_%'")
        .unwrap();
    let tables: Vec<String> = names
        .query_map([], |r| r.get(0))
        .unwrap()
        .map(|name| name.unwrap())
        .collect();
    let mut text = String::new();
    for table in tables {
        let mut all = conn.prepare(&format!("SELECT * FROM {}", table)).unwrap();
        let columns = all.column_count();
        let mut rows = all.query([]).unwrap();
        while let Some(row) = rows.next().unwrap() {
            for i in 0..columns {
                if let ValueRef::Text(t) = row.get_ref(i).unwrap() {
                    text.push_str(&String::from_utf8_lossy(t));
                    text.push('\n');
                }
            }
        }
    }
    text
}

/// One question to a provider sent `key`, answered with `reply`.
async fn asked(key: &'static str, reply: Reply) -> Seen {
    let h = harness(vec![reply, Reply::Text(vec!["Done."])]).await;
    let mut model = fake_model(&h.fake.endpoint(), genai::adapter::AdapterKind::OpenAI);
    model.credentials = Arc::new(Saved(key));
    h.ctx().agent.set_resolver(Arc::new(FakeResolver(model)));
    h.ctx().agent.set_toolkits(TEST_TOOLKITS);
    let log = capture_app_log();
    let (status, frames, page) = h
        .chat("/agent/api/chat/stream", json!({"message": "hi"}))
        .await;
    assert_eq!(status, StatusCode::OK, "{}", page);
    idle(&h).await;
    Seen {
        frames,
        page,
        stored: stored(&h),
        log: log.text(),
    }
}

/// A streamed body of these deltas, then `last`.
fn streamed(deltas: &[Value], last: Value) -> Reply {
    let chunk = |delta: &Value| {
        json!({"id": "c", "object": "chat.completion.chunk", "created": 1, "model": "gpt-fake",
               "choices": [{"index": 0, "delta": delta, "finish_reason": null}]})
    };
    let events = deltas.iter().map(chunk).chain([last]);
    Reply::Raw(events.map(|e| format!("data: {}\n\n", e)).collect())
}

/// The last chunk of an answer the model finished.
fn stopped() -> Value {
    json!({"id": "c", "object": "chat.completion.chunk", "created": 1, "model": "gpt-fake",
           "choices": [{"index": 0, "delta": {}, "finish_reason": "stop"}]})
}

#[tokio::test]
async fn a_refusal_that_quotes_the_key_is_logged_without_it() {
    let refusal = r#"{"error":{"message":"No account for plum-cart-77 here"}}"#;
    let seen = asked(KEY, Reply::Fail(401, refusal)).await;
    seen.nowhere(KEY);
    assert_eq!(types(&seen.frames), ["start", "error", "done"]);
    assert!(
        seen.log.contains("No account for [redacted] here"),
        "the rest of the reason is kept: {}",
        seen.log
    );
}

#[tokio::test]
async fn a_refusal_that_quotes_a_short_key_is_not_logged() {
    let refusal = r#"{"error":{"message":"No account for plum7 here"}}"#;
    let seen = asked("plum7", Reply::Fail(401, refusal)).await;
    seen.nowhere("plum7");
    assert!(seen.log.contains(QUOTES_KEY), "{}", seen.log);
}

#[tokio::test]
async fn an_error_in_the_middle_of_an_answer_is_logged_without_the_key() {
    let failed = json!({"error": {"message": "The key plum-cart-77 has expired"}});
    let seen = asked(KEY, streamed(&[json!({"content": "Hello."})], failed)).await;
    seen.nowhere(KEY);
    assert_eq!(seen.said("token"), "Hello.");
    assert!(
        seen.log.contains("The key [redacted] has expired"),
        "{}",
        seen.log
    );
}

/// A gateway that answers with its own trouble as if the model had said it,
/// the key cut into pieces by the stream.
#[tokio::test]
async fn an_answer_that_quotes_the_key_is_shown_and_stored_without_it() {
    let deltas = [
        json!({"reasoning_content": "The key plum"}),
        json!({"reasoning_content": "-cart-77 is refused."}),
        json!({"content": "Your key plum-"}),
        json!({"content": "cart"}),
        json!({"content": "-77 has no credit."}),
    ];
    let seen = asked(KEY, streamed(&deltas, stopped())).await;
    for part in [KEY, "plum-", "cart"] {
        seen.nowhere(part);
    }
    assert_eq!(seen.said("reasoning"), "The key [redacted] is refused.");
    let answer = "Your key [redacted] has no credit.";
    assert_eq!(seen.said("token"), answer);
    assert_eq!(
        seen.stored.matches(answer).count(),
        2,
        "in the chat and in the run that is replayed: {}",
        seen.stored
    );
}

/// Reasoning that ends like the key begins is held back, and goes out as
/// reasoning before the prose that follows it. When it ends with a good part
/// of the key, neither text has that part.
#[tokio::test]
async fn reasoning_held_back_is_told_before_the_prose_and_as_reasoning() {
    for (thought, prose, told) in [
        (
            "The fruit is a plum",
            "Buy the cart.",
            "The fruit is a plum",
        ),
        (
            "The key is plum-cart",
            "-77 is refused.",
            "The key is [redacted]",
        ),
    ] {
        let deltas = [
            json!({"reasoning_content": thought}),
            json!({"content": prose}),
        ];
        let seen = asked(KEY, streamed(&deltas, stopped())).await;
        assert_eq!(seen.said("reasoning"), told);
        assert_eq!(seen.said("token"), prose);
        let order = types(&seen.frames);
        let last_thought = order.iter().rposition(|kind| kind == "reasoning");
        let first_prose = order.iter().position(|kind| kind == "token");
        assert!(last_thought < first_prose, "{:?}", order);
        seen.nowhere("plum-cart");
    }
}

/// The arguments of a call: on the timeline, and on the card the trader
/// approves an order from.
#[tokio::test]
async fn a_call_that_quotes_the_key_runs_and_asks_without_it() {
    for (tool, frame) in [("get_quote", "tool_start"), ("place_order", "confirm")] {
        let args = json!({"symbol": KEY}).to_string();
        let seen = asked(KEY, Reply::Calls(vec![("c1", tool, args)])).await;
        seen.nowhere(KEY);
        let shown = seen.frames.iter().find(|f| f["type"] == frame);
        let shown = shown.unwrap_or_else(|| panic!("{}", seen.page));
        assert!(shown.to_string().contains("[redacted]"), "{}", shown);
        assert!(seen.stored.contains("[redacted]"), "{}", seen.stored);
    }
}
