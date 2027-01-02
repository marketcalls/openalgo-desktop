//! The question of a report that was sent to the trader's Telegram (the web's
//! `TestAReportsQuestion` in `test/test_agent_chat_apps.py`): the next message
//! from there answers it, in the chat the report is in.

use super::bridge::a_bot;
use super::telegram_kit::{Telegram, ANOTHER_BOT, STRANGER, TRADER};
use super::whatsapp_kit::WhatsApp;
use crate::agent::also_send::deliver::{deliver, Asks, Keeper, Outgoing};
use crate::agent::also_send::SetWith;
use crate::agent::chat::tests::unattended::Trades;
use crate::agent::chat::tests::Harness;
use crate::agent::chat_apps::questions::{ANSWER_HERE, NOT_OPEN, SEVERAL};
use crate::agent::inbox::store::{self as items, Kind, NewItem};
use crate::agent::testing::Reply;
use crate::agent::unattended::clock::look;
use crate::messaging::channels::ChannelName;
use crate::messaging::telegram::db;
use crate::state::AppState;
use async_trait::async_trait;
use axum::http::StatusCode;
use chrono::Duration;
use serde_json::{json, Value};
use std::sync::Arc;

const NAME: &str = "run-7";
/// A row whose question is still on its way to the Inbox.
const ON_ITS_WAY: i64 = 8;

struct Reports;

#[async_trait]
impl Keeper for Reports {
    async fn sent(&self, _: &Arc<AppState>, _: i64, _: ChannelName, _: &str) {}

    async fn question_comes(&self, _: &Arc<AppState>, row: i64) -> bool {
        row == ON_ITS_WAY
    }
}

fn says(text: &'static str) -> Reply {
    Reply::Text(vec![text])
}

/// `account` gets the trader's alerts in Telegram.
fn linked(t: &Telegram, account: i64) {
    let ctx = t.h.ctx();
    let link = db::Link {
        telegram_id: account,
        username: "trader",
        api_key: None,
        host_url: None,
        first_name: "Asha",
        last_name: "",
        telegram_username: "trader",
        broker: "",
    };
    let conn = ctx.sqlite.conn().unwrap();
    db::create_or_update_user(&conn, &ctx.security, &link, ctx.now()).unwrap();
}

async fn paired(script: Vec<Reply>) -> Telegram {
    let t = Telegram::new(script).await;
    t.pair().await;
    linked(&t, TRADER);
    t.h.ctx().agent.set_policy(Arc::new(Trades));
    t
}

/// A chat with `bot` and the question of a report in it.
fn a_question(h: &Harness, bot: Option<i64>, trading: bool) -> i64 {
    a_question_named(h, NAME, bot, trading)
}

fn a_question_named(h: &Harness, name: &str, bot: Option<i64>, trading: bool) -> i64 {
    let ctx = h.ctx();
    let conn = ctx.sqlite.conn().unwrap();
    let chat = conn
        .query_row(
            "INSERT INTO ag_conversation (user_id, title, surface, bot_id, created_at, updated_at)
             VALUES ('trader', 'Reports', 'chat', ?1, '2026-10-02 10:00:00', '2026-10-02 10:00:00')
             RETURNING id",
            [bot],
            |r| r.get(0),
        )
        .unwrap();
    let item = NewItem {
        conversation: Some(chat),
        bot_id: bot,
        request_id: Some(name.into()),
        card: Some(json!({"trading": trading, "surface": "chat"})),
        ..NewItem::new(
            "trader",
            Kind::Question,
            "routine",
            "Morning",
            "Shall I look on?",
        )
    };
    items::open(&conn, &item, ctx.now()).unwrap();
    chat
}

fn report(to: &str, row: i64) -> Outgoing {
    report_of(to, row, NAME, None)
}

/// A report of `bot` that asks the question `name`.
fn report_of(to: &str, row: i64, name: &str, bot: Option<i64>) -> Outgoing {
    Outgoing {
        heading: "Morning".into(),
        text: "NIFTY is flat. Shall I look on?".into(),
        to: SetWith::read(&json!({"send_to": [to]}).to_string()).to,
        keeper: &Reports,
        row,
        question: Some(Asks {
            item: name.into(),
            bot,
            subject: "Morning".into(),
            question: "Shall I look on?".into(),
        }),
    }
}

/// The report is sent; what Telegram got.
async fn sent(t: &Telegram, row: i64) -> String {
    sends(t, report("telegram", row)).await
}

async fn sends(t: &Telegram, report: Outgoing) -> String {
    let before = t.fake.texts().len();
    deliver(t.h.ctx(), report).await;
    let text = t.fake.told(before + 1).await.swap_remove(before);
    // It is held once Telegram has answered.
    tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    text
}

/// The chat the trader's words are in.
fn chat_with(h: &Harness, words: &str) -> Option<i64> {
    let conn = h.ctx().sqlite.conn().unwrap();
    conn.query_row(
        "SELECT conversation_id FROM ag_message WHERE role = 'user' AND content = ?1",
        [words],
        |r| r.get(0),
    )
    .ok()
}

fn outcome(h: &Harness) -> Option<String> {
    let conn = h.ctx().sqlite.conn().unwrap();
    let sql = "SELECT outcome FROM ag_inbox WHERE request_id = ?1";
    conn.query_row(sql, [NAME], |r| r.get(0)).unwrap()
}

fn offered_orders(t: &Telegram, request: usize) -> bool {
    let tools = t.h.fake.sent()[request]["tools"].clone();
    let tools = tools.as_array().cloned().unwrap_or_default();
    let name = |tool: &Value| tool["function"]["name"] == "place_order";
    tools.iter().any(name)
}

#[tokio::test]
async fn the_next_message_answers_it_in_the_reports_chat() {
    let t = paired(vec![says("Looking on."), says("Hello.")]).await;
    let chat = a_question(&t.h, None, false);
    let text = sent(&t, 7).await;
    assert!(text.ends_with(ANSWER_HERE), "{}", text);
    t.says("Yes, look on").await;
    assert_eq!(t.fake.told(3).await[2], "Looking on.");
    t.settled().await;
    assert_eq!(chat_with(&t.h, "Yes, look on"), Some(chat));
    assert_eq!(outcome(&t.h).as_deref(), Some("Answered."));

    // It was answered once: the next one is a message like any other.
    t.says("Good morning").await;
    assert_eq!(t.fake.told(4).await[3], "Hello.");
    assert_ne!(chat_with(&t.h, "Good morning").unwrap(), chat);
}

/// The answer trades only where the app and the report's run both may.
#[tokio::test]
async fn it_is_offered_orders_where_both_may_trade() {
    for (app, report) in [(true, true), (true, false), (false, true)] {
        let t = paired(vec![says("Fine.")]).await;
        a_question(&t.h, None, report);
        t.switch(json!({"trading": app})).await;
        sent(&t, 7).await;
        t.says("Yes").await;
        t.fake.told(3).await;
        t.settled().await;
        assert_eq!(offered_orders(&t, 0), app && report, "{} {}", app, report);
    }
}

/// Anything that changed since, and the next message is not its answer.
#[tokio::test]
async fn it_waits_for_the_account_the_pairing_and_the_bot_it_was_sent_to() {
    let later = async |t: &Telegram| t.h.t.clock.advance(Duration::minutes(30));
    not_answered_after(later).await;
    let paused = async |t: &Telegram| {
        t.switch(json!({"enabled": false})).await;
        t.switch(json!({"enabled": true})).await;
    };
    not_answered_after(paused).await;
    not_answered_after(async |t| t.pair().await).await;
    let forgotten = async |t: &Telegram| t.h.ctx().agent.chat_apps().forget();
    not_answered_after(forgotten).await;
    let another_bot = async |t: &Telegram| {
        a_bot(&t.h, "Scout");
        let now = t.told("/bot 2").await;
        assert!(now.starts_with("Now talking to Scout."), "{}", now);
    };
    not_answered_after(another_bot).await;
}

async fn not_answered_after(change: impl AsyncFn(&Telegram)) {
    let t = paired(vec![says("Hello.")]).await;
    let chat = a_question(&t.h, None, false);
    sent(&t, 7).await;
    change(&t).await;
    t.says("Yes, look on").await;
    t.settled().await;
    let asked = chat_with(&t.h, "Yes, look on");
    assert!(asked.is_some_and(|there| there != chat), "{:?}", asked);
    assert_eq!(outcome(&t.h), None, "it waits in OpenAlgo");
}

/// A report of a bot this app does not talk to: a message here is not for it.
#[tokio::test]
async fn a_report_of_a_bot_that_is_not_talked_to_here_asks_nobody() {
    let t = paired(vec![says("Hello.")]).await;
    let scout = a_bot(&t.h, "Scout");
    let chat = a_question(&t.h, Some(scout), false);
    let text = sends(&t, report_of("telegram", 7, NAME, Some(scout))).await;
    assert!(!text.contains(ANSWER_HERE), "{}", text);
    t.says("Yes, look on").await;
    t.settled().await;
    assert_ne!(chat_with(&t.h, "Yes, look on").unwrap(), chat);
    assert_eq!(outcome(&t.h), None);
}

/// While two wait, nobody can tell which one the trader means: neither is
/// answered, and they are told once.
#[tokio::test]
async fn a_message_answers_neither_of_two_reports() {
    let t = paired(vec![says("Hello.")]).await;
    let chats = [
        a_question(&t.h, None, false),
        a_question_named(&t.h, "run-9", None, false),
    ];
    sent(&t, 7).await;
    sends(&t, report_of("telegram", 9, "run-9", None)).await;
    t.says("Yes").await;
    assert_eq!(t.fake.told(4).await[3], SEVERAL);
    assert!(t.h.fake.sent().is_empty());
    assert_eq!(chat_with(&t.h, "Yes"), None, "it is used for nothing");

    t.says("Good morning").await;
    assert_eq!(t.fake.told(5).await[4], "Hello.");
    let chat = chat_with(&t.h, "Good morning").unwrap();
    assert!(!chats.contains(&chat));
    assert_eq!(outcome(&t.h), None, "both wait in the Inbox");
}

/// One that was answered in OpenAlgo waits no more, so the other is the one.
#[tokio::test]
async fn a_message_answers_the_one_report_that_still_waits() {
    let t = paired(vec![says("Noted."), says("Looking on.")]).await;
    let chat = a_question(&t.h, None, false);
    a_question_named(&t.h, "run-9", None, false);
    sent(&t, 7).await;
    sends(&t, report_of("telegram", 9, "run-9", None)).await;
    let (_, inbox) = t.h.json("GET", "/agent/api/inbox", None).await;
    let path = format!("/agent/api/inbox/{}/answer", inbox["data"]["rows"][0]["id"]);
    let (s, v) = t.h.json("POST", &path, Some(json!({"text": "No"}))).await;
    assert_eq!(s, StatusCode::OK, "{}", v);
    t.settled().await;
    let newest = outcome(&t.h).is_none();
    t.says("Yes, look on").await;
    t.settled().await;
    assert!(newest, "the Inbox lists the newest first");
    assert_eq!(chat_with(&t.h, "Yes, look on"), Some(chat));
    assert_eq!(outcome(&t.h).as_deref(), Some("Answered."));
}

/// A whole automation: its run asks, the report is in Telegram before it is in
/// its chat, and the next message answers it once it is there.
#[tokio::test]
async fn an_automations_question_is_answered_from_telegram() {
    let asks = Reply::Text(vec!["SBIN broke out.\n", "NEEDS INPUT: Shall I look on?"]);
    let t = paired(vec![asks, says("Looking on.")]).await;
    let routine = json!({
        "name": "Open", "task": "Say how SBIN opened.",
        "schedule": "daily at 10:05", "options": {"send_to": ["telegram"]},
    });
    let of_the_bot = "/agent/api/bots/builtin/routines";
    let (s, v) = t.h.json("POST", of_the_bot, Some(routine)).await;
    assert_eq!(s, StatusCode::CREATED, "{}", v);
    let path = format!("/agent/api/routines/{}", v["data"]["id"]);
    let (s, v) =
        t.h.json("POST", &format!("{path}/run"), Some(json!({})))
            .await;
    assert_eq!(s, StatusCode::OK, "{}", v);
    let text = t.fake.told(2).await.swap_remove(1);
    assert!(text.contains("SBIN broke out."), "{}", text);
    assert!(text.ends_with(ANSWER_HERE), "{}", text);
    t.settled().await;

    t.says("Yes").await;
    assert_eq!(t.fake.told(3).await[2], NOT_OPEN);
    look(t.h.ctx()).await;
    t.says("Yes, look on").await;
    assert_eq!(t.fake.told(4).await[3], "Looking on.");
    t.settled().await;
    let (_, runs) = t.h.json("GET", &format!("{path}/runs"), None).await;
    let reported = runs["data"][0]["report_to"].as_i64();
    assert!(reported.is_some(), "{}", runs);
    assert_eq!(chat_with(&t.h, "Yes, look on"), reported);
}

/// An alert account that is not the paired one gets the report, and nobody is
/// asked there.
#[tokio::test]
async fn a_report_to_another_account_asks_nobody() {
    let t = Telegram::new(vec![says("Hello.")]).await;
    t.pair().await;
    linked(&t, STRANGER);
    let chat = a_question(&t.h, None, false);
    let text = sent(&t, 7).await;
    assert!(!text.contains(ANSWER_HERE), "{}", text);
    t.says("Yes, look on").await;
    t.settled().await;
    assert_ne!(chat_with(&t.h, "Yes, look on").unwrap(), chat);
    assert_eq!(outcome(&t.h), None);
}

/// A report that another bot brings asks nobody: this one's pairing is not
/// that one's.
#[tokio::test]
async fn a_report_by_another_bot_asks_nobody() {
    let t = paired(vec![]).await;
    a_question(&t.h, None, false);
    t.token_is(ANOTHER_BOT);
    let text = sent(&t, 7).await;
    assert!(!text.contains(ANSWER_HERE), "{}", text);
    t.says("Yes, look on").await;
    t.settled().await;
    assert_eq!(chat_with(&t.h, "Yes, look on"), None);
    assert_eq!(outcome(&t.h), None);
}

/// The web's `QUESTION_NOT_OPEN`.
#[tokio::test]
async fn a_report_that_waits_for_its_chat_is_answered_once_it_is_there() {
    let t = paired(vec![says("Looking on.")]).await;
    sent(&t, ON_ITS_WAY).await;
    t.says("Yes").await;
    assert_eq!(t.fake.told(3).await[2], NOT_OPEN);
    assert!(t.h.fake.sent().is_empty());
    let chat = a_question(&t.h, None, false);
    t.says("Yes, look on").await;
    t.settled().await;
    assert_eq!(chat_with(&t.h, "Yes, look on"), Some(chat));
}

/// An alert in WhatsApp goes to the trader's chat with themselves, which is
/// where a question is answered once it is turned on.
#[tokio::test]
async fn a_report_in_whatsapp_is_answered_there() {
    let w = WhatsApp::on(vec![says("I look on.")]).await;
    w.h.ctx().agent.set_policy(Arc::new(Trades));
    let chat = a_question(&w.h, None, false);
    deliver(w.h.ctx(), report("whatsapp", 7)).await;
    let got = w.phone.told(1).await;
    assert!(got[0].ends_with(ANSWER_HERE), "{}", got[0]);
    tokio::time::sleep(std::time::Duration::from_millis(100)).await;

    w.says("Yes, until ten").await;
    assert_eq!(w.phone.told(2).await[1], "I look on.");
    w.settled().await;
    assert_eq!(chat_with(&w.h, "Yes, until ten"), Some(chat));
    assert!(outcome(&w.h).is_some());
}

/// Not turned on, the chat with oneself is a notebook: nobody is asked there.
#[tokio::test]
async fn a_report_in_whatsapp_asks_nobody_while_it_is_off() {
    let w = WhatsApp::linked(vec![]).await;
    a_question(&w.h, None, false);
    deliver(w.h.ctx(), report("whatsapp", 7)).await;
    let got = w.phone.told(1).await;
    assert!(!got[0].contains(ANSWER_HERE), "{}", got[0]);
    w.says("Yes, until ten").await;
    w.settled().await;
    assert_eq!(chat_with(&w.h, "Yes, until ten"), None);
}
