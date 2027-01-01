//! A run of an automation, through the clock and a whole answer: the web's
//! `TestClock` and `TestRunNow`, and what holds for its orders.

use super::live::{chat_of, held, idle, order};
use super::session_end::{sent, ORDERS};
use super::unattended::{approve, sign_in_again};
use super::*;
use crate::agent::bots::levels::{store as level_store, Level};
use crate::agent::bots::store::Owner;
use crate::agent::contract::policy::{RunPolicy, RunSettings};
use crate::agent::contract::tool::{Capability, Surface};
use crate::agent::conversations::store;
use crate::agent::routines::reports::reading::RULES;
use crate::agent::unattended::clock::look;
use chrono::Duration;

/// The order tools need the trader's switch for orders.
const TOOLS: &[ToolGroup] = &[ToolGroup {
    key: "orders",
    requires: &[Capability::Trading],
    ..ORDERS[0]
}];

struct Trades;

impl RunPolicy for Trades {
    fn settings(&self, _: &AppState, _: Surface) -> RunSettings {
        RunSettings {
            trading_enabled: true,
            ..Default::default()
        }
    }
}

/// An automation of 10:05, made at 10:00.
async fn with_one(script: Vec<Reply>, options: Value) -> (Harness, i64) {
    let h = harness(script).await;
    h.ctx().agent.set_toolkits(TOOLS);
    h.ctx().agent.set_policy(Arc::new(Trades));
    let body = json!({
        "name": "Open", "task": "Say how NIFTY opened.",
        "schedule": "daily at 10:05", "options": options,
    });
    let (s, v) = h
        .json("POST", "/agent/api/bots/builtin/routines", Some(body))
        .await;
    assert_eq!(s, StatusCode::CREATED, "{}", v);
    let id = v["data"]["id"].as_i64().unwrap();
    (h, id)
}

async fn look_after(h: &Harness, minutes: i64) {
    h.t.clock.advance(Duration::minutes(minutes));
    look(h.ctx()).await;
    idle(h).await;
}

/// Its runs as the page lists them, the newest first.
async fn runs(h: &Harness, id: i64) -> Vec<Value> {
    let path = format!("/agent/api/routines/{}/runs", id);
    let (s, v) = h.json("GET", &path, None).await;
    assert_eq!(s, StatusCode::OK, "{}", v);
    v["data"].as_array().unwrap().clone()
}

fn tools_offered(h: &Harness, n: usize) -> Vec<String> {
    let tools = h.fake.sent()[n]["tools"].clone();
    let tools = tools.as_array().cloned().unwrap_or_default();
    tools
        .iter()
        .map(|t| t["function"]["name"].as_str().unwrap().to_string())
        .collect()
}

#[tokio::test]
async fn a_due_time_answers_once_in_a_chat_of_its_own() {
    let (h, id) = with_one(vec![Reply::Text(vec!["Up 40."])], json!({})).await;
    look(h.ctx()).await;
    assert!(runs(&h, id).await.is_empty(), "it is not due yet");
    look_after(&h, 8).await;
    look_after(&h, 1).await;
    let all = runs(&h, id).await;
    assert_eq!(all.len(), 1);
    assert_eq!(all[0]["status"], "started");
    assert_eq!(all[0]["outcome"], Value::Null);
    assert_eq!(all[0]["finished_at"], "2026-10-09T04:38:00+00:00");
    let chat = chat_of(&h, all[0]["conversation_id"].as_i64().unwrap()).await;
    assert_eq!(chat["data"]["title"], "Open, Fri 9 Oct 10:05");
    assert_eq!(chat["messages"][0]["origin"], "routine");
    let said = chat["messages"][0]["content"].as_str().unwrap();
    assert!(
        said.starts_with(
            "[Routine] Open, the run for 10:05 IST on Fri 9 Oct. Task: Say how NIFTY opened. \
             (started 3 minutes after its time)"
        ),
        "{}",
        said
    );
    assert_eq!(chat["messages"][1]["content"], "Up 40.");
    assert!(said.ends_with(RULES), "{}", said);
    let (_, listed) = h.json("GET", "/agent/api/conversations", None).await;
    let listed: Vec<i64> = listed["data"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c["id"].as_i64().unwrap())
        .collect();
    let own = all[0]["conversation_id"].as_i64().unwrap();
    assert!(!listed.contains(&own), "the sidebar leaves it out");
    assert_eq!(listed, [all[0]["report_to"].as_i64().unwrap()]);
}

/// Whatever level the bot has, whatever the automation is given and however
/// it was started: its order waits for the trader.
#[tokio::test]
async fn its_order_waits_for_the_trader_at_every_level() {
    for by_hand in [false, true] {
        let script = vec![order(), Reply::Text(vec!["Placed."])];
        let (h, id) = with_one(script, json!({"trading_enabled": true})).await;
        {
            let conn = h.ctx().sqlite.conn().unwrap();
            let owner = Owner {
                user: USER.into(),
                bot: None,
            };
            level_store::set_bot(&conn, &owner, Level::Full).unwrap();
        }
        if by_hand {
            let path = format!("/agent/api/routines/{}/run", id);
            let (s, v) = h.json("POST", &path, Some(json!({}))).await;
            assert_eq!(s, StatusCode::OK, "{}", v);
            assert_eq!(v["data"]["manual"], true);
            idle(&h).await;
        } else {
            look_after(&h, 5).await;
        }
        assert_eq!(tools_offered(&h, 0), ["place_order"]);
        let run = runs(&h, id).await.remove(0);
        let chat = run["conversation_id"].as_i64().unwrap();
        let asked = chat_of(&h, chat).await["open_requests"][0].clone();
        let run_id = asked["run_id"].clone();
        assert!(!sent(&run_id), "nobody has approved it");
        assert_eq!(run["finished_at"], Value::Null, "it is not over");
        let (_, v) = h
            .json("GET", "/agent/api/bots/builtin/routines", None)
            .await;
        assert_eq!(
            v["data"][0]["queued"]["line"],
            "Waiting for your approval in the Inbox"
        );
        // A look leaves it waiting.
        look(h.ctx()).await;
        assert_eq!(runs(&h, id).await[0]["finished_at"], Value::Null);
        let (s, v) = approve(&h, run_id.as_str().unwrap(), chat).await;
        assert_eq!(s, StatusCode::OK, "{}", v);
        assert!(sent(&run_id));
        assert_ne!(runs(&h, id).await[0]["finished_at"], Value::Null);
    }
}

/// "May offer orders" off: the order tools are not there at all.
#[tokio::test]
async fn without_may_offer_orders_it_has_no_order_tool() {
    let (h, id) = with_one(vec![Reply::Text(vec!["Ok."])], json!({})).await;
    look_after(&h, 5).await;
    assert_eq!(runs(&h, id).await.len(), 1);
    assert!(tools_offered(&h, 0).is_empty());
}

/// An approval nobody gives ends the run, and it says so.
#[tokio::test]
async fn an_approval_not_given_closes_the_run() {
    let (h, id) = with_one(vec![order()], json!({"trading_enabled": true})).await;
    look_after(&h, 5).await;
    assert_eq!(runs(&h, id).await[0]["finished_at"], Value::Null);
    look_after(&h, 60).await;
    look_after(&h, 1).await;
    let run = runs(&h, id).await.remove(0);
    assert_ne!(run["finished_at"], Value::Null);
    assert_eq!(
        run["outcome"],
        "It waited for your approval, which was not given, so nothing was done."
    );
}

/// The app was gone while it answered: the next look finds the row.
#[tokio::test]
async fn a_run_whose_answer_died_is_closed_and_says_so() {
    let (h, id) = with_one(vec![Reply::Text(vec!["Ok."])], json!({})).await;
    look_after(&h, 5).await;
    let conn = h.ctx().sqlite.conn().unwrap();
    let gone = "UPDATE ag_routine_run SET finished_at = NULL, run_id = 'a run of before'";
    conn.execute(gone, []).unwrap();
    drop(conn);
    look_after(&h, 1).await;
    let run = runs(&h, id).await.remove(0);
    assert_ne!(run["finished_at"], Value::Null);
    assert_eq!(
        run["outcome"],
        "It broke off: OpenAlgo was closed while it answered."
    );
}

/// One at a time, and never past how many may answer at once.
#[tokio::test]
async fn run_now_waits_for_the_run_before_and_for_a_free_place() {
    let (reply, go_on) = held("Up", Reply::Text(vec![" 40."]));
    let (h, id) = with_one(vec![reply, Reply::Text(vec!["Ok."])], json!({})).await;
    let path = format!("/agent/api/routines/{}/run", id);
    let (s, v) = h.json("POST", &path, Some(json!({}))).await;
    assert_eq!(s, StatusCode::OK, "{}", v);
    h.fake.wait_for_requests(1).await;
    let (s, v) = h.json("POST", &path, Some(json!({}))).await;
    assert_eq!(s, StatusCode::CONFLICT);
    assert!(v["message"].as_str().unwrap().contains("still answering"));
    go_on.notify_one();
    idle(&h).await;
    let line = h.ctx().agent.unattended().line();
    let now = h.ctx().now();
    let both = (line.claim(now).unwrap(), line.claim(now).unwrap());
    let (s, v) = h.json("POST", &path, Some(json!({}))).await;
    assert_eq!(
        (s, &v["kind"]),
        (StatusCode::TOO_MANY_REQUESTS, &json!("busy"))
    );
    assert_eq!(runs(&h, id).await.len(), 1, "nothing of it is left");
    drop(both);
    let (s, _) = h.json("POST", &path, Some(json!({}))).await;
    assert_eq!(s, StatusCode::OK);
    idle(&h).await;
}

/// Signed out, nothing runs; what came due runs late once they are back.
#[tokio::test]
async fn nothing_runs_while_nobody_is_signed_in() {
    let (mut h, id) = with_one(vec![Reply::Text(vec!["Ok."])], json!({})).await;
    h.ctx().sessions.clear();
    look_after(&h, 5).await;
    assert!(h.fake.sent().is_empty());
    sign_in_again(&mut h);
    look_after(&h, 1).await;
    assert_eq!(runs(&h, id).await.len(), 1);
}

/// A model that is not there fails the run, says why and leaves one item.
#[tokio::test]
async fn a_run_that_cannot_start_is_told_of_in_the_inbox() {
    let (h, id) = with_one(vec![], json!({})).await;
    h.ctx()
        .agent
        .set_resolver(Arc::new(crate::agent::contract::model::NoModelConfigured));
    look_after(&h, 5).await;
    let run = runs(&h, id).await.remove(0);
    assert_eq!(
        (&run["status"], &run["conversation_id"]),
        (&json!("failed"), &Value::Null)
    );
    assert!(run["outcome"]
        .as_str()
        .unwrap()
        .contains("No model is configured"));
    let (_, inbox) = h.json("GET", "/agent/api/inbox", None).await;
    let item = &inbox["data"]["rows"][0];
    assert_eq!(
        (&item["kind"], &item["subject"]),
        (&json!("failed"), &json!("Open"))
    );
    assert_eq!(item["routine_id"], id);
}

/// The chat of a run that is deleted while its order waits: the run is over.
#[tokio::test]
async fn a_run_whose_chat_was_deleted_is_closed() {
    let (h, id) = with_one(vec![order()], json!({"trading_enabled": true})).await;
    look_after(&h, 5).await;
    let chat = runs(&h, id).await[0]["conversation_id"].as_i64().unwrap();
    {
        let conn = h.ctx().sqlite.conn().unwrap();
        assert!(store::delete_conversation(&conn, chat, USER).unwrap());
    }
    look_after(&h, 1).await;
    let run = runs(&h, id).await.remove(0);
    assert_eq!(run["conversation_id"], Value::Null);
    assert_eq!(run["outcome"], "Its chat was deleted before it ended.");
}

/// The report of a run is in the bot's chat as soon as the clock looks again,
/// once, and the chat's next answer reads it as text from outside.
#[tokio::test]
async fn its_report_is_read_as_outside_text_by_the_next_answer() {
    let script = vec![
        Reply::Text(vec!["Up 40. ", "Nothing else moved."]),
        Reply::Text(vec!["It said so."]),
    ];
    let (h, id) = with_one(script, json!({})).await;
    look_after(&h, 5).await;
    assert_eq!(runs(&h, id).await[0]["report"], "held");
    look(h.ctx()).await;
    look(h.ctx()).await;
    let run = runs(&h, id).await.remove(0);
    assert_eq!(run["report"], "posted");
    let chat = run["report_to"].as_i64().unwrap();
    let held = chat_of(&h, chat).await;
    assert_eq!(held["data"]["kind"], "main");
    assert_eq!(held["messages"].as_array().unwrap().len(), 1);
    assert_eq!(held["messages"][0]["content"], "Up 40. Nothing else moved.");
    assert_eq!(held["messages"][0]["notices"][0]["type"], "report");
    let ask = json!({"message": "What moved?", "conversation_id": chat});
    h.chat("/agent/api/chat/stream", ask).await;
    idle(&h).await;
    let sent = h.fake.sent()[1]["messages"].clone();
    let system = sent[0]["content"].to_string();
    assert!(system.contains("REPORTS IN THIS CHAT"));
    assert!(system.contains("Up 40. Nothing else moved."));
    // It is no answer of the model's own.
    let roles: Vec<&str> = sent
        .as_array()
        .unwrap()
        .iter()
        .map(|m| m["role"].as_str().unwrap())
        .collect();
    assert!(!roles.contains(&"assistant"), "{:?}", roles);
}

/// A chat that answers is not written into; its reports follow the answer.
#[tokio::test]
async fn a_report_waits_for_the_answer_in_its_chat() {
    let (slow, go_on) = held("Well", Reply::Text(vec![", yes."]));
    let script = vec![
        Reply::Text(vec!["First."]),
        slow,
        Reply::Text(vec!["Second."]),
    ];
    let (h, id) = with_one(script, json!({})).await;
    look_after(&h, 5).await;
    look(h.ctx()).await;
    let chat = runs(&h, id).await[0]["report_to"].as_i64().unwrap();
    let ask = json!({"message": "And?", "conversation_id": chat});
    let (_, page) = super::live::asked_until_words(&h, ask).await;
    let path = format!("/agent/api/routines/{}/run", id);
    let (s, v) = h.json("POST", &path, Some(json!({}))).await;
    assert_eq!(s, StatusCode::OK, "{}", v);
    h.fake.wait_for_requests(3).await;
    within("the run to end", async {
        while runs(&h, id).await[0]["report"] != "held" {
            tokio::task::yield_now().await;
        }
    })
    .await;
    look(h.ctx()).await;
    assert_eq!(runs(&h, id).await[0]["report"], "held");
    go_on.notify_one();
    drop(page);
    idle(&h).await;
    look(h.ctx()).await;
    assert_eq!(runs(&h, id).await[0]["report"], "posted");
    let messages = chat_of(&h, chat).await["messages"].clone();
    let said: Vec<&str> = messages
        .as_array()
        .unwrap()
        .iter()
        .map(|m| m["content"].as_str().unwrap())
        .collect();
    assert_eq!(said, ["First.", "And?", "Well, yes.", "Second."]);
}

/// What the trader answers in the Inbox is their next message in the chat the
/// report is in, and may trade only where the run could and still can.
#[tokio::test]
async fn its_question_is_answered_in_the_chat_it_reported_into() {
    for (offers_orders, still) in [(false, false), (true, true), (true, false)] {
        let script = vec![
            Reply::Text(vec!["SBIN broke out.\n", "NEEDS INPUT: Buy it?"]),
            Reply::Text(vec!["Noted."]),
        ];
        let options = json!({"trading_enabled": offers_orders});
        let (h, id) = with_one(script, options).await;
        look_after(&h, 5).await;
        look(h.ctx()).await;
        let run = runs(&h, id).await.remove(0);
        assert_eq!(run["report"], "asked");
        let (_, inbox) = h.json("GET", "/agent/api/inbox", None).await;
        let item = &inbox["data"]["rows"][0];
        assert_eq!(item["conversation_id"], run["report_to"]);
        assert_eq!(item["text"], "Buy it?");
        let options = json!({"options": {"trading_enabled": still}});
        let routine = format!("/agent/api/routines/{}", id);
        let (s, v) = h.json("PATCH", &routine, Some(options)).await;
        assert_eq!(s, StatusCode::OK, "{}", v);
        let path = format!("/agent/api/inbox/{}/answer", item["id"]);
        let answer = json!({"text": "Yes, 1", "trading_enabled": true});
        let (s, v) = h.json("POST", &path, Some(answer)).await;
        assert_eq!(s, StatusCode::OK, "{}", v);
        idle(&h).await;
        let sent = h.fake.sent()[1]["messages"].clone();
        let last = sent.as_array().unwrap().last().unwrap().clone();
        assert!(last.to_string().contains("Yes, 1"), "{}", last);
        assert_eq!(!tools_offered(&h, 1).is_empty(), still);
    }
}
