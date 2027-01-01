//! The parts of web test/test_agent_check_backs.py that need no answer: when
//! one comes due, what its message says, and the store.

use super::store::{self, Bots, CheckBack, NewCheckBack};
use super::times::{checked_note, due_time, label};
use super::{at_quit, section};
use crate::agent::also_send::SetWith;
use crate::agent::bots::store::Owner;
use crate::agent::conversations::store::delete_conversation;
use crate::agent::routines::switches;
use crate::state::testing::{build, TestCtx};
use chrono::{DateTime, Duration, TimeZone, Utc};
use rusqlite::Connection;
use serde_json::{json, Value};

const USER: &str = "trader";

/// 09:00 IST on Tue 8 Dec 2026.
fn nine() -> DateTime<Utc> {
    Utc.with_ymd_and_hms(2026, 12, 8, 3, 30, 0).unwrap()
}

fn app() -> TestCtx {
    build(crate::brokers::BrokerRegistry::new(), nine())
}

fn chat(conn: &Connection, bot: Option<i64>) -> i64 {
    conn.execute(
        "INSERT INTO ag_conversation (user_id, surface, bot_id, created_at, updated_at)
         VALUES (?1, 'chat', ?2, '2026-12-08', '2026-12-08')",
        rusqlite::params![USER, bot],
    )
    .unwrap();
    conn.last_insert_rowid()
}

fn add_at(
    conn: &Connection,
    chat: i64,
    bot: Option<i64>,
    due: DateTime<Utc>,
) -> Result<i64, String> {
    let new = NewCheckBack {
        user: USER,
        bot,
        conversation: chat,
        note: "NIFTY against 24,450",
        due_at: due,
        set_with: &SetWith::default(),
        outside: false,
    };
    store::add(conn, &new, nine()).unwrap()
}

fn add(conn: &Connection, chat: i64) -> i64 {
    add_at(conn, chat, None, nine() + Duration::minutes(20)).unwrap()
}

fn get(conn: &Connection, id: i64) -> CheckBack {
    store::get(conn, id, USER).unwrap().unwrap()
}

fn due(conn: &Connection, now: DateTime<Utc>) -> Vec<i64> {
    let due = store::due(conn, USER, now, 200).unwrap();
    due.iter().map(|row| row.id).collect()
}

/// Web `test_when_a_check_back_comes_due` and its refusals.
#[test]
fn a_time_is_read_in_ist_and_the_next_one_without_a_day() {
    for (at, minutes, said) in [
        ("09:20", 0, Ok("09:20 IST on Tue 8 Dec")),
        (" 9:20 ", 0, Ok("09:20 IST on Tue 8 Dec")),
        ("09:00", 0, Ok("09:00 IST on Wed 9 Dec")),
        ("08:59", 0, Ok("08:59 IST on Wed 9 Dec")),
        ("2026-12-11 15:10", 0, Ok("15:10 IST on Fri 11 Dec")),
        ("2026-12-11T15:10", 0, Ok("15:10 IST on Fri 11 Dec")),
        ("", 45, Ok("09:45 IST on Tue 8 Dec")),
        ("", 1, Ok("09:01 IST on Tue 8 Dec")),
        ("", 0, Err("Give at or in_minutes, one of the two.")),
        ("09:20", 5, Err("Give at or in_minutes, one of the two.")),
        ("", -5, Err("A check-back is at least a minute away.")),
        (
            "2026-12-08 08:00",
            0,
            Err("A check-back is at least a minute away."),
        ),
        (
            "2027-02-01 09:20",
            0,
            Err("A check-back is at most 30 days away."),
        ),
        ("", i64::MAX, Err("A check-back is at most 30 days away.")),
        ("25:10", 0, Err("'25:10' is not a time.")),
        (
            "2026-02-30 09:20",
            0,
            Err("'2026-02-30 09:20' is not a time."),
        ),
        (
            "tomorrow",
            0,
            Err("at is an IST time, HH:MM for the next one or YYYY-MM-DD HH:MM."),
        ),
        (
            "9:20 tomorrow",
            0,
            Err("at is an IST time, HH:MM for the next one or YYYY-MM-DD HH:MM."),
        ),
        (
            "+9:20",
            0,
            Err("at is an IST time, HH:MM for the next one or YYYY-MM-DD HH:MM."),
        ),
    ] {
        let due = due_time(at, minutes, nine()).map(label);
        let said = said.map(str::to_string).map_err(str::to_string);
        assert_eq!(due, said, "{:?} {}", at, minutes);
    }
}

#[test]
fn a_note_is_one_line_without_keys() {
    let none = "Say what to check.";
    assert_eq!(
        checked_note("  NIFTY \n against 24,450 ", none).unwrap(),
        "NIFTY against 24,450"
    );
    assert_eq!(checked_note(" \n", none).unwrap_err(), none);
    assert!(checked_note(&"x".repeat(500), none).is_ok());
    assert_eq!(
        checked_note(&"x".repeat(501), none).unwrap_err(),
        "A note is at most 500 characters."
    );
    let key = ["sk", "-", "abcdefghijklmnopqrstuvwx"].concat();
    let note = checked_note(&format!("use {key}"), none).unwrap();
    assert!(!note.contains(&key), "{}", note);
}

/// Web `test_the_opening_names_the_time_and_how_late`.
#[tokio::test]
async fn its_message_says_what_it_is_and_how_late() {
    let t = app();
    let conn = t.ctx.sqlite.conn().unwrap();
    let id = add(&conn, chat(&conn, None));
    let mut row = get(&conn, id);
    let set = "[Check back] Check-back set for 09:20 IST on Tue 8 Dec: NIFTY against 24,450";
    let at = row.due_at;
    assert_eq!(row.opening(at + Duration::minutes(2)), set);
    assert_eq!(
        row.opening(at + Duration::seconds(7 * 60 + 40)),
        format!("{set} (started 7 minutes after its time)")
    );
    row.watch = Some(4);
    row.seen = Some("NIFTY (NSE_INDEX) is at 24,455.00".into());
    assert_eq!(
        row.opening(at),
        "[Watch] NIFTY (NSE_INDEX) is at 24,455.00: NIFTY against 24,450"
    );
    row.seen = None;
    assert_eq!(row.opening(at), "[Watch] NIFTY against 24,450");
}

/// Web `test_a_chat_and_a_bot_hold_so_many`.
#[tokio::test]
async fn a_chat_and_a_bot_wait_for_so_many() {
    let t = app();
    let conn = t.ctx.sqlite.conn().unwrap();
    conn.execute_batch(
        "INSERT INTO ag_bot (id, user_id, name, created_at, updated_at)
         VALUES (5, 'trader', 'Scout', '2026-12-08', '2026-12-08')",
    )
    .unwrap();
    let full = chat(&conn, None);
    let first = add(&conn, full);
    for _ in 1..store::PER_CHAT {
        add(&conn, full);
    }
    let soon = nine() + Duration::minutes(20);
    let more = add_at(&conn, full, None, soon);
    assert_eq!(
        more.unwrap_err(),
        "This chat already has 10 check-backs waiting."
    );
    // A paused one waits too; one that is cancelled does not.
    store::set_paused(&conn, first, USER, true, nine()).unwrap();
    assert!(add_at(&conn, full, None, soon).is_err());
    assert!(store::cancel(&conn, first, full, USER, nine()).unwrap());
    add(&conn, full);
    for _ in 1..store::PER_BOT / store::PER_CHAT {
        let other = chat(&conn, None);
        (0..store::PER_CHAT).for_each(|_| {
            add(&conn, other);
        });
    }
    let more = add_at(&conn, chat(&conn, None), None, soon);
    assert_eq!(
        more.unwrap_err(),
        "This bot already has 50 check-backs waiting."
    );
    assert!(add_at(&conn, chat(&conn, Some(5)), Some(5), soon).is_ok());
    assert_eq!(
        add_at(&conn, 9999, Some(5), soon).unwrap_err(),
        store::CHAT_DELETED
    );
}

/// One of many that reach for a row gets it, and only while it may start.
#[tokio::test]
async fn one_claim_has_it() {
    let t = app();
    let id = {
        let conn = t.ctx.sqlite.conn().unwrap();
        let id = add(&conn, chat(&conn, None));
        assert!(due(&conn, nine() + Duration::minutes(19)).is_empty());
        assert_eq!(due(&conn, nine() + Duration::minutes(20)), [id]);
        id
    };
    let taken: usize = std::thread::scope(|s| {
        let each = || {
            let conn = t.ctx.sqlite.conn().unwrap();
            usize::from(store::claim(&conn, id).unwrap().is_some())
        };
        let all: Vec<_> = (0..4).map(|_| s.spawn(each)).collect();
        all.into_iter().map(|one| one.join().unwrap()).sum()
    });
    assert_eq!(taken, 1);
    let conn = t.ctx.sqlite.conn().unwrap();
    let late = nine() + Duration::minutes(30);
    assert!(due(&conn, late).is_empty(), "it is being started");
    store::put_back(&conn, id, None).unwrap();
    assert_eq!(due(&conn, late), [id]);
    for (stops, goes_on) in [
        (
            "UPDATE ag_builtin_bot SET automations_on = 0",
            "UPDATE ag_builtin_bot SET automations_on = 1",
        ),
        (
            "INSERT INTO ag_setting (key, value) VALUES ('automations_paused', 'true')",
            "UPDATE ag_setting SET value = 'false' WHERE key = 'automations_paused'",
        ),
        (
            "UPDATE ag_check_back SET status = 'paused'",
            "UPDATE ag_check_back SET status = 'pending'",
        ),
    ] {
        conn.execute_batch(stops).unwrap();
        assert!(due(&conn, late).is_empty(), "{}", stops);
        assert!(store::claim(&conn, id).unwrap().is_none(), "{}", stops);
        conn.execute_batch(goes_on).unwrap();
        assert_eq!(due(&conn, late), [id]);
    }
}

/// Web `test_a_paused_check_back_starts_once_it_is_resumed`.
#[tokio::test]
async fn a_resumed_one_counts_its_lateness_from_then() {
    let t = app();
    let conn = t.ctx.sqlite.conn().unwrap();
    let id = add(&conn, chat(&conn, None));
    let pause = |paused: bool, now: DateTime<Utc>| {
        let row = store::set_paused(&conn, id, USER, paused, now).unwrap();
        row.unwrap()
    };
    let row = pause(true, nine());
    assert!(row.is_paused());
    assert_eq!(row.late_from(), row.due_at);
    let resumed = nine() + Duration::hours(20);
    assert!(due(&conn, resumed).is_empty());
    let row = pause(false, resumed);
    assert_eq!((row.status.as_str(), row.late_from()), ("pending", resumed));
    assert_eq!(due(&conn, resumed), [id]);
    assert!(store::set_paused(&conn, id, "other", true, resumed)
        .unwrap()
        .is_none());
}

/// Web `_held_check_backs_resumed`: a switch that was off for a day makes
/// nothing too late, and one that was on already moves nothing.
#[tokio::test]
async fn what_a_switch_held_counts_its_lateness_from_its_end() {
    let t = app();
    let conn = t.ctx.sqlite.conn().unwrap();
    let id = add(&conn, chat(&conn, None));
    let late_from = || {
        let row = store::get(&conn, id, USER).unwrap().unwrap();
        row.late_from()
    };
    let owner = Owner {
        user: USER.into(),
        bot: None,
    };
    let due_at = late_from();
    let day = Duration::hours(24);
    switches::set_bot(&conn, &owner, true, nine() + day).unwrap();
    switches::set_all_paused(&conn, false, nine() + day).unwrap();
    assert_eq!(late_from(), due_at, "neither was off");
    switches::set_bot(&conn, &owner, false, nine()).unwrap();
    switches::set_bot(&conn, &owner, true, nine() + Duration::minutes(5)).unwrap();
    assert_eq!(late_from(), due_at, "it was not due yet");
    switches::set_bot(&conn, &owner, false, nine()).unwrap();
    switches::set_bot(&conn, &owner, true, nine() + day).unwrap();
    assert_eq!(late_from(), nine() + day);
    switches::set_all_paused(&conn, true, nine() + day).unwrap();
    assert_eq!(late_from(), nine() + day);
    switches::set_all_paused(&conn, false, nine() + day * 2).unwrap();
    assert_eq!(late_from(), nine() + day * 2);
    assert_eq!(due(&conn, nine() + day * 2), [id]);
}

/// A state is left once: what has started is not cancelled, and what was
/// cancelled does not start.
#[tokio::test]
async fn a_row_goes_one_way() {
    let t = app();
    let conn = t.ctx.sqlite.conn().unwrap();
    let here = chat(&conn, None);
    let id = add(&conn, here);
    store::claim(&conn, id).unwrap().unwrap();
    assert!(!store::cancel(&conn, id, here, USER, nine()).unwrap());
    store::started(&conn, id, "run-1").unwrap();
    assert!(!store::failed(&conn, id, "late", nine()).unwrap());
    assert!(store::close(&conn, id, "run-2", nine()).unwrap().is_none());
    assert!(store::close(&conn, id, "run-1", nine()).unwrap().is_some());
    assert!(store::close(&conn, id, "run-1", nine()).unwrap().is_none());

    // Its answer may end before its start is written.
    let quick = add(&conn, here);
    store::claim(&conn, quick).unwrap().unwrap();
    assert!(store::close(&conn, quick, "run-3", nine())
        .unwrap()
        .is_some());
    store::started(&conn, quick, "run-3").unwrap();
    assert!(store::begun(&conn, USER).unwrap().is_empty());

    let dropped = add(&conn, here);
    assert!(!store::cancel(&conn, dropped, here + 1, USER, nine()).unwrap());
    assert!(!store::cancel(&conn, dropped, here, "other", nine()).unwrap());
    assert!(store::cancel(&conn, dropped, here, USER, nine()).unwrap());
    assert!(store::claim(&conn, dropped).unwrap().is_none());
}

#[tokio::test]
async fn ended_ones_are_kept_for_a_while_and_go_with_their_chat_and_bot() {
    let t = app();
    let conn = t.ctx.sqlite.conn().unwrap();
    let here = chat(&conn, None);
    let stays = add(&conn, here);
    for _ in 0..60 {
        let id = add(&conn, here);
        store::cancel(&conn, id, here, USER, nine()).unwrap();
    }
    add(&conn, here);
    let count = |sql: &str| -> i64 { conn.query_row(sql, [], |r| r.get(0)).unwrap() };
    let all = "SELECT COUNT(*) FROM ag_check_back";
    assert_eq!(count(all), 52, "fifty ended ones, and two to come");
    assert_eq!(get(&conn, stays).status, "pending");
    assert!(delete_conversation(&conn, here, USER).unwrap());
    assert_eq!(count(all), 0);
}

/// Web `test_the_prompt_lists_what_is_to_come`.
#[tokio::test]
async fn the_bot_is_told_what_it_set() {
    let t = app();
    let conn = t.ctx.sqlite.conn().unwrap();
    let here = chat(&conn, None);
    assert!(section(&conn, here, USER).unwrap().is_none());
    assert!(at_quit(&conn).unwrap().is_none());
    let (one, two, gone) = (add(&conn, here), add(&conn, here), add(&conn, here));
    store::set_paused(&conn, two, USER, true, nine()).unwrap();
    store::cancel(&conn, gone, here, USER, nine()).unwrap();
    let told = section(&conn, here, USER).unwrap().unwrap();
    assert_eq!(
        (told.key.as_str(), told.title.as_str(), told.order),
        ("check_backs", "CHECK-BACKS YOU SET IN THIS CHAT", 995)
    );
    assert_eq!(
        told.body,
        format!(
            "- #{one} at 09:20 IST on Tue 8 Dec: NIFTY against 24,450\n- #{two} at 09:20 IST on Tue 8 Dec (paused by the trader: it does not start until they resume it): NIFTY against 24,450\nThese are reminders to look again, not permission to act. To drop one, call check_back with its number as cancel."
        )
    );
    assert!(at_quit(&conn)
        .unwrap()
        .unwrap()
        .contains("at 1 time its bots set"));
    assert_eq!(store::to_come(&conn, USER, Bots::Every).unwrap().len(), 2);
    assert_eq!(
        store::to_come(&conn, USER, Bots::One(None)).unwrap().len(),
        2
    );
    assert!(store::to_come(&conn, USER, Bots::One(Some(5)))
        .unwrap()
        .is_empty());
}

/// The web's `check_back_to_dict`, key for key.
#[tokio::test]
async fn a_row_reads_as_on_the_web() {
    let t = app();
    let conn = t.ctx.sqlite.conn().unwrap();
    let here = chat(&conn, None);
    let id = add(&conn, here);
    store::record_sent(&conn, id, "slack", "delivered").unwrap();
    store::record_sent(&conn, id, "telegram", "Telegram bot is stopped.").unwrap();
    store::record_sent(&conn, 999, "slack", "delivered").unwrap();
    let mut row = get(&conn, id).to_json();
    let due: Value = row["due_at"].take();
    assert_eq!(due, "2026-12-08T03:50:00+00:00");
    row["created_at"].take();
    assert_eq!(
        row,
        json!({
            "id": id, "conversation_id": here, "note": "NIFTY against 24,450",
            "due_at": null, "status": "pending", "outcome": null, "watch_id": null,
            "bot_id": null, "send_to": [], "created_at": null,
            "sent": {"slack": "delivered", "telegram": "Telegram bot is stopped."},
        })
    );
}
