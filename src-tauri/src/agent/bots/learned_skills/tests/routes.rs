//! Learned skills in answers and behind their list: what the model is told
//! and may call, and the routes as the page calls them.

use crate::agent::bots::tests::page::{answered, calls, notices, said, say};
use crate::agent::chat::tests::{harness, Harness};
use axum::http::StatusCode;
use serde_json::{json, Value};

const BUILTIN: &str = "/agent/api/bots/builtin/skills";

fn create() -> Value {
    json!({
        "action": "create", "name": "option-plan", "description": "Use when planning options",
        "body": "- Show the spread",
    })
}

async fn get(h: &Harness, path: &str) -> Value {
    let (s, v) = h.json("GET", path, None).await;
    assert_eq!(
        (s, &v["status"]),
        (StatusCode::OK, &json!("success")),
        "{}",
        v
    );
    v["data"].clone()
}

fn prompt(h: &Harness, n: usize) -> String {
    let sent = h.fake.sent();
    sent[n]["messages"][0]["content"]
        .as_str()
        .unwrap()
        .to_string()
}

/// A skill is listed in the bot's next chat and read there, and no other
/// bot is told of it. No argument names another bot.
#[tokio::test]
async fn a_learned_skill_is_listed_and_read_in_the_next_chat_of_its_bot_alone() {
    let h = harness(vec![
        calls("skill_manage", create()),
        said("Saved."),
        calls(
            "skill_manage",
            json!({"action": "read", "name": "option-plan"}),
        ),
        said("Done your way."),
        calls(
            "skill_manage",
            json!({"action": "read", "name": "option-plan"}),
        ),
        said("I have none."),
    ])
    .await;
    let first = say(&h, None, "Always show the spread", json!([])).await;
    assert_eq!(notices(&first), ["Its skills changed. Learned option-plan"]);
    assert!(answered(&h, 1).contains("Saved the skill option-plan."));
    assert!(!prompt(&h, 0).contains("YOUR SKILLS\n"));

    say(&h, None, "Plan an option trade", json!([])).await;
    let told = prompt(&h, 2);
    let listed = told.find("- option-plan: Use when planning options");
    assert!(
        told.find("not an order to act").unwrap() < listed.unwrap(),
        "{}",
        told
    );
    assert!(answered(&h, 3).contains("Follow them exactly.\n\n- Show the spread"));

    let (s, bot) = h
        .json("POST", "/agent/api/bots", Some(json!({"name": "Desk"})))
        .await;
    assert_eq!(s, StatusCode::CREATED);
    let id = bot["data"]["id"].as_i64().unwrap();
    let body = json!({"message": "Plan an option trade", "bot_id": id});
    let (s, _, raw) = h.chat("/agent/api/chat/stream", body).await;
    assert_eq!(s, StatusCode::OK, "{}", raw);
    crate::agent::chat::tests::live::idle(&h).await;
    assert!(!prompt(&h, 4).contains("option-plan"));
    assert!(answered(&h, 5).contains("There is no skill named option-plan"));
    assert_eq!(
        get(&h, &format!("/agent/api/bots/{}/skills", id)).await,
        json!([])
    );
}

/// The list as the page works it: a switch keeps a skill out of the prompt,
/// a delete names the revision that was shown, and Undo brings it back.
#[tokio::test]
async fn the_trader_lists_switches_deletes_and_undoes() {
    let h = harness(vec![
        calls("skill_manage", create()),
        said("Saved."),
        said("Hi."),
    ])
    .await;
    say(&h, None, "Always show the spread", json!([])).await;
    let listed = json!([{
        "name": "option-plan", "description": "Use when planning options",
        "body": "- Show the spread", "revision": 1, "enabled": true,
    }]);
    assert_eq!(get(&h, BUILTIN).await, listed);

    let one = format!("{}/option-plan", BUILTIN);
    let off = Some(json!({"enabled": false}));
    let (s, v) = h.json("PATCH", &one, off).await;
    assert_eq!(
        (s, &v["data"][0]["enabled"]),
        (StatusCode::OK, &json!(false))
    );
    say(&h, None, "Hi", json!([])).await;
    assert!(!prompt(&h, 2).contains("option-plan"));

    let (s, v) = h.json("DELETE", &one, Some(json!({"revision": 7}))).await;
    assert_eq!(s, StatusCode::CONFLICT);
    assert_eq!(v["message"], "The skill changed since it was read");
    let (s, v) = h.json("DELETE", &one, Some(json!({"revision": 1}))).await;
    assert_eq!((s, &v["data"]), (StatusCode::OK, &json!([])));

    let changes = get(&h, &format!("{}/changes", BUILTIN)).await;
    assert_eq!(
        (&changes[0]["actor"], &changes[0]["summary"]),
        (&json!("person"), &json!("Deleted option-plan"))
    );
    assert_eq!(changes[1]["actor"], "bot");
    let undo = |id: &Value| format!("{}/changes/{}/undo", BUILTIN, id);
    let (s, v) = h
        .json("POST", &undo(&changes[1]["id"]), Some(json!({})))
        .await;
    assert_eq!(s, StatusCode::CONFLICT, "{}", v);
    let (s, v) = h
        .json("POST", &undo(&changes[0]["id"]), Some(json!({})))
        .await;
    assert_eq!(
        (s, &v["data"][0]["enabled"]),
        (StatusCode::OK, &json!(false))
    );
    let (s, v) = h.json("POST", &undo(&json!(99)), Some(json!({}))).await;
    assert_eq!(s, StatusCode::NOT_FOUND, "{}", v);
}

#[tokio::test]
async fn what_names_no_skill_or_bot_of_the_traders_is_refused() {
    let h = harness(vec![]).await;
    let one = format!("{}/option-plan", BUILTIN);
    for (method, path, body, status) in [
        ("PATCH", one.as_str(), json!({"enabled": "no"}), 400),
        ("PATCH", one.as_str(), json!({"enabled": true}), 404),
        ("DELETE", one.as_str(), json!({"revision": 0}), 400),
        ("DELETE", one.as_str(), json!({"revision": 1}), 409),
        (
            "PATCH",
            "/agent/api/bots/77/skills/option-plan",
            json!({"enabled": true}),
            404,
        ),
    ] {
        let (s, v) = h.json(method, path, Some(body)).await;
        assert_eq!(s.as_u16(), status, "{} {}: {}", method, path, v);
        assert_eq!(v["status"], "error");
    }
    let (s, _) = h.json("GET", "/agent/api/bots/77/skills", None).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
}
