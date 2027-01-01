//! A call through the tool directory in a chat (the web's `TestCalls` and
//! `TestShown`): the chat shows and keeps the tool it ran, a call made before
//! the schema was read draws and places nothing, and no order is reached
//! through it. `draw` of `TEST_TOOLKITS` is the tool behind it.

use super::live::chat_of;
use super::*;

/// One answer whose model calls `call_tool` with each of `asks` in turn, then
/// ends; its frames without the line under it, and the chat as stored.
async fn answer(asks: &[Value]) -> (Harness, Vec<Value>, Value) {
    let mut script: Vec<Reply> = asks
        .iter()
        .map(|ask| Reply::Calls(vec![("c1", "call_tool", ask.to_string())]))
        .collect();
    script.push(Reply::Text(vec!["Done."]));
    let h = harness(script).await;
    h.ctx().agent.set_toolkits(TEST_TOOLKITS);
    let body = json!({"message": "draw INFY", "trading_enabled": true});
    let (s, f, raw) = h.chat("/agent/api/chat/stream", body).await;
    assert_eq!(s, StatusCode::OK, "{}", raw);
    let stored = chat_of(&h, f[0]["conversation_id"].as_i64().unwrap()).await;
    (h, f, stored)
}

/// The answer the model read to its last call, in its request `n`.
fn read(h: &Harness, n: usize) -> String {
    let sent = h.fake.sent();
    let last = sent[n]["messages"].as_array().unwrap().last().unwrap();
    assert_eq!(last["role"], "tool");
    last["content"].as_str().unwrap().to_string()
}

#[tokio::test]
async fn a_tool_reached_by_name_runs_and_is_shown_as_itself() {
    let args = json!({"symbol": "INFY"});
    let (h, f, stored) = answer(&[json!({"name": "draw", "arguments": args})]).await;
    assert_eq!(
        types(&f),
        [
            "start",
            "usage",
            "tool_start",
            "tool_end",
            "viz",
            "token",
            "usage",
            "done"
        ]
    );
    assert_eq!((&f[2]["name"], &f[2]["args"]), (&json!("draw"), &args));
    assert_eq!((&f[3]["name"], &f[3]["ok"]), (&json!("draw"), &json!(true)));
    assert!(f[3].get("loaded").is_none());
    assert_eq!(f[4]["kind"], "candles");
    assert_eq!(stored["messages"][1]["tools"][0]["name"], "draw");
    assert!(read(&h, 1).contains(r#""symbol":"INFY""#));
}

/// The first guess is answered with the schema and is no failure; the next
/// one is.
#[tokio::test]
async fn a_guess_before_the_schema_draws_nothing_and_reads_the_schema() {
    let guess = json!({"name": "draw", "arguments": {"symbl": "INFY"}});
    let (h, f, stored) = answer(&[guess.clone(), guess]).await;
    assert!(!types(&f).contains(&"viz".to_string()), "{:?}", types(&f));
    let ends: Vec<&Value> = f.iter().filter(|f| f["type"] == "tool_end").collect();
    let marks = |step: &Value| ["ok", "loaded", "failed"].map(|mark| step[mark].clone());
    let (no, yes) = (json!(false), json!(true));
    assert_eq!(marks(ends[0]), [no.clone(), yes.clone(), no.clone()]);
    assert_eq!(marks(ends[1]), [no.clone(), Value::Null, yes.clone()]);
    let tools = &stored["messages"][1]["tools"];
    assert_eq!(marks(&tools[0]), [no.clone(), yes.clone(), Value::Null]);
    assert_eq!(marks(&tools[1]), [no, Value::Null, yes]);

    let details: Value = serde_json::from_str(&read(&h, 1)).unwrap();
    assert_eq!(details["tool_details_loaded"], "draw");
    assert_eq!(details["parameters"]["required"], json!(["symbol"]));
    assert!(read(&h, 2).ends_with(" draw is reached only through call_tool."));
}

/// No card, no step and no order: what asks the trader first is never behind
/// it, so the model is only told so.
#[tokio::test]
async fn an_order_cannot_be_asked_for_through_it() {
    let order = json!({"symbol": "INFY", "quantity": 1});
    let (h, f, stored) = answer(&[json!({"name": "place_order", "arguments": order})]).await;
    assert_eq!(types(&f), ["start", "usage", "token", "usage", "done"]);
    assert_eq!(
        read(&h, 1),
        "There is no tool named place_order behind call_tool. The ones there are: draw."
    );
    assert_eq!(stored["messages"][1]["tools"], json!([]));
}
