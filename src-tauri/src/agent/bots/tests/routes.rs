//! `/agent/api/bots` as the page calls it, and the sandbox engine that
//! follows where the bots trade.

use crate::agent::bots::service::MAX_BOTS;
use crate::agent::bots::BUILTIN_STAYS;
use crate::agent::chat::tests::{harness, Harness};
use crate::services::analyzer_service::AnalyzerService;
use axum::http::StatusCode;
use serde_json::{json, Value};

async fn made(h: &Harness, fields: Value) -> Value {
    let (s, v) = h.json("POST", "/agent/api/bots", Some(fields)).await;
    assert_eq!((s, &v["status"]), (StatusCode::CREATED, &json!("success")));
    v["data"].clone()
}

async fn on(h: &Harness, method: &str, bot: &Value, body: Option<Value>) -> (StatusCode, Value) {
    h.json(method, &format!("/agent/api/bots/{}", bot), body)
        .await
}

#[tokio::test]
async fn the_list_has_the_builtin_bot_and_the_toolkits_a_bot_can_be_given() {
    let h = harness(vec![]).await;
    let (s, v) = h.json("GET", "/agent/api/bots", None).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!((&v["status"], &v["data"]), (&json!("success"), &json!([])));
    let builtin = &v["builtin"];
    assert_eq!(
        (&builtin["id"], &builtin["name"], &builtin["may_trade"]),
        (&Value::Null, &json!("OpenAlgo"), &json!(true))
    );
    let toolkits = v["toolkits"].as_array().unwrap();
    let keys: Vec<&str> = toolkits
        .iter()
        .map(|t| t["key"].as_str().unwrap())
        .collect();
    for given in ["market", "account", "websearch", "mcp"] {
        assert!(keys.contains(&given), "{:?}", keys);
    }
    // Orders follow the trading switch and skills their own, every bot has
    // the view of what it read, the guide to writing Python and the card of a
    // switch, and the chart's tools are the chart's.
    for other in [
        "orders",
        "skills",
        "skill_card",
        "show_data",
        "sdk_guide",
        "usage",
        "settings_card",
        "chart",
    ] {
        assert!(!keys.contains(&other), "{:?}", keys);
    }
    assert!(toolkits
        .iter()
        .all(|t| t["description"].as_str().is_some_and(|d| !d.is_empty())));
}

#[tokio::test]
async fn a_bot_is_made_changed_and_deleted() {
    let h = harness(vec![]).await;
    let bot = made(&h, json!({"name": "Desk", "instructions": "Be brief."})).await;
    assert_eq!(
        (&bot["may_trade"], &bot["paper"]),
        (&json!(false), &json!(false))
    );
    let id = &bot["id"];
    let (s, v) = on(
        &h,
        "PATCH",
        id,
        Some(json!({"may_trade": true, "position": 2})),
    )
    .await;
    assert_eq!((s, &v["data"]["may_trade"]), (StatusCode::OK, &json!(true)));
    assert_eq!(v["data"]["instructions"], "Be brief.", "the rest stays");
    let changes = format!("/agent/api/bots/{}/changes", id);
    let (s, v) = h.json("GET", &changes, None).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(v["data"].as_array().unwrap().len(), 1);
    assert_eq!(v["data"][0]["summary"], "Trading: off to on");
    // A refused change stores nothing, not even what it got right.
    let wrong = json!({"name": "Other", "may_trade": "no"});
    let (s, v) = on(&h, "PATCH", id, Some(wrong)).await;
    assert_eq!(
        (s, &v["message"]),
        (
            StatusCode::BAD_REQUEST,
            &json!("may_trade must be true or false")
        )
    );
    let (_, v) = h.json("GET", "/agent/api/bots", None).await;
    assert_eq!(
        (&v["data"][0]["name"], &v["data"][0]["position"]),
        (&json!("Desk"), &json!(2))
    );
    let (s, v) = on(&h, "DELETE", id, None).await;
    assert_eq!((s, &v["message"]), (StatusCode::OK, &json!("Bot deleted")));
    let (s, v) = h.json("GET", &changes, None).await;
    assert_eq!(
        (s, &v["message"]),
        (StatusCode::NOT_FOUND, &json!("Bot not found"))
    );
}

#[tokio::test]
async fn fifty_bots_are_the_most_with_the_archived_among_them() {
    let h = harness(vec![]).await;
    let first = made(&h, json!({"name": "0", "archived": true})).await;
    for n in 1..MAX_BOTS {
        made(&h, json!({"name": n.to_string()})).await;
    }
    let (s, v) = h
        .json("POST", "/agent/api/bots", Some(json!({"name": "more"})))
        .await;
    assert_eq!(
        (s, &v["message"]),
        (
            StatusCode::BAD_REQUEST,
            &json!("A user may have at most 50 bots")
        )
    );
    on(&h, "DELETE", &first["id"], None).await;
    made(&h, json!({"name": "more"})).await;
}

#[tokio::test]
async fn the_builtin_bot_changes_but_is_never_archived_or_deleted() {
    let h = harness(vec![]).await;
    let builtin = "/agent/api/bots/builtin";
    let away = json!({"archived": true, "name": "Gone"});
    for (method, body) in [("PATCH", Some(away)), ("DELETE", None)] {
        let (s, v) = h.json(method, builtin, body).await;
        assert_eq!(
            (s, &v["message"]),
            (StatusCode::CONFLICT, &json!(BUILTIN_STAYS))
        );
    }
    let set = json!({"name": "Vega", "position": 9, "archived": false});
    let (s, v) = h.json("PATCH", builtin, Some(set)).await;
    assert_eq!(s, StatusCode::OK, "{}", v);
    let (_, v) = h.json("GET", "/agent/api/bots", None).await;
    assert_eq!(
        (&v["builtin"]["name"], &v["builtin"]["position"]),
        (&json!("Vega"), &json!(0))
    );
    let (_, v) = h.json("GET", &format!("{}/changes", builtin), None).await;
    assert_eq!(v["data"][0]["summary"], "Name: \"OpenAlgo\" to \"Vega\"");
}

#[tokio::test]
async fn a_bot_that_is_not_there_is_not_found() {
    let h = harness(vec![]).await;
    for bot in ["99", "desk", "-1", "99999999999999999999"] {
        let path = format!("/agent/api/bots/{}", bot);
        let changes = format!("{}/changes", path);
        for (method, path, body) in [
            ("PATCH", &path, Some(json!({"name": "x"}))),
            ("DELETE", &path, None),
            ("GET", &changes, None),
        ] {
            let (s, v) = h.json(method, path, body).await;
            assert_eq!(
                (s, &v["message"]),
                (StatusCode::NOT_FOUND, &json!("Bot not found")),
                "{} {}",
                method,
                path
            );
        }
    }
}

#[tokio::test]
async fn the_chats_of_one_bot_are_listed() {
    let h = harness(vec![]).await;
    let desk = made(&h, json!({"name": "Desk"})).await["id"].clone();
    for bot_id in [desk.clone(), Value::Null] {
        let (s, v) = h
            .json(
                "POST",
                "/agent/api/conversations",
                Some(json!({"bot_id": bot_id})),
            )
            .await;
        assert_eq!((s, &v["data"]["bot_id"]), (StatusCode::CREATED, &bot_id));
    }
    for (asked, whose) in [
        (format!("?bot_id={}", desk), json!([desk])),
        ("?bot_id=builtin".into(), json!([null])),
        (String::new(), json!([null, desk])),
        ("?bot_id=99".into(), json!([])),
    ] {
        let (_, v) = h
            .json("GET", &format!("/agent/api/conversations{}", asked), None)
            .await;
        let found: Vec<&Value> = v["data"]
            .as_array()
            .unwrap()
            .iter()
            .map(|c| &c["bot_id"])
            .collect();
        assert_eq!(json!(found), whose, "{}", asked);
    }
    let (s, v) = h
        .json("GET", "/agent/api/conversations?bot_id=desk", None)
        .await;
    assert_eq!(
        (s, &v["message"]),
        (
            StatusCode::BAD_REQUEST,
            &json!("bot_id must be a bot's id or builtin")
        )
    );
}

/// What rests in the sandbox is filled and squared off by its engine, so
/// the engine runs while any bot trades there, Live or not (the web's
/// `run_the_sandbox`).
#[tokio::test]
async fn the_sandbox_engine_runs_while_a_bot_trades_there() {
    let h = harness(vec![]).await;
    let app = h.ctx().clone();
    AnalyzerService::set_mode(&app, false).await.unwrap();
    assert!(!app.sandbox.is_engine_running().await);
    let desk = made(&h, json!({"name": "Desk", "paper": true})).await["id"].clone();
    assert!(app.sandbox.is_engine_running().await);
    // Analyzer mode off again does not stop it.
    AnalyzerService::set_mode(&app, true).await.unwrap();
    AnalyzerService::set_mode(&app, false).await.unwrap();
    assert!(app.sandbox.is_engine_running().await);
    on(&h, "PATCH", &desk, Some(json!({"paper": false}))).await;
    assert!(!app.sandbox.is_engine_running().await);
    let builtin = "/agent/api/bots/builtin";
    h.json("PATCH", builtin, Some(json!({"paper": true}))).await;
    assert!(app.sandbox.is_engine_running().await);
    // And after the app is started again.
    app.sandbox.stop_engine().await;
    AnalyzerService::resume(&app);
    let resumed = async {
        while !app.sandbox.is_engine_running().await {
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
    };
    tokio::time::timeout(std::time::Duration::from_secs(10), resumed)
        .await
        .expect("the engine resumes");
    h.json("PATCH", builtin, Some(json!({"paper": false})))
        .await;
    on(&h, "PATCH", &desk, Some(json!({"paper": true}))).await;
    on(&h, "DELETE", &desk, None).await;
    assert!(!app.sandbox.is_engine_running().await);
}
