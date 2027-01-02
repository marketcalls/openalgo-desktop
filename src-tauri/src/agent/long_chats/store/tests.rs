//! What a turn reads of its chat around a divider, and when one may be
//! drawn: the cases of the web's `test/test_agent_compaction.py` and
//! `test_agent_fresh_start.py` that are decided in the database.

use super::*;
use crate::agent::conversations::store::{
    add_message, awaits_trader, beside_chart, create_conversation, delete_runs, insert_run,
    list_messages, migrate, migrate_identity, save_paused, save_run, stamp, truncate_from,
    PausedRow,
};
use crate::agent::follow_ups::store as waiting;
use chrono::{Duration, TimeZone};

const SESSION: &str = "s";
const SUMMARY: &str = "The operator watches NIFTY.";

fn now() -> DateTime<Utc> {
    Utc.with_ymd_and_hms(2027, 1, 1, 5, 0, 0).unwrap()
}

fn db() -> (Connection, i64) {
    let c = Connection::open_in_memory().unwrap();
    c.execute_batch("PRAGMA foreign_keys=ON;").unwrap();
    migrate(&c).unwrap();
    migrate_identity(&c).unwrap();
    beside_chart::migrate(&c).unwrap();
    waiting::migrate(&c).unwrap();
    crate::agent::unattended::store::migrate(&c).unwrap();
    crate::agent::inbox::store::migrate(&c).unwrap();
    crate::agent::check_backs::store::migrate(&c).unwrap();
    crate::agent::watches::store::migrate(&c).unwrap();
    let chat = create_conversation(&c, "trader", None, "chat", now()).unwrap();
    (c, chat.id)
}

fn say(c: &Connection, chat: i64, role: &str, content: &str, notices: &Value) -> i64 {
    add_message(c, chat, role, content, None, Some(notices), now())
        .unwrap()
        .unwrap()
        .id
}

/// A question and its answer, by a run that ended as `status`; the
/// question's row.
fn exchange(c: &Connection, chat: i64, i: usize, status: &str) -> i64 {
    let question = say(c, chat, "user", &format!("question {}", i), &json!([]));
    let run = format!("run-{}", i);
    insert_run(c, &run, chat, SESSION, now()).unwrap();
    save_run(c, &run, status, &run, now()).unwrap();
    let notices = json!([{"type": "run", "run_id": run}]);
    say(c, chat, "assistant", &format!("answer {}", i), &notices);
    question
}

/// A chat of `n` exchanges; the rows of its questions.
fn chat_of(n: usize) -> (Connection, i64, Vec<i64>) {
    let (c, chat) = db();
    let questions = (0..n).map(|i| exchange(&c, chat, i, "completed")).collect();
    (c, chat, questions)
}

fn fold(c: &Connection, chat: i64, keep: usize, words: &str) -> Option<Message> {
    let work = work(c, chat, keep).unwrap()?;
    let go_on = CancellationToken::new();
    add_summary(c, chat, &work, words, CompactedBy::Auto, &go_on, now()).unwrap()
}

fn reads(c: &Connection, chat: i64) -> Past {
    past(c, chat, Some(SESSION)).unwrap()
}

fn runs(ids: std::ops::Range<usize>) -> Vec<String> {
    ids.map(|i| format!("run-{}", i)).collect()
}

/// The web's `TestDue`, as its `due` answered each recorded chat.
#[test]
fn a_summary_is_due_when_the_web_says_so() {
    let web: Value = serde_json::from_str(include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/fixtures/agent/compaction.json"
    )))
    .unwrap();
    for case in web["due"].as_array().unwrap() {
        let (c, chat) = db();
        for row in case["rows"].as_array().unwrap() {
            c.execute(
                "INSERT INTO ag_message (id, conversation_id, role, content, notices, created_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, '')",
                params![
                    row["id"].as_i64(),
                    chat,
                    row["role"].as_str(),
                    row["content"].as_str(),
                    row["notices"].to_string()
                ],
            )
            .unwrap();
        }
        let keep = due(&c, chat).unwrap();
        assert_eq!(json!(keep), case["keep"], "{}", case["name"]);
    }
}

/// The web's `test_the_older_turns_become_one_summary_row` and
/// `test_after_a_fold_the_turn_replays_only_the_kept_runs`.
#[test]
fn the_older_turns_become_one_row_and_are_not_replayed() {
    let (c, chat, questions) = chat_of(8);
    let before = reads(&c, chat);
    assert_eq!((before.runs, before.summary), (runs(0..8), None));
    let work = work(&c, chat, 4).unwrap().unwrap();
    assert!(work.turns.contains("question 3") && work.turns.contains("answer 3"));
    assert!(!work.turns.contains("question 4") && work.previous.is_empty());
    let row = fold(&c, chat, 4, SUMMARY).unwrap();
    assert_eq!((row.role.as_str(), row.content.as_str()), (ROLE, SUMMARY));
    assert_eq!(
        row.notices,
        json!([{"type": "compaction", "by": "auto",
                "first_kept_message_id": questions[4], "folded_messages": 8}])
    );
    let after = reads(&c, chat);
    assert_eq!(after.runs, runs(4..8));
    assert_eq!(
        after.summary,
        Some(Summary {
            id: row.id,
            by: CompactedBy::Auto,
            text: SUMMARY.into(),
            unseen: true
        })
    );
    assert_eq!(due(&c, chat).unwrap(), None, "counted from the summary on");
    assert_eq!(list_messages(&c, chat, 500).unwrap().len(), 17, "all stay");
}

/// The web's `test_once_a_question_follows_the_summary_it_has_been_shown` and
/// `test_the_replay_never_exceeds_the_window`.
#[test]
fn a_summary_is_told_once_and_the_window_stays_eight() {
    let (c, chat, _) = chat_of(8);
    fold(&c, chat, 4, SUMMARY).unwrap();
    for i in 8..14 {
        exchange(&c, chat, i, "completed");
    }
    let past = reads(&c, chat);
    assert_eq!(past.runs, runs(6..14));
    assert!(past.summary.is_some_and(|s| !s.unseen));
}

/// The web's `test_a_second_fold_merges_the_first_and_reads_only_what_followed`.
#[test]
fn a_second_summary_builds_on_the_first() {
    let (c, chat, _) = chat_of(8);
    fold(&c, chat, 4, SUMMARY).unwrap();
    for i in 8..12 {
        exchange(&c, chat, i, "completed");
    }
    let again = work(&c, chat, 2).unwrap().unwrap();
    assert_eq!(again.previous, SUMMARY);
    assert!(again.turns.contains("question 4") && again.turns.contains("question 9"));
    assert!(!again.turns.contains("question 3") && !again.turns.contains("question 10"));
    assert!(!again.turns.contains(SUMMARY), "it is no turn");
}

/// The web's `test_a_chat_no_longer_than_what_is_kept_is_not_folded`.
#[test]
fn a_short_chat_is_left_alone() {
    let (c, chat, _) = chat_of(2);
    assert_eq!(work(&c, chat, 2).unwrap(), None);
    assert_eq!(refused_by_hand(&c, chat, now()).unwrap(), None);
    let (c, chat, _) = chat_of(1);
    assert_eq!(
        refused_by_hand(&c, chat, now()).unwrap(),
        Some(NotNow::TooShort)
    );
}

/// A message sent into an answer belongs to that answer's turn: the web cuts
/// there, and the model then reads half a turn.
#[test]
fn a_turn_is_never_cut_in_two() {
    let (c, chat, questions) = chat_of(2);
    c.execute(
        "UPDATE ag_message SET sent_mid_turn = 1 WHERE id = ?1",
        [questions[1]],
    )
    .unwrap();
    assert_eq!(work(&c, chat, 1).unwrap(), None, "one turn, two messages");
    let third = exchange(&c, chat, 2, "completed");
    let work = work(&c, chat, 1).unwrap().unwrap();
    assert_eq!((work.first_kept, work.folded), (third, 4));
}

/// The web's `test_a_summary_s_window_never_reaches_a_turn_it_summarised`.
#[test]
fn a_turn_that_did_not_finish_pulls_no_older_one_in() {
    let (c, chat, _) = chat_of(8);
    fold(&c, chat, 1, SUMMARY).unwrap();
    exchange(&c, chat, 8, "cancelled");
    exchange(&c, chat, 9, "error");
    assert_eq!(reads(&c, chat).runs, runs(7..8));
}

/// An edit takes the lock a summary is stored under, and says first that it
/// is not wanted: what the trader edited away is in neither.
#[test]
fn a_summary_that_was_stopped_is_not_kept() {
    let (c, chat, _) = chat_of(3);
    let work = work(&c, chat, 1).unwrap().unwrap();
    let stop = CancellationToken::new();
    stop.cancel();
    let row = add_summary(&c, chat, &work, SUMMARY, CompactedBy::Auto, &stop, now()).unwrap();
    assert_eq!(row, None);
    assert_eq!(reads(&c, chat).summary, None);
}

#[test]
fn an_edit_above_a_divider_takes_it_away() {
    for fresh in [false, true] {
        let (c, chat, questions) = chat_of(8);
        if fresh {
            assert!(matches!(
                start_fresh(&c, chat, now()).unwrap(),
                Fresh::Started(_)
            ));
            assert!(reads(&c, chat).runs.is_empty());
        } else {
            fold(&c, chat, 4, SUMMARY).unwrap();
        }
        truncate_from(&c, chat, questions[2], now()).unwrap();
        delete_runs(&c, &runs(2..8)).unwrap();
        let past = reads(&c, chat);
        assert_eq!((past.runs, past.summary), (runs(0..2), None));
    }
}

/// The web's `TestFreshStart`: nothing above the line is read, whatever
/// stands there, and nothing is deleted.
#[test]
fn nothing_above_a_fresh_start_is_read() {
    let (c, chat, _) = chat_of(8);
    fold(&c, chat, 4, SUMMARY).unwrap();
    let Fresh::Started(row) = start_fresh(&c, chat, now()).unwrap() else {
        panic!("not started");
    };
    assert_eq!((row.role.as_str(), row.content.as_str()), (ROLE, ""));
    assert_eq!(row.notices, json!([{"type": "compaction", "by": "fresh"}]));
    assert_eq!(reads(&c, chat), Past::default());
    assert_eq!(list_messages(&c, chat, 500).unwrap().len(), 18);
    for i in 8..11 {
        exchange(&c, chat, i, "completed");
    }
    assert_eq!(reads(&c, chat).runs, runs(8..11));
    assert_eq!(due(&c, chat).unwrap(), None);
    let later = work(&c, chat, 1).unwrap().unwrap();
    assert!(later.previous.is_empty(), "not the summary from before it");
    assert!(later.turns.starts_with("Operator: question 8"));
}

/// The web's `test_an_empty_chat_has_nothing_to_start_fresh_from`,
/// `test_twice_in_a_row_is_once` and
/// `test_a_fresh_start_waits_for_every_approval_open_in_the_chat`.
#[test]
fn a_fresh_start_is_refused_where_there_is_no_reason_for_one() {
    let (c, chat) = db();
    assert_eq!(start_fresh(&c, chat, now()).unwrap(), Fresh::Empty);
    exchange(&c, chat, 0, "completed");
    save_paused(
        &c,
        &PausedRow {
            run_id: "waits".into(),
            conversation_id: chat,
            session_id: SESSION.into(),
            user_id: "trader".into(),
            pending: "{}".into(),
            paused_at: stamp(now()),
            expires_at: stamp(now() + Duration::minutes(10)),
        },
    )
    .unwrap();
    assert_eq!(start_fresh(&c, chat, now()).unwrap(), Fresh::AwaitsApproval);
    exchange(&c, chat, 1, "completed");
    assert_eq!(
        refused_by_hand(&c, chat, now()).unwrap(),
        Some(NotNow::AwaitsApproval)
    );
    let later = now() + Duration::minutes(11);
    assert_eq!(refused_by_hand(&c, chat, later).unwrap(), None, "expired");
    assert!(matches!(
        start_fresh(&c, chat, later).unwrap(),
        Fresh::Started(_)
    ));
    assert_eq!(start_fresh(&c, chat, later).unwrap(), Fresh::Already);
    assert_eq!(start_fresh(&c, 999, later).unwrap(), Fresh::Empty);
}

/// The web's `TestUndo`.
#[test]
fn a_fresh_start_is_taken_back_only_while_nothing_follows_it() {
    let (c, chat, _) = chat_of(3);
    let started = |c: &Connection| match start_fresh(c, chat, now()).unwrap() {
        Fresh::Started(row) => row.id,
        other => panic!("{:?}", other),
    };
    let line = started(&c);
    assert!(
        !undo_fresh_start(&c, chat, line - 1, now()).unwrap(),
        "an answer"
    );
    assert!(
        !undo_fresh_start(&c, chat + 1, line, now()).unwrap(),
        "elsewhere"
    );
    assert!(undo_fresh_start(&c, chat, line, now()).unwrap());
    assert_eq!(reads(&c, chat).runs, runs(0..3), "all read again");
    let line = started(&c);
    exchange(&c, chat, 3, "completed");
    assert!(!undo_fresh_start(&c, chat, line, now()).unwrap());
    let summary = fold(&c, chat, 1, SUMMARY);
    assert!(summary.is_none(), "one turn since the line");
    exchange(&c, chat, 4, "completed");
    let summary = fold(&c, chat, 1, SUMMARY).unwrap();
    assert!(!undo_fresh_start(&c, chat, summary.id, now()).unwrap());
}

/// A card the model put to the trader still waits when only a summary
/// follows it, so nothing in the list is asked past it. A fresh start leaves
/// it behind.
#[test]
fn a_question_still_waits_behind_a_summary_and_not_behind_a_fresh_start() {
    let (c, chat, _) = chat_of(2);
    let card = json!([{"type": "question", "id": "q", "questions": []}]);
    say(&c, chat, "user", "which one?", &json!([]));
    say(&c, chat, "assistant", "Pick one.", &card);
    assert!(awaits_trader(&c, chat, now()).unwrap());
    fold(&c, chat, 1, SUMMARY).unwrap();
    assert!(awaits_trader(&c, chat, now()).unwrap());
    start_fresh(&c, chat, now()).unwrap();
    assert!(!awaits_trader(&c, chat, now()).unwrap());
}

/// What the web tools may take words from is what the trader typed: a
/// summary is the model's account of it, a web page's words included.
#[test]
fn a_summary_gives_the_trader_no_words() {
    let (c, chat, _) = chat_of(3);
    fold(&c, chat, 1, "The page names ZYXWCORP.").unwrap();
    let typed = crate::agent::chat::operator_history::read(&c, chat);
    assert!(typed.contains("question 2"), "{}", typed);
    assert!(!typed.contains("ZYXWCORP"), "{}", typed);
}

/// A summary is read as what was said: what OpenAlgo started an answer with
/// is not put into the trader's mouth.
#[test]
fn a_summary_tells_what_openalgo_started_from_what_the_trader_asked() {
    let (c, chat, _) = chat_of(12);
    c.execute(
        "UPDATE ag_message SET origin = 'check_back' WHERE content = 'question 2'",
        [],
    )
    .unwrap();
    let work = work(&c, chat, 4).unwrap().unwrap();
    assert!(
        work.turns.contains("OpenAlgo: question 2"),
        "{}",
        work.turns
    );
    assert!(
        work.turns.contains("Operator: question 1"),
        "{}",
        work.turns
    );
    assert!(!work.turns.contains("Operator: question 2"));
}
