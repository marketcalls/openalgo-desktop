//! WhatsApp (the web's `test/test_agent_whatsapp_chat.py`): the trader's chat
//! with themselves reaches their bot, and a typed answer, with its number,
//! sends one order.

use super::bridge::a_bot;
use super::whatsapp_kit::{WhatsApp, ONE};
use crate::agent::chat::tests::live::{held, order};
use crate::agent::chat::tests::session_end::{times_sent, ORDERS};
use crate::agent::testing::Reply;
use crate::messaging::whatsapp::testkit::{Received, HERE};
use crate::security::Secret;
use crate::state::BrokerSession;
use axum::http::StatusCode;
use serde_json::{json, Value};

const ENDED: &str = "That request has ended, or was answered already.";
const WHICH: &str = "Send approve or deny with the number below the request, such as approve 123, \
     so that it answers the one you mean.";
const NOT_ON: &str =
    "Your bots are not on WhatsApp. Turn them on in OpenAlgo: Agent, Settings, Chat apps.";

fn says(text: &'static str) -> Reply {
    Reply::Text(vec![text])
}

/// The web's `test_words_start_a_turn_and_the_answer_comes_back`.
#[tokio::test]
async fn words_to_oneself_are_answered_there() {
    let w = WhatsApp::on(vec![says("It is at **24,500**.")]).await;
    w.says("What is NIFTY at?").await;
    assert_eq!(w.phone.told(1).await, ["It is at *24,500*."]);
    w.settled().await;
    assert_eq!(w.h.fake.sent().len(), 1);

    // Its own words coming back ask nothing.
    w.says("It is at *24,500*.").await;
    w.settled().await;
    assert_eq!(w.h.fake.sent().len(), 1);
    assert_eq!(w.phone.sent().len(), 1);
}

/// The web's `test_with_whatsapp_off_a_note_to_self_is_left_alone` and
/// `test_with_whatsapp_off_a_command_says_how_to_turn_it_on`.
#[tokio::test]
async fn off_the_chat_with_oneself_is_a_notebook() {
    let w = WhatsApp::linked(vec![]).await;
    for note in ["Buy milk", "approve", "approve 123", "deny"] {
        w.says(note).await;
    }
    w.settled().await;
    assert!(w.phone.sent().is_empty(), "{:?}", w.phone.sent());
    assert_eq!(w.told("/bots").await, NOT_ON);
    assert!(w.h.fake.sent().is_empty());
}

/// Nothing but what the owner types in that chat changes anything.
#[tokio::test]
async fn nobody_else_and_nothing_else_reaches_a_bot() {
    let a = asked(vec![]).await;
    let w = &a.w;
    let answer = format!("approve {}", a.number);
    for text in ["Sell everything", answer.as_str(), "/new", "/stop"] {
        let own = Received::to_self(text);
        for message in [
            Received {
                from_me: false,
                ..own.clone()
            },
            Received {
                chat: "919811111111@s.whatsapp.net",
                ..own.clone()
            },
            Received {
                from_me: false,
                chat: "919811111111@s.whatsapp.net",
                ..own.clone()
            },
            Received {
                group: true,
                chat: "1203@g.us",
                ..own.clone()
            },
            Received {
                typed: false,
                ..own.clone()
            },
            Received {
                device: HERE,
                ..own.clone()
            },
        ] {
            w.gets(message).await;
        }
    }
    w.settled().await;
    // A stranger's command is refused once, as before the bots were there.
    let sent = w.phone.sent();
    let to_bots = sent
        .iter()
        .filter(|t| !t.contains("answers only the OpenAlgo account"));
    assert_eq!(to_bots.count(), 1, "the request alone: {:?}", sent);
    assert_eq!(w.h.fake.sent().len(), 1);
    assert_eq!(a.orders_sent(), 0);
}

/// The web's `test_the_trader_who_linked_whatsapp_turns_it_on` and
/// `test_nobody_else_can_turn_it_on`.
#[tokio::test]
async fn only_who_linked_it_turns_it_on() {
    let w = WhatsApp::linked(vec![]).await;
    let device = |linked: bool, yours: bool, running: bool| json!({"linked": linked, "yours": yours, "running": running});
    assert_eq!(w.listed().await["whatsapp"], device(true, true, true));
    let (s, v) = w.turn_on().await;
    assert_eq!(s, StatusCode::OK, "{}", v);
    assert_eq!(v["data"]["kind"], "whatsapp");
    assert_eq!(v["data"]["label"], "+919800000000");
    assert_eq!(v["data"]["trading"], false);
    assert_eq!(w.listed().await["channels"][0]["kind"], "whatsapp");

    w.link("someone", "2026-10-02 09:30:00");
    let (s, v) = w.turn_on().await;
    assert_eq!(s, StatusCode::CONFLICT);
    assert_eq!(
        v["message"],
        "WhatsApp is linked to OpenAlgo by another user."
    );
    assert_eq!(w.listed().await["whatsapp"], device(true, false, true));
    assert_eq!(
        w.listed().await["channels"],
        json!([]),
        "it is another phone"
    );

    w.unlink();
    let (s, v) = w.turn_on().await;
    assert_eq!(s, StatusCode::CONFLICT);
    assert_eq!(v["message"], "Link WhatsApp on the WhatsApp page first.");
    assert_eq!(w.listed().await["whatsapp"], device(false, false, false));
}

/// The web's `test_only_whatsapp_turns_on_without_a_code`.
#[tokio::test]
async fn only_whatsapp_turns_on_without_a_code() {
    let w = WhatsApp::linked(vec![]).await;
    for (app, why) in [
        ("telegram", "That chat app pairs with a code"),
        ("slack", "That chat app pairs with a code"),
        ("pager", "Unknown chat app"),
    ] {
        let path = format!("/agent/api/channels/{}", app);
        let (s, v) = w.h.json("POST", &path, None).await;
        assert_eq!((s, &v["message"]), (StatusCode::NOT_FOUND, &json!(why)));
    }
    let (s, _) = w.h.json("POST", &format!("{}/code", ONE), None).await;
    assert_eq!(s, StatusCode::CONFLICT, "and it takes none");
}

/// The web's `test_bots_lists_them_numbered_and_bot_n_switches`,
/// `test_new_starts_a_new_chat_with_the_same_bot` and
/// `test_a_command_that_does_nothing_says_why`.
#[tokio::test]
async fn the_trader_picks_who_answers_by_number() {
    let w = WhatsApp::on(vec![]).await;
    a_bot(&w.h, "Scout");
    let list = "1. OpenAlgo\n2. Scout\n\nSend /bot and a number to talk to that bot. Your next \
                message starts a new chat with it.";
    for text in ["/bots", "/bot", "/bot two"] {
        assert_eq!(w.told(text).await, list, "{}", text);
    }
    let now = "Now talking to Scout. Your next message starts a new chat with it.";
    assert_eq!(w.told("/bot 2").await, now);
    let none = "There is no bot 9. Send /bots for the list.";
    assert_eq!(w.told("/bot 9").await, none);
    assert_eq!(
        w.told("/new").await,
        "Your next message starts a new chat with Scout."
    );
    assert_eq!(w.told("/stop").await, "Nothing is running.");
}

/// A trader who may trade from WhatsApp, whose bot asks for an order.
struct Asked {
    w: WhatsApp,
    card: String,
    /// What an answer names it by.
    number: u16,
    item: Value,
}

async fn asked(rest: Vec<Reply>) -> Asked {
    asked_by(WhatsApp::linked([vec![order()], rest].concat()).await).await
}

/// The trader turns it on, and their bot asks.
async fn asked_by(w: WhatsApp) -> Asked {
    let (s, v) = w.turn_on().await;
    assert_eq!(s, StatusCode::OK, "{}", v);
    w.trades().await;
    let ctx = w.h.ctx();
    ctx.agent.set_toolkits(ORDERS);
    ctx.set_broker_session(Some(BrokerSession {
        broker_id: "zerodha".into(),
        auth_token: Secret::new("token"),
        feed_token: None,
        user_id: "AB1234".into(),
        user_name: None,
        authenticated_at: ctx.now(),
    }));
    w.says("Buy 1 SBIN").await;
    let card = w.phone.told(1).await.swap_remove(0);
    w.settled().await;
    let item = waiting(&w).await.swap_remove(0);
    Asked {
        number: number_of(&card),
        w,
        card,
        item,
    }
}

/// The number a request ends with.
fn number_of(card: &str) -> u16 {
    let last = card.trim_end_matches('.').rsplit(' ').next().unwrap();
    last.parse().unwrap()
}

async fn waiting(w: &WhatsApp) -> Vec<Value> {
    let (_, v) = w.h.json("GET", "/agent/api/inbox", None).await;
    v["data"]["rows"].as_array().unwrap().clone()
}

impl Asked {
    fn orders_sent(&self) -> usize {
        times_sent(&self.item["run_id"])
    }
}

/// The web's `test_a_call_is_offered_and_approve_answers_it`.
#[tokio::test]
async fn an_approve_with_the_requests_number_sends_the_order_once() {
    let a = asked(vec![says("Placed.")]).await;
    // Letter for letter, in a block where WhatsApp's marks draw nothing.
    let (block, how) = a.card.rsplit_once("\n\n").unwrap();
    let shown = block.strip_prefix("```Your bot asks to:\n").unwrap();
    assert!(shown.ends_with("```"), "{}", a.card);
    for line in [
        "Symbol: SBIN",
        "Quantity: 1",
        "It is for your live account.",
    ] {
        assert!(shown.lines().any(|l| l == line), "{}: {}", line, a.card);
    }
    let n = a.number;
    assert_eq!(how, format!("Reply approve {} or deny {}.", n, n));

    let approve = format!("Approve {}.", n);
    a.w.says(&approve).await;
    let told = a.w.phone.told(3).await;
    assert!(
        told.contains(&"Approved. Your bot goes on.".to_string()),
        "{:?}",
        told
    );
    assert!(told.contains(&"Placed.".to_string()), "{:?}", told);
    a.w.settled().await;
    assert_eq!(a.orders_sent(), 1);

    // Said again, it is told how it ended.
    for text in [approve, format!("deny {}", n)] {
        assert_eq!(a.w.told(&text).await, "Approved.");
    }
    a.w.settled().await;
    assert_eq!(a.orders_sent(), 1);
    assert_eq!(a.w.h.fake.sent().len(), 2);
}

#[tokio::test]
async fn a_deny_with_the_requests_number_sends_nothing() {
    let a = asked(vec![says("Left alone.")]).await;
    a.w.says(&format!("deny {}", a.number)).await;
    let told = a.w.phone.told(3).await;
    assert!(
        told.contains(&"Denied. Your bot is told.".to_string()),
        "{:?}",
        told
    );
    a.w.settled().await;
    assert_eq!(a.orders_sent(), 0);
}

/// "Approve" alone, or with the number of no request, approves nothing: it
/// may have been meant for another.
#[tokio::test]
async fn an_answer_that_names_no_request_answers_none() {
    let a = asked(vec![]).await;
    for text in ["approve", "Approve!", "deny"] {
        assert_eq!(a.w.told(text).await, WHICH, "{}", text);
    }
    let other = if a.number == 999 { 998 } else { a.number + 1 };
    for text in [format!("approve {}", other), format!("deny {}", other)] {
        assert_eq!(a.w.told(&text).await, ENDED, "{}", text);
    }
    a.w.settled().await;
    assert_eq!(a.orders_sent(), 0);
    assert_eq!(waiting(&a.w).await[0]["id"], a.item["id"], "it waits on");
    assert_eq!(a.w.h.fake.sent().len(), 1, "no bot was asked");
}

/// The web's `test_approve_with_nothing_offered_is_words_for_the_bot`.
#[tokio::test]
async fn approve_with_no_request_sent_is_words_for_the_bot() {
    let w = WhatsApp::on(vec![says("Approve what?")]).await;
    assert_eq!(w.told("approve").await, "Approve what?");
    w.settled().await;
}

/// What WhatsApp would draw as something else is approved in OpenAlgo only.
#[tokio::test]
async fn a_request_that_whatsapp_would_not_show_whole_is_denied_there_only() {
    let marked = Reply::Calls(vec![(
        "c9",
        "place_order",
        json!({"symbol": "SBIN", "quantity": 1, "strategy": "```x"}).to_string(),
    )]);
    let w = WhatsApp::on(vec![marked]).await;
    w.trades().await;
    w.h.ctx().agent.set_toolkits(ORDERS);
    w.says("Buy 1 SBIN").await;
    let card = w.phone.told(1).await.swap_remove(0);
    let n = number_of(&card);
    assert!(
        card.ends_with(&format!("\n\nReply deny {}.", n)),
        "{}",
        card
    );
    assert!(card.contains("so it cannot be approved here"), "{}", card);
    w.settled().await;
    let run = waiting(&w).await[0]["run_id"].clone();
    let told = w.told(&format!("approve {}", n)).await;
    assert_eq!(told, "This request can only be approved in OpenAlgo.");
    assert_eq!(times_sent(&run), 0);
}

/// The web's `test_a_turn_says_nothing_more_once_whatsapp_is_linked_again`:
/// a phone linked again, by anybody, is not the one that was turned on.
#[tokio::test]
async fn a_phone_linked_again_reaches_nothing_of_the_one_before() {
    let a = asked(vec![says("Placed.")]).await;
    a.w.link("trader", "2026-10-02 11:00:00");
    a.w.says(&format!("approve {}", a.number)).await;
    a.w.says("What is NIFTY at?").await;
    a.w.settled().await;
    assert_eq!(a.w.phone.sent().len(), 1, "{:?}", a.w.phone.sent());
    assert_eq!(a.orders_sent(), 0);

    // Turned on again, it is another pairing: what was sent before is over.
    let (s, _) = a.w.turn_on().await;
    assert_eq!(s, StatusCode::OK);
    a.w.trades().await;
    assert_eq!(a.w.told(&format!("approve {}", a.number)).await, ENDED);
    a.w.settled().await;
    assert_eq!(a.orders_sent(), 0);
}

/// A run of the phone before can be alive when another is linked and turned
/// on. What its owner types is not the new one's: no words, no command and no
/// approval of it does anything.
#[tokio::test]
async fn nothing_the_phone_before_hands_over_is_the_new_ones() {
    for (owner, when) in [
        ("trader", "2026-10-02 11:00:00"),
        ("someone", "2026-10-02 11:00:00"),
    ] {
        let w = WhatsApp::linked(vec![order()]).await;
        let before = w.link(owner, when);
        w.link("trader", "2026-10-02 12:00:00");
        let a = asked_by(w).await;
        let sent = a.w.phone.sent().len();
        for text in ["Sell everything", "/new", "/stop", "/bots", "/help", "deny"] {
            a.w.says_by(&before, text).await;
        }
        for answer in ["approve", "deny"] {
            let text = format!("{} {}", answer, a.number);
            a.w.says_by(&before, &text).await;
        }
        a.w.settled().await;
        assert_eq!(a.w.phone.sent().len(), sent, "{:?}", a.w.phone.sent());
        assert_eq!(a.w.h.fake.sent().len(), 1);
        assert_eq!(a.orders_sent(), 0);
        assert_eq!(waiting(&a.w).await[0]["id"], a.item["id"], "it waits on");
    }
}

/// A message goes out through the client that is connected: one of another
/// linking would take it to another account.
#[tokio::test]
async fn nothing_goes_out_through_the_client_of_another_phone() {
    let w = WhatsApp::linked(vec![says("It is up.")]).await;
    let before = w.link("someone", "2026-10-02 08:00:00");
    let now = w.link("trader", "2026-10-02 12:00:00");
    let (s, _) = w.turn_on().await;
    assert_eq!(s, StatusCode::OK);
    w.phone.runs_as(&before);
    for text in ["What is NIFTY at?", "/bots"] {
        w.says(text).await;
    }
    w.settled().await;
    assert_eq!(w.h.fake.sent().len(), 1);
    assert!(w.phone.sent().is_empty(), "{:?}", w.phone.sent());
    w.phone.runs_as(&now);
    assert!(w.told("/bots").await.starts_with("1. OpenAlgo"));
}

/// An answer that is being written when the phone is linked again stays in
/// OpenAlgo.
#[tokio::test]
async fn an_answer_is_not_sent_to_the_phone_linked_next() {
    let (reply, go_on) = held("The answer", says(" is no."));
    let w = WhatsApp::on(vec![reply]).await;
    w.says("What is NIFTY at?").await;
    w.h.fake.wait_for_requests(1).await;
    w.link("trader", "2026-10-02 11:00:00");
    go_on.notify_one();
    w.settled().await;
    assert!(w.phone.sent().is_empty(), "{:?}", w.phone.sent());
}

/// With trading off a request waits in OpenAlgo, without a word of it.
#[tokio::test]
async fn with_trading_off_a_request_waits_in_openalgo() {
    let w = WhatsApp::on(vec![order()]).await;
    w.h.ctx().agent.set_toolkits(ORDERS);
    let told = w.told("Buy 1 SBIN").await;
    assert_eq!(
        told,
        "Your bot asks for your approval. The request waits for you in OpenAlgo."
    );
}
