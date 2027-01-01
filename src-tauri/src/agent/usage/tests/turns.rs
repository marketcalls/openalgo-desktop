//! What a whole answer books, the two routes, and the monthly spend limit
//! (the web's `test/test_agent_spend_cap.py`), through the HTTP routes.

use super::super::ledger::{self, Origin, Source};
use super::super::{report, spend_cap};
use super::{answer, metered, plan};
use crate::agent::chat::tests::{harness, types, Harness, TEST_TOOLKITS};
use crate::agent::contract::model::Pricing;
use crate::agent::testing::{fake_model, FakeResolver, Reply};
use axum::http::StatusCode;
use serde_json::{json, Value};
use std::sync::Arc;

const CHAT: &str = "/agent/api/chat/stream";

async fn data(h: &Harness, path: &str) -> Value {
    let (s, v) = h.json("GET", path, None).await;
    assert_eq!(s, StatusCode::OK, "{}", v);
    v["data"].clone()
}

async fn set(h: &Harness, body: Value) -> (StatusCode, Value) {
    h.json("PUT", "/agent/api/settings", Some(body)).await
}

async fn limit(h: &Harness, dollars: &str) {
    let (s, v) = set(h, json!({"monthly_spend_limit_usd": dollars})).await;
    assert_eq!(s, StatusCode::OK, "{}", v);
}

/// Money already spent this month.
fn spent(h: &Harness, dollars: f64) {
    booked(h, metered(Some(dollars)), h.ctx().now());
}

fn booked(
    h: &Harness,
    used: crate::agent::contract::frames::Usage,
    at: chrono::DateTime<chrono::Utc>,
) {
    let earlier = answer(999, "earlier", Origin::Asked(Source::You), used);
    let conn = h.ctx().sqlite.conn().unwrap();
    assert!(ledger::book(&conn, &earlier, at).unwrap());
}

fn chats(h: &Harness) -> i64 {
    let conn = h.ctx().sqlite.conn().unwrap();
    conn.query_row("SELECT COUNT(*) FROM ag_conversation", [], |r| r.get(0))
        .unwrap()
}

/// The fake provider reports 100 prompt tokens, 40 of them cached, and 10
/// answered.
const ONE_CALL: f64 = 60.0 * 0.000_001 + 40.0 * 0.000_000_5 + 10.0 * 0.000_002;

#[tokio::test]
async fn an_answer_books_its_last_usage_frame_once() {
    let h = harness(vec![Reply::Text(vec!["Up 1%."])]).await;
    let (_, f, raw) = h.chat(CHAT, json!({"message": "How is SBIN?"})).await;
    assert_eq!(types(&f), ["start", "token", "usage", "done"], "{}", raw);
    let month = data(&h, "/agent/api/usage").await;
    assert_eq!(month["by_billing"]["metered"]["rows"], 1);
    assert_eq!(month["by_billing"]["metered"]["input_tokens"], 100);
    assert!((month["spent_usd"].as_f64().unwrap() - ONE_CALL).abs() < 1e-9);
    let week = data(&h, "/agent/api/usage/week").await;
    assert_eq!(
        (&week["weeks_ago"], &week["total"]["tokens"]),
        (&json!(0), &json!(110))
    );
    assert_eq!(week["sources"][0]["runs"], 1);
    let last = data(&h, "/agent/api/usage/week?weeks_ago=1").await;
    assert_eq!(last["total"]["tokens"], 0);
}

/// The web's `test_a_resumed_run_reports_only_the_calls_it_made` and
/// `test_an_approved_call_resumes_under_the_source_that_started_the_run`.
#[tokio::test]
async fn an_approved_run_books_each_part_and_counts_once() {
    let order = Reply::Calls(vec![("c9", "place_order", r#"{"symbol":"SBIN"}"#.into())]);
    let h = harness(vec![order, Reply::Text(vec!["Placed."])]).await;
    h.ctx().agent.set_toolkits(TEST_TOOLKITS);
    let (_, f, raw) = h.chat(CHAT, json!({"message": "Buy SBIN"})).await;
    let confirm = f.last().unwrap_or_else(|| panic!("{}", raw)).clone();
    assert_eq!(confirm["type"], "confirm");
    let approve = json!({"run_id": confirm["run_id"], "decisions": {"c9": true},
                         "conversation_id": f[0]["conversation_id"]});
    let (_, f, _) = h.chat("/agent/api/chat/confirm", approve).await;
    let used = f.iter().find(|x| x["type"] == "usage").unwrap();
    assert_eq!(used["input_tokens"], 100, "only what this part asked");
    let week = data(&h, "/agent/api/usage/week").await;
    let you = &week["sources"][0];
    assert_eq!((&you["tokens"], &you["runs"]), (&json!(220), &json!(1)));
    assert_eq!(week["sources"].as_array().unwrap().len(), 4, "none unknown");
}

#[tokio::test]
async fn a_week_out_of_range_and_an_unreadable_ledger_say_why() {
    let h = harness(vec![]).await;
    for asked in ["-1", "53", "one", "1.5", ""] {
        let path = format!("/agent/api/usage/week?weeks_ago={}", asked);
        let (s, v) = h.json("GET", &path, None).await;
        assert_eq!(s, StatusCode::BAD_REQUEST, "{}", asked);
        assert_eq!(
            v["message"],
            "Choose a week from 0 (this week) to 52 (weeks ago)."
        );
    }
    drop_ledger(&h);
    for (path, why) in [
        ("/agent/api/usage", "Could not read the agent usage"),
        ("/agent/api/usage/week", report::UNREADABLE),
    ] {
        let (s, v) = h.json("GET", path, None).await;
        assert_eq!(s, StatusCode::INTERNAL_SERVER_ERROR);
        assert_eq!(v["message"], why);
    }
}

fn drop_ledger(h: &Harness) {
    let conn = h.ctx().sqlite.conn().unwrap();
    conn.execute_batch("DROP TABLE ag_usage").unwrap();
}

/// The web's `test_agent_show_usage_setting.py` and the limit's setting.
#[tokio::test]
async fn usage_is_hidden_and_unlimited_until_the_trader_says_so() {
    let h = harness(vec![]).await;
    let shipped = data(&h, "/agent/api/settings").await;
    assert_eq!(shipped["show_usage"], false);
    assert_eq!(shipped["monthly_spend_limit_usd"], "0");
    let (_, v) = set(
        &h,
        json!({"show_usage": true, "monthly_spend_limit_usd": "12.345"}),
    )
    .await;
    assert_eq!(v["data"]["show_usage"], true);
    assert_eq!(v["data"]["monthly_spend_limit_usd"], "12.35");
    let (s, v) = set(&h, json!({"monthly_spend_limit_usd": "-1"})).await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    assert!(
        v["message"].as_str().unwrap().contains("at least 0"),
        "{}",
        v
    );
}

#[tokio::test]
async fn a_question_at_the_limit_is_refused_before_anything_is_stored() {
    let h = harness(vec![]).await;
    limit(&h, "10").await;
    spent(&h, 6.0);
    spent(&h, 4.0);
    let ask = json!({"message": "How is SBIN?"});
    let (s, v) = h.json("POST", CHAT, Some(ask)).await;
    assert_eq!(s, StatusCode::CONFLICT);
    assert_eq!(v["kind"], "config");
    let next = ledger::month_start(h.ctx().now()) + chrono::Duration::days(32);
    let resets = next.format("%B");
    assert_eq!(
        v["message"],
        format!(
            "This month's API model spend, $10.00, has reached your $10.00 monthly limit. Raise the limit in Agent settings, or ask with a ChatGPT plan model. The limit resets on 1 {}.",
            resets
        )
    );
    assert_eq!((h.fake.sent().len(), chats(&h)), (0, 0));
}

#[tokio::test]
async fn a_question_near_the_limit_is_answered_after_one_warning_a_month() {
    let said = || Reply::Text(vec!["Up 1%."]);
    let h = harness(vec![said(), said(), said()]).await;
    limit(&h, "5").await;
    spent(&h, 3.9);
    let ask = || h.chat(CHAT, json!({"message": "How is SBIN?"}));
    assert_eq!(ask().await.1[0]["type"], "start", "under 80%");
    spent(&h, 0.6);
    let (_, f, _) = ask().await;
    assert_eq!(
        f[0],
        json!({"type": "notice", "level": "warning", "message": "This month's API model spend is $4.50 of your $5.00 monthly limit. New messages to API models stop at the limit."})
    );
    assert_eq!(types(&f[1..]), ["start", "token", "usage", "done"]);
    assert_eq!(ask().await.1[0]["type"], "start", "told once");
}

/// A ChatGPT plan's model answers past the limit, and what it used does not
/// count toward it; nor does last month's spend.
#[tokio::test]
async fn only_this_months_money_counts_toward_the_limit() {
    let said = || Reply::Text(vec!["Up 1%."]);
    let h = harness(vec![said(), said()]).await;
    limit(&h, "10").await;
    booked(&h, plan(90_000_000, 0), h.ctx().now());
    let before = ledger::month_start(h.ctx().now()) - chrono::Duration::seconds(1);
    booked(&h, metered(Some(25.0)), before);
    let ask = || h.chat(CHAT, json!({"message": "How is SBIN?"}));
    assert_eq!(ask().await.0, StatusCode::OK);
    spent(&h, 25.0);
    let mut on_plan = fake_model(&h.fake.endpoint(), genai::adapter::AdapterKind::OpenAI);
    on_plan.pricing = Pricing::Subscription;
    h.ctx().agent.set_resolver(Arc::new(FakeResolver(on_plan)));
    assert_eq!(ask().await.0, StatusCode::OK);
}

/// With a limit set and no way to read what was spent, a question is
/// refused rather than guessed about; with none, the ledger is not read.
#[tokio::test]
async fn an_unreadable_ledger_refuses_only_when_there_is_a_limit() {
    let h = harness(vec![Reply::Text(vec!["Up 1%."])]).await;
    drop_ledger(&h);
    let (s, f, raw) = h.chat(CHAT, json!({"message": "How is SBIN?"})).await;
    assert_eq!(s, StatusCode::OK, "{}", raw);
    // The answer is whole though its usage could not be booked.
    assert_eq!(types(&f), ["start", "token", "usage", "done"]);
    limit(&h, "10").await;
    let ask = json!({"message": "And INFY?"});
    let (s, v) = h.json("POST", CHAT, Some(ask)).await;
    assert_eq!(s, StatusCode::CONFLICT);
    assert_eq!(v["message"], spend_cap::UNREADABLE);
}

/// An order the trader approves is finished past the limit: the run was
/// started before it.
#[tokio::test]
async fn an_approval_is_taken_up_past_the_limit() {
    let order = Reply::Calls(vec![("c9", "place_order", r#"{"symbol":"SBIN"}"#.into())]);
    let h = harness(vec![order, Reply::Text(vec!["Placed."])]).await;
    h.ctx().agent.set_toolkits(TEST_TOOLKITS);
    limit(&h, "10").await;
    let (_, f, _) = h.chat(CHAT, json!({"message": "Buy SBIN"})).await;
    spent(&h, 10.0);
    let approve = json!({"run_id": f.last().unwrap()["run_id"], "decisions": {"c9": true},
                         "conversation_id": f[0]["conversation_id"]});
    let (s, _, raw) = h.chat("/agent/api/chat/confirm", approve).await;
    assert_eq!(s, StatusCode::OK, "{}", raw);
}
