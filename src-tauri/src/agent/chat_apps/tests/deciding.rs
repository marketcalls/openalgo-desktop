//! Approve and Deny from a phone (the web's `test/test_agent_chat_app_cards.py`
//! and `test/test_agent_chat_app_guards.py`): an order goes out once, by a
//! press of the account its request was sent to, and by nothing else.

use super::telegram_kit::{button, press, Telegram, ANOTHER_BOT, GROUP, ONE, STRANGER, TRADER};
use crate::agent::chat::approval::{Only, SentTo, ONLY_THERE, SENT_BEFORE};
use crate::agent::chat::tests::live::order;
use crate::agent::chat::tests::session_end::{times_sent, ORDERS};
use crate::agent::chat::tests::{within, Harness};
use crate::agent::chat::{self, Caller};
use crate::agent::chat_apps::store::{self, Account, Pairing};
use crate::agent::inbox::{answering, WROTE_PAST};
use crate::agent::testing::Reply;
use crate::messaging::channels::ChannelName;
use crate::security::Secret;
use crate::session::of_the_app;
use crate::state::BrokerSession;
use axum::http::StatusCode;
use chrono::Duration;
use serde_json::{json, Value};

pub(super) const WAITS: &str =
    "Your bot asks for your approval. The request waits for you in OpenAlgo.";
const ENDED: &str = "That request has ended, or was answered already.";

/// A trader who may trade from Telegram, whose bot asks for an order.
struct Asked {
    t: Telegram,
    /// The request as it was sent.
    card: Value,
    /// Its item in the Inbox.
    item: Value,
}

async fn asked(rest: Vec<Reply>) -> Asked {
    asked_for([vec![order()], rest].concat()).await
}

async fn asked_for(script: Vec<Reply>) -> Asked {
    let t = Telegram::new(script).await;
    t.pair().await;
    t.h.ctx().agent.set_toolkits(ORDERS);
    connected(&t.h, "zerodha", "AB1234");
    t.switch(json!({"trading": true})).await;
    t.says("Buy 1 SBIN").await;
    let card = t.fake.asked("sendMessage", 2).await.swap_remove(1);
    t.settled().await;
    let item = waiting(&t.h).await.swap_remove(0);
    Asked { t, card, item }
}

/// This account of a broker's is the one connected.
pub(super) fn connected(h: &Harness, broker: &str, account: &str) {
    let ctx = h.ctx();
    ctx.set_broker_session(Some(BrokerSession {
        broker_id: broker.into(),
        auth_token: Secret::new("token"),
        feed_token: None,
        user_id: account.into(),
        user_name: None,
        authenticated_at: ctx.now(),
    }));
}

/// A request as it was sent to this pairing, whose order says its own size.
pub(super) fn sent_to(pairing: &Pairing) -> SentTo {
    SentTo {
        account: pairing.account.clone(),
        tie: pairing.tie(),
        saw: None,
    }
}

/// What waits in the Inbox.
pub(super) async fn waiting(h: &Harness) -> Vec<Value> {
    let (_, v) = h.json("GET", "/agent/api/inbox", None).await;
    v["data"]["rows"].as_array().unwrap().clone()
}

impl Asked {
    /// A press of the button `label` by `from` in `chat`, as Telegram hands it
    /// over.
    fn pressed_by(&self, from: i64, chat: i64, label: &str) -> Value {
        let data = button(&self.card, label).unwrap();
        let mut update = press(from, chat, 7, &data);
        update["callback_query"]["message"]["text"] = self.card["text"].clone();
        update
    }

    async fn presses(&self, label: &str) {
        self.t.gets(self.pressed_by(TRADER, TRADER, label)).await;
    }

    /// Press and read what the request says then, below itself.
    async fn says_after(&self, label: &str) -> String {
        let before = self.t.fake.of("editMessageText").len();
        self.presses(label).await;
        let edits = self.t.fake.asked("editMessageText", before + 1).await;
        let edit = &edits[before];
        assert_eq!(edit["chat_id"], TRADER);
        assert_eq!(edit["message_id"], 7);
        assert!(edit.get("reply_markup").is_none(), "its buttons go");
        let below = edit["text"].as_str().unwrap();
        let below = below.strip_prefix(self.card["text"].as_str().unwrap());
        below.unwrap().trim_start().to_string()
    }

    fn orders_sent(&self) -> usize {
        times_sent(&self.item["run_id"])
    }

    fn pairing(&self) -> Pairing {
        let conn = self.t.h.ctx().sqlite.conn().unwrap();
        let paired = store::in_app(&conn, "trader", ChannelName::Telegram);
        paired.unwrap().unwrap()
    }

    fn caller(&self, account: Option<Account>) -> Caller {
        let (session, user) = of_the_app(self.t.h.ctx()).unwrap();
        Caller {
            user,
            session,
            app: account,
        }
    }
}

/// The web's `test_a_press_approves_once_and_the_answer_goes_on`.
#[tokio::test]
async fn a_press_of_approve_sends_the_order_and_the_answer_goes_on() {
    let a = asked(vec![Reply::Text(vec!["Placed."])]).await;
    let text = a.card["text"].as_str().unwrap();
    assert!(text.starts_with("Your bot asks to:\n"), "{}", text);
    for line in [
        "Symbol: SBIN",
        "Quantity: 1",
        "It is for your live account.",
    ] {
        assert!(text.lines().any(|l| l == line), "{}: {}", line, text);
    }
    assert!(text.contains("Approve it?"), "{}", text);
    assert_eq!(a.card["link_preview_options"], json!({"is_disabled": true}));

    assert_eq!(a.says_after("Approve").await, "Approved. Your bot goes on.");
    assert_eq!(a.t.fake.told(3).await[2], "Placed.");
    a.t.settled().await;
    assert_eq!(a.orders_sent(), 1);
    assert!(waiting(&a.t.h).await.is_empty());

    // Pressed again, it says how it ended, and nothing is sent.
    for label in ["Approve", "Deny"] {
        assert_eq!(a.says_after(label).await, "Approved.");
    }
    a.t.settled().await;
    assert_eq!(a.orders_sent(), 1);
    assert_eq!(a.t.h.fake.sent().len(), 2, "no other answer was started");
}

#[tokio::test]
async fn a_press_of_deny_sends_nothing() {
    let a = asked(vec![Reply::Text(vec!["Left alone."])]).await;
    assert_eq!(a.says_after("Deny").await, "Denied. Your bot is told.");
    assert_eq!(a.t.fake.told(3).await[2], "Left alone.");
    a.t.settled().await;
    assert_eq!(a.orders_sent(), 0);
    assert_eq!(a.says_after("Approve").await, "Rejected.");
    assert_eq!(a.orders_sent(), 0);
}

/// Pressed twice before the first was taken, it is given once. The other press
/// is told that it was, or that the chat is at work on it.
#[tokio::test]
async fn two_presses_at_once_send_one_order() {
    let a = asked(vec![Reply::Text(vec!["Placed."])]).await;
    let (one, two) = (
        a.pressed_by(TRADER, TRADER, "Approve"),
        a.pressed_by(TRADER, TRADER, "Approve"),
    );
    tokio::join!(a.t.gets(one), a.t.gets(two));
    // What each press came to, and the answer's own words.
    let told = || a.t.fake.of("editMessageText").len() + a.t.fake.texts().len() - 2;
    let both = async {
        while told() < 3 {
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
    };
    within("both presses to be answered", both).await;
    a.t.settled().await;
    assert_eq!(a.orders_sent(), 1);
    assert_eq!(a.t.h.fake.sent().len(), 2);
}

/// Answered in OpenAlgo first, a press is told how; and the other way round.
#[tokio::test]
async fn the_phone_and_openalgo_answer_it_once_between_them() {
    let a = asked(vec![Reply::Text(vec!["Placed."])]).await;
    let path = format!("/agent/api/inbox/{}/answer", a.item["id"]);
    let (s, v) =
        a.t.h
            .json("POST", &path, Some(json!({"decision": "approve"})))
            .await;
    assert_eq!(s, StatusCode::OK, "{}", v);
    assert_eq!(a.says_after("Approve").await, "Approved.");
    a.t.settled().await;
    assert_eq!(a.orders_sent(), 1);

    let a = asked(vec![Reply::Text(vec!["Placed."])]).await;
    assert_eq!(a.says_after("Approve").await, "Approved. Your bot goes on.");
    let path = format!("/agent/api/inbox/{}/answer", a.item["id"]);
    let (s, v) =
        a.t.h
            .json("POST", &path, Some(json!({"decision": "approve"})))
            .await;
    assert_eq!(
        (s, &v["message"]),
        (StatusCode::CONFLICT, &json!("Approved."))
    );
    a.t.settled().await;
    assert_eq!(a.orders_sent(), 1);
}

/// Nobody but the account it was sent to, in its own private chat.
#[tokio::test]
async fn nobody_else_answers_a_request() {
    let a = asked(vec![]).await;
    for (from, chat) in [
        (STRANGER, STRANGER),
        (STRANGER, TRADER),
        (TRADER, GROUP),
        (STRANGER, GROUP),
    ] {
        for label in ["Approve", "Deny"] {
            a.t.gets(a.pressed_by(from, chat, label)).await;
        }
    }
    a.t.settled().await;
    assert!(a.t.fake.of("editMessageText").is_empty());
    assert_eq!(a.t.fake.texts().len(), 2);
    assert_eq!(a.orders_sent(), 0);
    assert_eq!(waiting(&a.t.h).await[0]["id"], a.item["id"], "it waits on");
}

/// `end` leaves a request that was sent with buttons that approve nothing.
async fn approves_nothing_after(end: impl AsyncFn(&Telegram), says: &str) {
    let a = asked(vec![]).await;
    end(&a.t).await;
    a.t.settled().await;
    assert_eq!(a.says_after("Approve").await, says);
    a.t.settled().await;
    assert_eq!(a.orders_sent(), 0);
    assert_eq!(a.t.h.fake.sent().len(), 1, "no answer went on");
}

#[tokio::test]
async fn a_request_sent_before_the_app_was_switched_is_not_approved_after() {
    for off in [json!({"trading": false}), json!({"enabled": false})] {
        let key = off.as_object().unwrap().keys().next().unwrap().clone();
        let to = async |t: &Telegram| {
            t.switch(off.clone()).await;
            t.switch(json!({ (key.as_str()): true })).await;
        };
        approves_nothing_after(to, SENT_BEFORE).await;
    }
}

#[tokio::test]
async fn a_request_sent_to_the_pairing_before_is_not_approved_by_the_next() {
    let again = async |t: &Telegram| {
        let (s, _) = t.h.json("DELETE", ONE, None).await;
        assert_eq!(s, StatusCode::OK);
        t.pair().await;
        t.switch(json!({"trading": true})).await;
    };
    approves_nothing_after(again, SENT_BEFORE).await;
}

/// While the app is paused, a press says so and the request is over there.
#[tokio::test]
async fn a_paused_app_approves_nothing() {
    let paused = "OpenAlgo is paused here. Turn it back on in OpenAlgo, Agent settings, Chat apps.";
    let pause = async |t: &Telegram| t.switch(json!({"enabled": false})).await;
    approves_nothing_after(pause, paused).await;
}

/// A sign-out and a restart forget what the buttons carry.
#[tokio::test]
async fn a_request_ends_with_the_sign_out() {
    let out = async |t: &Telegram| t.h.ctx().agent.chat_apps().forget();
    approves_nothing_after(out, ENDED).await;

    let a = asked(vec![]).await;
    a.t.h.ctx().sessions.remove(a.t.h.browser_session());
    a.presses("Approve").await;
    let told = a.t.fake.told(3).await;
    assert!(told[2].starts_with("Nobody is signed in"), "{}", told[2]);
    a.t.settled().await;
    assert_eq!(a.orders_sent(), 0);
}

/// A request holds in the mode and with the account it was asked in, and for
/// ten minutes.
#[tokio::test]
async fn a_request_ends_with_its_time_its_mode_and_its_account() {
    let late = async |t: &Telegram| t.h.t.clock.advance(Duration::minutes(10));
    approves_nothing_after(late, crate::agent::inbox::RAN_OUT).await;
    let mode = async |t: &Telegram| t.h.ctx().sqlite.set_analyze_mode(true).unwrap();
    approves_nothing_after(
        mode,
        "OpenAlgo was switched between live and analyzer mode after this was asked, so nothing \
         was done. Ask the bot again.",
    )
    .await;
    let account = async |t: &Telegram| connected(&t.h, "zerodha", "CD5678");
    approves_nothing_after(
        account,
        "Another broker account was connected after this was asked, so nothing was done. Ask the \
         bot again.",
    )
    .await;
}

/// A press that reaches the bot before answers nothing once the trader uses
/// another one, and the next pairing does not answer it either.
#[tokio::test]
async fn a_request_ends_with_the_bot_it_was_sent_by() {
    let a = asked(vec![]).await;
    a.t.token_is(ANOTHER_BOT);
    for label in ["Approve", "Deny"] {
        a.presses(label).await;
    }
    a.t.settled().await;
    assert!(a.t.fake.of("editMessageText").is_empty());
    assert_eq!(a.t.fake.texts().len(), 2);
    assert_eq!(a.orders_sent(), 0);
    assert_eq!(waiting(&a.t.h).await[0]["id"], a.item["id"], "it waits on");
}

/// The claim itself reads the pairing again: one that changed between the
/// press and the claim approves nothing.
#[tokio::test]
async fn the_claim_reads_the_pairing_again() {
    let a = asked(vec![]).await;
    let before = a.pairing();
    a.t.switch(json!({"trading": false})).await;
    a.t.switch(json!({"trading": true})).await;
    let caller = a.caller(Some(before.account.clone()));
    let id = a.item["id"].as_i64().unwrap();
    let refused = answering::press(a.t.h.ctx(), &caller, id, true, sent_to(&before)).await;
    assert_eq!(refused.err().unwrap().message(), SENT_BEFORE);

    // So does one whose bot was replaced.
    let now = a.pairing();
    a.t.token_is(ANOTHER_BOT);
    let refused = answering::press(a.t.h.ctx(), &caller, id, true, sent_to(&now)).await;
    assert_eq!(refused.err().unwrap().message(), SENT_BEFORE);
    a.t.settled().await;
    assert_eq!(a.orders_sent(), 0);
    assert_eq!(waiting(&a.t.h).await.len(), 1, "it waits in OpenAlgo");
}

/// The claim takes a phone's approval for one exact order only, whatever the
/// request was shown as: a call of a tool nobody knows today is denied there,
/// and approved in OpenAlgo.
#[tokio::test]
async fn the_claim_takes_an_approval_of_one_order_only() {
    let a = asked(vec![Reply::Text(vec!["Left alone."])]).await;
    let conn = a.t.h.ctx().sqlite.conn().unwrap();
    let named = "UPDATE ag_paused_run
                 SET pending = replace(pending, '\"place_order\"', '\"a_tool_of_tomorrow\"')";
    assert_eq!(conn.execute(named, []).unwrap(), 1);
    drop(conn);
    let pairing = a.pairing();
    let caller = a.caller(Some(pairing.account.clone()));
    let id = a.item["id"].as_i64().unwrap();
    let refused = answering::press(a.t.h.ctx(), &caller, id, true, sent_to(&pairing)).await;
    assert_eq!(refused.err().unwrap().message(), ONLY_THERE);
    assert_eq!(waiting(&a.t.h).await.len(), 1, "it waits in OpenAlgo");

    // The same through the button the phone was sent before.
    a.presses("Approve").await;
    a.t.settled().await;
    assert_eq!(waiting(&a.t.h).await.len(), 1);

    let denied = answering::press(a.t.h.ctx(), &caller, id, false, sent_to(&pairing)).await;
    assert!(denied.is_ok());
    drop(denied);
    a.t.settled().await;
    assert!(waiting(&a.t.h).await.is_empty());
    assert_eq!(a.orders_sent(), 0);
}

/// A run that asks again keeps its name. Buttons of its first request do not
/// answer its second, not even in the claim.
#[tokio::test]
async fn the_buttons_of_one_request_do_not_answer_the_next() {
    let a = asked(vec![order(), Reply::Text(vec!["Done."])]).await;
    assert_eq!(a.says_after("Approve").await, "Approved. Your bot goes on.");
    a.t.fake.told(3).await;
    a.t.settled().await;
    let next = waiting(&a.t.h).await.swap_remove(0);
    assert_eq!(next["run_id"], a.item["run_id"]);
    assert_ne!(next["id"], a.item["id"]);
    assert_eq!(a.says_after("Approve").await, "Approved.");

    let body = json!({
        "run_id": next["run_id"],
        "conversation_id": next["conversation_id"],
        "surface": "chat",
        "decisions": {"c9": true},
    });
    let only = Only {
        item: a.item["id"].as_i64().unwrap(),
        pressed: None,
    };
    let body = body.as_object().unwrap().clone();
    let refused = chat::resume(a.t.h.ctx(), &a.caller(None), body, Some(only)).await;
    assert_eq!(refused.err().unwrap().status, 409);
    a.t.settled().await;
    assert_eq!(a.orders_sent(), 1, "the first one's");
    assert_eq!(waiting(&a.t.h).await.len(), 1);
}

/// A request that could not be shown whole has no Approve, and a made-up
/// press of one approves nothing.
#[tokio::test]
async fn a_request_that_is_not_shown_whole_is_denied_there_only() {
    let hidden = Reply::Calls(vec![(
        "c9",
        "place_order",
        json!({"symbol": "SB\u{200b}IN", "quantity": 1}).to_string(),
    )]);
    let a = asked_for(vec![hidden, Reply::Text(vec!["Left alone."])]).await;
    assert_eq!(button(&a.card, "Approve"), None);
    let deny = button(&a.card, "Deny").unwrap();
    let forged = deny.replace("agent:no:", "agent:ok:");
    a.t.presses(7, &forged).await;
    let told = a.t.fake.told(3).await;
    assert_eq!(told[2], ONLY_THERE);
    a.t.settled().await;
    assert_eq!(a.orders_sent(), 0);
    assert_eq!(a.says_after("Deny").await, "Denied. Your bot is told.");
    a.t.settled().await;
    assert_eq!(a.orders_sent(), 0);
}

#[tokio::test]
async fn a_made_up_token_answers_nothing() {
    let a = asked(vec![]).await;
    for data in ["agent:ok:", "agent:ok:AAAAAAAAAAAA", "agent:no:1"] {
        a.t.presses(7, data).await;
    }
    let told = a.t.fake.told(5).await;
    assert_eq!(told[2..], [ENDED, ENDED, ENDED]);
    a.t.settled().await;
    assert_eq!(a.orders_sent(), 0);
    assert_eq!(waiting(&a.t.h).await.len(), 1);
}

/// Trading turned off while the bot works: the app is told that a request
/// waits, and nothing of it.
#[tokio::test]
async fn with_trading_off_nothing_of_a_request_leaves() {
    let t = Telegram::new(vec![order()]).await;
    t.pair().await;
    t.h.ctx().agent.set_toolkits(ORDERS);
    t.says("Buy 1 SBIN").await;
    let card = t.fake.asked("sendMessage", 2).await.swap_remove(1);
    assert_eq!(card["text"], WAITS);
    assert!(card.get("reply_markup").is_none(), "{}", card);
}

/// A message typed while a request waits does not answer it.
#[tokio::test]
async fn words_do_not_approve_on_telegram() {
    let a = asked(vec![]).await;
    for words in ["approve", "yes", "Approve it", "ok"] {
        a.t.says(words).await;
    }
    a.t.settled().await;
    assert_eq!(a.orders_sent(), 0);
    // They were the trader's next messages, which ended the request.
    assert_eq!(a.says_after("Approve").await, WROTE_PAST);
    assert_eq!(a.orders_sent(), 0);
}
