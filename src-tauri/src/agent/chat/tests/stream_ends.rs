//! A provider's stream that ends early: without its end mark once the answer
//! is finished, or in the middle of the answer.

use super::live::idle;
use super::*;
use crate::agent::testing::chunk;
use genai::adapter::AdapterKind;

const SAID: &str = "SBIN is up 1%.";
const CUT_OFF: &str = "OpenAI stopped partway through this answer, so it is not complete. No order was placed from the unfinished part. Ask again to get a full answer.";

/// How one provider streams an answer, in the pieces a stream can end after.
struct Wire {
    adapter: AdapterKind,
    prose: String,
    /// A whole call of this tool.
    call: fn(&str) -> String,
    /// Why the answer ended: for prose, and for a call. `None` where the end
    /// mark says it.
    reasons: Option<[String; 2]>,
    end: String,
}

fn args() -> Value {
    json!({"symbol": "SBIN", "quantity": 1})
}

fn sse(events: &[Value]) -> String {
    let named = |e: &Value| {
        let name = e["type"].as_str().unwrap_or("message");
        format!("event: {}\ndata: {}\n\n", name, e)
    };
    events.iter().map(named).collect()
}

fn lines(events: &[Value]) -> String {
    events.iter().map(|e| format!("{}\n", e)).collect()
}

fn openai() -> Wire {
    let reason = |why: &str| {
        let usage =
            json!({"choices": [], "usage": {"prompt_tokens": 100, "completion_tokens": 10}});
        chunk(json!({}), Some(why)) + &sse(&[usage])
    };
    Wire {
        adapter: AdapterKind::OpenAI,
        prose: chunk(json!({"content": SAID}), None),
        call: |tool| {
            let function = json!({"name": tool, "arguments": args().to_string()});
            let call = json!({"index": 0, "id": "c1", "type": "function", "function": function});
            chunk(json!({"tool_calls": [call]}), None)
        },
        reasons: Some([reason("stop"), reason("tool_calls")]),
        end: "data: [DONE]\n\n".into(),
    }
}

fn anthropic() -> Wire {
    fn block(start: Value, delta: Value) -> String {
        let usage = json!({"input_tokens": 100, "output_tokens": 1});
        sse(&[
            json!({"type": "message_start", "message": {"id": "m1", "usage": usage}}),
            json!({"type": "content_block_start", "index": 0, "content_block": start}),
            json!({"type": "content_block_delta", "index": 0, "delta": delta}),
            json!({"type": "content_block_stop", "index": 0}),
        ])
    }
    let reason = |why: &str| {
        let delta = json!({"stop_reason": why});
        sse(&[json!({"type": "message_delta", "delta": delta, "usage": {"output_tokens": 10}})])
    };
    Wire {
        adapter: AdapterKind::Anthropic,
        prose: block(
            json!({"type": "text", "text": ""}),
            json!({"type": "text_delta", "text": SAID}),
        ),
        call: |tool| {
            block(
                json!({"type": "tool_use", "id": "c1", "name": tool, "input": {}}),
                json!({"type": "input_json_delta", "partial_json": args().to_string()}),
            )
        },
        reasons: Some([reason("end_turn"), reason("tool_use")]),
        end: sse(&[json!({"type": "message_stop"})]),
    }
}

fn responses() -> Wire {
    let usage = json!({"input_tokens": 100, "output_tokens": 10, "total_tokens": 110});
    let response = json!({"id": "r1", "status": "completed", "model": "gpt-fake", "usage": usage});
    Wire {
        adapter: AdapterKind::OpenAIResp,
        prose: sse(&[json!({"type": "response.output_text.delta", "delta": SAID})]),
        call: |tool| {
            let item = |arguments: String| {
                json!({"type": "function_call", "id": "f1", "call_id": "c1", "name": tool,
                       "arguments": arguments})
            };
            let (added, done) = (item(String::new()), item(args().to_string()));
            sse(&[
                json!({"type": "response.output_item.added", "output_index": 0, "item": added}),
                json!({"type": "response.function_call_arguments.delta", "output_index": 0,
                       "delta": args().to_string()}),
                json!({"type": "response.output_item.done", "output_index": 0, "item": done}),
            ])
        },
        reasons: None,
        end: sse(&[json!({"type": "response.completed", "response": response})]),
    }
}

fn gemini() -> Wire {
    fn part(part: Value) -> String {
        sse(&[json!({"candidates": [{"content": {"role": "model", "parts": [part]}}]})])
    }
    let usage =
        json!({"promptTokenCount": 100, "candidatesTokenCount": 10, "totalTokenCount": 110});
    Wire {
        adapter: AdapterKind::Gemini,
        prose: part(json!({"text": SAID})),
        call: |tool| part(json!({"functionCall": {"name": tool, "args": args()}})),
        reasons: None,
        end: sse(&[json!({"candidates": [{"finishReason": "STOP"}], "usageMetadata": usage})]),
    }
}

fn ollama() -> Wire {
    Wire {
        adapter: AdapterKind::Ollama,
        prose: lines(&[json!({"message": {"content": SAID}, "done": false})]),
        call: |tool| {
            let call = json!({"function": {"name": tool, "arguments": args()}});
            lines(&[json!({"message": {"content": "", "tool_calls": [call]}, "done": false})])
        },
        reasons: None,
        end: lines(&[
            json!({"message": {"content": ""}, "done": true, "done_reason": "stop",
                            "prompt_eval_count": 100, "eval_count": 10}),
        ]),
    }
}

fn wires() -> [Wire; 5] {
    [openai(), anthropic(), responses(), gemini(), ollama()]
}

async fn trading() -> Harness {
    let h = harness(Vec::new()).await;
    h.ctx().agent.set_toolkits(TEST_TOOLKITS);
    h
}

/// Post `body` to `path`, the provider streaming `reply`.
async fn answered(
    h: &Harness,
    wire: &Wire,
    reply: Reply,
    (path, body): (&str, Value),
) -> Vec<Value> {
    let model = fake_model(&h.fake.endpoint(), wire.adapter);
    h.ctx().agent.set_resolver(Arc::new(FakeResolver(model)));
    h.fake.push(reply);
    let (status, frames, raw) = h.chat(path, body).await;
    assert_eq!(status, StatusCode::OK, "{:?}: {}", wire.adapter, raw);
    idle(h).await;
    frames
}

/// A question in a new chat.
async fn asked(h: &Harness, wire: &Wire, reply: Reply) -> Vec<Value> {
    let question = json!({"message": "SBIN?", "trading_enabled": true});
    answered(h, wire, reply, ("/agent/api/chat/stream", question)).await
}

fn last_request(h: &Harness) -> String {
    h.fake.sent().last().unwrap().to_string()
}

fn used(frames: &[Value]) -> (u64, u64) {
    let usage = frames.iter().find(|f| f["type"] == "usage").unwrap();
    let count = |key: &str| usage[key].as_u64().unwrap();
    (count("input_tokens"), count("output_tokens"))
}

/// The ways a stream can end once its answer is finished: with its end mark,
/// and where a reason comes first, without it, closed or dropped.
fn finished(wire: &Wire, said: &str, which: usize) -> Vec<Reply> {
    let Some(reasons) = &wire.reasons else {
        return vec![Reply::Raw(format!("{}{}", said, wire.end))];
    };
    let told = format!("{}{}", said, reasons[which]);
    vec![
        Reply::Raw(format!("{}{}", told, wire.end)),
        Reply::Raw(told.clone()),
        Reply::Dropped(told),
    ]
}

#[tokio::test]
async fn a_finished_answer_is_whole_without_its_end_mark() {
    let h = trading().await;
    for wire in wires() {
        for reply in finished(&wire, &wire.prose, 0) {
            let case = format!("{:?} {:?}", wire.adapter, reply);
            let f = asked(&h, &wire, reply).await;
            assert_eq!(types(&f), ["start", "token", "usage", "done"], "{}", case);
            assert_eq!(f[3]["reason"], "stop", "{}", case);
            assert_eq!(used(&f), (100, 10), "{}", case);
            let next = json!({"message": "And?", "conversation_id": f[0]["conversation_id"]});
            let reply = Reply::Raw(format!("{}{}", wire.prose, wire.end));
            answered(&h, &wire, reply, ("/agent/api/chat/stream", next)).await;
            assert!(last_request(&h).contains(SAID), "replayed: {}", case);
        }
    }
}

/// An order is asked for and placed as from any other stream.
#[tokio::test]
async fn a_finished_order_is_asked_for_without_its_end_mark() {
    let h = trading().await;
    for wire in wires() {
        for reply in finished(&wire, &(wire.call)("place_order"), 1) {
            let case = format!("{:?} {:?}", wire.adapter, reply);
            let f = asked(&h, &wire, reply).await;
            assert_eq!(types(&f), ["start", "usage", "confirm"], "{}", case);
            let card = &f[2]["requirements"][0];
            assert_eq!(card["args"]["symbol"], "SBIN", "{}", case);
            assert_eq!(card["missing"], json!([]), "{}", case);
            let id = card["tool_call_id"].as_str().unwrap();
            let yes = json!({
                "run_id": f[2]["run_id"], "session_id": f[2]["session_id"],
                "conversation_id": f[0]["conversation_id"], "decisions": {id: true}
            });
            let reply = finished(&wire, &wire.prose, 0).remove(0);
            let f = answered(&h, &wire, reply, ("/agent/api/chat/confirm", yes)).await;
            let placed = f.iter().find(|f| f["type"] == "tool_end").unwrap();
            assert_eq!(placed["ok"], true, "{}", case);
        }
    }
}

/// What was shown stays, the trader is told, and the chat goes on.
#[tokio::test]
async fn an_answer_cut_off_is_kept_and_said_to_be_incomplete() {
    let h = trading().await;
    for wire in wires() {
        let said = wire.prose.clone();
        for reply in [Reply::Raw(said.clone()), Reply::Dropped(said)] {
            let case = format!("{:?} {:?}", wire.adapter, reply);
            let f = asked(&h, &wire, reply).await;
            assert_eq!(types(&f), ["start", "token", "error", "done"], "{}", case);
            assert_eq!(f[2]["message"], CUT_OFF, "{}", case);
            assert_eq!(f[3]["reason"], "incomplete", "{}", case);
            let chat = f[0]["conversation_id"].as_i64().unwrap();
            let (kept, notices): (String, String) = h
                .ctx()
                .sqlite
                .conn()
                .unwrap()
                .query_row(
                    "SELECT content, notices FROM ag_message
                     WHERE conversation_id = ?1 AND role = 'assistant'",
                    [chat],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )
                .unwrap();
            assert_eq!(kept, SAID, "{}", case);
            assert!(notices.contains(CUT_OFF), "{}: {}", case, notices);
            let next = json!({"message": "Again", "conversation_id": chat});
            let reply = finished(&wire, &wire.prose, 0).remove(0);
            let f = answered(&h, &wire, reply, ("/agent/api/chat/stream", next)).await;
            assert_eq!(types(&f), ["start", "token", "usage", "done"], "{}", case);
        }
    }
}

/// The call looks whole in each of these, and is not: nothing said so.
#[tokio::test]
async fn no_call_of_a_stream_that_was_cut_off_runs_or_asks() {
    let h = trading().await;
    for wire in wires() {
        for tool in ["place_order", "get_quote"] {
            let call = (wire.call)(tool);
            for reply in [Reply::Raw(call.clone()), Reply::Dropped(call)] {
                let case = format!("{:?} {:?}", wire.adapter, reply);
                let requests = h.fake.sent().len();
                let f = asked(&h, &wire, reply).await;
                assert_eq!(types(&f), ["start", "error", "done"], "{}", case);
                assert_eq!(f[1]["message"], CUT_OFF, "{}", case);
                assert_eq!(f[2]["reason"], "incomplete", "{}", case);
                assert_eq!(h.fake.sent().len(), requests + 1, "{}", case);
            }
        }
    }
    let waiting: i64 = h
        .ctx()
        .sqlite
        .conn()
        .unwrap()
        .query_row("SELECT COUNT(*) FROM ag_paused_run", [], |r| r.get(0))
        .unwrap();
    assert_eq!(waiting, 0);
}

/// An end mark ends the stream, not the answer.
#[tokio::test]
async fn an_order_needs_a_finish_reason_and_text_does_not() {
    let h = trading().await;
    for wire in [openai(), anthropic()] {
        let case = format!("{:?}", wire.adapter);
        let order = (wire.call)("place_order") + &wire.end;
        let f = asked(&h, &wire, Reply::Raw(order)).await;
        assert_eq!(types(&f), ["start", "error", "done"], "{}", case);
        assert_eq!(f[1]["message"], CUT_OFF, "{}", case);
        // A server that never gives a reason still answers.
        let text = wire.prose.clone() + &wire.end;
        let f = asked(&h, &wire, Reply::Raw(text)).await;
        assert_eq!(f.last().unwrap()["reason"], "stop", "{}", case);
    }
}

/// Some reasons say that the provider broke off, and an empty one says
/// nothing.
#[tokio::test]
async fn a_finish_reason_has_to_say_that_the_answer_is_finished() {
    let h = trading().await;
    let wire = openai();
    let order = (wire.call)("place_order");
    let why = |reason: &str| chunk(json!({}), Some(reason));
    for reason in ["", "abort", "error"] {
        let reply = Reply::Raw(format!("{}{}{}", order, why(reason), wire.end));
        let f = asked(&h, &wire, reply).await;
        assert_eq!(types(&f), ["start", "error", "done"], "{:?}", reason);
        assert_eq!(f[1]["message"], CUT_OFF, "{:?}", reason);
    }
    // An empty one after the real one does not take it away.
    let reply = Reply::Raw(format!("{}{}{}", order, why("tool_calls"), why("")));
    let f = asked(&h, &wire, reply).await;
    assert_eq!(types(&f), ["start", "confirm"]);
}

/// Closed in the middle of an event; and a failure the provider reports
/// keeps its own sentence.
#[tokio::test]
async fn half_an_event_cuts_an_answer_off_and_a_reported_failure_does_not() {
    let h = trading().await;
    let wire = openai();
    let half = format!("{}data: {{\"choices\": [{{\"del", wire.prose);
    let f = asked(&h, &wire, Reply::Raw(half)).await;
    assert_eq!(types(&f), ["start", "token", "error", "done"]);
    assert_eq!(f[2]["message"], CUT_OFF);
    let failed = sse(&[json!({"error": {"message": "Rate limit reached"}})]);
    let f = asked(&h, &wire, Reply::Raw(wire.prose.clone() + &failed)).await;
    assert_eq!(types(&f), ["start", "token", "error", "done"]);
    let limited = "OpenAI is limiting requests right now. Wait a minute, then try again.";
    assert_eq!(f[2]["message"], limited);
}
