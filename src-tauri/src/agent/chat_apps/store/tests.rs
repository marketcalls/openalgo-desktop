//! What the web's `TestPairing` says of its store, and what ends with a
//! pairing that is switched.

use super::*;
use crate::agent::bots::store as bots;
use crate::agent::conversations::store::{create_conversation, delete_conversation};
use crate::state::testing::{build, TestCtx};
use chrono::TimeZone;

const USER: &str = "trader";
const TELEGRAM: ChannelName = ChannelName::Telegram;

fn now() -> DateTime<Utc> {
    Utc.with_ymd_and_hms(2026, 12, 4, 5, 0, 0).unwrap()
}

fn app() -> TestCtx {
    build(crate::brokers::BrokerRegistry::new(), now())
}

fn account(id: &str) -> Account {
    Account {
        app: TELEGRAM,
        id: id.into(),
        chat: id.into(),
        through: "123456".into(),
        label: "@trader".into(),
        reply_to: None,
    }
}

fn found(conn: &Connection, id: &str) -> Option<Pairing> {
    of_account(conn, &account(id)).unwrap()
}

fn off_or_on(conn: &Connection, trading: Option<bool>, enabled: Option<bool>) -> Pairing {
    let to = Switches { trading, enabled };
    assert!(switch(conn, USER, TELEGRAM, to).unwrap());
    in_app(conn, USER, TELEGRAM).unwrap().unwrap()
}

/// The web's `test_a_pairing_starts_with_trading_off`, and its fields as the
/// settings page reads them.
#[tokio::test]
async fn a_pairing_starts_on_and_without_trading() {
    let t = app();
    let conn = t.ctx.sqlite.conn().unwrap();
    let made = pair(&conn, USER, &account("5550001"), now()).unwrap();
    assert_eq!(
        made.to_json(),
        json!({
            "kind": "telegram",
            "label": "@trader",
            "bot_id": null,
            "conversation_id": null,
            "trading": false,
            "enabled": true,
            "created_at": "2026-12-04T05:00:00+00:00",
        })
    );
    assert_eq!(found(&conn, "5550001"), Some(made));
}

/// Pairing again, from either side, replaces the earlier pairing: trading is
/// off again, and what was sent under the earlier one is tied to nothing.
#[tokio::test]
async fn pairing_again_replaces_either_sides_earlier_pairing() {
    let t = app();
    let conn = t.ctx.sqlite.conn().unwrap();
    pair(&conn, USER, &account("5550001"), now()).unwrap();
    let before = off_or_on(&conn, Some(true), None);
    let again = pair(&conn, USER, &account("5550001"), now()).unwrap();
    assert!(!again.trading);
    assert_ne!(again.tie(), before.tie());
    // Another account of the trader's takes the first one's place.
    pair(&conn, USER, &account("5550002"), now()).unwrap();
    assert_eq!(found(&conn, "5550001"), None);
    assert_eq!(of_user(&conn, USER).unwrap().len(), 1);
    // And one account is never in two rows.
    pair(&conn, "other", &account("5550002"), now()).unwrap();
    assert!(of_user(&conn, USER).unwrap().is_empty());
}

/// The web's `test_messages_count_only_from_the_chat_it_paired_in`: the same
/// account in a group is nobody.
#[tokio::test]
async fn an_account_counts_only_in_the_chat_it_was_paired_in() {
    let t = app();
    let conn = t.ctx.sqlite.conn().unwrap();
    pair(&conn, USER, &account("5550001"), now()).unwrap();
    let in_a_group = Account {
        chat: "-100200".into(),
        ..account("5550001")
    };
    assert_eq!(of_account(&conn, &in_a_group).unwrap(), None);
    assert!(!unpair_account(&conn, &in_a_group).unwrap());
    let to_another_bot = Account {
        through: "654321".into(),
        ..account("5550001")
    };
    assert_eq!(of_account(&conn, &to_another_bot).unwrap(), None);
    assert!(!unpair_account(&conn, &to_another_bot).unwrap());
    let elsewhere = Account {
        app: ChannelName::Slack,
        ..account("5550001")
    };
    assert_eq!(of_account(&conn, &elsewhere).unwrap(), None);
    assert!(unpair_account(&conn, &account("5550001")).unwrap());
    assert_eq!(found(&conn, "5550001"), None);
}

/// What is turned off ends what was sent before it; turning it on again does
/// not bring that back, and turning on ends nothing.
#[tokio::test]
async fn turning_off_ends_what_was_sent_under_it() {
    let t = app();
    let conn = t.ctx.sqlite.conn().unwrap();
    let paired = pair(&conn, USER, &account("5550001"), now()).unwrap();
    let trades = off_or_on(&conn, Some(true), None);
    assert_eq!(trades.tie(), paired.tie());
    for (trading, enabled) in [(Some(false), None), (None, Some(false))] {
        let before = off_or_on(&conn, Some(true), Some(true));
        let off = off_or_on(&conn, trading, enabled);
        assert_ne!(off.tie(), before.tie(), "{:?} {:?}", trading, enabled);
        let on_again = off_or_on(&conn, Some(true), Some(true));
        assert_eq!(on_again.tie(), off.tie());
        assert_ne!(on_again.tie(), before.tie());
    }
    // Said again, it changes nothing.
    let off = off_or_on(&conn, Some(false), None);
    assert_eq!(off_or_on(&conn, Some(false), None).tie(), off.tie());
}

/// The web's `test_deleting_its_chat_or_its_bot_keeps_the_pairing`. The
/// built-in bot that answers then does not inherit the trading the trader
/// turned on for the deleted one.
#[tokio::test]
async fn deleting_its_chat_or_its_bot_keeps_the_pairing() {
    let t = app();
    let conn = t.ctx.sqlite.conn().unwrap();
    let paired = pair(&conn, USER, &account("5550001"), now()).unwrap();
    conn.execute(
        "INSERT INTO ag_bot (id, user_id, name, created_at, updated_at)
         VALUES (7, ?1, 'Scalper', '2026-12-04', '2026-12-04')",
        [USER],
    )
    .unwrap();
    let chat = create_conversation(&conn, USER, None, "chat", now())
        .unwrap()
        .id;
    assert!(point(&conn, paired.id, Some(7), Some(chat)).unwrap());
    delete_conversation(&conn, chat, USER).unwrap();
    let left = found(&conn, "5550001").unwrap();
    assert_eq!((left.bot, left.conversation), (Some(7), None));

    let before = off_or_on(&conn, Some(true), None);
    bots::delete(&conn, 7, USER, now()).unwrap();
    let left = found(&conn, "5550001").unwrap();
    assert_eq!((left.bot, left.trading, left.enabled), (None, false, true));
    assert_ne!(left.tie(), before.tie());
}

/// A pairing that ended while a message was being sent on is not pointed
/// anywhere, and a new one is not pointed in its place.
#[tokio::test]
async fn a_pairing_that_ended_is_not_pointed() {
    let t = app();
    let conn = t.ctx.sqlite.conn().unwrap();
    let first = pair(&conn, USER, &account("5550001"), now()).unwrap();
    let second = pair(&conn, USER, &account("5550002"), now()).unwrap();
    assert!(!point(&conn, first.id, Some(3), None).unwrap());
    assert_eq!(found(&conn, "5550002").unwrap().bot, None);
    assert_ne!(first.id, second.id);
    assert!(unpair(&conn, USER, TELEGRAM).unwrap());
    assert!(!unpair(&conn, USER, TELEGRAM).unwrap());
}
