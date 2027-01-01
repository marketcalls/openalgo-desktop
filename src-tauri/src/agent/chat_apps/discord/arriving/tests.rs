//! What of an event is a member's own words, where it came from, and what
//! becomes of a pressed message.

use super::*;
use crate::agent::chat_apps::messenger;
use crate::agent::chat_apps::tests::own_bots::{
    discord_says, discord_token, OwnBots, ANOTHER_CHANNEL, BOT, DIRECT, PICKED, SERVER, TRADER,
};
use crate::agent::testing::Reply;

fn said(text: &str) -> Value {
    json!({
        "type": 0,
        "channel_id": DIRECT,
        "content": text,
        "author": {"id": TRADER, "username": "asha"},
    })
}

/// The web's `test_a_bot_a_webhook_or_a_system_message_is_ignored`.
#[test]
fn only_a_members_own_message_is_read() {
    let words = |message: &Value| typed(message, BOT);
    assert_eq!(words(&said(" NIFTY? ")).unwrap(), "NIFTY?");
    for named in [format!("<@{}> NIFTY?", BOT), format!("<@!{}>  NIFTY?", BOT)] {
        assert_eq!(words(&said(&named)).unwrap(), "NIFTY?");
    }
    let another = format!("<@{}> NIFTY?", TRADER);
    assert_eq!(words(&said(&another)).unwrap(), another);
    assert!(words(&said(&format!("<@{}>", BOT))).is_none());
    for (field, value) in [
        ("author", json!({"id": TRADER, "bot": true})),
        ("author", json!({"id": BOT})),
        ("webhook_id", json!("1")),
        ("type", json!(7)),
        ("type", Value::Null),
        ("content", json!("")),
        ("content", Value::Null),
        ("message_reference", json!({"type": 1})),
        ("message_snapshots", json!([{}])),
    ] {
        let mut other = said("Buy 1 SBIN");
        other[field] = value.clone();
        assert!(words(&other).is_none(), "{}: {}", field, value);
    }
    // An answer to another message is the member's own.
    let mut reply = said("NIFTY?");
    reply["type"] = json!(19);
    reply["message_reference"] = json!({"type": 0, "message_id": "1"});
    assert_eq!(words(&reply).unwrap(), "NIFTY?");
}

#[test]
fn a_chat_is_the_bots_own_only_where_discord_says_so() {
    let at = |channel: &str, guild: Value, context: Value, picked: &str| {
        let of = json!({"channel_id": channel, "guild_id": guild, "context": context});
        place(&of, picked)
    };
    assert_eq!(at(DIRECT, Value::Null, Value::Null, PICKED), Place::Private);
    assert_eq!(at(DIRECT, Value::Null, json!(1), ""), Place::Private);
    for context in [0, 2, 3] {
        let elsewhere = at(DIRECT, Value::Null, json!(context), PICKED);
        assert_eq!(elsewhere, Place::Elsewhere);
    }
    let server = || json!(SERVER);
    assert_eq!(at(PICKED, server(), json!(0), PICKED), Place::Picked);
    // A server's channel is never a private one, whatever else is said.
    assert_eq!(at(PICKED, server(), json!(1), PICKED), Place::Picked);
    assert_eq!(
        at(ANOTHER_CHANNEL, server(), json!(1), PICKED),
        Place::Elsewhere
    );
    assert_eq!(at("", server(), json!(0), ""), Place::Elsewhere);
}

#[test]
fn a_command_is_read_with_its_options() {
    let of = |name: &str, options: Value| command_of(&json!({"name": name, "options": options}));
    let code = json!([{"name": "code", "value": "ABCD"}]);
    assert_eq!(of("pair", code), Command::Pair("ABCD".into()));
    assert_eq!(of("pair", Value::Null), Command::Pair(String::new()));
    let number = |n: Value| json!([{"name": "number", "value": n}]);
    assert_eq!(of("bot", number(json!(2))), Command::Bot(2));
    assert_eq!(of("bot", number(json!(-2))), Command::Bots);
    assert_eq!(of("bot", Value::Null), Command::Bots);
    assert_eq!(of("new", json!([])), Command::New);
    assert_eq!(of("anything", json!([])), Command::Help);
}

/// The web's `_after_press`.
#[test]
fn a_press_leaves_the_request_and_says_what_came_of_it() {
    let card = "```\nYour bot asks to:\nBuy 1 SBIN\n```";
    let rows = json!([{"type": 1, "components": [{"custom_id": "agent:ok:abc"}]}]);
    let shown = json!({"content": card, "components": rows});
    let after = after_press(&shown, "Your bot still answers.", true);
    assert_eq!(
        after["content"],
        format!("{}\n\nYour bot still answers.", card)
    );
    assert_eq!(after["components"], rows);
    // Pressed again, what it said the first time goes.
    let after = after_press(&after, "Approved.", false);
    assert_eq!(after["content"], format!("{}\n\nApproved.", card));
    assert_eq!(after["components"], json!([]));

    let rows = json!([{"type": 1, "components": [{"custom_id": "agent:bot:builtin"}]}]);
    let picker = json!({"content": "Which bot?", "components": rows});
    let after = after_press(&picker, "Now talking to it.", false);
    assert_eq!(after["content"], "Now talking to it.");
    assert_eq!(
        after_press(&Value::Null, "Ended.", false)["content"],
        "Ended."
    );
}

/// SECURITY: the token of another bot is saved while a message to the first
/// waits to be read: it is nobody's, and is not answered by the new one.
#[tokio::test]
async fn a_message_to_the_bot_before_is_nobodys() {
    let b = OwnBots::new(vec![Reply::Text(vec!["Up."])]).await;
    b.connect("discord").await;
    b.pair_discord().await;
    let app = b.h.ctx().clone();
    let connections = app.agent.chat_apps().connections();
    let before = connections.live(ChannelName::Discord).unwrap();
    let account = b.account(ChannelName::Discord);
    assert!(messenger::to(&app, &account).await.is_some());
    let another = json!({"tokens": {"bot_token": discord_token("OTHER")}});
    b.put("discord", another).await;
    assert!(messenger::to(&app, &account).await.is_none());
    for text in ["Sell everything", "new", "unpair"] {
        message(app.clone(), before.clone(), said(text)).await;
    }
    b.settled(ChannelName::Discord).await;
    let told = b.fake.of(&discord_says(DIRECT)).len();
    assert_eq!(told, 1, "only that it was paired");
    assert!(b.h.fake.sent().is_empty());
}
