use super::*;
use crate::agent::long_chats::store::past;
use chrono::{Duration, TimeZone};

fn db() -> Connection {
    let c = Connection::open_in_memory().unwrap();
    c.execute_batch("PRAGMA foreign_keys=ON;").unwrap();
    migrate(&c).unwrap();
    migrate_identity(&c).unwrap();
    beside_chart::migrate(&c).unwrap();
    crate::agent::bots::setup::store::migrate(&c).unwrap();
    crate::agent::bots::notice::store::migrate(&c).unwrap();
    crate::agent::follow_ups::store::migrate(&c).unwrap();
    crate::agent::apps::store::migrate(&c).unwrap();
    crate::agent::media::store::migrate(&c).unwrap();
    crate::agent::unattended::store::migrate(&c).unwrap();
    crate::agent::inbox::store::migrate(&c).unwrap();
    crate::agent::routines::store::migrate(&c).unwrap();
    crate::agent::routines::store::reports::migrate(&c).unwrap();
    crate::agent::check_backs::store::migrate(&c).unwrap();
    crate::agent::watches::store::migrate(&c).unwrap();
    c
}

fn t0() -> DateTime<Utc> {
    Utc.with_ymd_and_hms(2026, 10, 27, 9, 0, 0).unwrap()
}

#[test]
fn the_migration_runs_twice_and_keeps_rows() {
    let c = db();
    let conv = create_conversation(&c, "trader", Some("q"), "chat", t0()).unwrap();
    add_message(&c, conv.id, "user", "hi", None, None, t0()).unwrap();
    migrate(&c).unwrap();
    assert_eq!(list_messages(&c, conv.id, 500).unwrap().len(), 1);
}

#[test]
fn rows_read_back_as_the_web_writes_them() {
    let c = db();
    let conv = create_conversation(&c, "trader", None, "chart", t0()).unwrap();
    let v = conv.to_json();
    assert_eq!(
        (&v["surface"], &v["opened_on"]),
        (&json!("chat"), &json!("trading"))
    );
    assert_eq!(v["title"], Value::Null);
    assert_eq!(v["agno_session_id"], Value::Null);
    assert_eq!(v["created_at"], "2026-10-27T09:00:00+00:00");
    let later = t0() + Duration::microseconds(1500);
    let m = add_message(
        &c,
        conv.id,
        "assistant",
        "ok",
        None,
        Some(&json!([{"type": "usage"}])),
        later,
    )
    .unwrap()
    .unwrap();
    let back = list_messages(&c, conv.id, 500).unwrap();
    assert_eq!(back[0].to_json(), m.to_json());
    assert_eq!(back[0].to_json()["tools"], json!([]));
    assert_eq!(
        back[0].to_json()["created_at"],
        "2026-10-27T09:00:00.001500+00:00"
    );
    // Adding a message moves the conversation up.
    let listed = list_conversations(&c, "trader", &[], OfBot::Any, None, 100).unwrap();
    assert_eq!(listed[0].updated_at, stamp(later));
}

/// Only what the trader typed are their words: not what OpenAlgo asked for
/// them, not what a webhook sent, and not the report of an automation.
#[test]
fn the_traders_words_are_only_those_they_typed() {
    let c = db();
    let conv = create_conversation(&c, "trader", None, "chat", t0()).unwrap();
    add_message(&c, conv.id, "user", "typed", None, None, t0()).unwrap();
    for origin in [
        TurnOrigin::Routine,
        TurnOrigin::CheckBack,
        TurnOrigin::Watch,
    ] {
        let new = NewMessage {
            role: "user",
            content: "sent to the webhook",
            tools: None,
            notices: None,
            sent_mid_turn: false,
            origin: Some(origin),
        };
        insert_message(&c, conv.id, &new, t0()).unwrap();
    }
    let report = json!([{"type": "report", "routine": "Brief"}]);
    add_message(
        &c,
        conv.id,
        "assistant",
        "reported",
        None,
        Some(&report),
        t0(),
    )
    .unwrap();
    let there = json!([{"type": "run_options"}, among_others()]);
    let in_a_channel = Some(&there);
    add_message(&c, conv.id, "user", "said", None, in_a_channel, t0()).unwrap();
    let words = trader_messages(&c, conv.id, 10).unwrap();
    let words: Vec<&str> = words.iter().map(|(text, _)| text.as_str()).collect();
    assert!(words.contains(&"typed"));
    assert!(
        words.iter().all(|w| ["typed", ""].contains(w)),
        "{:?}",
        words
    );
}

#[test]
fn another_users_conversation_reads_as_absent() {
    let c = db();
    let conv = create_conversation(&c, "trader", None, "chat", t0()).unwrap();
    assert!(get_conversation(&c, conv.id, "someone").unwrap().is_none());
    assert!(!delete_conversation(&c, conv.id, "someone").unwrap());
    assert!(
        update_conversation(&c, conv.id, "someone", Some("x"), None, t0())
            .unwrap()
            .is_none()
    );
}

#[test]
fn listing_filters_surfaces_and_orders_newest_first() {
    let c = db();
    let a = create_conversation(&c, "trader", None, "chat", t0()).unwrap();
    let b = create_conversation(&c, "trader", None, "voice", t0() + Duration::seconds(1)).unwrap();
    let other = create_conversation(&c, "trader", None, "chart", t0() + Duration::seconds(2));
    let other = other.unwrap();
    let beside = Some(beside_chart::OPENED_BESIDE_CHART);
    let listed = list_conversations(&c, "trader", &[], OfBot::One(None), beside, 100).unwrap();
    assert_eq!(listed.iter().map(|x| x.id).collect::<Vec<_>>(), [other.id]);
    let both = list_conversations(
        &c,
        "trader",
        &["chat".into(), "voice".into()],
        OfBot::Any,
        None,
        100,
    )
    .unwrap();
    assert_eq!(
        both.iter().map(|x| x.id).collect::<Vec<_>>(),
        vec![other.id, b.id, a.id]
    );
    assert_eq!(
        list_conversations(&c, "trader", &[], OfBot::Any, None, 2)
            .unwrap()
            .len(),
        2
    );
}

#[test]
fn truncation_removes_the_message_and_everything_after() {
    let c = db();
    let conv = create_conversation(&c, "trader", None, "chat", t0()).unwrap();
    let ids: Vec<i64> = (0..4)
        .map(|i| {
            add_message(&c, conv.id, "user", &i.to_string(), None, None, t0())
                .unwrap()
                .unwrap()
                .id
        })
        .collect();
    let done = truncate_from(&c, conv.id, ids[1], t0()).unwrap();
    let Truncated::Removed(removed, _) = done else {
        panic!("{:?}", done)
    };
    assert_eq!(
        removed.iter().map(|m| m.id).collect::<Vec<_>>(),
        ids[1..].to_vec()
    );
    assert_eq!(list_messages(&c, conv.id, 500).unwrap().len(), 1);
}

/// The runs a new turn of a chat without a divider replays.
fn history(c: &Connection, conversation: i64, session: &str) -> Vec<String> {
    past(c, conversation, Some(session)).unwrap().runs
}

#[test]
fn history_is_the_last_eight_completed_runs_oldest_first() {
    let c = db();
    let conv = create_conversation(&c, "trader", None, "chat", t0()).unwrap();
    let ended = ["completed", "cancelled", "completed", "error", "paused"];
    for (i, status) in ended.iter().chain(&["completed"; 7]).enumerate() {
        let id = format!("r{}", i);
        let at = t0() + Duration::seconds(i as i64);
        insert_run(&c, &id, conv.id, "s", at).unwrap();
        save_run(&c, &id, status, &format!("[\"{}\"]", id), at).unwrap();
    }
    let runs =
        |ids: &[i64]| -> Vec<String> { ids.iter().map(|i| format!("[\"r{}\"]", i)).collect() };
    let now = history(&c, conv.id, "s");
    assert_eq!(now, runs(&[2, 5, 6, 7, 8, 9, 10, 11]));
    assert_eq!(delete_runs(&c, &["r2".into(), "nope".into()]).unwrap(), 1);
    let now = history(&c, conv.id, "s");
    assert_eq!(now, runs(&[0, 5, 6, 7, 8, 9, 10, 11]));
    assert!(history(&c, conv.id, "another").is_empty());
    assert!(past(&c, conv.id, None).unwrap().runs.is_empty());
}

fn paused(c: &Connection, run: &str, at: DateTime<Utc>) {
    let conv = create_conversation(c, "trader", None, "chat", at).unwrap();
    save_paused(
        c,
        &PausedRow {
            run_id: run.into(),
            conversation_id: conv.id,
            session_id: "s".into(),
            user_id: "trader".into(),
            pending: "{}".into(),
            paused_at: stamp(at),
            expires_at: stamp(at + Duration::minutes(10)),
        },
    )
    .unwrap();
}

/// D-021 on the web: approving from two tabs resumed the run twice. The
/// claim is one statement, so the second approval finds it taken.
#[test]
fn a_paused_run_is_claimed_once() {
    let c = db();
    paused(&c, "r1", t0());
    let now = t0() + Duration::minutes(1);
    assert!(matches!(
        claim_paused(&c, "r1", "trader", now).unwrap(),
        Claim::Claimed(_)
    ));
    assert_eq!(
        claim_paused(&c, "r1", "trader", now).unwrap(),
        Claim::AlreadyAnswered
    );
    release_paused(&c, "r1").unwrap();
    assert_eq!(
        claim_paused(&c, "r1", "trader", now).unwrap(),
        Claim::AlreadyAnswered
    );
    assert_eq!(
        claim_paused(&c, "r1", "other", now).unwrap(),
        Claim::NotFound
    );
}

#[test]
fn a_paused_run_expires_after_ten_minutes() {
    let c = db();
    paused(&c, "r1", t0());
    let late = t0() + Duration::minutes(10);
    assert_eq!(
        claim_paused(&c, "r1", "trader", late).unwrap(),
        Claim::Expired
    );
    assert_eq!(
        claim_paused(&c, "r1", "trader", t0()).unwrap(),
        Claim::Expired
    );
}

#[test]
fn deleting_a_conversation_takes_its_runs_and_paused_runs() {
    let c = db();
    paused(&c, "r1", t0());
    let conv = list_conversations(&c, "trader", &[], OfBot::Any, None, 1).unwrap()[0].clone();
    insert_run(&c, "r1", conv.id, "s", t0()).unwrap();
    assert!(delete_conversation(&c, conv.id, "trader").unwrap());
    assert_eq!(
        claim_paused(&c, "r1", "trader", t0()).unwrap(),
        Claim::NotFound
    );
    assert!(run_messages(&c, "r1").unwrap().is_none());
}

#[test]
fn a_run_left_running_by_a_quit_is_closed_and_never_replayed() {
    let c = db();
    let conv = create_conversation(&c, "trader", None, "chat", t0()).unwrap();
    insert_run(&c, "r1", conv.id, "s", t0()).unwrap();
    assert_eq!(close_interrupted_runs(&c, t0()).unwrap(), 1);
    assert!(history(&c, conv.id, "s").is_empty());
}

/// A database an older version left: a chat was deleted, and other tables
/// still name it.
fn from_before_the_floor(named: &str) -> Connection {
    let c = Connection::open_in_memory().unwrap();
    // The older build's rows were written with the check off, or by hand.
    c.execute_batch("PRAGMA foreign_keys=OFF;").unwrap();
    migrate(&c).unwrap();
    c.execute_batch(
        "INSERT INTO ag_conversation (id, user_id, title, created_at, updated_at)
         VALUES (4, 'trader', 'Kept', 't', 't');",
    )
    .unwrap();
    c.execute_batch(named).unwrap();
    migrate_identity(&c).unwrap();
    beside_chart::migrate(&c).unwrap();
    crate::agent::bots::setup::store::migrate(&c).unwrap();
    crate::agent::follow_ups::store::migrate(&c).unwrap();
    crate::agent::apps::store::migrate(&c).unwrap();
    crate::agent::unattended::store::migrate(&c).unwrap();
    crate::agent::inbox::store::migrate(&c).unwrap();
    crate::agent::routines::store::migrate(&c).unwrap();
    crate::agent::routines::store::reports::migrate(&c).unwrap();
    crate::agent::check_backs::store::migrate(&c).unwrap();
    crate::agent::watches::store::migrate(&c).unwrap();
    c
}

/// The web's `test_a_new_chat_is_never_given_the_id_of_a_deleted_one`,
/// `test_a_store_from_before_the_floor_reuses_no_id_once_started` and
/// `test_a_store_from_before_the_floor_numbers_past_a_deleted_chat_a_table_names`.
#[test]
fn a_new_chat_is_never_given_the_id_of_a_deleted_one() {
    let c = db();
    let one = create_conversation(&c, "trader", None, "chat", t0()).unwrap();
    assert!(delete_conversation(&c, one.id, "trader").unwrap());
    let two = create_conversation(&c, "trader", None, "chat", t0()).unwrap();
    assert!(two.id > one.id);
    for (named, next) in [
        ("", 5),
        (
            "INSERT INTO ag_message (conversation_id, role, created_at) VALUES (9, 'user', 't');",
            10,
        ),
        (
            "INSERT INTO ag_run (run_id, conversation_id, session_id, status, created_at, updated_at)
             VALUES ('r', 11, 's', 'completed', 't', 't');",
            12,
        ),
        (
            "INSERT INTO ag_paused_run (run_id, conversation_id, session_id, user_id, state, pending, paused_at, expires_at)
             VALUES ('r', 13, 's', 'trader', 'paused', '{}', 't', 't');",
            14,
        ),
    ] {
        let c = from_before_the_floor(named);
        // Run again, as on a database the migration was cut short on.
        migrate_identity(&c).unwrap();
        let kept = get_conversation(&c, 4, "trader").unwrap().unwrap();
        assert_eq!((kept.title.as_deref(), kept.bot_id), (Some("Kept"), None));
        let new = create_conversation(&c, "trader", None, "chat", t0()).unwrap();
        assert_eq!(new.id, next, "{}", named);
    }
    raise_id_floor(&c, 40).unwrap();
    raise_id_floor(&c, 12).unwrap();
    let past = create_conversation(&c, "trader", None, "chat", t0()).unwrap();
    assert_eq!(past.id, 41, "the floor only rises");
}

/// The web's `test_nothing_is_written_into_a_deleted_chat`.
#[test]
fn nothing_is_written_into_a_deleted_chat() {
    let c = db();
    let conv = create_conversation(&c, "trader", None, "chat", t0()).unwrap();
    delete_conversation(&c, conv.id, "trader").unwrap();
    let late = add_message(&c, conv.id, "assistant", "late", None, None, t0()).unwrap();
    assert!(late.is_none());
    let rows: i64 = c
        .query_row("SELECT COUNT(*) FROM ag_message", [], |r| r.get(0))
        .unwrap();
    assert_eq!(rows, 0);
}

#[test]
fn only_an_approval_that_still_waits_is_open() {
    let c = db();
    paused(&c, "r1", t0());
    let conv: i64 = c
        .query_row("SELECT conversation_id FROM ag_paused_run", [], |r| {
            r.get(0)
        })
        .unwrap();
    let open = |at| open_approvals(&c, conv, at).unwrap();
    assert_eq!(open(t0()), ["r1"]);
    assert!(open(t0() + Duration::minutes(10)).is_empty(), "expired");
    claim_paused(&c, "r1", "trader", t0()).unwrap();
    assert!(open(t0()).is_empty(), "answered");
}

/// A chat waits for the trader while a card is open: an approval, or the
/// question its last answer ends with. Whatever they say next answers it.
#[test]
fn a_chat_awaits_the_trader_until_their_next_message() {
    let c = db();
    paused(&c, "r1", t0());
    let conv: i64 = c
        .query_row("SELECT conversation_id FROM ag_paused_run", [], |r| {
            r.get(0)
        })
        .unwrap();
    let later = t0() + Duration::minutes(10);
    assert!(awaits_trader(&c, conv, t0()).unwrap());
    assert!(!awaits_trader(&c, conv, later).unwrap(), "expired");
    let said = |role, notices: Value| {
        add_message(&c, conv, role, "x", None, Some(&notices), later).unwrap();
        awaits_trader(&c, conv, later).unwrap()
    };
    let asked = json!([{"type": "question", "id": "q_1", "questions": []}, {"type": "run"}]);
    assert!(!said("assistant", json!([{"type": "notice"}])));
    assert!(said("assistant", asked.clone()));
    assert!(!said("user", json!([])));
    assert!(said("assistant", asked));
}

/// The web's `_question_row` (D-004): a resume takes its run options from
/// the question that opened the run, never from a message sent into its
/// answer, and not from a later question either.
#[test]
fn a_paused_run_was_asked_its_question_and_what_was_sent_into_it() {
    let c = db();
    let conv = create_conversation(&c, "trader", None, "chat", t0())
        .unwrap()
        .id;
    let add = |role: &str, content: &str, sent_mid_turn: bool| {
        let message = NewMessage {
            role,
            content,
            tools: None,
            notices: None,
            sent_mid_turn,
            origin: None,
        };
        insert_message(&c, conv, &message, t0())
            .unwrap()
            .unwrap()
            .id
    };
    let asked = |run: &str| -> Vec<String> {
        words_of_run(&c, conv, run)
            .unwrap()
            .into_iter()
            .map(|m| m.content)
            .collect()
    };
    assert!(asked("r1").is_empty());
    add("user", "earlier", false);
    add("assistant", "yes", false);
    let question = add("user", "buy 1 SBIN", false);
    add("assistant", "Looking", false);
    let sent_in = add("user", "make it 2", true);
    add("user", "as CNC", true);
    add("assistant", "", false);
    let pause = |pending: Value| {
        save_paused(
            &c,
            &PausedRow {
                run_id: "r1".into(),
                conversation_id: conv,
                session_id: "s".into(),
                user_id: "trader".into(),
                pending: pending.to_string(),
                paused_at: stamp(t0()),
                expires_at: stamp(t0() + Duration::minutes(10)),
            },
        )
        .unwrap();
    };
    let whole = ["buy 1 SBIN", "make it 2", "as CNC"];
    pause(json!({"user_message_id": question}));
    assert_eq!(asked("r1"), whole);
    add("user", "and why?", false);
    assert_eq!(asked("r1"), whole, "a later question is not this run's");
    assert_eq!(asked("another run"), ["and why?"]);
    // A run kept before its question was named, or one that names a message
    // sent into an answer.
    for pending in [
        json!({"user_message_id": ""}),
        json!({"user_message_id": sent_in}),
        json!({}),
    ] {
        pause(pending);
        assert_eq!(asked("r1"), ["and why?"]);
    }
}

/// The web's `test_the_migration_makes_the_panels_chats_the_builtin_bots_and_reverts`:
/// on a database in use, and run again.
#[test]
fn the_panels_chats_of_before_become_the_built_in_bots() {
    let c = Connection::open_in_memory().unwrap();
    migrate(&c).unwrap();
    migrate_identity(&c).unwrap();
    for (surface, bot) in [
        ("chart", None),
        ("chat", None),
        ("voice", None),
        ("chat", Some(7)),
    ] {
        c.execute(
            "INSERT INTO ag_conversation (user_id, surface, bot_id, created_at, updated_at)
             VALUES ('trader', ?1, ?2, '2026-12-01 09:00:00.000000', '2026-12-01 09:00:00.000000')",
            params![surface, bot],
        )
        .unwrap();
    }
    for _ in 0..2 {
        beside_chart::migrate(&c).unwrap();
        let mut read = c
            .prepare("SELECT surface, opened_on, bot_id FROM ag_conversation ORDER BY id")
            .unwrap();
        let rows: Vec<(String, Option<String>, Option<i64>)> = read
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
            .unwrap()
            .collect::<rusqlite::Result<_>>()
            .unwrap();
        assert_eq!(
            rows,
            [
                ("chat".to_string(), Some("trading".to_string()), None),
                ("chat".to_string(), None, None),
                ("voice".to_string(), None, None),
                ("chat".to_string(), None, Some(7)),
            ]
        );
    }
}
