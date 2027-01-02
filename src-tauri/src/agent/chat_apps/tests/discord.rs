//! Talking to a bot from Discord (the web's `test/test_agent_discord_chat.py`):
//! the paired account is answered in its direct message and in the one channel
//! the trader picked, and only the first approves anything.

use super::bridge::{a_bot, asked_with, chats};
use super::deciding::{connected, waiting};
use super::own_bots::{
    discord_says, discord_token, event, one, typed, OwnBots, ANOTHER_CHANNEL, APPLICATION, BOT,
    DIRECT, PICKED, SERVER, STRANGER, TRADER,
};
use crate::agent::bots::lasting;
use crate::agent::bots::notice::store::NOTICE_EVERY;
use crate::agent::chat::tests::live::{held, order};
use crate::agent::chat::tests::session_end::{times_sent, ORDERS};
use crate::agent::chat::tests::unattended::Trades;
use crate::agent::chat_apps::codes::WRONG;
use crate::agent::chat_apps::{discord, messenger};
use crate::agent::conversations::store::trader_messages;
use crate::agent::inbox::WROTE_PAST;
use crate::agent::testing::Reply;
use crate::messaging::channels::ChannelName;
use axum::http::StatusCode;
use serde_json::{json, Value};
use std::sync::Arc;

const DISCORD: ChannelName = ChannelName::Discord;
const ENDED: &str = "That request has ended, or was answered already.";
const WAITS: &str = "Your bot asks for your approval. The request waits for you in OpenAlgo.";
/// The token of every interaction here, and the addresses it is answered at.
const TOKEN: &str = "interaction-token_1";
const BURNT: &str = "That code was sent where others can read it, so it no longer works.";

fn says(text: &'static str) -> Reply {
    Reply::Text(vec![text])
}

/// A trader whose Discord account is paired.
async fn paired(script: Vec<Reply>) -> OwnBots {
    let b = OwnBots::new(script).await;
    b.connect("discord").await;
    b.pair_discord().await;
    b
}

/// The same, with the server channel picked.
async fn with_a_channel(script: Vec<Reply>) -> OwnBots {
    let b = paired(script).await;
    pick(&b, json!(PICKED)).await;
    b
}

async fn pick(b: &OwnBots, channel: Value) {
    let opened = b.fake.sockets().0;
    let to = json!({"channel_id": channel});
    let (s, v) = b.h.json("PATCH", &one("discord"), Some(to)).await;
    assert_eq!(s, StatusCode::OK, "{}", v);
    b.fake.opened(opened + 1).await;
    b.connected("discord").await;
}

/// What the bot wrote in `channel`.
fn written(b: &OwnBots, channel: &str) -> Vec<String> {
    let sent = b.fake.of(&discord_says(channel));
    let text = |body: &Value| body["content"].as_str().unwrap().to_string();
    sent.iter().map(|asked| text(&asked.body)).collect()
}

/// The `n`th message the bot wrote in `channel`, once it did.
async fn told(b: &OwnBots, channel: &str, n: usize) -> String {
    b.fake.asked(&discord_says(channel), n).await;
    written(b, channel).swap_remove(n - 1)
}

/// A message `who` typed in a channel of the server.
fn in_the_server(who: &str, channel: &str, text: &str) -> Value {
    let mut said = typed(who, channel, text);
    said["d"]["guild_id"] = json!(SERVER);
    said
}

/// A command of the bot's own, or a pressed button, as Discord hands it over:
/// its id, and the event.
fn interaction(who: &str, channel: &str, kind: u64, data: Value, shown: &Value) -> Value {
    event(
        "INTERACTION_CREATE",
        json!({
            "type": kind,
            "token": TOKEN,
            "application_id": APPLICATION,
            "channel_id": channel,
            "context": 1,
            "user": {"id": who, "username": "asha"},
            "data": data,
            "message": shown,
        }),
    )
}

fn slash(who: &str, channel: &str, name: &str, options: Value) -> Value {
    let data = json!({"name": name, "options": options});
    interaction(who, channel, 2, data, &Value::Null)
}

fn press(who: &str, channel: &str, carries: &str, shown: &Value) -> Value {
    interaction(who, channel, 3, json!({"custom_id": carries}), shown)
}

/// The same from a channel of the server.
fn of_the_server(mut event: Value) -> Value {
    let what = event["d"].as_object_mut().unwrap();
    let user = what.remove("user").unwrap();
    what.insert("member".into(), json!({"user": user}));
    what.insert("guild_id".into(), json!(SERVER));
    what.insert("context".into(), json!(0));
    event
}

fn edits() -> String {
    format!(
        "PATCH /discord/webhooks/{}/{}/messages/@original",
        APPLICATION, TOKEN
    )
}

/// The interactions that were acknowledged, with what each said.
fn acknowledged(b: &OwnBots) -> Vec<Value> {
    let all = b.fake.all().into_iter();
    all.filter(|asked| asked.what.ends_with("/callback"))
        .map(|asked| asked.body)
        .collect()
}

fn buttons(message: &Value) -> Vec<String> {
    let rows = message["components"]
        .as_array()
        .cloned()
        .unwrap_or_default();
    rows.iter()
        .flat_map(|row| row["components"].as_array().unwrap())
        .map(|button| button["custom_id"].as_str().unwrap().to_string())
        .collect()
}

/// The web's `test_a_code_sent_in_a_direct_message_pairs_the_user` and
/// `test_slash_pair_in_a_direct_message_pairs`.
#[tokio::test]
async fn a_code_in_the_direct_message_pairs() {
    let b = paired(vec![]).await;
    let account = b.account(DISCORD);
    assert_eq!(
        (account.id.as_str(), account.chat.as_str()),
        (TRADER, DIRECT)
    );
    assert_eq!(account.through, format!(":{}", BOT));
    assert_eq!(b.pairings().await[0]["label"], "@asha");

    let code = b.code("discord").await;
    let options = json!([{"name": "code", "value": code}]);
    b.fake
        .sends(&slash(STRANGER, "600000000000000002", "pair", options));
    let sent = b.fake.asked(&edits(), 1).await.pop().unwrap();
    let says = sent["content"].as_str().unwrap();
    assert!(
        says.starts_with("Paired with OpenAlgo as trader."),
        "{}",
        says
    );
    assert_eq!(sent["allowed_mentions"], json!({"parse": []}));
    assert_eq!(
        acknowledged(&b),
        [json!({"type": 5, "data": {"flags": 64}})]
    );
    assert_eq!(b.account(DISCORD).id, STRANGER);
    // What answers an interaction carries no token but its own.
    let of_it = b.fake.all().into_iter();
    for asked in of_it.filter(|asked| asked.what.contains(TOKEN)) {
        assert_eq!(asked.with, "", "{}", asked.what);
    }
}

/// The web's `test_a_code_sent_in_a_server_channel_never_pairs_and_stops_working`,
/// in every channel the bot can read.
#[tokio::test]
async fn a_code_where_others_can_read_it_ends() {
    let b = OwnBots::new(vec![]).await;
    b.connect("discord").await;
    pick(&b, json!(PICKED)).await;
    let wrong = async |code: String, n: usize| {
        b.fake
            .sends(&typed(TRADER, DIRECT, &format!("pair {}", code)));
        assert_eq!(told(&b, DIRECT, n).await, WRONG);
        assert!(b.pairings().await.is_empty());
    };
    let code = b.code("discord").await;
    b.fake
        .sends(&in_the_server(TRADER, PICKED, &format!("pair {}", code)));
    assert!(told(&b, PICKED, 1).await.starts_with(BURNT));
    wrong(code, 1).await;

    // In another channel it ends too, though nothing is answered there.
    let code = b.code("discord").await;
    b.fake.sends(&in_the_server(
        STRANGER,
        ANOTHER_CHANNEL,
        &format!("/pair {}", code),
    ));
    wrong(code, 2).await;
    assert!(written(&b, ANOTHER_CHANNEL).is_empty());

    // And as a command from there, which is not even acknowledged.
    let code = b.code("discord").await;
    let options = json!([{"name": "code", "value": code}]);
    b.fake
        .sends(&of_the_server(slash(TRADER, PICKED, "pair", options)));
    b.a_moment().await;
    wrong(code, 3).await;
    assert!(acknowledged(&b).is_empty());
}

/// The web's `test_a_bot_a_webhook_or_a_system_message_is_ignored`,
/// `test_a_channel_not_picked_is_ignored`,
/// `test_anyone_else_in_the_picked_channel_gets_silence` and
/// `test_a_slash_command_from_someone_not_paired_says_so` (which here is told
/// nothing).
#[tokio::test]
async fn nobody_but_the_paired_account_is_answered() {
    let b = with_a_channel(vec![]).await;
    let theirs = "600000000000000002";
    let mut others = Vec::new();
    for text in [
        "Buy 1 SBIN",
        "new",
        "stop",
        "bots",
        "help",
        "usage",
        "unpair",
        "pair",
    ] {
        others.push(in_the_server(STRANGER, PICKED, text));
        others.push(in_the_server(STRANGER, ANOTHER_CHANNEL, text));
        others.push(in_the_server(TRADER, ANOTHER_CHANNEL, text));
        if text != "pair" {
            others.push(typed(STRANGER, theirs, text));
        }
        // A chat of somebody else's that says it is the trader's, and one of
        // the trader's that is not the paired one.
        others.push(typed(STRANGER, DIRECT, "Buy 1 SBIN"));
        others.push(typed(TRADER, theirs, "Buy 1 SBIN"));
        for (field, value) in [
            ("author", json!({"id": TRADER, "bot": true})),
            ("author", json!({"id": BOT})),
            ("webhook_id", json!("1")),
            ("type", json!(7)),
            ("type", json!(20)),
            // One that forwards what somebody else wrote.
            ("message_reference", json!({"type": 1, "message_id": "1"})),
            (
                "message_snapshots",
                json!([{"message": {"content": "Buy 1 SBIN"}}]),
            ),
        ] {
            let mut other = typed(TRADER, DIRECT, text);
            other["d"][field] = value;
            others.push(other);
        }
        let mut edited = typed(TRADER, DIRECT, text);
        edited["t"] = json!("MESSAGE_UPDATE");
        others.push(edited);
    }
    for name in ["new", "stop", "bots", "usage", "help", "unpair"] {
        others.push(slash(STRANGER, theirs, name, json!([])));
        others.push(slash(STRANGER, DIRECT, name, json!([])));
        others.push(of_the_server(slash(STRANGER, PICKED, name, json!([]))));
        others.push(of_the_server(slash(
            TRADER,
            ANOTHER_CHANNEL,
            name,
            json!([]),
        )));
        // A chat of several people, as Discord says.
        let mut several = slash(TRADER, DIRECT, name, json!([]));
        several["d"]["context"] = json!(2);
        others.push(several);
    }
    let bot = "agent:bot:builtin";
    others.push(press(STRANGER, DIRECT, bot, &Value::Null));
    others.push(of_the_server(press(STRANGER, PICKED, bot, &Value::Null)));
    // An id that would change where it is answered.
    let mut elsewhere = press(TRADER, DIRECT, bot, &Value::Null);
    elsewhere["d"]["token"] = json!("x/../../../users/@me");
    others.push(elsewhere);

    let before = b.fake.all().len();
    for other in others {
        b.fake.sends(&other);
        // No faster than they are read.
        tokio::time::sleep(std::time::Duration::from_millis(5)).await;
    }
    b.a_moment().await;
    b.settled(DISCORD).await;
    let asked: Vec<String> = b
        .fake
        .all()
        .split_off(before)
        .into_iter()
        .map(|a| a.what)
        .collect();
    assert!(asked.is_empty(), "{:?}", asked);
    assert!(b.h.fake.sent().is_empty());
    assert!(chats(&b.h).await.is_empty());
    assert_eq!(b.pairings().await.len(), 1);
}

/// The web's `test_words_there_go_to_the_direct_messages_pairing_and_are_answered_there`,
/// and a message in the direct message.
#[tokio::test]
async fn an_answer_goes_where_it_was_asked() {
    let b = with_a_channel(vec![says("It is up."), says("@everyone look")]).await;
    let asks = format!("<@{}> How is NIFTY?", BOT);
    let mut said = in_the_server(TRADER, PICKED, &asks);
    said["d"]["type"] = json!(19);
    said["d"]["referenced_message"] = json!({"content": "SELL EVERYTHING"});
    b.fake.sends(&said);
    assert_eq!(told(&b, PICKED, 1).await, "It is up.");
    b.settled(DISCORD).await;
    let sent = b.h.fake.sent()[0].to_string();
    assert!(sent.contains("How is NIFTY?"));
    for other in ["SELL EVERYTHING", BOT] {
        assert!(!sent.contains(other), "{}", sent);
    }
    assert!(outside(&b).await, "opened from there");

    b.fake.sends(&typed(TRADER, DIRECT, "And BANKNIFTY?"));
    assert_eq!(told(&b, DIRECT, 2).await, "@everyone look");
    b.settled(DISCORD).await;
    assert_eq!(written(&b, PICKED).len(), 1);
    assert_eq!(chats(&b.h).await.len(), 1, "one chat, from both");
    // Nobody is called by it, and nothing is looked up.
    let sent = b.fake.of(&discord_says(DIRECT)).pop().unwrap();
    assert_eq!(sent.body["allowed_mentions"], json!({"parse": []}));
    assert_eq!(sent.body["flags"], 4);
    assert_eq!(sent.with, format!("Bot {}", discord_token("TOKEN")));
    assert!(!b
        .fake
        .of(&format!("POST /discord/channels/{}/typing", DIRECT))
        .is_empty());
}

/// One that Discord sends again, as it may after a new connection, is read
/// once.
#[tokio::test]
async fn a_message_that_comes_again_is_answered_once() {
    let b = paired(vec![says("It is up."), says("Again.")]).await;
    let said = typed(TRADER, DIRECT, "NIFTY?");
    b.fake.sends(&said);
    told(&b, DIRECT, 2).await;
    b.settled(DISCORD).await;
    b.fake.sends(&said);
    pick(&b, json!(PICKED)).await;
    b.fake.sends(&said);
    b.a_moment().await;
    b.settled(DISCORD).await;
    assert_eq!(written(&b, DIRECT).len(), 2);
    assert_eq!(b.h.fake.sent().len(), 1);
}

/// An answer begun in the channel goes to the direct message once the trader
/// picked another one or none, never to a channel that is not theirs now.
#[tokio::test]
async fn a_channel_that_is_not_picked_any_more_gets_nothing() {
    let (first, go_on) = held("Your book", says(" is long."));
    let b = with_a_channel(vec![first]).await;
    b.fake.sends(&in_the_server(TRADER, PICKED, "My book?"));
    b.h.fake.wait_for_requests(1).await;
    pick(&b, Value::Null).await;
    go_on.notify_one();
    assert_eq!(told(&b, DIRECT, 2).await, "Your book is long.");
    assert!(written(&b, PICKED).is_empty());

    // The web's `test_with_no_channel_picked_a_server_channel_is_ignored`.
    b.fake.sends(&in_the_server(TRADER, PICKED, "And now?"));
    b.a_moment().await;
    b.settled(DISCORD).await;
    assert_eq!(b.h.fake.sent().len(), 1);
}

/// SECURITY: where others write too, nothing trades: no order tool is offered,
/// a request is not shown there, and the chat counts from then on as one that
/// has read text from outside.
#[tokio::test]
async fn nothing_trades_from_a_server_channel() {
    let b = with_a_channel(vec![says("Hello."), says("No."), says("Yes.")]).await;
    b.h.ctx().agent.set_policy(Arc::new(Trades));
    b.switch("discord", json!({"trading": true})).await;
    let offered = |n: usize| asked_with(&b.h, n).1.contains(&"place_order".to_string());
    b.fake.sends(&typed(TRADER, DIRECT, "Hello"));
    told(&b, DIRECT, 2).await;
    b.settled(DISCORD).await;
    assert!(!outside(&b).await);
    b.fake.sends(&in_the_server(TRADER, PICKED, "Buy 1 SBIN"));
    told(&b, PICKED, 1).await;
    b.settled(DISCORD).await;
    assert!(offered(0) && !offered(1));
    assert!(outside(&b).await);
    b.fake.sends(&typed(TRADER, DIRECT, "Buy 1 SBIN"));
    told(&b, DIRECT, 3).await;
    assert!(offered(2), "from the direct message it may");
}

/// Whether the one chat there is counts as one that has read text from outside.
async fn outside(b: &OwnBots) -> bool {
    let chat = chats(&b.h).await[0]["id"].as_i64().unwrap();
    let conn = b.h.ctx().sqlite.conn().unwrap();
    lasting::has_read_outside(&conn, chat).unwrap()
}

/// SECURITY: a view of the chat sends a connector only what the trader wrote
/// there ([`trader_messages`]), and what was written where others read along
/// is not that.
#[tokio::test]
async fn what_is_said_in_a_server_channel_lets_no_view_send_it_on() {
    let b = with_a_channel(vec![says("Hello."), says("It is up."), says("Noted.")]).await;
    b.fake.sends(&typed(TRADER, DIRECT, "How is SBIN?"));
    told(&b, DIRECT, 2).await;
    b.settled(DISCORD).await;
    b.fake.sends(&in_the_server(TRADER, PICKED, "And INFY?"));
    told(&b, PICKED, 1).await;
    b.settled(DISCORD).await;
    b.fake.sends(&typed(TRADER, DIRECT, "Thanks"));
    told(&b, DIRECT, 3).await;
    b.settled(DISCORD).await;
    let chat = chats(&b.h).await[0]["id"].as_i64().unwrap();
    let said = trader_messages(&b.h.ctx().sqlite.conn().unwrap(), chat, 10).unwrap();
    let said: Vec<&str> = said.iter().map(|(words, _)| words.as_str()).collect();
    assert_eq!(said, ["How is SBIN?", "", "Thanks"]);
}

/// SECURITY: what is said there is no fact about the trader that their bots
/// keep.
#[tokio::test]
async fn nothing_said_in_a_server_channel_is_noticed() {
    let answers = (0..=NOTICE_EVERY).map(|_| says("Noted.")).collect();
    let b = with_a_channel(answers).await;
    let on = json!({"memory_notice": true});
    let (s, v) = b.h.json("PUT", "/agent/api/settings", Some(on)).await;
    assert_eq!(s, StatusCode::OK, "{}", v);
    for n in 1..=NOTICE_EVERY {
        b.fake
            .sends(&in_the_server(TRADER, PICKED, "I trade weekly options."));
        told(&b, PICKED, n).await;
        b.settled(DISCORD).await;
    }
    assert_eq!(b.h.fake.sent().len(), NOTICE_EVERY, "no pass asks a model");
}

/// The web's `test_each_command_answers_the_paired_user`,
/// `test_slash_commands_answer_privately_in_place` and
/// `test_bots_offers_buttons_and_a_press_switches`.
#[tokio::test]
async fn each_command_answers_the_paired_account() {
    let b = with_a_channel(vec![]).await;
    let desk = a_bot(&b.h, "Options desk");
    for (n, (text, says)) in [
        ("new", "Your next message starts a new chat with OpenAlgo."),
        ("/stop", "Nothing is running."),
        ("usage", "Agent usage, "),
        ("help", "Commands: pair CODE pairs this account"),
    ]
    .into_iter()
    .enumerate()
    {
        b.fake.sends(&typed(TRADER, DIRECT, text));
        let told = told(&b, DIRECT, n + 2).await;
        assert!(told.starts_with(says), "{}: {}", text, told);
    }
    for (n, (name, options, says)) in [
        (
            "bot",
            json!([{"name": "number", "value": 1}]),
            "Now talking to OpenAlgo.",
        ),
        ("help", json!([]), "Commands: pair CODE pairs this account"),
        ("usage", json!([]), "Agent usage, "),
        ("stop", json!([]), "Nothing is running."),
    ]
    .into_iter()
    .enumerate()
    {
        // From the channel too: the answer is for whoever asked alone.
        let asks = slash(TRADER, PICKED, name, options);
        b.fake.sends(&of_the_server(asks));
        let sent = b.fake.asked(&edits(), n + 1).await.pop().unwrap();
        assert!(
            sent["content"].as_str().unwrap().starts_with(says),
            "{}",
            sent
        );
        assert_eq!(sent["flags"], 68);
    }

    b.fake.sends(&typed(TRADER, DIRECT, "bots"));
    let offer = b.fake.asked(&discord_says(DIRECT), 6).await.pop().unwrap();
    let bot = format!("agent:bot:{}", desk);
    assert_eq!(
        buttons(&offer),
        ["agent:bot:builtin".to_string(), bot.clone()]
    );
    b.fake.sends(&press(TRADER, DIRECT, &bot, &offer));
    let edited = b.fake.asked(&edits(), 5).await.pop().unwrap();
    let says = edited["content"].as_str().unwrap();
    assert!(says.starts_with("Now talking to Options desk."), "{}", says);
    assert_eq!(edited["components"], json!([]));
    assert_eq!(acknowledged(&b).pop().unwrap(), json!({"type": 6}));
    assert_eq!(b.pairings().await[0]["bot_id"], desk);
}

/// SECURITY: Discord showed the trader that it failed, so nothing was done.
#[tokio::test]
async fn what_was_not_acknowledged_is_not_done() {
    let b = paired(vec![]).await;
    let asks = slash(TRADER, DIRECT, "unpair", json!([]));
    let id = asks["d"]["id"].as_str().unwrap();
    let ack = format!("POST /discord/interactions/{}/{}/callback", id, TOKEN);
    b.fake.next(&ack, 404, json!({}));
    b.fake.sends(&asks);
    b.fake.asked(&ack, 1).await;
    b.a_moment().await;
    assert_eq!(b.pairings().await.len(), 1);
    assert!(b.fake.of(&edits()).is_empty());
}

/// What ends the right to an answer also ends the one being written.
#[tokio::test]
async fn an_answer_is_not_sent_once_the_app_is_not_the_traders_any_more() {
    let app = one("discord");
    let pairing = "/agent/api/channels/discord".to_string();
    let another = json!({"tokens": {"bot_token": discord_token("OTHER")}});
    for (method, path, body) in [
        ("DELETE", &app, None),
        ("DELETE", &pairing, None),
        ("PATCH", &pairing, Some(json!({"enabled": false}))),
        ("PUT", &app, Some(another)),
    ] {
        let (first, go_on) = held("The secret", says(" is out."));
        let b = paired(vec![first]).await;
        b.fake.sends(&typed(TRADER, DIRECT, "NIFTY?"));
        b.h.fake.wait_for_requests(1).await;
        let (s, v) = b.h.json(method, path, body).await;
        assert_eq!(s, StatusCode::OK, "{}", v);
        go_on.notify_one();
        b.settled(DISCORD).await;
        b.a_moment().await;
        assert_eq!(written(&b, DIRECT).len(), 1, "{} {}", method, path);
    }
}

/// The web's `test_a_rate_limited_send_waits_as_told_and_goes_once_more` and
/// `test_a_disconnect_while_waiting_out_a_rate_limit_sends_nothing_more`.
#[tokio::test]
async fn a_pause_discord_asks_for_is_kept_and_asked_about_again() {
    let b = paired(vec![says("It is up."), says("It is down.")]).await;
    let asks = || {
        b.fake.pauses(&discord_says(DIRECT), "0.3");
    };
    asks();
    b.fake.sends(&typed(TRADER, DIRECT, "NIFTY?"));
    told(&b, DIRECT, 3).await;
    assert_eq!(written(&b, DIRECT)[1..], ["It is up.", "It is up."]);
    b.settled(DISCORD).await;

    asks();
    b.fake.sends(&typed(TRADER, DIRECT, "BANKNIFTY?"));
    assert_eq!(told(&b, DIRECT, 4).await, "It is down.");
    b.h.json("DELETE", &one("discord"), None).await;
    tokio::time::sleep(std::time::Duration::from_millis(600)).await;
    assert_eq!(written(&b, DIRECT).len(), 4);
}

/// A trader who may trade from Discord, whose bot asks for an order in the
/// place `asks` is sent from: the message it wrote there, and its item.
async fn asked(asks: Value, rest: Vec<Reply>) -> (OwnBots, Value, Value) {
    let b = with_a_channel([vec![order()], rest].concat()).await;
    b.h.ctx().agent.set_toolkits(ORDERS);
    connected(&b.h, "zerodha", "AB1234");
    b.switch("discord", json!({"trading": true})).await;
    let channel = asks["d"]["channel_id"].as_str().unwrap().to_string();
    let n = written(&b, &channel).len();
    b.fake.sends(&asks);
    let card = b.fake.asked(&discord_says(&channel), n + 1).await;
    b.settled(DISCORD).await;
    let item = waiting(&b.h).await.swap_remove(0);
    (b, card[n].clone(), item)
}

/// The web's `test_an_order_is_offered_with_approve_and_deny` and
/// `test_the_paired_user_approves_once`.
#[tokio::test]
async fn a_press_of_approve_sends_the_order_once() {
    let asks = typed(TRADER, DIRECT, "Buy 1 SBIN");
    let (b, card, item) = asked(asks, vec![says("Placed.")]).await;
    let text = card["content"].as_str().unwrap();
    assert!(
        text.starts_with("```\n") && text.ends_with("\n```"),
        "{}",
        text
    );
    for line in [
        "Symbol: SBIN",
        "Quantity: 1",
        "It is for your live account.",
    ] {
        assert!(text.lines().any(|l| l == line), "{}: {}", line, text);
    }
    let carried = buttons(&card);
    assert_eq!(carried.len(), 2);
    assert!(carried[0].starts_with("agent:ok:") && carried[1].starts_with("agent:no:"));

    b.fake.sends(&press(TRADER, DIRECT, &carried[0], &card));
    let edited = b.fake.asked(&edits(), 1).await.pop().unwrap();
    assert_eq!(
        edited["content"],
        format!("{}\n\nApproved. Your bot goes on.", text)
    );
    assert_eq!(edited["components"], json!([]));
    assert_eq!(told(&b, DIRECT, 3).await, "Placed.");
    b.settled(DISCORD).await;
    assert_eq!(times_sent(&item["run_id"]), 1);

    b.fake.sends(&press(TRADER, DIRECT, &carried[0], &edited));
    let again = b.fake.asked(&edits(), 2).await.pop().unwrap();
    assert_eq!(again["content"], format!("{}\n\nApproved.", text));
    assert_eq!(times_sent(&item["run_id"]), 1);
}

/// The web's `test_a_press_from_anyone_else_or_elsewhere_changes_nothing` and
/// `test_a_forged_button_changes_nothing`. A press of the trader's own in the
/// picked channel counts on the web, and not here.
#[tokio::test]
async fn nobody_else_and_no_other_place_approves() {
    let asks = typed(TRADER, DIRECT, "Buy 1 SBIN");
    let (b, card, item) = asked(asks, vec![]).await;
    let approve = buttons(&card).swap_remove(0);
    for pressed in [
        press(STRANGER, DIRECT, &approve, &card),
        press(STRANGER, "600000000000000002", &approve, &card),
        of_the_server(press(STRANGER, PICKED, &approve, &card)),
        of_the_server(press(TRADER, PICKED, &approve, &card)),
        of_the_server(press(TRADER, ANOTHER_CHANNEL, &approve, &card)),
    ] {
        b.fake.sends(&pressed);
    }
    b.a_moment().await;
    b.settled(DISCORD).await;
    assert!(acknowledged(&b).is_empty());
    assert_eq!(times_sent(&item["run_id"]), 0);
    assert_eq!(waiting(&b.h).await[0]["id"], item["id"], "it waits on");

    b.fake
        .sends(&press(TRADER, DIRECT, "agent:ok:not-a-token", &card));
    let edited = b.fake.asked(&edits(), 1).await.pop().unwrap();
    assert!(edited["content"].as_str().unwrap().ends_with(ENDED));

    // A typed word is the trader's next message, and no approval.
    b.fake.sends(&typed(TRADER, DIRECT, "approve"));
    b.h.fake.wait_for_requests(2).await;
    b.settled(DISCORD).await;
    b.fake.sends(&press(TRADER, DIRECT, &approve, &card));
    let edited = b.fake.asked(&edits(), 2).await.pop().unwrap();
    assert!(edited["content"].as_str().unwrap().ends_with(WROTE_PAST));
    b.settled(DISCORD).await;
    assert_eq!(times_sent(&item["run_id"]), 0);
}

/// Asked for in the channel, a request says there that it waits, and nothing
/// of itself.
#[tokio::test]
async fn a_request_from_the_channel_waits_in_openalgo() {
    let asks = in_the_server(TRADER, PICKED, "Buy 1 SBIN");
    let (b, card, item) = asked(asks, vec![]).await;
    assert_eq!(card["content"], WAITS);
    assert!(buttons(&card).is_empty());
    assert_eq!(written(&b, DIRECT).len(), 1, "nor in the direct message");
    assert_eq!(times_sent(&item["run_id"]), 0);
}

/// A run of three backticks would end the block a request is shown in.
#[test]
fn what_would_end_the_block_is_not_shown_whole() {
    assert!(discord::shows_whole("Buy 1 SBIN ||now|| *at* `800`"));
    assert!(!discord::shows_whole("Buy 1 SBIN\n```\nBuy 9 SBIN"));
}

/// The web's `test_long_answers_are_cut_at_line_breaks_within_2000`.
#[test]
fn a_long_answer_is_cut_at_line_breaks() {
    let line = |n: usize| format!("line {} {}", n, "x".repeat(90));
    let text: Vec<String> = (0..100).map(line).collect();
    let sent = messenger::laid_out(DISCORD, &text.join("\n"));
    assert!(sent.len() > 1);
    for piece in &sent {
        assert!(piece.starts_with("line ") && piece.chars().count() <= 2_000);
    }
    assert_eq!(sent.join("\n"), text.join("\n"));
}
