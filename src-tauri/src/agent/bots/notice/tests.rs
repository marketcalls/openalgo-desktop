//! What a pass reads, what it keeps and when it runs at all (the web's
//! `test/test_agent_memory_notice.py`), and what ends it.

mod ends;
mod outside;
mod words;

use super::{after_turn, Chat};
use crate::agent::bots::memory::{self, State};
use crate::agent::bots::store::{self as bots, Owner};
use crate::agent::bots::tests::page::{said, say};
use crate::agent::bots::Bot;
use crate::agent::chat::tests::{harness, within, Harness};
use crate::agent::chat::Caller;
use crate::agent::contract::frames::{Billing, Usage};
use crate::agent::contract::tool::{Capabilities, Surface};
use crate::agent::conversations::store::{self as chats, NewConversation};
use crate::agent::testing::Reply;
use crate::agent::tools::testing;
use crate::agent::usage::ledger::{self, Booking, Origin, Source};
use crate::db::sqlite::migrations::run_migrations;
use axum::http::StatusCode;
use serde_json::{json, Value};

const USER: &str = "trader";
const SAID: [&str; 6] = [
    "I only trade NIFTY weekly options, never stocks.",
    "Keep your answers short, two lines at most.",
    "What is the NIFTY spot right now?",
    "Maybe I would try BANKNIFTY if it were cheaper.",
    "My broker is Zerodha.",
    "Ok thanks.",
];
const WEEKLIES: &str = "Trades only NIFTY weekly options";

fn uses_zerodha() -> Value {
    json!({"fact": "Uses Zerodha", "quote": "My broker is Zerodha", "until": ""})
}

fn trades_weeklies() -> Value {
    json!({"fact": WEEKLIES, "quote": SAID[0], "until": ""})
}

/// The model lists `items`, with a word before them.
fn lists(items: Value) -> Reply {
    said(Box::leak(
        format!("Here you go:\n{}", items).into_boxed_str(),
    ))
}

async fn set(h: &Harness, setting: Value) -> Value {
    let (s, v) = h.json("PUT", "/agent/api/settings", Some(setting)).await;
    assert_eq!(s, StatusCode::OK, "{}", v);
    v["data"].clone()
}

async fn switch(h: &Harness, on: bool) {
    let stored = set(h, json!({ "memory_notice": on })).await;
    assert_eq!(stored["memory_notice"], on);
}

async fn limit(h: &Harness, dollars: &str) {
    set(h, json!({ "monthly_spend_limit_usd": dollars })).await;
}

/// An app whose trader has switched noticing on.
async fn noticing(script: Vec<Reply>) -> Harness {
    let h = harness(script).await;
    switch(&h, true).await;
    h
}

fn made(h: &Harness, name: &str) -> i64 {
    let bot = Bot {
        name: name.into(),
        ..Bot::blank()
    };
    let conn = h.ctx().sqlite.conn().unwrap();
    let made = bots::insert(&conn, USER, bot, h.ctx().now()).unwrap();
    made.id.unwrap()
}

fn owner(bot: Option<i64>) -> Owner {
    Owner {
        user: USER.into(),
        bot,
    }
}

fn write(h: &Harness, chat: i64, role: &str, text: &str) {
    let conn = h.ctx().sqlite.conn().unwrap();
    chats::add_message(&conn, chat, role, text, None, None, h.ctx().now())
        .unwrap()
        .expect("the chat is there");
}

/// Each of `messages` asked and answered.
fn says(h: &Harness, chat: i64, messages: &[&str]) {
    for text in messages {
        write(h, chat, "user", text);
        write(h, chat, "assistant", &format!("Reply to: {}", text));
    }
}

/// A chat with a bot, in which the trader has said `messages`.
fn chat_with(h: &Harness, bot: Option<i64>, messages: &[&str]) -> Chat {
    let new = NewConversation {
        user: USER.into(),
        title: Some("Morning plan".into()),
        surface: "chat".into(),
        bot_id: bot,
    };
    let opened = {
        let conn = h.ctx().sqlite.conn().unwrap();
        chats::insert_conversation(&conn, &new, h.ctx().now()).unwrap()
    };
    says(h, opened.id, messages);
    Chat {
        id: opened.id,
        owner: owner(bot),
        model_id: None,
        outside: Default::default(),
    }
}

fn caller(h: &Harness) -> Caller {
    Caller {
        user: USER.into(),
        session: h.browser_session().into(),
    }
}

/// What follows an answer in `chat`, to its end.
async fn pass(h: &Harness, chat: &Chat) {
    after_turn(h.ctx(), &caller(h), chat.clone()).await;
}

fn memory_of(h: &Harness, bot: Option<i64>) -> State {
    let conn = h.ctx().sqlite.conn().unwrap();
    memory::store::read(&conn, &owner(bot)).unwrap()
}

fn notes(h: &Harness) -> String {
    memory_of(h, None).notes
}

fn asked(h: &Harness) -> usize {
    h.fake.sent().len()
}

async fn journal(h: &Harness, list: &str) -> Value {
    let (s, v) = h.json("GET", "/agent/api/bots/builtin/journal", None).await;
    assert_eq!(s, StatusCode::OK, "{}", v);
    v["data"][list].clone()
}

#[tokio::test]
async fn it_keeps_proven_facts_marked_noticed_and_books_its_tokens() {
    let h = noticing(vec![lists(json!([
        trades_weeklies(),
        uses_zerodha(),
        {"fact": "Trades BANKNIFTY", "quote": "Reply to: Maybe I would try", "until": ""},
    ]))])
    .await;
    let chat = chat_with(&h, None, &SAID);
    pass(&h, &chat).await;
    assert_eq!(
        notes(&h).lines().collect::<Vec<_>>(),
        [
            "- 2026-10-09 \u{b7} from chat \"Morning plan\" (noticed) \u{b7} Trades only NIFTY weekly options",
            "- 2026-10-09 \u{b7} from chat \"Morning plan\" (noticed) \u{b7} Uses Zerodha",
        ]
    );
    let changes = {
        let conn = h.ctx().sqlite.conn().unwrap();
        memory::store::changes(&conn, &owner(None)).unwrap()
    };
    let told: Vec<&Value> = changes.iter().map(|c| &c["summary"]).collect();
    assert_eq!(
        told,
        [
            "Noticed: Uses Zerodha",
            "Noticed: Trades only NIFTY weekly options"
        ]
    );
    let sent = &h.fake.sent()[0];
    assert_eq!(sent["messages"][0]["content"], super::read::INSTRUCTIONS);
    let source = sent["messages"][1]["content"].as_str().unwrap();
    assert!(
        source.starts_with(&format!("TRADER: {}\nASSISTANT: Reply to:", SAID[0])),
        "{}",
        source
    );
    assert!(sent.get("tools").is_none(), "no tool is offered");
    let spend = journal(&h, "spend").await;
    assert_eq!(
        (&spend[0]["kind"], &spend[0]["calls"]),
        (&json!("memory"), &json!(1))
    );
    let calls = journal(&h, "calls").await;
    assert_eq!(
        (&calls[0]["tool"], &calls[0]["outcome"], &calls[0]["line"]),
        (&json!("noticing"), &json!("done"), &json!("kept=2"))
    );
    assert_eq!(calls[0]["paper"], Value::Null, "it reached no account");
}

#[tokio::test]
async fn it_waits_for_enough_new_messages_and_reads_each_once() {
    let h = noticing(vec![lists(json!([])), lists(json!([]))]).await;
    let chat = chat_with(&h, None, &SAID[..5]);
    pass(&h, &chat).await;
    assert_eq!(asked(&h), 0);

    write(&h, chat.id, "user", SAID[5]);
    pass(&h, &chat).await;
    pass(&h, &chat).await;
    assert_eq!(asked(&h), 1);

    let later = SAID.map(|text| format!("Later: {}", text));
    says(&h, chat.id, &later.each_ref().map(String::as_str));
    pass(&h, &chat).await;
    let sent = h.fake.sent();
    let source = sent[1]["messages"][1]["content"].as_str().unwrap();
    let lines: Vec<&str> = source.lines().collect();
    assert_eq!(lines[0], format!("TRADER: Later: {}", SAID[0]));
    assert!(!lines.contains(&format!("TRADER: {}", SAID[1]).as_str()));
}

#[tokio::test]
async fn it_writes_the_memory_of_the_chats_bot_and_no_others() {
    let h = noticing(vec![lists(json!([uses_zerodha()]))]).await;
    let (bot, other) = (made(&h, "Scalper"), made(&h, "Investor"));
    let chat = chat_with(&h, Some(bot), &SAID);
    pass(&h, &chat).await;
    assert!(memory_of(&h, Some(bot))
        .notes
        .ends_with("(noticed) \u{b7} Uses Zerodha"));
    assert_eq!(notes(&h), "");
    assert_eq!(memory_of(&h, Some(other)).notes, "");
}

#[tokio::test]
async fn a_fact_already_kept_or_forgotten_is_not_kept_again() {
    let h = noticing(vec![lists(json!([uses_zerodha(), trades_weeklies()]))]).await;
    let before = State {
        notes: "- 2026-10-01 \u{b7} Uses Zerodha".into(),
        forgotten: "weekly options".into(),
        ..State::default()
    };
    let change = memory::store::Change {
        actor: memory::store::Actor::Bot,
        summary: "s".into(),
        conversation_id: None,
    };
    {
        let conn = h.ctx().sqlite.conn().unwrap();
        memory::store::write(&conn, &owner(None), &before, &change, h.ctx().now()).unwrap();
    }
    pass(&h, &chat_with(&h, None, &SAID)).await;
    assert_eq!(asked(&h), 1);
    assert_eq!(notes(&h), before.notes);
    assert_eq!(journal(&h, "calls").await, json!([]));
}

/// SECURITY: a key in what the trader wrote reaches neither the model of a
/// pass nor the memory.
#[tokio::test]
async fn a_key_is_masked_before_it_is_read_and_before_it_is_kept() {
    let key = ["sk-", "a1b2c3d4e5f6", "a7b8c9d0e1f2"].concat();
    let fact = json!({"fact": format!("Uses the key {}", key), "quote": SAID[0]});
    let h = noticing(vec![lists(json!([fact]))]).await;
    let chat = chat_with(&h, None, &SAID);
    write(&h, chat.id, "user", &format!("My key is {}", key));
    pass(&h, &chat).await;
    assert!(!h.fake.sent()[0].to_string().contains(&key));
    let kept = notes(&h);
    assert!(kept.contains("Uses the key"), "{}", kept);
    assert!(!kept.contains(&key), "{}", kept);
}

/// The messages of a model that could not be reached are read after the next
/// answer; one that answered, with words or without, is not asked again.
#[tokio::test]
async fn only_a_model_that_did_not_answer_is_asked_again() {
    let h = noticing(vec![
        Reply::Fail(400, r#"{"error": {"message": "no"}}"#),
        said(""),
    ])
    .await;
    let chat = chat_with(&h, None, &SAID);
    pass(&h, &chat).await;
    pass(&h, &chat).await;
    assert_eq!(asked(&h), 2);
    pass(&h, &chat).await;
    assert_eq!(asked(&h), 2);
}

#[tokio::test]
async fn a_chats_model_that_is_gone_gives_way_to_the_default_one() {
    let h = noticing(vec![lists(json!([uses_zerodha()]))]).await;
    let chat = Chat {
        model_id: Some(99),
        ..chat_with(&h, None, &SAID)
    };
    pass(&h, &chat).await;
    assert!(notes(&h).ends_with("Uses Zerodha"));
}

/// A pass costs money, so it is held to the month's limit as an answer is.
#[tokio::test]
async fn it_asks_nothing_at_the_monthly_spend_limit() {
    let h = noticing(vec![lists(json!([uses_zerodha()]))]).await;
    let chat = chat_with(&h, None, &SAID);
    let spent = Booking {
        kind: ledger::TURN,
        conversation_id: chat.id,
        run_id: None,
        user: USER.into(),
        origin: Origin::Asked(Source::You),
        usage: Usage {
            input_tokens: 1,
            cost_usd: Some(1.0),
            billing: Billing::Metered,
            ..Usage::default()
        },
    };
    {
        let conn = h.ctx().sqlite.conn().unwrap();
        assert!(ledger::book(&conn, &spent, h.ctx().now()).unwrap());
    }
    limit(&h, "1").await;
    pass(&h, &chat).await;
    assert_eq!(asked(&h), 0);
    limit(&h, "0").await;
    pass(&h, &chat).await;
    assert!(
        notes(&h).ends_with("Uses Zerodha"),
        "the messages are read then"
    );
}

#[tokio::test]
async fn nothing_is_asked_until_the_trader_switches_it_on() {
    let h = harness(vec![lists(json!([uses_zerodha()]))]).await;
    let (_, v) = h.json("GET", "/agent/api/settings", None).await;
    assert_eq!(v["data"]["memory_notice"], false);
    let chat = chat_with(&h, None, &SAID);
    pass(&h, &chat).await;
    assert_eq!(asked(&h), 0);
    switch(&h, true).await;
    pass(&h, &chat).await;
    assert!(notes(&h).ends_with("Uses Zerodha"));
}

/// The chats of an install from before: they gain a column, and nothing of
/// them has been read.
#[tokio::test]
async fn a_chat_from_before_is_read_once_noticing_is_on() {
    let h = noticing(vec![lists(json!([uses_zerodha()]))]).await;
    let chat = chat_with(&h, None, &SAID);
    {
        let conn = h.ctx().sqlite.conn().unwrap();
        conn.execute_batch(
            "ALTER TABLE ag_conversation DROP COLUMN noticed_through;
             DELETE FROM migrations WHERE name = '131_agent_noticed_through';",
        )
        .unwrap();
        run_migrations(&conn).unwrap();
        super::store::migrate(&conn).unwrap();
    }
    pass(&h, &chat).await;
    assert!(notes(&h).ends_with("Uses Zerodha"));
}

/// The web's `TestTheChatRoute`, and that the chat is free while a pass
/// runs: the next question does not wait for it.
#[tokio::test]
async fn it_follows_an_answer_and_holds_up_no_question() {
    let h = noticing(vec![said("Sure."), Reply::Hang, said("24,000.")]).await;
    let chat = chat_with(&h, None, &SAID[..5]);
    say(&h, Some(chat.id), SAID[5], json!([])).await;
    within("the pass to begin", h.fake.wait_for_requests(2)).await;
    assert_eq!(
        h.fake.sent()[1]["messages"][0]["content"],
        super::read::INSTRUCTIONS
    );
    let next = say(&h, Some(chat.id), "And now?", json!([])).await;
    assert!(next.iter().any(|f| f["delta"] == "24,000."), "{:?}", next);
    assert!(!h.ctx().agent.noticing().is_idle(), "still running");
}

/// A bot that keeps no memory hands its chat to no pass, and neither does a
/// spoken chat or the chart's.
#[tokio::test]
async fn only_a_chat_whose_bot_keeps_a_memory_is_read() {
    let h = noticing(vec![]).await;
    let chat = chat_with(&h, None, &SAID);
    let caps = Capabilities::default();
    let mut ctx = testing::ctx(h.ctx().clone(), Surface::Chat, caps);
    ctx.conversation_id = Some(chat.id);
    assert_eq!(Chat::of(&ctx, None).unwrap().id, chat.id);
    ctx.scope.toolkits = Some(["market".to_string()].into());
    assert!(Chat::of(&ctx, None).is_none());
    for surface in ["chart", "voice"] {
        let conn = h.ctx().sqlite.conn().unwrap();
        conn.execute("UPDATE ag_conversation SET surface = ?1", [surface])
            .unwrap();
        drop(conn);
        pass(&h, &chat).await;
    }
    assert_eq!(asked(&h), 0);
}
