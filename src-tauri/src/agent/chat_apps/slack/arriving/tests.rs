//! What of an event is a member's own words, and what OpenAlgo makes of one
//! that comes late or twice.

use super::*;
use crate::agent::chat_apps::tests::own_bots::{OwnBots, ANOTHER_BOT_TOKEN, APP_TOKEN, SLACK_SAYS};
use crate::agent::testing::Reply;

const SLACK: ChannelName = ChannelName::Slack;

fn event(text: &str) -> Value {
    json!({
        "type": "message", "channel_type": "im", "user": "U1", "channel": "D1", "text": text,
    })
}

fn payload(text: &str) -> Value {
    json!({"event": event(text)})
}

/// The web's `test_a_bot_an_edit_or_the_app_itself_is_ignored`.
#[test]
fn only_a_members_new_message_is_read() {
    let sent = event("NIFTY &lt; 24,000 &amp;amp; up?");
    let (user, channel, words) = typed(&sent, "UBOT").unwrap();
    assert_eq!((user, channel), ("U1", "D1"));
    assert_eq!(words, "NIFTY < 24,000 &amp; up?");
    for (field, value) in [
        ("type", json!("app_mention")),
        ("subtype", json!("message_changed")),
        ("subtype", json!("file_share")),
        ("subtype", json!("thread_broadcast")),
        ("bot_id", json!("B1")),
        ("app_id", json!("A1")),
        ("bot_profile", json!({})),
        ("user", json!("UBOT")),
        ("user", json!("")),
        ("user", json!(7)),
        ("channel", Value::Null),
        ("text", json!("  \n")),
        ("text", Value::Null),
    ] {
        let mut other = event("Buy 1 SBIN");
        other[field] = value.clone();
        assert!(typed(&other, "UBOT").is_none(), "{}: {}", field, value);
    }
}

#[test]
fn a_press_leaves_the_request_and_says_what_came_of_it() {
    let request = section("Buy 1 SBIN");
    let buttons = json!({"type": "actions", "block_id": APPROVAL, "elements": []});
    let shown = [request.clone(), buttons.clone()];
    let after = after_press(&shown, "Your bot still answers.", true);
    assert_eq!(after.len(), 3);
    assert_eq!((&after[0], &after[2]), (&request, &buttons));
    // Pressed again, what it said the first time goes.
    let after = after_press(&after, "Approved.", false);
    assert_eq!(after.len(), 2);
    assert_eq!(after[0], request);
    assert_eq!(after[1]["text"]["text"], "Approved.");

    let picker = [
        section("Which bot?"),
        json!({"type": "actions", "block_id": BOTS, "elements": []}),
    ];
    let after = after_press(&picker, "Now talking to it.", false);
    assert_eq!(after.len(), 1);
    assert_eq!(after[0]["text"]["text"], "Now talking to it.");
}

async fn paired() -> OwnBots {
    let b = OwnBots::new(vec![Reply::Text(vec!["Up."])]).await;
    b.connect("slack").await;
    b.pair_slack().await;
    b
}

/// SECURITY: the tokens of another bot are saved while a message to the first
/// waits to be read: it is nobody's, and is not answered by the new one.
#[tokio::test]
async fn a_message_to_the_bot_before_is_nobodys() {
    let b = paired().await;
    let app = b.h.ctx().clone();
    let before = app.agent.chat_apps().connections().live(SLACK).unwrap();
    let another = json!({"app_token": APP_TOKEN, "bot_token": ANOTHER_BOT_TOKEN});
    b.put("slack", json!({"tokens": another})).await;
    for (n, text) in ["Sell everything", "new", "unpair"].iter().enumerate() {
        let id = format!("Ev{}", n);
        message(app.clone(), before.clone(), payload(text), id).await;
    }
    b.settled(SLACK).await;
    assert_eq!(b.fake.of(SLACK_SAYS).len(), 1, "only that it was paired");
    assert!(b.h.fake.sent().is_empty());
}

/// Restarted, OpenAlgo still knows the events it acted on.
#[tokio::test]
async fn an_event_is_acted_on_once_also_after_a_restart() {
    let b = paired().await;
    let app = b.h.ctx().clone();
    let live = app.agent.chat_apps().connections().live(SLACK).unwrap();
    for _ in 0..2 {
        // Past what the connection remembers, which a restart forgets.
        let id = "EvSAME".to_string();
        message(app.clone(), live.clone(), payload("NIFTY?"), id).await;
        b.settled(SLACK).await;
    }
    assert_eq!(b.h.fake.sent().len(), 1);
}

/// One that could not be noted is not acted on, and the trader is told.
#[tokio::test]
async fn an_event_that_cannot_be_noted_does_nothing() {
    let b = paired().await;
    let app = b.h.ctx().clone();
    let live = app.agent.chat_apps().connections().live(SLACK).unwrap();
    {
        let conn = app.sqlite.conn().unwrap();
        conn.execute_batch(
            "CREATE TRIGGER no_more BEFORE INSERT ON ag_setting
             BEGIN SELECT RAISE(ABORT, 'no more'); END;",
        )
        .unwrap();
    }
    message(app.clone(), live, payload("NIFTY?"), "Ev1".into()).await;
    let told = b.fake.asked(SLACK_SAYS, 2).await.pop().unwrap();
    let told = told["text"].as_str().unwrap();
    assert!(told.contains("could not record this message"), "{}", told);
    b.settled(SLACK).await;
    assert!(b.h.fake.sent().is_empty());
}
