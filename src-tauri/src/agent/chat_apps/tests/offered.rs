//! What an answer that is read in a chat app is offered and taught: everything
//! its bot has, but for the view the model writes, which never reaches the app
//! (the web's `NOT_IN_CHAT_APPS`, openalgo#2828, and
//! `test_no_model_in_a_chat_app_turn_is_offered_a_view_it_writes`).

use super::super::NOT_OFFERED;
use super::bridge::a_bot;
use super::telegram_kit::{button, press, Telegram, TRADER};
use crate::agent::chat::tests::bots::{live, sbin};
use crate::agent::chat::tests::live::idle;
use crate::agent::chat::tests::taught::{of_a_bot, right};
use crate::agent::contract::tool::{BotScope, Surface};
use crate::agent::testing::Reply;
use axum::http::StatusCode;
use serde_json::{json, Value};

fn says(text: &'static str) -> Reply {
    Reply::Text(vec![text])
}

/// What an answer in a chat app is narrowed to of `scope`.
fn in_an_app(scope: BotScope) -> BotScope {
    BotScope {
        withheld: NOT_OFFERED,
        ..scope
    }
}

/// The same chat, asked from the app and from OpenAlgo: the app's answers have
/// neither the tool, its guide nor a word of either, and the same prompt from
/// one message to the next, which a provider's prompt cache needs.
#[tokio::test]
async fn an_answer_in_a_chat_app_is_not_offered_the_view_it_cannot_show() {
    let t = Telegram::new(vec![says("One."), says("Two."), says("Three.")]).await;
    t.pair().await;
    for (words, told) in [("hi", 2), ("and now?", 3)] {
        t.says(words).await;
        t.fake.told(told).await;
        t.settled().await;
    }
    let chat = super::bridge::chats(&t.h).await[0]["id"].clone();
    let body = json!({"message": "And here?", "conversation_id": chat});
    let (s, _, raw) = t.h.chat("/agent/api/chat/stream", body).await;
    assert_eq!(s, StatusCode::OK, "{raw}");
    idle(&t.h).await;

    let sent = t.h.fake.sent();
    let app = in_an_app(BotScope::default());
    let (first, offered) = right(&sent[0], Surface::Chat, &app);
    for gone in ["render_ui", "read_ui_guide"] {
        assert!(!offered.contains(gone), "{gone}");
    }
    for kept in ["show_data", "get_quote", "plot_price_chart"] {
        assert!(offered.contains(kept), "{kept}");
    }
    assert!(first.contains("THIS TURN: A CHAT APP\n"));
    assert!(!first.contains("DRAWING A VIEW"));
    let (second, still) = right(&sent[1], Surface::Chat, &app);
    assert_eq!((&second, &still), (&first, &offered));
    assert_eq!(sent[1]["tools"], sent[0]["tools"]);

    let (here, all) = right(&sent[2], Surface::Chat, &BotScope::default());
    assert!(here.contains("DRAWING A VIEW\n") && !here.contains("THIS TURN: A CHAT APP"));
    let withheld: Vec<&String> = all.difference(&offered).collect();
    assert_eq!(withheld, ["read_ui_guide", "render_ui"]);
}

/// A bot with its own list of tools has the same taken from it, and nothing
/// else.
#[tokio::test]
async fn a_bot_with_a_list_of_tools_loses_that_one_alone() {
    let t = Telegram::new(vec![says("One.")]).await;
    t.pair().await;
    let desk = a_bot(&t.h, "Desk");
    let path = format!("/agent/api/bots/{desk}");
    let tools = json!({"toolkits": ["openui", "market"]});
    let (s, v) = t.h.json("PATCH", &path, Some(tools)).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    t.told("/bot 2").await;
    t.says("hi").await;
    t.fake.told(3).await;
    t.settled().await;
    let scope = in_an_app(of_a_bot(&["openui", "market"]));
    let (_, offered) = right(&t.h.fake.sent()[0], Surface::Chat, &scope);
    assert!(offered.contains("get_quote") && !offered.contains("render_ui"));
}

/// The answer after an approval on the phone is read there too.
#[tokio::test]
async fn an_answer_that_was_approved_on_a_phone_has_what_its_question_had() {
    let script = vec![sbin(), says("Placed.")];
    let t = Telegram::over(live(script).await.h).await;
    t.pair().await;
    t.switch(json!({"trading": true})).await;
    t.says("Buy 1 SBIN").await;
    let card: Value = t.fake.asked("sendMessage", 2).await.swap_remove(1);
    t.settled().await;
    let data = button(&card, "Approve").unwrap();
    let mut pressed = press(TRADER, TRADER, 7, &data);
    pressed["callback_query"]["message"]["text"] = card["text"].clone();
    t.gets(pressed).await;
    t.fake.told(3).await;
    t.settled().await;
    let sent = t.h.fake.sent();
    assert_eq!(sent.len(), 2);
    let app = in_an_app(BotScope::default());
    let (_, asked) = right(&sent[0], Surface::Chat, &app);
    let (_, approved) = right(&sent[1], Surface::Chat, &app);
    assert_eq!(asked, approved);
    assert!(approved.contains("place_order") && !approved.contains("render_ui"));
}
