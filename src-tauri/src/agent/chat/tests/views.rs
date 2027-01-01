//! A read kept by its label and drawn by `show_data`, through a whole turn:
//! the model reads the label, names it, and the page gets the read's own
//! figures.

use super::*;
use crate::agent::prompts::untrusted::wrap_tool_result;
use crate::agent::tools::show_data;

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
