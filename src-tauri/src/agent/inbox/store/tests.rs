use super::*;
use crate::agent::conversations::store as chats;
use chrono::{Duration, TimeZone};

const USER: &str = "trader";

fn now() -> DateTime<Utc> {
    Utc.with_ymd_and_hms(2027, 1, 1, 5, 0, 0).unwrap()
}

/// A database with every table of the app, and one chat.
fn db() -> (Connection, i64) {
    let c = Connection::open_in_memory().unwrap();
    c.execute_batch("PRAGMA foreign_keys=ON;").unwrap();
    crate::db::sqlite::migrations::run_migrations(&c).unwrap();
    let chat = chats::create_conversation(&c, USER, Some("Watch SBIN"), "chart", now()).unwrap();
    (c, chat.id)
}

fn failed(about: &str, text: &str) -> NewItem {
    NewItem {
        request_id: Some(about.into()),
        ..NewItem::new(USER, Kind::Failed, "check_back", "9:20", text)
    }
}

/// Web `test_only_the_newest_settled_items_are_kept`: what is open is never
/// dropped for it, whatever its age.
#[test]
fn the_oldest_settled_items_go_and_open_ones_stay() {
    let (c, _) = db();
    let first = open(&c, &failed("open", "x"), now()).unwrap().unwrap();
    for n in 0..KEPT + 5 {
        let id = open(&c, &failed(&n.to_string(), "x"), now()).unwrap();
        let settled = settle(
            &c,
            &Which::item(id.unwrap()),
            SettledBy::Dismissed,
            "Dismissed.",
            now(),
        );
        assert!(settled.unwrap());
    }
    open(&c, &failed("last", "x"), now()).unwrap();
    let kept: i64 = c
        .query_row(
            "SELECT COUNT(*) FROM ag_inbox WHERE state = 'settled'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(kept, KEPT);
    let all = waiting(&c, USER, now()).unwrap();
    assert_eq!(all.rows.last().unwrap().id, first);
}

#[test]
fn a_long_list_is_cut_and_its_count_is_not() {
    let (c, _) = db();
    for n in 0..LISTED + 5 {
        open(&c, &failed(&n.to_string(), "x"), now()).unwrap();
    }
    let all = waiting(&c, USER, now()).unwrap();
    assert_eq!((all.rows.len() as i64, all.count), (LISTED, LISTED + 5));
    assert!(all.rows[0].id > all.rows[1].id, "newest first");
    assert!(waiting(&c, "somebody", now()).unwrap().rows.is_empty());
}

/// An item is settled once: the second one to try is told so, and a settled
/// item is not settled again with other words.
#[test]
fn an_item_is_settled_once() {
    let (c, _) = db();
    let id = open(&c, &failed("a", "x"), now()).unwrap().unwrap();
    let which = Which::item(id);
    assert!(settle(&c, &which, SettledBy::Trader, "Answered.", now()).unwrap());
    assert!(!settle(&c, &which, SettledBy::Dismissed, "Dismissed.", now()).unwrap());
    let item = of_user(&c, USER, id, now()).unwrap().unwrap();
    assert!(!item.open);
    assert_eq!(item.outcome.as_deref(), Some("Answered."));
    assert_eq!(item.settled_by.as_deref(), Some("trader"));
    assert!(of_user(&c, "somebody", id, now()).unwrap().is_none());
}

/// An id is never given again, so an answer on its way to an item of a chat
/// that is gone cannot meet another.
#[test]
fn an_id_is_never_given_again() {
    let (c, chat) = db();
    let item = NewItem {
        conversation: Some(chat),
        ..failed("a", "x")
    };
    let id = open(&c, &item, now()).unwrap().unwrap();
    assert!(chats::delete_conversation(&c, chat, USER).unwrap());
    assert!(of_user(&c, USER, id, now()).unwrap().is_none());
    assert_eq!(open(&c, &item, now()).unwrap(), None, "its chat is gone");
    assert!(open(&c, &failed("b", "x"), now()).unwrap().unwrap() > id);
}

/// What goes wrong again and again is one item, brought up to date, until it
/// is settled.
#[test]
fn one_item_per_streak() {
    let (c, _) = db();
    let put = |text: &str| crate::agent::inbox::open_once(&c, &failed("a", text), now()).unwrap();
    put("The broker is logged out.");
    put("The model is gone.");
    let rows = waiting(&c, USER, now()).unwrap().rows;
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].text, "The model is gone.");
    let about = Which::about(Kind::Failed, "a");
    assert!(settle(&c, &about, SettledBy::Resolved, "It ran again.", now()).unwrap());
    put("The broker is logged out.");
    assert_ne!(waiting(&c, USER, now()).unwrap().rows[0].id, rows[0].id);
}

/// A card is read from what its run keeps: an item whose run was given, is
/// over or has run out of time is not open, whatever its own row says, and a
/// chart's item opens on the chart.
#[test]
fn an_approval_is_open_only_while_its_run_waits() {
    let (c, chat) = db();
    let until = now() + Duration::minutes(10);
    chats::save_paused(
        &c,
        &chats::PausedRow {
            run_id: "r1".into(),
            conversation_id: chat,
            session_id: "s".into(),
            user_id: USER.into(),
            pending: r#"{"calls": [], "calls_made": 1, "user_message_id": 1, "trading": true}"#
                .into(),
            paused_at: stamp(now()),
            expires_at: stamp(until),
        },
    )
    .unwrap();
    let item = NewItem {
        conversation: Some(chat),
        run_id: Some("r1".into()),
        ..NewItem::new(USER, Kind::Approval, "chat", "buy", "Buy.")
    };
    open(&c, &item, now()).unwrap();
    let open_at = |at| waiting(&c, USER, at).unwrap();
    let rows = open_at(now()).rows;
    assert_eq!(rows[0].to_json()["surface"], "chart");
    assert_eq!(rows[0].to_json()["card"]["session_id"], "s");
    assert_eq!(waiting_in(&c, chat, now()).unwrap().len(), 1);
    assert_eq!(open_at(until).count, 0, "its time is over");
    for state in ["resuming", "done", "expired"] {
        c.execute("UPDATE ag_paused_run SET state = ?1", [state])
            .unwrap();
        assert!(open_at(now()).rows.is_empty(), "{}", state);
        assert!(waiting_in(&c, chat, now()).unwrap().is_empty());
    }
}

/// A database in use, and the step run twice.
#[test]
fn the_step_runs_twice_and_keeps_what_waits() {
    let (c, _) = db();
    open(&c, &failed("a", "x"), now()).unwrap();
    migrate(&c).unwrap();
    assert_eq!(waiting(&c, USER, now()).unwrap().count, 1);
}
