//! A read kept by its label and drawn by `show_data`, through a whole turn:
//! the model reads the label, names it, and the page gets the read's own
//! figures.

use super::follow_ups::{answered, steer};
use super::live::{asked_until_words, chat_of, held, idle};
use super::*;
use crate::agent::chat_apps::tests::telegram_kit::Telegram;
use crate::agent::prompts::untrusted::wrap_tool_result;
use crate::agent::tools::{ask, memory, show_data};

/// A read of three changes, and a save that answers like one.
struct Gainers(ToolSpec);

#[async_trait]
impl AgentTool for Gainers {
    fn spec(&self) -> &ToolSpec {
        &self.0
    }
    async fn call(&self, _: &ToolCtx, _: Map<String, Value>) -> ToolOutcome {
        let rows = json!({"data": [
            {"symbol": "SBIN", "change_pct": 2.4},
            {"symbol": "INFY", "change_pct": 0.6},
            {"symbol": "TCS", "change_pct": -1.1},
        ]});
        ToolOutcome::Ok(wrap_tool_result(self.0.name, &rows.to_string(), &[]))
    }
}

fn gainers(name: &'static str, needs_approval: bool) -> Arc<dyn AgentTool> {
    Arc::new(Gainers(ToolSpec {
        name,
        description: "Reads changes.".into(),
        parameters: json!({"type": "object", "properties": {}, "required": []}),
        needs_approval,
    }))
}

const READS: &[ToolGroup] = &[
    ToolGroup {
        key: "reads",
        build: |_| vec![gainers("scan_symbols", false), gainers("save_scan", true)],
        ..TEST_TOOLKITS[0]
    },
    show_data::GROUP,
];

/// The text of the last tool result the model was sent.
fn last_result(request: &Value) -> String {
    let messages = request["messages"].as_array().cloned().unwrap_or_default();
    let last = messages.iter().rfind(|m| m["role"] == "tool");
    let content = last.map(|m| &m["content"]);
    content
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string()
}

/// The label the last read carries; empty when it carries none.
fn label(result: &str) -> String {
    let after = result.split(" result=\"").nth(1).unwrap_or_default();
    after.split('"').next().unwrap_or_default().to_string()
}

fn draw_it(request: &Value) -> Reply {
    let asked =
        json!({"shape": "change", "source": label(&last_result(request)), "title": "Moves"});
    Reply::Calls(vec![("c2", "show_data", asked.to_string())])
}

#[tokio::test]
async fn a_read_is_labelled_drawn_and_kept_with_the_answer() {
    let h = harness(vec![
        Reply::Calls(vec![("c1", "scan_symbols", "{}".into())]),
        Reply::Reading(draw_it),
        Reply::Text(vec!["SBIN leads."]),
    ])
    .await;
    h.ctx().agent.set_toolkits(READS);
    let asked = json!({"message": "Who moved?"});
    let (_, f, raw) = h.chat("/agent/api/chat/stream", asked).await;
    let drawn: Vec<&Value> = f.iter().filter(|x| x["type"] == "viz").collect();
    let [view] = drawn[..] else { panic!("{raw}") };
    assert_eq!(
        (&view["kind"], &view["title"]),
        (&json!("data_view"), &json!("Moves"))
    );
    let spec = &view["spec"];
    assert_eq!(spec["view"], "diverging_bars");
    assert_eq!(spec["chart"]["labels"], json!(["SBIN", "INFY", "TCS"]));
    assert_eq!(spec["chart"]["values"], json!([2.4, 0.6, -1.1]));
    let read = label(&last_result(&h.fake.sent()[1]));
    assert!(read.starts_with("r1-") && read.len() == 6, "{read}");
    assert_eq!(
        spec["sources"],
        json!([{"label": read, "tool": "scan_symbols", "name": "scan_symbols"}])
    );
    // The model is told what was drawn, and not one of its figures.
    let told = last_result(&h.fake.sent()[2]);
    assert!(told.contains("\"drawn\":\"diverging_bars\""), "{told}");
    assert!(!told.contains("2.4") && label(&told).is_empty(), "{told}");
    // The stored answer opens with the same view.
    let path = format!("/agent/api/conversations/{}", f[0]["conversation_id"]);
    let (_, stored) = h.json("GET", &path, None).await;
    let kept = stored["messages"][1]["notices"].as_array().cloned();
    let kept = kept.unwrap_or_default();
    assert!(
        kept.iter()
            .any(|n| n["kind"] == "data_view" && n["spec"] == *spec),
        "{stored}"
    );
}

/// The web's `test_a_telegram_top_gainers_turn_sends_the_stored_figures_once`:
/// the reader of a chat app gets the view as a table, and the model is told
/// that it is sent, so it types no second one.
#[tokio::test]
async fn a_chat_app_gets_the_figures_of_a_view_once() {
    let t = Telegram::new(vec![
        Reply::Calls(vec![("c1", "scan_symbols", "{}".into())]),
        Reply::Reading(draw_it),
        Reply::Text(vec!["SBIN leads."]),
    ])
    .await;
    t.h.ctx().agent.set_toolkits(READS);
    t.pair().await;
    t.says("Who moved?").await;
    let told = t.fake.told(2).await.swap_remove(1);
    assert!(told.starts_with("SBIN leads.\n\nMoves\n"), "{told}");
    assert_eq!(told.matches("0.6 | INFY").count(), 1, "{told}");
    assert!(!told.contains("shows in OpenAlgo"), "{told}");
    let system = t.h.fake.sent()[0]["messages"][0]["content"].clone();
    let words: Vec<&str> = system.as_str().unwrap().split_whitespace().collect();
    let words = words.join(" ");
    for said in [
        "reaches them as a table of its stored figures, sent for you: never type that table again",
        "No other chart or view reaches them",
    ] {
        assert!(words.contains(said), "{said}");
    }
}

/// What changes something is not a read, so its answer has no label; a label
/// from before the trader's approval belongs to the turn it paused.
#[tokio::test]
async fn an_approved_calls_answer_is_never_a_read() {
    let h = harness(vec![
        Reply::Calls(vec![("c9", "save_scan", "{}".into())]),
        Reply::Text(vec!["Saved."]),
    ])
    .await;
    h.ctx().agent.set_toolkits(READS);
    let (confirm, conv) = paused(&h).await;
    let approve =
        json!({"run_id": confirm["run_id"], "conversation_id": conv, "decisions": {"c9": true}});
    let (_, _, raw) = h.chat("/agent/api/chat/confirm", approve).await;
    let result = last_result(&h.fake.sent()[1]);
    assert!(
        result.starts_with("<tool_result tool=\"save_scan\">"),
        "{raw}"
    );
}

/// [`READS`], and what a bot keeps for itself.
const READS_AND_MEMORY: &[ToolGroup] = &[
    ToolGroup { ..READS[0] },
    ToolGroup { ..READS[1] },
    memory::GROUP,
];

/// A bot's own notes and skills change with no approval of the tool's own,
/// and the answer to such a change is no read either. Each read beside it is
/// labelled, one of the same tool included.
#[tokio::test]
async fn a_change_that_asks_nobody_has_no_label_and_every_read_has() {
    let skill = |action: &str| {
        json!({
            "action": action,
            "name": "covered-calls",
            "description": "Use when the trader asks for a covered call.",
            "body": "Name the strike first.",
        })
        .to_string()
    };
    let keep = json!({"action": "append", "text": "Trades only SBIN"});
    let h = harness(vec![
        Reply::Calls(vec![
            ("c1", "scan_symbols", "{}".into()),
            ("c2", "memory_update", keep.to_string()),
            ("c3", "skill_manage", skill("create")),
            ("c4", "skill_manage", skill("read")),
            ("c5", "memory_search", json!({"query": "SBIN"}).to_string()),
        ]),
        Reply::Text(vec!["Noted."]),
    ])
    .await;
    h.ctx().agent.set_toolkits(READS_AND_MEMORY);
    let asked = json!({"message": "Remember that I trade only SBIN"});
    let (_, f, raw) = h.chat("/agent/api/chat/stream", asked).await;
    idle(&h).await;
    let steps = |kind: &str, field: &str| -> Vec<Value> {
        let of_kind = f.iter().filter(|x| x["type"] == kind);
        of_kind.map(|x| x[field].clone()).collect()
    };
    assert_eq!(steps("tool_end", "ok"), vec![json!(true); 5], "{}", raw);
    let changed = [false, true, true, false, false];
    assert_eq!(json!(steps("tool_start", "writes")), json!(changed));
    let told = results(&h.fake.sent()[1]);
    // A label would have had its place in every one of them.
    assert!(told.iter().all(|r| r.starts_with("<tool_result ")));
    let labels: Vec<String> = told
        .iter()
        .map(|r| label(r).chars().take_while(|c| *c != '-').collect())
        .collect();
    assert_eq!(labels, ["r1", "", "", "r2", "r3"], "{:?}", told);
}

/// [`READS`], and the questions with buttons.
const READS_AND_QUESTIONS: &[ToolGroup] = &[
    ToolGroup { ..READS[0] },
    ToolGroup { ..READS[1] },
    ask::GROUP,
];

/// What `messages` says of the calls it answered, oldest first.
fn results(request: &Value) -> Vec<String> {
    let messages = request["messages"].as_array().cloned().unwrap_or_default();
    messages
        .iter()
        .filter(|m| m["role"] == "tool")
        .map(|m| m["content"].as_str().unwrap_or_default().to_string())
        .collect()
}

/// A view of the answer's first read, under `title`.
fn view(request: &Value, id: &'static str, title: &str) -> (&'static str, &'static str, String) {
    let read = results(request).first().map(|r| label(r));
    let asked = json!({"shape": "change", "source": read, "title": title});
    (id, "show_data", asked.to_string())
}

fn kinds(message: &Value) -> Vec<String> {
    let notices = message["notices"].as_array().cloned().unwrap_or_default();
    let kind = |n: &Value| {
        n["kind"]
            .as_str()
            .or(n["type"].as_str())
            .map(str::to_string)
    };
    notices.iter().filter_map(kind).collect()
}

/// A view and a question with buttons in one message of the model's: both
/// are shown, both are stored, and the answer ends with the question.
#[tokio::test]
async fn a_view_and_a_question_in_one_answer_are_both_shown_and_kept() {
    let h = harness(vec![
        Reply::Calls(vec![("c1", "scan_symbols", "{}".into())]),
        Reply::Reading(|request| {
            let question = json!({"questions": [
                {"question": "Which one?", "options": ["SBIN", "INFY"]}
            ]});
            Reply::Calls(vec![
                view(request, "c2", "Moves"),
                ("c3", "ask_trader", question.to_string()),
            ])
        }),
    ])
    .await;
    h.ctx().agent.set_toolkits(READS_AND_QUESTIONS);
    let asked = json!({"message": "Who moved?"});
    let (_, f, raw) = h.chat("/agent/api/chat/stream", asked).await;
    idle(&h).await;
    let shown: Vec<String> = types(&f)
        .into_iter()
        .filter(|t| ["viz", "question", "done"].contains(&t.as_str()))
        .collect();
    assert_eq!(shown, ["viz", "question", "done"], "{}", raw);
    let conv = f[0]["conversation_id"].as_i64().unwrap();
    let kept = kinds(&chat_of(&h, conv).await["messages"][1]);
    for kind in ["data_view", "question"] {
        assert!(kept.iter().any(|k| k == kind), "{}: {:?}", kind, kept);
    }
    assert_eq!(h.fake.sent().len(), 2, "the model is asked nothing more");
}

/// A message taken in carries the same answer on: what it read is drawn
/// still, and its four views are counted over the whole of it, as on the web.
#[tokio::test]
async fn a_message_taken_in_keeps_the_answers_reads_and_its_count_of_views() {
    let (fourth, go_on) = held("Three.", Reply::Text(vec!["."]));
    let h = harness(vec![
        Reply::Calls(vec![("c1", "scan_symbols", "{}".into())]),
        Reply::Reading(|r| {
            Reply::Calls(vec![
                view(r, "c2", "A"),
                view(r, "c3", "B"),
                view(r, "c4", "C"),
            ])
        }),
        fourth,
        Reply::Reading(|r| Reply::Calls(vec![view(r, "c5", "D"), view(r, "c6", "E")])),
        Reply::Text(vec!["One more."]),
    ])
    .await;
    h.ctx().agent.set_toolkits(READS);
    let (conv, body) = asked_until_words(&h, json!({"message": "Who moved?"})).await;
    assert_eq!(steer(&h, conv, "And two more").await["action"], "steer");
    go_on.notify_one();
    within("the answer", rest(body)).await;
    answered(&h, conv, 2).await;
    let told = results(&h.fake.sent()[4]);
    let [.., drawn, left_out] = told.as_slice() else {
        panic!("{:?}", told)
    };
    assert!(drawn.contains("\"drawn\":\"diverging_bars\""), "{}", drawn);
    let limit = "is left out: an answer shows at most 4 views.";
    assert!(left_out.contains(limit), "{}", left_out);
    let v = chat_of(&h, conv).await;
    let views = |n: usize| {
        let all = kinds(&v["messages"][n]);
        all.iter().filter(|k| *k == "data_view").count()
    };
    assert_eq!((views(1), views(3)), (3, 1), "{}", v);
}

/// A label the chat still shows is not a result of this turn: not after
/// another question, and not from behind a summary or a fresh start, where
/// the model reads nothing of it.
#[tokio::test]
async fn a_read_of_an_earlier_turn_is_not_drawn_again() {
    for between in [None, Some("compact"), Some("fresh-start")] {
        let h = harness(vec![
            Reply::Calls(vec![("c1", "scan_symbols", "{}".into())]),
            Reply::Text(vec!["SBIN leads."]),
            Reply::Text(vec!["Yes."]),
        ])
        .await;
        h.ctx().agent.set_toolkits(READS);
        let mut conv = Value::Null;
        for message in ["Who moved?", "Is that all?"] {
            let asked = json!({"message": message, "conversation_id": conv});
            let (_, f, _) = h.chat("/agent/api/chat/stream", asked).await;
            conv = f[0]["conversation_id"].clone();
            idle(&h).await;
        }
        let read = label(&last_result(&h.fake.sent()[1]));
        assert!(!read.is_empty());
        if let Some(way) = between {
            if way == "compact" {
                h.fake.push(Reply::Text(vec!["SBIN led."]));
            }
            let path = format!("/agent/api/conversations/{}/{}", conv, way);
            let (s, v) = h.json("POST", &path, Some(json!({}))).await;
            assert_eq!(s, StatusCode::OK, "{}", v);
        }
        let again = json!({"shape": "change", "source": read, "title": "Again"});
        h.fake
            .push(Reply::Calls(vec![("c2", "show_data", again.to_string())]));
        h.fake.push(Reply::Text(vec!["I cannot."]));
        let asked = json!({"message": "Draw it", "conversation_id": conv});
        let (_, f, raw) = h.chat("/agent/api/chat/stream", asked).await;
        assert!(!types(&f).contains(&"viz".to_string()), "{}", raw);
        let told = last_result(h.fake.sent().last().unwrap());
        let why = format!("{} is a result of an earlier turn or another chat", read);
        assert!(told.contains(&why), "{:?}: {}", between, told);
    }
}
