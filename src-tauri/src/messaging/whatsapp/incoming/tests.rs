//! The web's `TestTheSelfChat` and `TestTheBotsInbox` in
//! `test/test_agent_whatsapp_chat.py`, and what WhatsApp says of a message.

use super::*;
use crate::brokers::BrokerRegistry;
use crate::messaging::whatsapp::testkit::{HERE, SELF, SELF_HIDDEN};
use crate::state::testing::{build, TestCtx};
use whatsapp_rust::prelude::Jid;

const FRIEND: &str = "919811111111@s.whatsapp.net";

fn own() -> Own {
    Own {
        jids: vec![SELF.into(), SELF_HIDDEN.into()],
        device: Some(HERE),
    }
}

fn typed(text: &str) -> Incoming {
    Incoming {
        is_from_me: true,
        is_group: false,
        sender: SELF.into(),
        device: 0,
        chat: SELF.into(),
        text: text.into(),
        typed: true,
    }
}

/// Who gets `message`, in a word.
fn goes(t: &TestCtx, message: Incoming) -> &'static str {
    match goes_to(&t.ctx, &own(), message) {
        To::Nobody => "nobody",
        To::Worker(Task::Command { .. }) => "this bot",
        To::Worker(Task::ToTheAgent(_)) => "the agent",
        To::Stranger { .. } => "a stranger",
    }
}

/// The web's `test_words_in_the_self_chat_go_to_the_owners_bot` and
/// `test_the_agents_commands_go_to_it_and_the_rest_stay_with_the_bot`.
#[tokio::test]
async fn words_and_the_agents_commands_go_to_the_agent_and_the_rest_to_this_bot() {
    let t = build(BrokerRegistry::with(vec![]), chrono::Utc::now());
    for text in [
        "What is NIFTY at?",
        "approve 123",
        "/bots",
        "/bot 2",
        "/new",
        "/stop",
    ] {
        assert_eq!(goes(&t, typed(text)), "the agent", "{}", text);
        // From any of their devices, and by the account's other name.
        let hidden = Incoming {
            chat: SELF_HIDDEN.into(),
            device: 3,
            ..typed(text)
        };
        assert_eq!(goes(&t, hidden), "the agent", "{}", text);
    }
    for text in ["/closeall", "/help", "/positions", "/nothing"] {
        assert_eq!(goes(&t, typed(text)), "this bot", "{}", text);
    }
    assert_eq!(goes(&t, typed("")), "nobody");
}

/// The web's `test_words_in_any_other_chat_never_reach_the_agent`.
#[tokio::test]
async fn nothing_from_any_other_chat_reaches_the_agent() {
    let t = build(BrokerRegistry::with(vec![]), chrono::Utc::now());
    for text in ["Buy 1 SBIN", "approve 123", "/new"] {
        for (is_from_me, is_group, chat) in [
            (true, false, FRIEND),
            (false, false, FRIEND),
            (false, false, SELF),
            (true, true, SELF),
            (true, false, "1203@g.us"),
            (false, true, "1203@g.us"),
            (true, false, "1@newsletter"),
            (true, false, "status@broadcast"),
        ] {
            let message = Incoming {
                is_from_me,
                is_group,
                chat: chat.into(),
                ..typed(text)
            };
            let to = goes(&t, message);
            assert_ne!(to, "the agent", "{} {} {}", text, is_from_me, chat);
            assert_ne!(to, "this bot", "{} {} {}", text, is_from_me, chat);
        }
    }
}

/// What was forwarded or edited is nobody's words for a bot, and answers no
/// request.
#[tokio::test]
async fn only_what_was_typed_reaches_the_agent() {
    let t = build(BrokerRegistry::with(vec![]), chrono::Utc::now());
    for text in ["Buy 1 SBIN", "approve 123", "/new"] {
        let message = Incoming {
            typed: false,
            ..typed(text)
        };
        assert_eq!(goes(&t, message), "nobody", "{}", text);
    }
}

/// The web's `test_a_copy_of_what_the_device_sent_is_not_read_as_the_owners`
/// and `test_a_copy_of_what_the_device_sent_never_runs_as_a_command`.
#[tokio::test]
async fn what_this_device_sent_is_not_read_as_the_owners() {
    let t = build(BrokerRegistry::with(vec![]), chrono::Utc::now());
    for text in ["Shall I buy it?", "/closeall", "/new"] {
        let echo = Incoming {
            device: HERE,
            ..typed(text)
        };
        assert_eq!(goes(&t, echo), "nobody", "its own device: {}", text);

        // Known by its words, whichever device WhatsApp names.
        let to = [SELF.to_string()];
        t.ctx.messaging.whatsapp.send(&t.ctx, &to, text).await;
        assert_eq!(goes(&t, typed(text)), "nobody", "{}", text);
        assert_ne!(goes(&t, typed(text)), "nobody", "the owner's own: {}", text);
    }
}

fn jid(text: &str) -> Jid {
    text.parse().unwrap()
}

fn info() -> MessageInfo {
    let mut info = MessageInfo::default();
    info.source.is_from_me = true;
    info.source.chat = jid(SELF);
    info.source.sender = jid("919800000000:3@s.whatsapp.net");
    info
}

/// A message with its own words, one it quotes and the preview of a link.
fn with_context(forwarded: bool) -> wa::Message {
    let quoted = wa::Message {
        conversation: Some("approve 123".into()),
        ..Default::default()
    };
    wa::Message {
        extended_text_message: Some(Box::new(wa::message::ExtendedTextMessage {
            text: Some(" What does it say? ".into()),
            description: Some("Sell everything".into()),
            title: Some("A page".into()),
            context_info: Some(Box::new(wa::ContextInfo {
                is_forwarded: Some(forwarded),
                quoted_message: Some(Box::new(quoted)),
                ..Default::default()
            })),
            ..Default::default()
        })),
        ..Default::default()
    }
}

#[test]
fn only_a_messages_own_words_are_read() {
    let read = Incoming::of(&with_context(false), &info());
    assert_eq!(read.text, "What does it say?");
    assert!(read.typed && read.is_from_me);
    assert_eq!((read.device, read.chat.as_str()), (3, SELF));
    assert_eq!(read.sender, SELF);

    let file = wa::Message {
        image_message: Some(Box::new(wa::message::ImageMessage {
            caption: Some("Buy it".into()),
            ..Default::default()
        })),
        ..Default::default()
    };
    assert_eq!(Incoming::of(&file, &info()).text, "");
}

#[test]
fn a_forwarded_and_an_edited_message_are_told_apart() {
    assert!(!Incoming::of(&with_context(true), &info()).typed);
    let edited = MessageInfo {
        edit: EditAttribute::MessageEdit,
        ..info()
    };
    assert!(!Incoming::of(&with_context(false), &edited).typed);
}
