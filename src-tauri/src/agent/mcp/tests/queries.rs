//! A long answer as a table and a query over it (openalgo#2579), through the
//! tool: the web's cases of `test_agent_mcp.py`. What a query itself may do
//! is tested in `agent/tools/mcp/query/tests.rs`.

use super::toolkit::{payload, setup, Setup, ASKED};
use crate::agent::contract::tool::ToolOutcome;
use serde_json::{json, Value};
use std::time::Duration;

fn answers(s: &Setup, text: String) {
    *s.server.call_result.lock() = json!({"content": [{"type": "text", "text": text}]});
}

async fn ask(s: &Setup, more: Value) -> ToolOutcome {
    let mut args = json!({"server": "demo_eod", "tool": "get_market_mood"});
    for (name, value) in more.as_object().into_iter().flatten() {
        args[name] = value.clone();
    }
    s.call("call_mcp_tool", args, ASKED).await
}

fn stocks(many: usize) -> Value {
    let row = |i: usize| {
        let sector = ["IT", "Banks"][i % 2];
        json!({"symbol": format!("SYM{:03}", i), "pe": i as f64 / 4.0, "sector": sector, "volume": 1000 + i})
    };
    json!({"data": (0..many).map(row).collect::<Vec<_>>()})
}

/// A table names each key once, so fewer pages hold the same list.
#[tokio::test]
async fn a_list_of_records_goes_as_a_table_in_fewer_pages() {
    let s = setup();
    let list = stocks(500).to_string();
    answers(&s, list.clone());
    let first = payload(&ask(&s, json!({})).await);
    let table = &first["content"]["data"];
    assert_eq!(
        table["columns"],
        json!(["pe", "sector", "symbol", "volume"])
    );
    assert_eq!(table["rows"][1], json!([0.25, "Banks", "SYM001", 1001]));
    let as_records = list.len().div_ceil(9000) as u64;
    assert!(first["pages"].as_u64().unwrap() * 2 <= as_records + 1);
}

/// Records with mostly other keys, or with very many, are documents.
#[tokio::test]
async fn records_that_share_few_keys_stay_records() {
    let s = setup();
    let mixed = (0..400).map(|i| json!({format!("key_{}", i): i, "symbol": "SBIN".repeat(40)}));
    let mixed: Vec<Value> = mixed.collect();
    let wide = (0..70).map(|i| (format!("key_{}", i), Value::from(i)));
    let wide = Value::Object(wide.collect());
    let wide = vec![wide; 30];
    for list in [mixed, wide] {
        answers(&s, json!({"data": list}).to_string());
        let told = payload(&ask(&s, json!({})).await);
        assert!(told["content"]["data"].is_array());
        assert!(!told["note"].as_str().unwrap().contains("sql"));
        let refused = ask(&s, json!({"sql": "SELECT 1"})).await;
        assert!(refused.text().contains("is not a list of records"));
    }
}

/// The query the model is pointed to runs, on the answer that is kept.
#[tokio::test]
async fn a_list_of_records_is_queried_without_another_call() {
    let s = setup();
    answers(&s, stocks(500).to_string());
    let ask = |more: Value| ask(&s, more);
    let first = payload(&ask(json!({})).await);
    let note = first["note"].as_str().unwrap();
    let wanted = "SELECT \"symbol\", \"pe\" FROM result ORDER BY \"pe\" DESC LIMIT 10";
    assert!(note.contains(wanted), "{}", note);
    let calls = s.server.count("tools/call");

    let out = ask(json!({ "sql": wanted })).await;
    assert!(out.text().contains("trust=\"third-party\""));
    let found = payload(&out);
    assert_eq!(found["query"], "over 500 rows of data");
    assert_eq!(found["columns"], json!(["symbol", "pe"]));
    assert_eq!(found["rows"][0], json!(["SYM499", 124.75]));
    assert_eq!(found["rows"].as_array().unwrap().len(), 10);
    assert!(found.get("more").is_none() && found.get("note").is_none());

    let every = payload(&ask(json!({"sql": "SELECT symbol FROM result"})).await);
    assert_eq!(every["more"], true);
    assert!(every["note"]
        .as_str()
        .unwrap()
        .starts_with("More rows matched"));
    for (more, said) in [
        (json!({"sql": "SELECT price FROM result"}), "pe REAL"),
        (
            json!({"sql": "DROP TABLE result"}),
            "Send one SELECT over result",
        ),
        (
            json!({"sql": "SELECT 1", "page": 2}),
            "pass page or sql, not both",
        ),
    ] {
        let told = ask(more).await;
        assert!(
            !told.is_ok() && told.text().contains(said),
            "{}",
            told.text()
        );
    }
    assert_eq!(
        s.server.count("tools/call"),
        calls,
        "nothing was sent again"
    );
    // Without a kept answer the connector is asked once.
    s.clock.advance(Duration::from_secs(301));
    let counted = payload(&ask(json!({"sql": "SELECT count(*) AS n FROM result"})).await);
    assert_eq!(counted["rows"], json!([[500]]));
    assert_eq!(s.server.count("tools/call"), calls + 1);
}

/// A query reads every row, so it goes with no later page. It is refused
/// before the connector is asked anything.
#[tokio::test]
async fn a_later_page_takes_no_query() {
    let s = setup();
    answers(&s, stocks(3).to_string());
    let sql = "SELECT count(*) AS n FROM result";
    let refused = ask(&s, json!({"sql": sql, "page": 2})).await;
    assert!(!refused.is_ok());
    let said = "pass page or sql, not both";
    assert!(refused.text().contains(said), "{}", refused.text());
    assert!(s.server.seen.lock().is_empty());

    let found = payload(&ask(&s, json!({"sql": sql, "page": 1})).await);
    assert_eq!(found["rows"], json!([[3]]));
    assert_eq!(s.server.count("tools/call"), 1);
}

#[tokio::test]
async fn an_answer_that_is_no_list_cannot_be_queried() {
    let s = setup();
    for text in ["Margins held.", "{\"a\": 1}", "[1, 2, 3]"] {
        answers(&s, text.to_string());
        let told = ask(&s, json!({"sql": "SELECT 1"})).await;
        assert!(
            told.text().contains("is not a list of records"),
            "{}",
            told.text()
        );
    }
}

/// Prose beside the data its tool declares: both are read.
#[tokio::test]
async fn declared_data_goes_beside_prose_and_not_beside_itself() {
    let s = setup();
    for (text, wanted) in [
        ("Fear.", json!({"summary": "Fear.", "data": {"mood": 22}})),
        ("{\"mood\": 22}", json!({"mood": 22})),
        ("", json!({"mood": 22})),
    ] {
        *s.server.call_result.lock() = json!({
            "content": [{"type": "text", "text": text}], "structuredContent": {"mood": 22}
        });
        let out = ask(&s, json!({})).await;
        assert_eq!(payload(&out)["content"], wanted, "{}", text);
    }
}
