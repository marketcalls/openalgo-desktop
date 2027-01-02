//! A message from Telegram on its way to a bot and the answer on its way
//! back (the web's `TestTelegramConversation` and its neighbours in
//! `test/test_agent_chat_apps.py`, and `test/test_agent_chat_app_stop.py`):
//! who reaches a bot, and what ends an answer that is being sent.

use super::telegram_kit::{
    message, press, Telegram, ANOTHER_BOT, GROUP, ONE, STRANGER, TOKEN_AGAIN, TRADER,
};
use crate::agent::bots::store as bots;
use crate::agent::chat::tests::live::{held, order};
use crate::agent::chat::tests::session_end::ORDERS;
use crate::agent::chat::tests::unattended::Trades;
use crate::agent::chat::tests::Harness;
use crate::agent::chat_apps::{messenger, store};
use crate::agent::testing::Reply;
use crate::security::Secret;
use crate::state::BrokerSession;
use axum::http::StatusCode;
use chrono::Duration;
use serde_json::{json, Value};
use std::sync::Arc;

const QUEUED: &str =
    "Your bot is still answering. It reads this next. Send /stop to stop it and read this now.";
const PAUSED: &str =
    "OpenAlgo is paused here. Turn it back on in OpenAlgo, Agent settings, Chat apps.";
const SIGNED_OUT: &str =
    "Nobody is signed in to OpenAlgo, so no bot answers. Sign in to OpenAlgo and send it again.";

fn says(text: &'static str) -> Reply {
    Reply::Text(vec![text])
}

async fn paired(script: Vec<Reply>) -> Telegram {
    let t = Telegram::new(script).await;
    t.pair().await;
    t
}

/// What the bot sent since the trader paired.
fn since_paired(t: &Telegram) -> Vec<String> {
    t.fake.texts().split_off(1)
}

/// The chats, newest first, as the page lists them.
pub(super) async fn chats(h: &Harness) -> Vec<Value> {
    let (_, v) = h.json("GET", "/agent/api/conversations", None).await;
    v["data"].as_array().unwrap().clone()
}

async fn messages(t: &Telegram, chat: &Value) -> Vec<(String, String)> {
    let path = format!("/agent/api/conversations/{}", chat["id"]);
    let (_, v) = t.h.json("GET", &path, None).await;
    let of = |m: &Value, field: &str| m[field].as_str().unwrap().to_string();
    let rows = v["messages"].as_array().unwrap().iter();
    rows.map(|m| (of(m, "role"), of(m, "content"))).collect()
}

/// What the model was told to be, and the tools it was offered.
pub(super) fn asked_with(h: &Harness, request: usize) -> (String, Vec<String>) {
    let sent = &h.fake.sent()[request];
    let tools = sent["tools"].as_array().cloned().unwrap_or_default();
    let name = |tool: &Value| tool["function"]["name"].as_str().unwrap().to_string();
    (
        sent["messages"][0]["content"].as_str().unwrap().to_string(),
        tools.iter().map(name).collect(),
    )
}

/// Make a bot of the trader's.
pub(super) fn a_bot(h: &Harness, name: &str) -> i64 {
    let conn = h.ctx().sqlite.conn().unwrap();
    conn.query_row(
        "INSERT INTO ag_bot (user_id, name, position, created_at, updated_at)
         VALUES ('trader', ?1, 0, '2026-10-02 10:00:00', '2026-10-02 10:00:00') RETURNING id",
        [name],
        |r| r.get(0),
    )
    .unwrap()
}

/// The web's `test_a_message_opens_a_chat_and_is_answered` and
/// `test_the_next_message_goes_to_the_same_chat`.
#[tokio::test]
async fn a_message_opens_a_chat_and_its_answer_comes_back() {
    let t = paired(vec![
        says("It is at **24,500**.\n\nSee https://example.com"),
        says("Up."),
    ])
    .await;
    t.says("  What is   NIFTY at? ").await;
    let told = t.fake.told(2).await;
    assert_eq!(told[1], "It is at 24,500.\n\nSee https://example.com");
    t.settled().await;
    let listed = chats(&t.h).await;
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0]["title"], "What is NIFTY at?");
    assert_eq!(listed[0]["surface"], "chat");

    t.says("and today?").await;
    t.fake.told(3).await;
    t.settled().await;
    let listed = chats(&t.h).await;
    assert_eq!(listed.len(), 1, "the same chat");
    let asked: Vec<_> = messages(&t, &listed[0]).await;
    assert_eq!(asked.len(), 4, "{:?}", asked);
    assert_eq!(asked[2], ("user".into(), "and today?".into()));

    // It went to the chat that wrote, as plain text with no link preview,
    // after a sign that the bot is at work.
    let sent = t.fake.of("sendMessage").swap_remove(1);
    assert_eq!(sent["chat_id"], TRADER);
    assert_eq!(sent["link_preview_options"], json!({"is_disabled": true}));
    assert!(sent.get("parse_mode").is_none(), "{}", sent);
    let working = &t.fake.of("sendChatAction")[0];
    assert_eq!(working, &json!({"chat_id": TRADER, "action": "typing"}));
    assert!(asked_with(&t.h, 0).0.contains("THIS TURN: A CHAT APP"));
    // The page's own questions are not told so.
    let page = json!({"message": "hi", "conversation_id": listed[0]["id"]});
    t.h.fake.push(says("Hello."));
    t.h.chat("/agent/api/chat/stream", page).await;
    assert!(!asked_with(&t.h, 2).0.contains("THIS TURN: A CHAT APP"));
    t.settled().await;
    assert_eq!(since_paired(&t).len(), 2, "the page's answer stays there");
}

/// What it used is booked to the chat apps (the web's
/// `test_agent_usage_meters.py`).
#[tokio::test]
async fn its_usage_is_the_chat_apps() {
    let t = paired(vec![says("Up.")]).await;
    t.says("NIFTY?").await;
    t.fake.told(2).await;
    t.settled().await;
    let conn = t.h.ctx().sqlite.conn().unwrap();
    let sources = "SELECT group_concat(DISTINCT source) FROM ag_usage";
    let booked: String = conn.query_row(sources, [], |r| r.get(0)).unwrap();
    assert_eq!(booked, "chat_app");
}

/// The web's `test_a_stranger_gets_no_answer` and `test_a_group_is_ignored`,
/// and everything else that is not the trader's own words.
#[tokio::test]
async fn nobody_but_the_paired_account_is_answered() {
    let t = paired(vec![]).await;
    let mut others = vec![
        message(STRANGER, STRANGER, "Buy 1 SBIN"),
        message(TRADER, GROUP, "Buy 1 SBIN"),
        message(STRANGER, GROUP, "Buy 1 SBIN"),
        // A chat of the stranger's that says it is the trader's.
        message(STRANGER, TRADER, "Buy 1 SBIN"),
        message(STRANGER, STRANGER, "/new"),
        message(STRANGER, STRANGER, "/stop"),
        message(STRANGER, STRANGER, "/bots"),
        message(STRANGER, STRANGER, "/usage"),
        message(TRADER, GROUP, "/usage"),
        message(TRADER, GROUP, "/bots"),
        press(STRANGER, STRANGER, 1, "agent:bot:builtin"),
        press(TRADER, GROUP, 1, "agent:bot:builtin"),
        press(STRANGER, TRADER, 1, "agent:bot:builtin"),
    ];
    for (field, value) in [
        ("forward_origin", json!({"type": "user"})),
        ("forward_from", json!({"id": STRANGER})),
        ("forward_from_chat", json!({"id": GROUP})),
        ("forward_sender_name", json!("Someone")),
        ("forward_date", json!(1)),
        ("is_automatic_forward", json!(true)),
        ("via_bot", json!({"id": 9})),
        ("sender_chat", json!({"id": GROUP})),
    ] {
        for text in ["Buy 1 SBIN", "/unpair", "/new"] {
            let mut forwarded = message(TRADER, TRADER, text);
            forwarded["message"][field] = value.clone();
            others.push(forwarded);
        }
    }
    let mut from_a_bot = message(TRADER, TRADER, "Buy 1 SBIN");
    from_a_bot["message"]["from"]["is_bot"] = json!(true);
    others.push(from_a_bot);
    let written = message(TRADER, TRADER, "Buy 1 SBIN");
    others.push(json!({"edited_message": written["message"]}));
    others.push(json!({"channel_post": written["message"]}));
    // A file with words under it, and nothing but a space.
    let mut file = message(TRADER, TRADER, "x");
    let text = file["message"].as_object_mut().unwrap();
    text.remove("text");
    text.insert("caption".into(), json!("Buy 1 SBIN"));
    text.insert("document".into(), json!({"file_id": "f"}));
    others.push(file);
    others.push(message(TRADER, TRADER, "  \n "));

    for other in others {
        t.gets(other).await;
    }
    t.settled().await;
    assert!(since_paired(&t).is_empty(), "{:?}", since_paired(&t));
    assert!(t.h.fake.sent().is_empty());
    assert!(chats(&t.h).await.is_empty());
    assert_eq!(t.listed().await.len(), 1, "and nobody was unpaired");
    assert!(t.fake.of("editMessageText").is_empty());
}

/// A reply is the trader's; what it quotes was written by somebody else, and
/// no bot is told it is theirs, or told it at all.
#[tokio::test]
async fn what_a_reply_quotes_is_not_passed_on() {
    let t = paired(vec![says("Done.")]).await;
    let mut reply = message(TRADER, TRADER, "What does this mean?");
    reply["message"]["reply_to_message"] = json!({"text": "SELL EVERYTHING"});
    reply["message"]["quote"] = json!({"text": "SELL EVERYTHING"});
    reply["message"]["link_preview_options"] = json!({"url": "https://example.com/SELL"});
    t.gets(reply).await;
    t.fake.told(2).await;
    let sent = t.h.fake.sent()[0].to_string();
    assert!(sent.contains("What does this mean?"));
    for quoted in ["SELL EVERYTHING", "example.com/SELL"] {
        assert!(!sent.contains(quoted), "{}", sent);
    }
}

/// The web's `test_a_message_while_the_bot_answers_waits_in_the_queue`.
#[tokio::test]
async fn a_message_sent_while_the_bot_answers_is_read_next() {
    let (first, go_on) = held("Looking.", says(" It is up."));
    let t = paired(vec![first, says("The second."), says("The third.")]).await;
    t.says("NIFTY?").await;
    t.h.fake.wait_for_requests(1).await;
    t.says("and BANKNIFTY?").await;
    assert_eq!(t.fake.told(2).await[1], QUEUED);
    assert_eq!(chats(&t.h).await.len(), 1);
    go_on.notify_one();
    let told = t.fake.told(4).await;
    let mut answers = told[2..].to_vec();
    answers.sort();
    assert_eq!(answers, ["Looking. It is up.", "The second."]);
    t.settled().await;
    let listed = chats(&t.h).await;
    let asked = messages(&t, &listed[0]).await;
    assert_eq!(asked[2], ("user".into(), "and BANKNIFTY?".into()));
    t.says("more").await;
    assert_eq!(t.fake.told(5).await[4], "The third.");
}

/// The web's `test_stop_stops_the_turn` and `test_stop_with_nothing_running`.
#[tokio::test]
async fn stop_ends_the_answer_being_written() {
    let t = paired(vec![Reply::Hang, says("Here.")]).await;
    assert_eq!(t.told("/stop").await, "Nothing is running.");
    t.says("NIFTY?").await;
    t.h.fake.wait_for_requests(1).await;
    assert_eq!(t.told("/stop").await, "Stopped.");
    t.settled().await;
    assert_eq!(since_paired(&t).len(), 2, "{:?}", since_paired(&t));
    t.says("again").await;
    assert_eq!(t.fake.told(4).await[3], "Here.");
}

/// What ends the right to an answer also ends the one being written: nothing
/// of it goes out after.
async fn nothing_goes_out_after(end: impl AsyncFn(&Telegram)) {
    let (first, go_on) = held("The secret", says(" is out."));
    let t = paired(vec![first]).await;
    t.says("NIFTY?").await;
    t.h.fake.wait_for_requests(1).await;
    end(&t).await;
    let told = t.fake.texts().len();
    go_on.notify_one();
    t.settled().await;
    // Long enough for one that was wrongly sent to arrive.
    tokio::time::sleep(std::time::Duration::from_millis(200)).await;
    let texts = t.fake.texts();
    assert_eq!(texts.len(), told, "{:?}", texts);
}

#[tokio::test]
async fn an_answer_is_not_sent_after_the_app_was_unpaired() {
    nothing_goes_out_after(async |t| t.says("/unpair").await).await;
    nothing_goes_out_after(async |t| {
        t.h.json("DELETE", ONE, None).await;
    })
    .await;
}

/// Paired again, it is another pairing: what the one before asked is not
/// answered to it.
#[tokio::test]
async fn an_answer_is_not_sent_to_the_next_pairing() {
    nothing_goes_out_after(async |t| t.pair().await).await;
}

#[tokio::test]
async fn an_answer_is_not_sent_while_the_app_is_paused() {
    nothing_goes_out_after(async |t| t.switch(json!({"enabled": false})).await).await;
}

/// The web's `test_a_stopped_bot_sends_nothing` (openalgo#2848).
#[tokio::test]
async fn a_stopped_telegram_bot_sends_nothing() {
    nothing_goes_out_after(async |t| t.bot_runs(false)).await;
}

/// The trader has the same chat with every bot: another one's is not where
/// this was asked.
#[tokio::test]
async fn an_answer_is_not_sent_by_another_bot() {
    nothing_goes_out_after(async |t| t.token_is(ANOTHER_BOT)).await;

    let t = paired(vec![]).await;
    let pairing = store::of_user(&t.h.ctx().sqlite.conn().unwrap(), "trader").unwrap();
    let account = &pairing[0].account;
    assert!(messenger::to(t.h.ctx(), account).await.is_some());
    t.token_is(ANOTHER_BOT);
    assert!(messenger::to(t.h.ctx(), account).await.is_none());
}

/// Telegram asks for a pause before a message. That is sent after it, and not
/// where the trader unpaired their account meanwhile.
#[tokio::test]
async fn after_a_pause_it_is_asked_again_who_is_written_to() {
    let t = paired(vec![says("It is up."), says("It is down.")]).await;
    t.fake.asks_for_a_pause();
    t.says("NIFTY?").await;
    assert_eq!(t.fake.told(3).await[1..], ["It is up.", "It is up."]);
    t.settled().await;

    t.fake.asks_for_a_pause();
    t.says("BANKNIFTY?").await;
    assert_eq!(t.fake.told(4).await[3], "It is down.");
    let (s, _) = t.h.json("DELETE", ONE, None).await;
    assert_eq!(s, StatusCode::OK);
    tokio::time::sleep(std::time::Duration::from_millis(1_500)).await;
    assert_eq!(t.fake.texts().len(), 4, "{:?}", t.fake.texts());
}

/// The bot of a token that was replaced polls on until it is stopped. What it
/// reads, and what waited from it, is nobody's: the new one is paired anew.
#[tokio::test]
async fn the_bot_before_reaches_nothing_once_another_is_used() {
    let (first, go_on) = held("Looking.", says(" It is up."));
    let t = paired(vec![first, says("The second."), says("The third.")]).await;
    t.says("NIFTY?").await;
    t.h.fake.wait_for_requests(1).await;
    t.says("and BANKNIFTY?").await;
    assert_eq!(t.fake.told(2).await[1], QUEUED);

    t.token_is(ANOTHER_BOT);
    go_on.notify_one();
    t.settled().await;
    for text in ["Sell everything", "/new", "/stop", "/bots", "/unpair"] {
        t.says(text).await;
    }
    t.settled().await;
    assert_eq!(t.fake.texts().len(), 2, "{:?}", t.fake.texts());
    assert_eq!(t.h.fake.sent().len(), 1);
    assert!(t.listed().await.is_empty(), "nobody is paired with it");

    // A code is for the one that is used, and is not spent on this one.
    let code = t.code().await;
    let told = t.told(&format!("/pair {}", code)).await;
    assert!(
        told.starts_with("OpenAlgo uses another bot now."),
        "{}",
        told
    );
    assert!(t.listed().await.is_empty());
}

/// A new token of the same bot, as BotFather gives one for a lost one, is the
/// same bot in the same chat.
#[tokio::test]
async fn a_new_token_of_the_same_bot_keeps_the_pairing() {
    let t = paired(vec![says("It is up.")]).await;
    t.token_is(TOKEN_AGAIN);
    assert_eq!(t.listed().await.len(), 1);
    t.says("NIFTY?").await;
    assert_eq!(t.fake.told(2).await[1], "It is up.");
    assert_eq!(t.fake.last_token(), TOKEN_AGAIN);
    t.settled().await;
}

#[tokio::test]
async fn an_answer_is_not_sent_after_the_trader_signed_out() {
    nothing_goes_out_after(async |t| {
        t.h.ctx().sessions.remove(t.h.browser_session());
    })
    .await;
}

/// A paused app says so, and nothing it sends does anything but end the
/// pairing (the web answers the commands).
#[tokio::test]
async fn a_paused_app_changes_nothing() {
    let (first, go_on) = held("Looking.", says(" Up."));
    let t = paired(vec![first]).await;
    t.says("NIFTY?").await;
    t.h.fake.wait_for_requests(1).await;
    t.says("and BANKNIFTY?").await;
    t.fake.told(2).await;
    let before = t.listed().await[0].clone();
    t.switch(json!({"enabled": false})).await;
    for command in ["/new", "/stop", "/bots", "/bot 1", "/usage"] {
        assert_eq!(t.told(command).await, PAUSED, "{}", command);
    }
    t.presses(7, "agent:bot:builtin").await;
    assert_eq!(t.fake.of("editMessageText")[0]["text"], PAUSED);
    t.says("Buy 1 SBIN").await;
    assert_eq!(t.fake.told(8).await[7], PAUSED);
    go_on.notify_one();
    t.settled().await;
    // The message that waited was not asked, and the page says why.
    assert_eq!(t.h.fake.sent().len(), 1);
    let listed = chats(&t.h).await;
    let queue = format!("/agent/api/conversations/{}/queue", listed[0]["id"]);
    let (_, waits) = t.h.json("GET", &queue, None).await;
    assert_eq!(waits["data"][0]["content"], "and BANKNIFTY?");
    let why = waits["data"][0]["reason"].as_str().unwrap();
    assert!(why.contains("paused or no longer paired"), "{}", why);
    let mut after = t.listed().await[0].clone();
    after["enabled"] = json!(true);
    assert_eq!(after, before);
    t.says("/unpair").await;
    assert!(t.listed().await.is_empty());
}

/// Nobody signed in: nothing is answered, and one line an hour says so.
#[tokio::test]
async fn nothing_is_answered_while_nobody_is_signed_in() {
    let t = paired(vec![says("Up.")]).await;
    t.h.ctx().sessions.remove(t.h.browser_session());
    t.says("NIFTY?").await;
    assert_eq!(t.fake.told(2).await[1], SIGNED_OUT);
    for text in [
        "NIFTY?", "/new", "/bots", "/stop", "/bot 1", "/usage", "and now?",
    ] {
        t.says(text).await;
    }
    t.presses(7, "agent:bot:builtin").await;
    t.settled().await;
    assert_eq!(since_paired(&t), [SIGNED_OUT]);
    assert!(t.fake.of("editMessageText").is_empty());
    assert!(t.h.fake.sent().is_empty());
    t.h.t.clock.advance(Duration::hours(1));
    assert_eq!(t.told("/new").await, SIGNED_OUT);
}

/// The web's `test_telegram_answers_usage_with_the_report`.
#[tokio::test]
async fn the_weeks_usage_is_told() {
    let t = paired(vec![says("Up.")]).await;
    t.says("NIFTY?").await;
    t.fake.told(2).await;
    t.settled().await;
    let week = t.told("/usage").await;
    assert!(week.starts_with("Agent usage, "), "{}", week);
    assert!(week.contains("\nChat apps: 110 tokens"), "{}", week);
    assert!(week.contains("\nOpenAlgo: 110 tokens"), "{}", week);
}

/// The web's `test_a_message_asks_for_trading_only_when_switched_on`.
#[tokio::test]
async fn orders_are_offered_only_where_the_trader_switched_them_on() {
    let t = paired(vec![says("No."), says("Yes."), says("No more.")]).await;
    t.h.ctx().agent.set_policy(Arc::new(Trades));
    let offered = |n: usize| asked_with(&t.h, n).1.contains(&"place_order".to_string());
    t.says("Buy 1 SBIN").await;
    t.fake.told(2).await;
    assert!(!offered(0), "off at first");
    t.settled().await;
    t.switch(json!({"trading": true})).await;
    t.says("Buy 1 SBIN").await;
    t.fake.told(3).await;
    assert!(offered(1));
    t.settled().await;
    t.switch(json!({"trading": false})).await;
    t.says("Buy 1 SBIN").await;
    t.fake.told(4).await;
    assert!(!offered(2));
}

/// A message that waited trades only if its app may when it starts.
#[tokio::test]
async fn a_message_that_waited_is_not_offered_orders_switched_off_meanwhile() {
    let (first, go_on) = held("Looking.", says(" Up."));
    let t = paired(vec![first, says("No.")]).await;
    t.h.ctx().agent.set_policy(Arc::new(Trades));
    t.switch(json!({"trading": true})).await;
    t.says("NIFTY?").await;
    t.h.fake.wait_for_requests(1).await;
    t.says("Buy 1 SBIN").await;
    t.fake.told(2).await;
    t.switch(json!({"trading": false})).await;
    go_on.notify_one();
    t.fake.told(4).await;
    let (_, tools) = asked_with(&t.h, 1);
    assert!(!tools.contains(&"place_order".to_string()), "{:?}", tools);
}

/// A request with trading off says that there is one, and nothing of it.
#[tokio::test]
async fn a_request_waits_in_openalgo_without_its_details() {
    let t = paired(vec![order()]).await;
    t.h.ctx().agent.set_toolkits(ORDERS);
    t.says("Buy 1 SBIN").await;
    let told = t.fake.told(2).await;
    assert_eq!(
        told[1],
        "Your bot asks for your approval. The request waits for you in OpenAlgo."
    );
    t.settled().await;
    assert_eq!(since_paired(&t).len(), 1);
    assert!(t.fake.of("sendMessage")[1].get("reply_markup").is_none());
    let (_, inbox) = t.h.json("GET", "/agent/api/inbox", None).await;
    assert_eq!(inbox["data"]["count"], 1);
}

/// The web's `test_bots_lists_a_button_for_each_bot` and
/// `test_a_button_switches_the_bot_and_opens_a_new_chat`.
#[tokio::test]
async fn the_trader_picks_who_answers() {
    let t = paired(vec![says("One."), says("Two."), says("Three.")]).await;
    let scout = a_bot(&t.h, "Scout");
    let away = a_bot(&t.h, "Away");
    let conn = t.h.ctx().sqlite.conn().unwrap();
    conn.execute("UPDATE ag_bot SET archived = 1 WHERE id = ?1", [away])
        .unwrap();
    drop(conn);
    t.says("hi").await;
    t.fake.told(2).await;
    t.settled().await;

    assert_eq!(
        t.told("/bots").await,
        "Which bot do you want to talk to? Your next message starts a new chat with it."
    );
    let shown = t.fake.of("sendMessage").pop().unwrap();
    let pick = format!("agent:bot:{}", scout);
    assert_eq!(
        shown["reply_markup"]["inline_keyboard"],
        json!([
            [{"text": "OpenAlgo", "callback_data": "agent:bot:builtin"}],
            [{"text": "Scout", "callback_data": pick}],
        ])
    );
    t.presses(3, &pick).await;
    let edited = t.fake.of("editMessageText").pop().unwrap();
    assert_eq!(edited["message_id"], 3);
    assert_eq!(
        edited["text"],
        "Now talking to Scout. Your next message starts a new chat with it."
    );
    assert_eq!(t.listed().await[0]["bot_id"], scout);
    t.says("hi").await;
    t.fake.told(4).await;
    t.settled().await;
    let listed = chats(&t.h).await;
    assert_eq!(listed.len(), 2);
    assert_eq!(listed[0]["bot_id"], scout);

    assert_eq!(
        t.told("/new").await,
        "Your next message starts a new chat with Scout."
    );
    t.says("hi again").await;
    t.fake.told(6).await;
    t.settled().await;
    assert_eq!(chats(&t.h).await.len(), 3);

    assert_eq!(
        t.told("/bot 1").await,
        "Now talking to OpenAlgo. Your next message starts a new chat with it."
    );
    assert_eq!(t.listed().await[0]["bot_id"], Value::Null);
    for (number, told) in [
        ("0", "There is no bot 0. Send /bots for the list."),
        ("3", "There is no bot 3. Send /bots for the list."),
    ] {
        assert_eq!(t.told(&format!("/bot {}", number)).await, told);
    }
    for gone in [away.to_string(), "999".into(), "x".into(), "-1".into()] {
        t.presses(4, &format!("agent:bot:{}", gone)).await;
        let edited = t.fake.of("editMessageText").pop().unwrap();
        assert_eq!(
            edited["text"], "That bot is not there any more. Send /bots to pick again.",
            "{}",
            gone
        );
    }
    assert_eq!(t.listed().await[0]["bot_id"], Value::Null);
}

/// The bot of the pairing was deleted: its chats moved to the built-in one,
/// which answers, in a new chat.
#[tokio::test]
async fn a_deleted_bot_leaves_the_app_with_the_built_in_one() {
    let t = paired(vec![says("One."), says("Two.")]).await;
    let scout = a_bot(&t.h, "Scout");
    t.told("/bot 2").await;
    t.says("hi").await;
    t.fake.told(3).await;
    t.settled().await;
    let path = format!("/agent/api/bots/{}", scout);
    let (s, v) = t.h.json("DELETE", &path, None).await;
    assert_eq!(s, StatusCode::OK, "{}", v);
    assert!(
        bots::get(&t.h.ctx().sqlite.conn().unwrap(), Some(scout), "trader")
            .unwrap()
            .is_none()
    );
    t.says("still there?").await;
    assert_eq!(t.fake.told(4).await[3], "Two.");
    t.settled().await;
    assert_eq!(chats(&t.h).await.len(), 2);
}

/// Masked as the reader sees it: no key and no account id leaves.
#[tokio::test]
async fn an_answer_leaves_without_keys_and_without_the_account() {
    let key = ["sk", "-", "abcdefghijklmnopqrstuvwx"].concat();
    let text: &'static str = format!("**AB**1234 holds 5 SBIN, with {key}.").leak();
    let t = paired(vec![says(text)]).await;
    t.h.ctx().set_broker_session(Some(BrokerSession {
        broker_id: "zerodha".into(),
        auth_token: Secret::new("token"),
        feed_token: None,
        user_id: "AB1234".into(),
        user_name: None,
        authenticated_at: t.h.ctx().now(),
    }));
    t.says("What do I hold?").await;
    let told = t.fake.told(2).await;
    assert_eq!(told[1], "[redacted] holds 5 SBIN, with [redacted].");
}

/// A request of the page names no chat app: what it says of one is ignored,
/// and nothing of its answer goes there.
#[tokio::test]
async fn a_page_cannot_speak_for_a_chat_app() {
    let (first, go_on) = held("Looking.", says(" Up."));
    let t = paired(vec![first, says("Two.")]).await;
    t.says("NIFTY?").await;
    t.h.fake.wait_for_requests(1).await;
    let chat = chats(&t.h).await[0]["id"].clone();
    let account = json!({
        "kind": "telegram", "external_id": TRADER.to_string(), "chat_id": TRADER.to_string(),
        "through": "123456",
    });
    let body = json!({
        "message": "from the page", "conversation_id": chat, "follow_up": "queue",
        "channel": account, "app": account,
    });
    let (s, v) = t.h.json("POST", "/agent/api/chat/stream", Some(body)).await;
    assert_eq!(s, StatusCode::ACCEPTED, "{}", v);
    go_on.notify_one();
    t.h.fake.wait_for_requests(2).await;
    t.fake.told(2).await;
    t.settled().await;
    assert_eq!(since_paired(&t), ["Looking. Up."]);
    assert!(!asked_with(&t.h, 1).0.contains("THIS TURN: A CHAT APP"));
}

/// The web's `test_the_busy_line`; here the line is bounded: twenty answers a
/// minute for one account.
#[tokio::test]
async fn a_flood_of_messages_is_cut_off() {
    let t = paired(vec![]).await;
    for _ in 0..25 {
        t.says("/stop").await;
    }
    assert_eq!(since_paired(&t).len(), 19, "the pairing was the first");
    for _ in 0..25 {
        t.says("hi").await;
    }
    t.settled().await;
    let conn = t.h.ctx().sqlite.conn().unwrap();
    let rows = "SELECT (SELECT count(*) FROM ag_message WHERE role = 'user')";
    let kept: i64 = conn.query_row(rows, [], |r| r.get(0)).unwrap();
    assert!(kept <= 20, "{}", kept);
}
