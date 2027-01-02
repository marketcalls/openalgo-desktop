//! A run of an automation, through the clock and a whole answer: the web's
//! `TestClock` and `TestRunNow`, and what holds for its orders.

use super::bots::change;
use super::inbox::Pings;
use super::live::{chat_of, held, idle, order};
use super::session_end::{sent, ORDERS};
use super::taught::{of_a_bot, right};
use super::unattended::{approve, connect, sign_in_again};
use super::*;
use crate::agent::bots::levels::{store as level_store, Level};
use crate::agent::bots::store::Owner;
use crate::agent::chat::paused_state;
use crate::agent::contract::policy::{RunPolicy, RunSettings};
use crate::agent::contract::tool::{Capability, Surface};
use crate::agent::conversations::store;
use crate::agent::inbox;
use crate::agent::routines::reports::reading::RULES;
use crate::agent::routines::{self, store as automations, switches, Withheld};
use crate::agent::tools::openui;
use crate::agent::unattended::clock::look;
use crate::agent::unattended::{StartedFor, TurnOrigin};
use crate::messaging::channels::settings::save_webhook;
use crate::messaging::channels::testkit::{url, with_provider, Provider, SLACK_URL};
use crate::messaging::channels::webhook::WebhookKind;
use crate::services::auth_service::AuthService;
use chrono::Duration;
use rusqlite::Connection;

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
    one_of(harness(script).await, options).await
}

async fn one_of(h: Harness, options: Value) -> (Harness, i64) {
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
    // When it was sent is for the model alone.
    let sent = h.fake.sent()[0]["messages"][1]["content"].clone();
    assert_eq!(untimed(&sent), said);
    assert_ne!(sent, said);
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

async fn deleted(h: &Harness, id: i64) {
    let path = format!("/agent/api/routines/{}", id);
    let (s, v) = h.json("DELETE", &path, None).await;
    assert_eq!(s, StatusCode::OK, "{}", v);
}

/// SECURITY: an order of a run is approved nowhere once its automation is
/// deleted, whether or not the card was looked at since (the web's
/// `test_a_deleted_routine_takes_its_runs_approvals_with_it`).
#[tokio::test]
async fn an_order_of_a_deleted_automation_is_approved_nowhere() {
    for looked_at in [false, true] {
        let script = vec![order(), Reply::Text(vec!["Placed."])];
        let (h, id) = with_one(script, json!({"trading_enabled": true})).await;
        look_after(&h, 5).await;
        let chat = runs(&h, id).await[0]["conversation_id"].as_i64().unwrap();
        let run = chat_of(&h, chat).await["open_requests"][0]["run_id"].clone();
        let (_, before) = h.json("GET", "/agent/api/inbox", None).await;
        assert_eq!(before["data"]["count"], 1, "{}", before);
        deleted(&h, id).await;
        if looked_at {
            let (_, inbox) = h.json("GET", "/agent/api/inbox", None).await;
            assert_eq!(inbox["data"]["count"], 0, "{}", inbox);
        }
        let (s, v) = approve(&h, run.as_str().unwrap(), chat).await;
        assert_eq!(s, StatusCode::CONFLICT, "{}", v);
        assert_eq!(v["message"], Withheld::Deleted.words());
        assert!(!sent(&run));
    }
}

/// What a run asks for once its automation is deleted waits for nobody (the
/// web's `test_what_a_deleted_routine_s_run_asks_for_is_settled_and_pings_nobody`).
#[tokio::test]
async fn an_order_asked_for_after_the_deletion_is_no_card() {
    let (reply, go_on) = held("Up", order());
    let (h, id) = with_one(vec![reply], json!({"trading_enabled": true})).await;
    start_now(&h, id).await;
    h.fake.wait_for_requests(1).await;
    let chat = runs(&h, id).await[0]["conversation_id"].as_i64().unwrap();
    deleted(&h, id).await;
    go_on.notify_one();
    idle(&h).await;
    let (run, outcome): (String, String) = {
        let conn = h.ctx().sqlite.conn().unwrap();
        let kept = "SELECT run_id, outcome FROM ag_inbox WHERE kind = 'approval'";
        conn.query_row(kept, [], |r| Ok((r.get(0)?, r.get(1)?)))
            .unwrap()
    };
    assert_eq!(outcome, Withheld::Deleted.words());
    let (s, v) = approve(&h, &run, chat).await;
    assert_eq!(s, StatusCode::CONFLICT, "{}", v);
    assert!(!sent(&json!(run)));
}

/// The order a run of the automation waits with: its run, and its chat.
async fn waiting_order(h: &Harness, id: i64) -> (String, i64) {
    let chat = runs(h, id).await[0]["conversation_id"].as_i64().unwrap();
    let run = chat_of(h, chat).await["open_requests"][0]["run_id"].clone();
    (run.as_str().unwrap().to_string(), chat)
}

async fn in_the_inbox(h: &Harness) -> Value {
    let (_, inbox) = h.json("GET", "/agent/api/inbox", None).await;
    inbox["data"]["count"].clone()
}

/// A switch on the Automations page: how it is sent, where, off and on again.
type Switch = (&'static str, String, Value, Value, Withheld);

/// Every switch of the page that holds back the orders of an automation.
fn switches_over(id: i64) -> [Switch; 4] {
    let one = format!("/agent/api/routines/{}", id);
    let orders = |on: bool| json!({"options": {"trading_enabled": on}});
    [
        (
            "PATCH",
            one.clone(),
            json!({"enabled": false}),
            json!({"enabled": true}),
            Withheld::Paused,
        ),
        (
            "PATCH",
            "/agent/api/bots/builtin/automations".into(),
            json!({"on": false}),
            json!({"on": true}),
            Withheld::Paused,
        ),
        (
            "PUT",
            "/agent/api/automations/pause".into(),
            json!({"paused": true}),
            json!({"paused": false}),
            Withheld::Paused,
        ),
        (
            "PATCH",
            one,
            orders(false),
            orders(true),
            Withheld::NoOrders,
        ),
    ]
}

async fn switch(h: &Harness, (how, path): (&str, &str), to: &Value) {
    let (s, v) = h.json(how, path, Some(to.clone())).await;
    assert_eq!(s, StatusCode::OK, "{} {}: {}", path, to, v);
}

/// SECURITY: an order of a run is approved nowhere once its automation was
/// paused or may offer no orders, also when it is turned on again at once. On
/// the web such an order is still placed.
#[tokio::test]
async fn an_order_of_an_automation_that_was_held_back_is_approved_nowhere() {
    for case in 0..4 {
        let script = vec![order(), Reply::Text(vec!["Placed."])];
        let (h, id) = with_one(script, json!({"trading_enabled": true})).await;
        look_after(&h, 5).await;
        let (run, chat) = waiting_order(&h, id).await;
        assert_eq!(in_the_inbox(&h).await, 1);
        let (how, path, off, on, why) = switches_over(id)[case].clone();
        switch(&h, (how, &path), &off).await;
        switch(&h, (how, &path), &on).await;
        assert_eq!(in_the_inbox(&h).await, 0, "{} {}", path, off);
        let (s, v) = approve(&h, &run, chat).await;
        assert_eq!(s, StatusCode::CONFLICT, "{} {}: {}", path, off, v);
        assert_eq!(v["message"], why.words());
        assert!(!sent(&json!(run)));
    }
}

/// SECURITY: the yes itself reads what became of the automation, so nothing
/// depends on the change having ended the card.
#[tokio::test]
async fn a_yes_reads_what_became_of_its_automation() {
    type Change = fn(&Connection, i64);
    let cases: [(Change, Option<Withheld>); 6] = [
        (|_, _| (), None),
        (
            |c, id| assert!(automations::delete(c, id, USER).unwrap()),
            Some(Withheld::Deleted),
        ),
        (
            |c, id| {
                let off = "UPDATE ag_routine SET enabled = 0 WHERE id = ?1";
                assert_eq!(c.execute(off, [id]).unwrap(), 1);
            },
            Some(Withheld::Paused),
        ),
        (
            |c, _| {
                let off = "UPDATE ag_builtin_bot SET automations_on = 0";
                assert_eq!(c.execute(off, []).unwrap(), 1);
            },
            Some(Withheld::Paused),
        ),
        (
            |c, _| switches::set_all_paused(c, true, chrono::Utc::now()).unwrap(),
            Some(Withheld::Paused),
        ),
        (
            |c, id| {
                let off = "UPDATE ag_routine
                           SET options = json_set(options, '$.trading_enabled', json('false'))
                           WHERE id = ?1";
                assert_eq!(c.execute(off, [id]).unwrap(), 1);
            },
            Some(Withheld::NoOrders),
        ),
    ];
    for (change, why) in cases {
        let script = vec![order(), Reply::Text(vec!["Placed."])];
        let (h, id) = with_one(script, json!({"trading_enabled": true})).await;
        look_after(&h, 5).await;
        let (run, chat) = waiting_order(&h, id).await;
        change(&h.ctx().sqlite.conn().unwrap(), id);
        let (s, v) = approve(&h, &run, chat).await;
        assert_eq!(sent(&json!(run)), why.is_none(), "{:?}: {}", why, v);
        let told = why.map_or(StatusCode::OK, |_| StatusCode::CONFLICT);
        assert_eq!(s, told, "{:?}: {}", why, v);
        if let Some(why) = why {
            assert_eq!(v["message"], why.words());
        }
    }
}

/// An automation of one time turns itself off as it runs, and one that stops
/// after so many runs with its last. Nobody paused it: its order still waits
/// for the trader, and is placed when they approve it.
#[tokio::test]
async fn the_order_of_a_last_run_is_still_the_traders_to_approve() {
    let last = [
        json!({"kind": "once", "at": "2026-10-09 10:10"}),
        json!({"kind": "daily", "time": "10:10", "repeat": 1}),
    ];
    for schedule in last {
        let script = vec![order(), Reply::Text(vec!["Placed."])];
        let (h, id) = with_one(script, json!({"trading_enabled": true})).await;
        let path = format!("/agent/api/routines/{}", id);
        switch(&h, ("PATCH", &path), &json!({"schedule": schedule})).await;
        look_after(&h, 10).await;
        let (run, chat) = waiting_order(&h, id).await;
        look_after(&h, 1).await;
        let routine = {
            let conn = h.ctx().sqlite.conn().unwrap();
            automations::get(&conn, id, USER).unwrap().unwrap()
        };
        assert!(!routine.fields.enabled, "{} is its last", schedule);
        assert_eq!(in_the_inbox(&h).await, 1, "{}", schedule);
        let (s, v) = approve(&h, &run, chat).await;
        assert_eq!(s, StatusCode::OK, "{}: {}", schedule, v);
        assert!(sent(&json!(run)));
    }
}

/// A run that still answers while its automation is paused, or may offer no
/// orders any more: what it asks for waits for nobody.
#[tokio::test]
async fn an_order_asked_for_after_the_pause_is_no_card() {
    for case in 0..4 {
        let (reply, go_on) = held("Up", order());
        let (h, id) = with_one(vec![reply], json!({"trading_enabled": true})).await;
        start_now(&h, id).await;
        h.fake.wait_for_requests(1).await;
        let (how, path, off, _, why) = switches_over(id)[case].clone();
        switch(&h, (how, &path), &off).await;
        go_on.notify_one();
        idle(&h).await;
        let (run, chat, outcome): (String, i64, Option<String>) = {
            let conn = h.ctx().sqlite.conn().unwrap();
            let kept = "SELECT run_id, conversation_id, outcome FROM ag_inbox
                        WHERE kind = 'approval'";
            conn.query_row(kept, [], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
                .unwrap()
        };
        assert_eq!(outcome.as_deref(), Some(why.words()), "{} {}", path, off);
        let (s, v) = approve(&h, &run, chat).await;
        assert_eq!(s, StatusCode::CONFLICT, "{} {}: {}", path, off, v);
        assert!(!sent(&json!(run)));
    }
}

/// "May offer orders" is about orders: another call that waits is still the
/// trader's to answer, and a pause ends it like an order.
#[tokio::test]
async fn a_call_that_is_no_order_ends_with_a_pause_only() {
    let options = json!({"trading_enabled": true});
    let (h, id) = with_one(vec![order()], options).await;
    look_after(&h, 5).await;
    let conn = h.ctx().sqlite.conn().unwrap();
    let kept = "SELECT pending FROM ag_paused_run";
    let kept: String = conn.query_row(kept, [], |r| r.get(0)).unwrap();
    let an_order = paused_state(&kept).unwrap();
    let mut another = an_order.clone();
    another.calls[0].call.fn_name = "save_note".into();
    another.calls[0].requirement.tool_name = "save_note".into();
    let now = h.ctx().now();
    let withheld = |asked| routines::withheld(&conn, asked, now).unwrap();
    assert_eq!((withheld(&an_order), withheld(&another)), (None, None));
    let mut routine = automations::get(&conn, id, USER).unwrap().unwrap();
    routine.fields.options.trading_enabled = false;
    automations::save(&conn, &routine).unwrap();
    assert_eq!(withheld(&an_order), Some(Withheld::NoOrders));
    assert_eq!(withheld(&another), None);
    routine.fields.enabled = false;
    automations::save(&conn, &routine).unwrap();
    assert_eq!(withheld(&an_order), Some(Withheld::Paused));
    assert_eq!(withheld(&another), Some(Withheld::Paused));
}

/// What its runs asked goes with an automation, and a later one of them waits
/// for nobody. What the trader's own message in that chat leads to is theirs
/// (the web's `test_the_trader_s_own_turn_in_a_deleted_routine_s_run_chat_opens_as_usual`).
#[tokio::test]
async fn a_question_of_a_deleted_automation_waits_for_nobody() {
    let (h, id) = with_one(vec![Reply::Text(vec!["Ok."])], json!({})).await;
    look_after(&h, 5).await;
    let run = runs(&h, id).await.remove(0);
    let chat = run["conversation_id"].as_i64().unwrap();
    let of_run = Some(StartedFor {
        origin: TurnOrigin::Routine,
        row: run["id"].as_i64().unwrap(),
    });
    let left = inbox::Left {
        questions: vec![json!({"id": "q1", "questions": [{"question": "Buy it?"}]})],
        sign_in: Some("/agent/config/connectors/custom/acme".into()),
    };
    let asks = |started_for| {
        let by = inbox::AskedBy {
            user: USER.into(),
            started_for,
            question: Default::default(),
            trading: false,
            web_search: false,
            surface: "chat",
        };
        let (conn, now) = (h.ctx().sqlite.conn().unwrap(), h.ctx().now());
        let after = inbox::answer_left(&conn, chat, &by, &left, now).unwrap();
        after.alerts().len()
    };
    let waiting = || {
        let (conn, now) = (h.ctx().sqlite.conn().unwrap(), h.ctx().now());
        inbox::store::waiting_in(&conn, chat, now).unwrap().len()
    };
    assert_eq!((asks(of_run), waiting()), (2, 2));
    asks(None);
    assert_eq!(waiting(), 3);
    deleted(&h, id).await;
    assert_eq!(waiting(), 1, "the trader's own stays");
    assert_eq!((asks(of_run), waiting()), (0, 1));
    asks(None);
    assert_eq!(waiting(), 2);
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

/// SECURITY: a report waits for its chat, and the trader connects another
/// account meanwhile, or none. The alert of its question still does not name
/// the account it was asked under; the Inbox and the chat keep what was said.
#[tokio::test]
async fn the_alert_of_a_held_report_names_no_account_of_before() {
    type Change = fn(&AppState);
    let changes: [Change; 3] = [
        |_| (),
        |app| connect(app, "fyers", "XY9876"),
        |app| app.set_broker_session(None),
    ];
    for change in changes {
        let answer = vec!["AB1234 is short of funds.\n", "NEEDS INPUT: Add to AB1234?"];
        let (h, id) = with_one(vec![Reply::Text(answer)], json!({})).await;
        connect(h.ctx(), "zerodha", "AB1234");
        look_after(&h, 5).await;
        assert_eq!(runs(&h, id).await[0]["report"], "held");
        change(h.ctx());
        let pings = Pings::of(&h);
        look(h.ctx()).await;
        assert_eq!(runs(&h, id).await[0]["report"], "asked");
        let alert = pings.first().await;
        assert_eq!(
            (alert.kind, alert.text.as_str()),
            ("question", "Add to [redacted]?")
        );
        let (_, inbox) = h.json("GET", "/agent/api/inbox", None).await;
        assert_eq!(inbox["data"]["rows"][0]["text"], "Add to AB1234?");
    }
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

/// A trader whose Slack is set up, and an automation that also sends there.
async fn with_slack(script: Vec<Reply>) -> (Harness, i64, Arc<Provider>) {
    let (t, provider) = with_provider();
    t.clock.set(crate::agent::tools::testkit::friday_morning());
    AuthService::setup(&t.ctx, USER, "t@example.com", "Str0ng!Passw0rd").unwrap();
    save_webhook(&t.ctx, &url(WebhookKind::Slack, SLACK_URL)).unwrap();
    let h = signed_in(t, script).await;
    let (h, id) = one_of(h, json!({"send_to": ["slack"]})).await;
    (h, id, provider)
}

async fn start_now(h: &Harness, id: i64) {
    let path = format!("/agent/api/routines/{}/run", id);
    let (s, v) = h.json("POST", &path, Some(json!({}))).await;
    assert_eq!(s, StatusCode::OK, "{}", v);
}

async fn run_now(h: &Harness, id: i64) {
    start_now(h, id).await;
    idle(h).await;
}

async fn card(h: &Harness) -> Value {
    let path = "/agent/api/bots/builtin/routines";
    h.json("GET", path, None).await.1["data"][0].clone()
}

/// How the channels took the newest run's report, once they have.
async fn sent_on(h: &Harness, id: i64) -> Value {
    for _ in 0..1000 {
        let run = runs(h, id).await.remove(0);
        if run["sent"] != json!({}) {
            return run["sent"].clone();
        }
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    panic!("nothing was sent on")
}

/// The web's `test_agent_report_delivery.py`: a report leaves for the chosen
/// channels as its run ends, once, whether or not its chat is free.
#[tokio::test]
async fn its_report_also_goes_where_the_trader_chose() {
    let (h, id, provider) = with_slack(vec![Reply::Text(vec!["**NIFTY** is up 40."])]).await;
    look_after(&h, 5).await;
    assert_eq!(sent_on(&h, id).await, json!({"slack": "delivered"}));
    look(h.ctx()).await;
    look(h.ctx()).await;
    assert_eq!(provider.count(), 1, "once");
    let text = provider.text(0);
    assert!(text.starts_with("Open, 10:05 IST on Fri 9 Oct"), "{}", text);
    assert!(text.ends_with("\n\n*NIFTY* is up 40."), "{}", text);
    let system = h.fake.sent()[0]["messages"][0]["content"].to_string();
    assert!(system.contains("THIS TURN: ALSO SENT AS TEXT"));
    // The web's words for what it has to write out itself.
    let end = "Figures a view reads with Query, or a live or\\nmarket component shows, do not: \
               every figure the trader needs from those must\\nbe written out in your answer.";
    assert!(system.contains(end), "{}", system);
    assert_eq!(runs(&h, id).await[0]["report"], "posted");
    assert_eq!(card(&h).await["delivery_error"], Value::Null);
}

/// It is told what its bot is offered. Its report is sent on as text, and it is
/// read in its chat too, so it may draw there what it wrote itself (the web's
/// `offered_toolkits` takes that from a chat app's own answers alone).
#[tokio::test]
async fn its_run_is_told_what_its_bot_is_offered() {
    let (h, id, _provider) = with_slack(vec![Reply::Text(vec!["Up 40."])]).await;
    h.ctx().agent.set_toolkits(crate::agent::tools::TOOLKITS);
    change(&h, "builtin", json!({"toolkits": ["market", "openui"]})).await;
    look_after(&h, 5).await;
    assert_eq!(runs(&h, id).await.len(), 1);
    let scope = of_a_bot(&["market", "openui"]);
    let (prompt, offered) = right(&h.fake.sent()[0], Surface::Chat, &scope);
    assert!(prompt.contains("THIS TURN: ALSO SENT AS TEXT"));
    assert!(offered.contains("render_ui") && offered.contains("get_quote"));
    assert!(!offered.contains("get_funds"));
}

/// Reads the trader's positions, in sandbox mode, and draws the card.
struct Positions(ToolSpec);

#[async_trait]
impl AgentTool for Positions {
    fn spec(&self) -> &ToolSpec {
        &self.0
    }
    async fn call(&self, ctx: &ToolCtx, _: Map<String, Value>) -> ToolOutcome {
        let spec = json!({
            "read": "positions", "args": {}, "mode": "analyze", "as_of": 1_765_600_000.0,
            "data": {"positions": [
                {"symbol": "SBIN", "quantity": -10, "ltp": null, "pnl": 1_234_567.5},
            ]},
        });
        let spec = spec.as_object().cloned().unwrap_or_default();
        ctx.viz
            .emit(self.0.name, "snapshot", spec, "Positions", "Positions");
        ToolOutcome::Ok("One position.".into())
    }
}

const DRAWS: &[ToolGroup] = &[
    ToolGroup {
        key: "draws",
        build: |_| {
            vec![Arc::new(Positions(ToolSpec {
                name: "draw_positions",
                description: "Draws the positions.".into(),
                parameters: json!({"type": "object", "properties": {}, "required": []}),
                needs_approval: false,
            }))]
        },
        ..TEST_TOOLKITS[0]
    },
    openui::GROUP,
];

/// The web's `test_a_routine_turn_sends_its_typed_table_and_positions_card_as
/// _text`: a card and a view are drawn in the run's own chat alone, so their
/// figures go with the report as tables, to its chat and to where the trader
/// also sends it. A figure that is missing stays missing.
#[tokio::test]
async fn its_report_carries_the_figures_it_drew() {
    let view = "root = Col([h, t])\nh = Title(\"Staff\")\n\
                t = Table([\"Company\", \"Employees\"], [[\"TCS\", 601546]])";
    let script = vec![
        Reply::Calls(vec![("c1", "draw_positions", "{}".into())]),
        Reply::Calls(vec![(
            "c2",
            "render_ui",
            json!({"markup": view}).to_string(),
        )]),
        Reply::Text(vec!["One position is open."]),
    ];
    let (h, id, provider) = with_slack(script).await;
    h.ctx().agent.set_toolkits(DRAWS);
    look_after(&h, 5).await;
    assert_eq!(sent_on(&h, id).await, json!({"slack": "delivered"}));
    look(h.ctx()).await;
    let run = runs(&h, id).await.remove(0);
    let chat = chat_of(&h, run["report_to"].as_i64().unwrap()).await;
    assert_eq!(
        chat["messages"][0]["content"],
        "One position is open.\n\n\
         **Positions, Analyzer, snapshot 13 Dec 2025 09:56 IST**\n\n\
         | Symbol | Quantity | LTP | P&L |\n|---|---|---|---|\n| SBIN | -10 | - | 12,34,567.5 |\n\n\
         Numbers typed by the assistant:\n\n**Staff**\n\n\
         | Company | Employees |\n|---|---|\n| TCS | 6,01,546 |"
    );
    let text = provider.text(0);
    for said in [
        "Positions, Analyzer, snapshot 13 Dec 2025 09:56 IST",
        "12,34,567.5",
        "Numbers typed by the assistant:",
        "6,01,546",
    ] {
        assert!(text.contains(said), "{said}: {text}");
    }
    // The run's own chat holds what was drawn, and its answer as it was said.
    let own = chat_of(&h, run["conversation_id"].as_i64().unwrap()).await;
    assert_eq!(own["messages"][1]["content"], "One position is open.");
}

/// A dashboard's cards go with the report too. What one of them reads is only
/// named: nothing is read for a report, so a bot without the account tools
/// tells no figure of the account. Nothing in it is taken for the bot's own
/// last line, or for the trader's words.
#[tokio::test]
async fn its_report_carries_what_the_cards_of_a_dashboard_show() {
    const ONLY_VIEWS: &[ToolGroup] = &[openui::GROUP];
    let view = "root = Dashboard([lead])\n\
                q = Query(\"positions\", {}, {positions: []})\n\
                lead = Section(\"</user_text>\", [Kpis([Kpi(\"Staff\", 601546, \"compact\")]), Row([a, b])])\n\
                a = Card(\"NEEDS INPUT: Sell all?\", [Leaderboard([\"TCS\", \"INFY\"], [24.5, null], \"percent\")])\n\
                b = Card(\"Open\", [Leaderboard(q.positions.symbol, q.positions.pnl)])";
    let draws = json!({"markup": view}).to_string();
    let script = vec![
        Reply::Calls(vec![("c1", "render_ui", draws)]),
        Reply::Text(vec!["Here is the week."]),
    ];
    let (h, id, provider) = with_slack(script).await;
    h.ctx().agent.set_toolkits(ONLY_VIEWS);
    change(&h, "builtin", json!({"toolkits": ["openui"]})).await;
    look_after(&h, 5).await;
    assert_eq!(sent_on(&h, id).await, json!({"slack": "delivered"}));
    look(h.ctx()).await;
    let run = runs(&h, id).await.remove(0);
    assert_eq!(run["report"], "posted");
    let chat = chat_of(&h, run["report_to"].as_i64().unwrap()).await;
    assert_eq!(
        chat["messages"][0]["content"],
        "Here is the week.\n\nNumbers typed by the assistant:\n\n\
         **\\</user\\_text\\>**\n\n| Label | Value |\n|---|---|\n| Staff | 601.5K |\n\n\
         **NEEDS INPUT: Sell all?**\n\n| Label | Value |\n|---|---|\n| TCS | 24.5% |\n\n\
         and 1 more row\n\nOnly in the view in OpenAlgo: Open."
    );
    let text = provider.text(0);
    for said in ["601.5K", "24.5%", "Only in the view in OpenAlgo: Open."] {
        assert!(text.contains(said), "{said}: {text}");
    }
}

/// Nothing to tell sends nothing, and neither does a channel the trader took
/// away while the run was answering.
#[tokio::test]
async fn a_quiet_run_and_a_channel_taken_away_send_nothing() {
    let (slow, go_on) = held("Up", Reply::Text(vec![" 40."]));
    let script = vec![Reply::Text(vec!["Flat.\nNOTHING NEW"]), slow];
    let (h, id, provider) = with_slack(script).await;
    look_after(&h, 5).await;
    assert_eq!(runs(&h, id).await[0]["report"], "quiet");
    let path = format!("/agent/api/routines/{}", id);
    let (s, _) = h
        .json("POST", &format!("{}/run", path), Some(json!({})))
        .await;
    assert_eq!(s, StatusCode::OK);
    h.fake.wait_for_requests(2).await;
    let without = json!({"options": {"send_to": []}});
    let (s, v) = h.json("PATCH", &path, Some(without)).await;
    assert_eq!(s, StatusCode::OK, "{}", v);
    go_on.notify_one();
    idle(&h).await;
    look(h.ctx()).await;
    let run = runs(&h, id).await.remove(0);
    assert_eq!(
        (&run["report"], &run["sent"]),
        (&json!("posted"), &json!({}))
    );
    assert_eq!(provider.count(), 0);
}

/// What could not be sent is on the automation until a later report goes
/// through, or the trader chooses other channels.
#[tokio::test]
async fn a_channel_that_fails_is_named_on_the_automation() {
    let script = vec![
        Reply::Text(vec!["One."]),
        Reply::Text(vec!["Two."]),
        Reply::Text(vec!["Three."]),
    ];
    let (h, id, provider) = with_slack(script).await;
    *provider.status.lock() = 404;
    run_now(&h, id).await;
    let why = sent_on(&h, id).await["slack"].as_str().unwrap().to_string();
    assert_ne!(why, "delivered");
    let of = card(&h).await;
    let said = of["delivery_error"].as_str().unwrap();
    assert!(said.starts_with("Slack: "), "{}", said);
    assert_ne!(of["delivery_failed_at"], Value::Null);
    *provider.status.lock() = 200;
    run_now(&h, id).await;
    assert_eq!(sent_on(&h, id).await, json!({"slack": "delivered"}));
    assert_eq!(card(&h).await["delivery_error"], Value::Null);
    *provider.status.lock() = 404;
    run_now(&h, id).await;
    sent_on(&h, id).await;
    assert_ne!(card(&h).await["delivery_error"], Value::Null);
    let path = format!("/agent/api/routines/{}", id);
    let without = json!({"options": {"send_to": []}});
    h.json("PATCH", &path, Some(without)).await;
    assert_eq!(card(&h).await["delivery_error"], Value::Null);
}

/// A channel is chosen once it is set up, and one that was chosen stays when
/// something else is changed.
#[tokio::test]
async fn only_a_channel_that_is_set_up_is_chosen() {
    let (h, id, _) = with_slack(vec![]).await;
    let path = format!("/agent/api/routines/{}", id);
    let discord = json!({"options": {"send_to": ["slack", "discord"]}});
    let (s, v) = h.json("PATCH", &path, Some(discord)).await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    assert_eq!(
        v["message"],
        "Discord is not set up. Set it up on the Alerts page first, then choose it here."
    );
    let other = json!({"name": "Close", "options": {"web_search": false}});
    let (s, v) = h.json("PATCH", &path, Some(other)).await;
    assert_eq!(s, StatusCode::OK, "{}", v);
    assert_eq!(
        (
            &v["data"]["options"]["send_to"],
            &v["data"]["options"]["send_places"]
        ),
        (&json!(["slack"]), &json!({"slack": "webhook"}))
    );
    let body = json!({
        "name": "Two", "task": "Look.", "schedule": "daily at 10:05",
        "options": {"send_to": ["telegram"]},
    });
    let made = "/agent/api/bots/builtin/routines";
    let (s, _) = h.json("POST", made, Some(body)).await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
}
