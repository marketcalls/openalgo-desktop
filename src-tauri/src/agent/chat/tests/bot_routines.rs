//! A bot making, changing and deleting automations when it is asked to,
//! through whole answers (the web's `test/test_agent_routines.py`,
//! `TestToolkit`, and `test_agent_approvals.py`). What each call may do is
//! tested beside [`crate::agent::routines::by_bot`].

use super::check_backs::told;
use super::live::{chat_of, idle};
use super::unattended::approve;
use super::*;
use crate::agent::bots::levels::{store as level_store, Level};
use crate::agent::bots::store::Owner;
use crate::agent::tools::routines;
use crate::agent::unattended::clock::look;
use chrono::Duration;

const TOOLS: &[ToolGroup] = &[routines::GROUP];

fn calls(tool: &'static str, args: Value) -> Reply {
    Reply::Calls(vec![("c9", tool, args.to_string())])
}

fn says(words: &'static str) -> Reply {
    Reply::Text(vec![words])
}

fn make() -> Reply {
    let when = "every weekday at 10:05";
    calls(
        "routine_manage",
        json!({"action": "create", "name": "Open", "task": "Look at NIFTY.", "when": when}),
    )
}

/// The trader's message, answered by `script`: the chat and its frames.
async fn asked(script: Vec<Reply>) -> (Harness, i64, Vec<Value>) {
    let h = harness(script).await;
    h.ctx().agent.set_toolkits(TOOLS);
    let (conv, frames) = ask(
        &h,
        json!({"message": "look at nifty every weekday at 10:05"}),
    )
    .await;
    (h, conv, frames)
}

async fn ask(h: &Harness, body: Value) -> (i64, Vec<Value>) {
    let (_, f, raw) = h.chat("/agent/api/chat/stream", body).await;
    let conv = f[0]["conversation_id"].as_i64().expect(&raw);
    idle(h).await;
    (conv, f)
}

/// The automations as the page lists them.
async fn listed(h: &Harness) -> Vec<Value> {
    let path = "/agent/api/bots/all/routines";
    let (_, v) = h.json("GET", path, None).await;
    v["data"].as_array().unwrap().clone()
}

/// The trader asks, the bot makes it, the chat says so, and it runs.
#[tokio::test]
async fn a_bot_makes_one_when_it_is_asked() {
    let (h, _, frames) = asked(vec![make(), says("Done."), says("Up 40.")]).await;
    let made = listed(&h).await.remove(0);
    assert_eq!(
        (&made["name"], &made["enabled"]),
        (&json!("Open"), &json!(true))
    );
    assert_eq!(made["options"]["trading_enabled"], false);
    let notice = frames.iter().find(|f| f["type"] == "notice").unwrap();
    let said = notice["message"].as_str().unwrap();
    assert!(said.starts_with("Made the automation Open: "), "{}", said);
    assert!(told(&h, 1).contains("Made #"), "{}", told(&h, 1));
    h.t.clock.advance(Duration::minutes(6));
    look(h.ctx()).await;
    idle(&h).await;
    assert_eq!(h.fake.sent().len(), 3);
    assert!(!h.fake.sent()[2]["tools"].to_string().contains("routine_"));
}

/// Deleted only once the trader approves the card, which shows it as it is
/// stored, at every level a chat can have.
#[tokio::test]
async fn a_delete_is_a_card_the_trader_approves() {
    for level in [Level::Ask, Level::Full] {
        let script = vec![make(), says("Done.")];
        let (h, conv, _) = asked(script).await;
        {
            let conn = h.ctx().sqlite.conn().unwrap();
            let owner = Owner {
                user: USER.into(),
                bot: None,
            };
            level_store::set_bot(&conn, &owner, level).unwrap();
        }
        let id = listed(&h).await[0]["id"].as_i64().unwrap();
        h.fake.push(calls("routine_delete", json!({"routine": id})));
        h.fake.push(says("It is gone."));
        ask(&h, json!({"message": "delete it", "conversation_id": conv})).await;
        let card = chat_of(&h, conv).await["open_requests"][0].clone();
        let shown = card.to_string();
        assert!(
            shown.contains("routine_delete") && shown.contains("Look at NIFTY."),
            "{}",
            shown
        );
        assert_eq!(listed(&h).await.len(), 1, "nobody has approved it");
        let (s, v) = approve(&h, card["run_id"].as_str().unwrap(), conv).await;
        assert_eq!(s, StatusCode::OK, "{}", v);
        assert!(listed(&h).await.is_empty());
        // The trail outlives the automation: it has the decision, not the task.
        let trail: Vec<String> = h
            .ctx()
            .logs
            .conn()
            .unwrap()
            .prepare("SELECT COALESCE(args, '') FROM ag_audit WHERE phase = 'decision'")
            .unwrap()
            .query_map([], |r| r.get(0))
            .unwrap()
            .collect::<rusqlite::Result<_>>()
            .unwrap();
        assert_eq!(trail.len(), 1);
        assert!(!trail[0].contains("NIFTY"), "{}", trail[0]);
    }
}

const CODE: &str = "study(\"Cross\")\nif close > open\n    alert(\"Up\")\n";

fn save_code(more: Value) -> Reply {
    let mut args = json!({
        "code": CODE, "name": "Cross", "symbol": "NIFTY", "exchange": "NSE_INDEX",
        "interval": "15m", "when": "every 15m",
    });
    for (field, value) in more.as_object().unwrap() {
        args[field] = value.clone();
    }
    calls("routine_code", args)
}

/// Code is saved by the card that shows it whole, at every level a chat can
/// have, and the approved code runs.
#[tokio::test]
async fn code_is_a_card_the_trader_approves() {
    for level in [Level::Ask, Level::Full] {
        let (h, conv, _) = asked(vec![says("What for?")]).await;
        {
            let conn = h.ctx().sqlite.conn().unwrap();
            let owner = Owner {
                user: USER.into(),
                bot: None,
            };
            level_store::set_bot(&conn, &owner, level).unwrap();
        }
        // Half a chart is answered at once, and nobody is asked.
        h.fake.push(save_code(json!({"interval": ""})));
        h.fake.push(save_code(json!({"time_limit": 30})));
        h.fake.push(says("Saved."));
        ask(&h, json!({"message": "write it", "conversation_id": conv})).await;
        let sent = h.fake.sent()[2].to_string();
        assert!(
            sent.contains("Not saved. The code runs on one chart"),
            "{}",
            sent
        );
        let card = chat_of(&h, conv).await["open_requests"][0].clone();
        let shown = &card["requirements"][0];
        assert_eq!(shown["tool_name"], "routine_code", "{}", card);
        assert_eq!(shown["args"]["code"], CODE);
        assert_eq!(shown["args"]["time_limit"], 30);
        assert!(listed(&h).await.is_empty(), "nobody has approved it");
        let (s, v) = approve(&h, card["run_id"].as_str().unwrap(), conv).await;
        assert_eq!(s, StatusCode::OK, "{}", v);
        let made = listed(&h).await.remove(0);
        assert_eq!(
            (&made["kind"], &made["code_approved"], &made["enabled"]),
            (&json!("code"), &json!(true), &json!(true))
        );
        let sql = "SELECT args FROM ag_audit WHERE phase = 'decision'";
        let trail: String = {
            let conn = h.ctx().logs.conn().unwrap();
            conn.query_row(sql, [], |r| r.get(0)).unwrap()
        };
        assert!(
            trail.contains("sha256 ") && trail.contains("NIFTY"),
            "{}",
            trail
        );
        assert!(
            !trail.contains("alert(") && !trail.contains("Cross"),
            "{}",
            trail
        );
    }
}

/// A run asks for more of itself: it has no tool for that, and nothing is
/// made or deleted.
#[tokio::test]
async fn a_run_changes_no_automation() {
    let script = vec![
        make(),
        says("Done."),
        make(),
        calls("routine_delete", json!({"routine": 1})),
        says("Flat."),
    ];
    let (h, _, _) = asked(script).await;
    h.t.clock.advance(Duration::minutes(6));
    look(h.ctx()).await;
    idle(&h).await;
    assert_eq!(h.fake.sent().len(), 5, "the run was answered to its end");
    let all = listed(&h).await;
    assert_eq!(all.len(), 1);
    assert_ne!(all[0]["last_run"]["finished_at"], Value::Null);
}
