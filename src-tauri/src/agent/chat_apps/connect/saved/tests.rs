//! What is kept of a connection: sealed, whole or not at all, and gone when it
//! is forgotten.

use super::super::tests::app;
use super::*;
use crate::state::testing::TestCtx;
use serde_json::json;

const SLACK: ChannelName = ChannelName::Slack;
const DISCORD: ChannelName = ChannelName::Discord;
const CHANNEL: &str = "500000000000000001";

fn given_tokens() -> Tokens {
    Tokens {
        app: Secret::new("xapp-TEST-TOKEN-ONE"),
        bot: Secret::new("xoxb-TEST-TOKEN-ONE"),
    }
}

fn of_the_bot(id: &str) -> Identity {
    Identity {
        bot_user_id: id.into(),
        bot_name: "openalgo".into(),
        ..Identity::default()
    }
}

fn keep(t: &TestCtx, app: ChannelName, whose: Identity) -> bool {
    let conn = t.ctx.sqlite.conn().unwrap();
    save(&conn, &t.ctx.security, app, &given_tokens(), whose).unwrap()
}

fn state(t: &TestCtx, app: ChannelName) -> &'static str {
    let conn = t.ctx.sqlite.conn().unwrap();
    kept(&conn, &t.ctx.security, app).unwrap().name()
}

#[tokio::test]
async fn what_is_kept_is_all_of_it_or_none() {
    let t = app();
    assert_eq!(state(&t, SLACK), "missing");
    assert!(keep(&t, SLACK, of_the_bot("UBOT")));
    assert_eq!(state(&t, SLACK), "set");
    assert_eq!(state(&t, DISCORD), "missing");
    let conn = t.ctx.sqlite.conn().unwrap();
    let read = tokens(&conn, &t.ctx.security, SLACK).unwrap();
    assert_eq!(read.app.expose(), "xapp-TEST-TOKEN-ONE");
    assert_eq!(read.bot.expose(), "xoxb-TEST-TOKEN-ONE");

    secrets::delete(&conn, "chat_app:slack:app_token").unwrap();
    assert_eq!(state(&t, SLACK), "partial");
    assert!(tokens(&conn, &t.ctx.security, SLACK).is_none());
    forget(&conn, SLACK).unwrap();
    assert_eq!(state(&t, SLACK), "missing");
}

/// A fresh start and an account reset take them along.
#[tokio::test]
async fn a_fresh_start_leaves_nothing_of_them() {
    let t = app();
    keep(&t, SLACK, of_the_bot("UBOT"));
    keep(&t, DISCORD, of_the_bot("1"));
    secrets::wipe(&t.ctx.sqlite.conn().unwrap()).unwrap();
    for app in [SLACK, DISCORD] {
        assert_eq!(state(&t, app), "missing");
    }
}

/// With nobody signed in there is no key to seal them with: nothing is kept,
/// and nothing of what was kept is read.
#[tokio::test]
async fn with_the_keys_locked_nothing_is_kept_or_read() {
    let t = app();
    assert!(keep(&t, DISCORD, of_the_bot("1")));
    t.ctx.security.lock_with(|| ());
    assert!(!keep(&t, SLACK, of_the_bot("UBOT")));
    let conn = t.ctx.sqlite.conn().unwrap();
    assert_eq!(identity(&conn, SLACK).unwrap(), None);
    assert_eq!(state(&t, DISCORD), "unreadable");
}

/// The web's `test_connecting_again_keeps_the_picked_channel`; another bot
/// starts without one.
#[tokio::test]
async fn the_picked_channel_is_the_bots() {
    let t = app();
    let conn = t.ctx.sqlite.conn().unwrap();
    assert!(!pick_channel(&conn, CHANNEL).unwrap(), "not connected");
    keep(&t, DISCORD, of_the_bot("1"));
    assert!(pick_channel(&conn, CHANNEL).unwrap());
    keep(&t, DISCORD, of_the_bot("1"));
    let channel = || identity(&conn, DISCORD).unwrap().unwrap().channel_id;
    assert_eq!(channel(), CHANNEL);
    keep(&t, DISCORD, of_the_bot("2"));
    assert_eq!(channel(), "");
}

/// An event is acted on once, also when Slack sends it again after a restart.
#[tokio::test]
async fn an_event_is_new_once() {
    let t = app();
    let conn = t.ctx.sqlite.conn().unwrap();
    for n in 0..150 {
        assert!(claim_event(&conn, SLACK, &format!("Ev{}", n)).unwrap());
    }
    for n in 50..150 {
        assert!(!claim_event(&conn, SLACK, &format!("Ev{}", n)).unwrap());
    }
    let text = settings::read(&conn, "chat_app_slack_seen").unwrap();
    let known: Vec<String> = serde_json::from_str(&text.unwrap()).unwrap();
    assert_eq!(known.len(), KEPT_EVENTS);
    forget(&conn, SLACK).unwrap();
    let left = settings::read(&conn, "chat_app_slack_seen").unwrap();
    assert!(left.is_none());
}

#[test]
fn a_token_is_its_apps() {
    let discord = ["A".repeat(24), "B".repeat(6), "C".repeat(30)].join(".");
    let sent = |v: Value| v.as_object().unwrap().clone();
    let both = json!({"app_token": " xapp-TEST-TOKEN-ONE ", "bot_token": "xoxb-TEST-TOKEN-ONE"});
    let read = given(SLACK, &sent(both)).unwrap();
    assert_eq!(read.app.expose(), "xapp-TEST-TOKEN-ONE");
    let one = json!({"bot_token": discord});
    assert_eq!(
        given(DISCORD, &sent(one)).unwrap().bot.expose(),
        discord.as_str()
    );
    for wrong in [
        "a.b.c".to_string(),
        discord.replace('.', "/"),
        format!("{}.D", discord),
        format!("{} ?", discord),
        format!("{}{}", discord, "C".repeat(40)),
    ] {
        let wrong = json!({"bot_token": wrong});
        assert_eq!(
            given(DISCORD, &sent(wrong)).unwrap_err(),
            NOT_A_DISCORD_TOKEN
        );
    }
}

#[test]
fn a_discord_id_is_digits_only() {
    assert!(is_discord_id(CHANNEL));
    for wrong in ["", "12", "general", "50000000000000000a", "1/../../users"] {
        assert!(!is_discord_id(wrong), "{}", wrong);
    }
}
