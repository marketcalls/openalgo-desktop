//! The waiting list and the one decision, with no run behind them: the
//! web's `test/test_agent_follow_ups.py` (its decision and row cases) and
//! `test/test_agent_queue.py`. What a whole answer does with a message is in
//! `chat::tests::follow_ups`.

use super::admission::{admit, as_one, newest_chart, next_question, Admission, FollowUp, Hold};
use super::admission::{Situation, CHART};
use super::owners::Owners;
use super::store::*;
use crate::agent::chat::request::MAX_MESSAGE_CHARS;
use crate::agent::conversations::store as conversations;
use crate::agent::conversations::store::{list_messages, PausedRow};
use crate::agent::run::steering::Switches;
use chrono::{DateTime, Duration, TimeZone, Utc};
use rusqlite::Connection;
use serde_json::{json, Map, Value};
use std::collections::HashMap;

const USER: &str = "trader";

fn t0() -> DateTime<Utc> {
    Utc.with_ymd_and_hms(2026, 12, 15, 5, 0, 0).unwrap()
}

fn db() -> Connection {
    let c = Connection::open_in_memory().unwrap();
    c.execute_batch("PRAGMA foreign_keys=ON;").unwrap();
    conversations::migrate(&c).unwrap();
    conversations::migrate_identity(&c).unwrap();
    conversations::beside_chart::migrate(&c).unwrap();
    crate::agent::bots::setup::store::migrate(&c).unwrap();
    migrate(&c).unwrap();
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

fn chat(c: &Connection) -> i64 {
    conversations::create_conversation(c, USER, None, "chat", t0())
        .unwrap()
        .id
}

fn object(v: Value) -> Map<String, Value> {
    v.as_object().cloned().unwrap()
}

/// What a message is sent with unless a test says otherwise.
fn usual() -> Map<String, Value> {
    object(json!({"trading_enabled": false, "surface": "chat", "web_search": true}))
}

fn with(more: Value) -> Map<String, Value> {
    let mut options = usual();
    options.extend(object(more));
    options
}

struct Sent<'a> {
    content: &'a str,
    options: Map<String, Value>,
    files: Vec<Value>,
    at: DateTime<Utc>,
}

fn sent(content: &str) -> Sent<'_> {
    Sent {
        content,
        options: usual(),
        files: Vec::new(),
        at: t0(),
    }
}

fn keep_it(c: &Connection, chat: i64, m: Sent<'_>) -> Kept {
    let attachments = json!([{"name": "a.png", "data": "x"}]);
    let new = NewWaiting {
        conversation_id: chat,
        user_id: USER,
        content: m.content,
        options: &m.options,
        files: &m.files,
        attachments: (!m.files.is_empty()).then_some(&attachments),
    };
    keep(c, &new, m.at).unwrap()
}

fn queue_it(c: &Connection, chat: i64, m: Sent<'_>) -> Waiting {
    match keep_it(c, chat, m) {
        Kept::Waits(w) => w,
        other => panic!("{:?}", other),
    }
}

fn queue(c: &Connection, chat: i64, content: &str) -> Waiting {
    queue_it(c, chat, sent(content))
}

fn words(rows: &[Waiting]) -> Vec<&str> {
    rows.iter().map(|m| m.content.as_str()).collect()
}

fn waiting(c: &Connection, chat: i64) -> Vec<Waiting> {
    list(c, chat).unwrap()
}

/// An approval open in the chat until ten minutes after `t0`.
fn open_card(c: &Connection, chat: i64) {
    let row = PausedRow {
        run_id: "r1".into(),
        conversation_id: chat,
        session_id: "s".into(),
        user_id: USER.into(),
        pending: "{}".into(),
        paused_at: conversations::stamp(t0()),
        expires_at: conversations::stamp(t0() + Duration::minutes(10)),
    };
    conversations::save_paused(c, &row).unwrap();
}

const QUIET: Switches = Switches {
    trading: false,
    web_search: true,
    beside_chart: false,
};

/// The web's `test_admission_steers_only_what_the_running_turn_can_take`,
/// with the desktop's two rules: no approval is passed, whatever was chosen,
/// and a message goes only into an answer with its own switches, on its own
/// page.
#[test]
fn a_message_goes_into_an_answer_only_when_that_can_take_it() {
    let c = db();
    let id = chat(&c);
    let plain = vec![queue(&c, id, "And my positions?")];
    let trading = vec![queue_it(
        &c,
        id,
        Sent {
            options: with(json!({"trading_enabled": true})),
            ..sent("Buy 1 SBIN")
        },
    )];
    let offline = vec![queue_it(
        &c,
        id,
        Sent {
            options: with(json!({"web_search": false})),
            ..sent("No web for this one")
        },
    )];
    let files = vec![queue_it(
        &c,
        id,
        Sent {
            files: vec![json!({"name": "a.png", "kind": "image"})],
            ..sent("What is on this chart?")
        },
    )];
    let beside = vec![queue_it(
        &c,
        id,
        Sent {
            options: with(json!({"surface": "chart"})),
            ..sent("And this one?")
        },
    )];
    let takes = Situation::Answering(Some(QUIET));
    let takes_beside = Situation::Answering(Some(Switches {
        beside_chart: true,
        ..QUIET
    }));
    let takes_none = Situation::Answering(None);
    let wait = Admission::Wait;
    for (choice, now, messages, expected) in [
        (FollowUp::Steer, takes, &plain, Admission::Steer),
        (FollowUp::Queue, takes, &plain, wait(None)),
        (FollowUp::Restart, takes, &plain, wait(Some(Hold::Restart))),
        (FollowUp::Steer, takes_none, &plain, wait(None)),
        (FollowUp::Steer, takes, &files, wait(Some(Hold::Files))),
        (FollowUp::Steer, takes, &trading, wait(Some(Hold::Switches))),
        (FollowUp::Steer, takes, &offline, wait(Some(Hold::Switches))),
        (FollowUp::Steer, takes, &beside, wait(Some(Hold::Page))),
        (
            FollowUp::Steer,
            takes_beside,
            &plain,
            wait(Some(Hold::Page)),
        ),
        (FollowUp::Steer, takes_beside, &beside, Admission::Steer),
        (FollowUp::Steer, Situation::Free, &plain, wait(None)),
        (FollowUp::Restart, Situation::Free, &plain, wait(None)),
    ] {
        assert_eq!(
            admit(choice, now, messages),
            expected,
            "{:?} {:?} {:?}",
            choice,
            now,
            words(messages)
        );
    }
    for choice in [FollowUp::Steer, FollowUp::Queue, FollowUp::Restart] {
        assert_eq!(
            admit(choice, Situation::WaitsForTrader, &plain),
            wait(Some(Hold::Person)),
            "{:?}",
            choice
        );
    }
}

/// The web's `test_an_unknown_follow_up_is_refused_and_none_means_the_default`.
#[test]
fn an_unknown_follow_up_is_refused_and_none_means_the_usual_one() {
    let parse = |raw: Value| FollowUp::parse(Some(&raw), FollowUp::Steer);
    assert_eq!(
        FollowUp::parse(None, FollowUp::Queue).unwrap(),
        FollowUp::Queue
    );
    assert_eq!(parse(Value::Null).unwrap(), FollowUp::Steer);
    assert_eq!(parse(json!("queue")).unwrap(), FollowUp::Queue);
    assert_eq!(parse(json!("restart")).unwrap(), FollowUp::Restart);
    for raw in [json!("later"), json!(1), json!({})] {
        let refused = parse(raw).unwrap_err();
        assert_eq!(refused.status, 400);
        assert_eq!(
            refused.message(),
            "follow_up must be one of: steer, queue, restart"
        );
    }
}

/// The web's `test_a_chat_holds_at_most_ten_waiting_questions` and
/// `test_questions_wait_oldest_first_and_are_taken_one_at_a_time`.
#[test]
fn at_most_ten_messages_wait_in_a_chat_oldest_first() {
    let c = db();
    let (id, other) = (chat(&c), chat(&c));
    for i in 0..MAX_WAITING {
        queue(&c, id, &format!("m{}", i));
    }
    assert_eq!(keep_it(&c, id, sent("one more")), Kept::Full);
    queue(&c, other, "elsewhere");
    let rows = waiting(&c, id);
    assert_eq!((rows.len(), rows[0].content.as_str()), (10, "m0"));
    assert!(rows.windows(2).all(|w| w[0].id < w[1].id));
    assert_eq!(counts(&c).unwrap(), HashMap::from([(id, 10), (other, 1)]));
    // A place is free again once one is gone.
    assert!(remove(&c, id, rows[3].id).unwrap());
    queue(&c, id, "one more");
}

/// The web's `test_a_question_is_removed_only_from_its_own_chat` and
/// `test_deleting_a_chat_deletes_its_waiting_questions`.
#[test]
fn a_message_belongs_to_its_chat() {
    let c = db();
    let (id, other) = (chat(&c), chat(&c));
    let m = queue(&c, id, "here");
    assert!(!remove(&c, other, m.id).unwrap());
    assert!(!mark_steering(&c, other, &[m.id]).unwrap());
    assert_eq!(
        ask(&c, other, &[m.id], "here", None, t0()).unwrap(),
        Asked::NotWaiting
    );
    let strangers = NewWaiting {
        conversation_id: id,
        user_id: "someone",
        content: "x",
        options: &usual(),
        files: &[],
        attachments: None,
    };
    assert_eq!(keep(&c, &strangers, t0()).unwrap(), Kept::NoChat);
    assert!(conversations::delete_conversation(&c, id, USER).unwrap());
    assert!(waiting(&c, id).is_empty());
    assert_eq!(keep_it(&c, id, sent("late")), Kept::NoChat);
    // Who sent a message is known by its number, so none is given twice.
    assert!(queue(&c, other, "next").id > m.id);
}

/// The web's `test_messages_queued_close_together_with_the_same_switches_run_as_one_turn`
/// and `test_a_message_queued_long_after_the_one_before_runs_on_its_own`.
#[test]
fn messages_sent_close_together_with_the_same_switches_are_one_question() {
    let c = db();
    let id = chat(&c);
    queue(&c, id, "Also show my positions");
    let near = Sent {
        at: t0() + Duration::seconds(120),
        ..sent("And the holdings")
    };
    queue_it(&c, id, near);
    let rows = waiting(&c, id);
    let group = next_question(&rows);
    assert_eq!(
        words(&group),
        ["Also show my positions", "And the holdings"]
    );
    assert_eq!(as_one(&group), "Also show my positions\n\nAnd the holdings");

    let late = Sent {
        at: t0() + Duration::seconds(241),
        ..sent("Afternoon")
    };
    queue_it(&c, id, late);
    assert_eq!(next_question(&waiting(&c, id)).len(), 2);

    for other in [
        json!({"web_search": false}),
        json!({"trading_enabled": true}),
        json!({"reasoning_effort": "high"}),
        json!({"surface": "chart"}),
    ] {
        let id = chat(&c);
        queue(&c, id, "First");
        let switched = Sent {
            options: with(other.clone()),
            ..sent("Second")
        };
        queue_it(&c, id, switched);
        queue(&c, id, "Third");
        let group = next_question(&waiting(&c, id));
        assert_eq!(words(&group), ["First"], "{}", other);
    }
}

/// The web's `test_a_message_with_files_runs_on_its_own`.
#[test]
fn a_message_with_files_is_asked_alone() {
    let c = db();
    let id = chat(&c);
    let picture = |content| Sent {
        files: vec![json!({"name": "a.png", "kind": "image"})],
        ..sent(content)
    };
    let first = queue_it(&c, id, picture("What is on this chart?"));
    queue_it(&c, id, picture("And on this one?"));
    queue(&c, id, "And NIFTY?");
    let rows = waiting(&c, id);
    assert_eq!(words(&next_question(&rows)), ["What is on this chart?"]);
    assert_eq!(words(&next_question(&rows[2..])), ["And NIFTY?"]);
    let files = attachments(&c, first.id).unwrap().unwrap();
    assert_eq!(files[0]["name"], "a.png");
    // The list says which files, never what is in them.
    let shown = first.to_json(false);
    assert_eq!(shown["files"][0], json!({"name": "a.png", "kind": "image"}));
    assert!(shown.get("attachments").is_none(), "{}", shown);
}

/// The web's `test_messages_the_trader_stopped_the_turn_for_go_first_together`.
#[test]
fn messages_that_stopped_the_answer_go_first_together() {
    let c = db();
    let id = chat(&c);
    queue(&c, id, "Waiting already");
    let one = queue(&c, id, "Start over with NIFTY");
    queue(&c, id, "Waiting too");
    let late = Sent {
        at: t0() + Duration::minutes(5),
        ..sent("And BANKNIFTY")
    };
    let two = queue_it(&c, id, late);
    hold(&c, id, &[one.id, two.id], Some("restart")).unwrap();
    assert_eq!(
        words(&next_question(&waiting(&c, id))),
        ["Start over with NIFTY", "And BANKNIFTY"]
    );
}

/// The web's `test_panel_messages_beside_one_chart_run_together_with_its_newest_reading`.
#[test]
fn messages_beside_one_chart_are_asked_together_with_its_newest_reading() {
    let c = db();
    let id = chat(&c);
    let beside = |content, symbol: &str, ltp: i64| Sent {
        options: with(json!({
            "surface": "chart",
            CHART: {"symbol": symbol, "exchange": "NSE", "interval": "5m", "ltp": ltp},
        })),
        ..sent(content)
    };
    queue_it(&c, id, beside("And this one?", "SBIN", 801));
    queue_it(&c, id, beside("With its options", "SBIN", 802));
    queue_it(&c, id, beside("And INFY?", "INFY", 1500));
    let group = next_question(&waiting(&c, id));
    assert_eq!(words(&group), ["And this one?", "With its options"]);
    assert_eq!(newest_chart(&group).unwrap()["ltp"], 802);
}

/// Each was within the length of a message when it was sent; together they
/// must be too, or the question they make is refused.
#[test]
fn messages_asked_together_stay_within_the_length_of_one() {
    let c = db();
    let id = chat(&c);
    let half = "x".repeat(MAX_MESSAGE_CHARS / 2 - 1);
    queue(&c, id, &half);
    queue(&c, id, &half);
    let group = next_question(&waiting(&c, id));
    assert_eq!(as_one(&group).chars().count(), MAX_MESSAGE_CHARS);
    queue(&c, id, "y");
    assert_eq!(next_question(&waiting(&c, id)).len(), 2);
    let id = chat(&c);
    queue(&c, id, &half);
    queue(&c, id, &format!("{}xx", half));
    assert_eq!(next_question(&waiting(&c, id)).len(), 1);
}

/// The web's `test_steered_messages_leave_the_queue_only_once_the_turn_takes_them_in`
/// and `test_a_turn_that_ends_before_taking_them_in_leaves_them_waiting_in_their_place`.
#[test]
fn a_message_handed_to_an_answer_waits_until_it_is_taken_in() {
    let c = db();
    let id = chat(&c);
    let (one, two) = (queue(&c, id, "Also positions"), queue(&c, id, "And NIFTY"));
    assert!(mark_steering(&c, id, &[one.id, two.id]).unwrap());
    assert!(waiting(&c, id).iter().all(|m| m.steering));
    assert!(!remove(&c, id, one.id).unwrap());
    assert!(
        !mark_steering(&c, id, &[one.id]).unwrap(),
        "handed over once"
    );
    assert_eq!(
        ask(&c, id, &[one.id], "Also positions", None, t0()).unwrap(),
        Asked::NotWaiting
    );

    let before = AnswerSoFar {
        content: "Funds are".into(),
        tools: None,
        notices: None,
    };
    let taken = take_in(&c, id, &[one.id], "Also positions", Some(&before), t0())
        .unwrap()
        .unwrap();
    assert_eq!(words(&waiting(&c, id)), ["And NIFTY"]);
    let stored: Vec<Value> = list_messages(&c, id, 500)
        .unwrap()
        .iter()
        .map(|m| json!([m.id, m.role, m.content, m.sent_mid_turn]))
        .collect();
    assert_eq!(
        stored,
        [
            json!([taken.answer.unwrap(), "assistant", "Funds are", false]),
            json!([taken.question, "user", "Also positions", true]),
        ]
    );
    let again = take_in(&c, id, &[one.id], "Also positions", None, t0()).unwrap();
    assert_eq!(again, None, "taken in once");

    assert_eq!(unmark_steering(&c, id, Some(&[one.id])).unwrap(), 0);
    assert_eq!(unmark_steering(&c, id, None).unwrap(), 1);
    assert_eq!(
        take_in(&c, id, &[two.id], "And NIFTY", None, t0()).unwrap(),
        None
    );
    assert_eq!(list_messages(&c, id, 500).unwrap().len(), 2);
    assert!(!waiting(&c, id)[0].steering);
}

/// SECURITY: a message from a place where others read along stays marked when
/// an answer takes it in, and one whose place cannot be read is marked too.
#[test]
fn what_was_written_among_others_stays_marked() {
    let from = |reply_to: Value| {
        json!({
            "kind": "discord", "external_id": "1", "chat_id": "2", "through": "3",
            "reply_to": reply_to,
        })
    };
    for (app, marked) in [
        (None, false),
        (Some(from(Value::Null)), false),
        (Some(from(json!("4"))), true),
        (Some(json!("discord")), true),
    ] {
        let c = db();
        let id = chat(&c);
        let options: Map<String, Value> = app.into_iter().map(|a| ("channel".into(), a)).collect();
        let m = Sent {
            options,
            ..sent("Also INFY")
        };
        let waits = queue_it(&c, id, m);
        assert!(mark_steering(&c, id, &[waits.id]).unwrap());
        let taken = take_in(&c, id, &[waits.id], "Also INFY", None, t0()).unwrap();
        assert!(taken.is_some());
        let words = conversations::trader_messages(&c, id, 10).unwrap();
        assert_eq!(words[0].0.is_empty(), marked, "{:?}", words);
    }
}

/// Some of them gone is none of them handed over, asked or taken in.
#[test]
fn messages_sent_together_go_together_or_not_at_all() {
    let c = db();
    let id = chat(&c);
    let (one, two) = (queue(&c, id, "a"), queue(&c, id, "b"));
    assert!(remove(&c, id, two.id).unwrap());
    let both = [one.id, two.id];
    assert!(!mark_steering(&c, id, &both).unwrap());
    assert!(!waiting(&c, id)[0].steering, "nothing was marked");
    assert_eq!(
        ask(&c, id, &both, "a\n\nb", None, t0()).unwrap(),
        Asked::NotWaiting
    );
    assert!(mark_steering(&c, id, &[one.id]).unwrap());
    assert_eq!(take_in(&c, id, &both, "a\n\nb", None, t0()).unwrap(), None);
    assert_eq!(words(&waiting(&c, id)), ["a"]);
    assert!(list_messages(&c, id, 500).unwrap().is_empty());
}

/// The web's `test_an_app_restart_puts_every_steered_message_back_to_wait`.
#[test]
fn a_start_of_the_app_puts_every_message_back_to_wait() {
    let c = db();
    let (id, other) = (chat(&c), chat(&c));
    for (chat, content) in [(id, "Mid answer"), (other, "Another chat")] {
        let m = queue(&c, chat, content);
        mark_steering(&c, chat, &[m.id]).unwrap();
    }
    migrate(&c).unwrap();
    assert_eq!(unmark_all_steering(&c).unwrap(), 2);
    assert!(!waiting(&c, id)[0].steering && !waiting(&c, other)[0].steering);
}

/// The brief's rule: an answer that waits for an approval is not passed.
#[test]
fn a_waiting_message_is_not_asked_past_an_open_approval() {
    let c = db();
    let id = chat(&c);
    let m = queue(&c, id, "And my positions?");
    open_card(&c, id);
    let ask_at = |at| ask(&c, id, &[m.id], "And my positions?", None, at).unwrap();
    assert_eq!(ask_at(t0()), Asked::WaitsForTrader);
    assert_eq!(words(&waiting(&c, id)), ["And my positions?"]);
    assert!(list_messages(&c, id, 500).unwrap().is_empty());
    assert!(hold_for_trader(&c, id).unwrap());
    assert!(!hold_for_trader(&c, id).unwrap(), "said once");
    assert_eq!(waiting(&c, id)[0].held.as_deref(), Some("person"));
    assert!(matches!(
        ask_at(t0() + Duration::minutes(10)),
        Asked::Stored(_)
    ));
    assert!(waiting(&c, id).is_empty());
    let rows = list_messages(&c, id, 500).unwrap();
    assert_eq!(
        (rows[0].role.as_str(), rows[0].sent_mid_turn),
        ("user", false)
    );
}

/// A deleted bot's chats are the built-in one's from then on. What waits in
/// them was written to the bot that is gone: a start that was under way does
/// not ask it, and its own refusal does not hide why.
#[test]
fn what_was_written_to_a_deleted_bot_is_asked_only_when_it_is_sent_again() {
    let c = db();
    let (of_bot, of_another) = (chat(&c), chat(&c));
    for (chat, bot) in [(of_bot, 7), (of_another, 8)] {
        c.execute(
            "UPDATE ag_conversation SET bot_id = ?1 WHERE id = ?2",
            [bot, chat],
        )
        .unwrap();
    }
    let (m, other) = (
        queue(&c, of_bot, "Buy 1 SBIN"),
        queue(&c, of_another, "And my funds?"),
    );
    let left = Left {
        conversation: of_bot,
        message: m.id,
    };
    assert_eq!(bot_deleted(&c, 7, "another trader").unwrap(), []);
    assert_eq!(bot_deleted(&c, 7, USER).unwrap(), [left]);
    let asks = |chat, id| ask(&c, chat, &[id], "asked", None, t0()).unwrap();
    assert_eq!(asks(of_bot, m.id), Asked::NotWaiting);
    refused(&c, of_bot, &[m.id], Some("It is no longer waiting")).unwrap();
    assert_eq!(waiting(&c, of_bot)[0].reason.as_deref(), Some(BOT_DELETED));
    assert!(matches!(asks(of_another, other.id), Asked::Stored(_)));
    // The trader sends it again, to the bot the chat has now.
    assert_eq!(hold(&c, of_bot, &[m.id], None).unwrap(), 1);
    assert!(matches!(asks(of_bot, m.id), Asked::Stored(_)));
}

#[test]
fn a_refused_message_says_why_until_it_is_sent_again() {
    let c = db();
    let id = chat(&c);
    let m = queue(&c, id, "hi");
    refused(&c, id, &[m.id], Some("At the limit")).unwrap();
    let shown = waiting(&c, id)[0].to_json(true);
    assert_eq!(
        (&shown["reason"], &shown["waits_for_you"]),
        (&json!("At the limit"), &json!(true))
    );
    hold(&c, id, &[m.id], None).unwrap();
    assert_eq!(waiting(&c, id)[0].reason, None);
}

#[test]
fn a_message_reads_back_as_the_web_writes_it() {
    let c = db();
    let id = chat(&c);
    let m = queue(&c, id, "hi");
    assert_eq!(
        m.to_json(false),
        json!({
            "id": m.id, "conversation_id": id, "content": "hi",
            "created_at": "2026-12-15T05:00:00+00:00", "steering": false, "held": null,
            "files": [], "reason": null, "waits_for_you": false,
        })
    );
    assert_eq!(m, waiting(&c, id)[0]);
}

/// Two browsers of the trader sent one each, close together: each question is
/// asked for the browser that sent it, or it would outlive that one's
/// sign-out in the other's.
#[test]
fn messages_of_two_browsers_are_not_one_question() {
    let c = db();
    let id = chat(&c);
    let (first, second) = (queue(&c, id, "one").id, queue(&c, id, "two").id);
    let asked = |senders: [(i64, &str); 2]| {
        let senders = senders.map(|(id, s)| (id, s.to_string()));
        match super::question(&c, id, &HashMap::from(senders)).unwrap() {
            super::Found::Question(next) => (next.caller.session, next.ids),
            _ => panic!("nothing is asked"),
        }
    };
    assert_eq!(
        asked([(first, "a"), (second, "a")]),
        ("a".to_string(), vec![first, second])
    );
    assert_eq!(
        asked([(first, "a"), (second, "b")]),
        ("a".to_string(), vec![first])
    );
}

#[test]
fn only_the_session_that_sent_a_message_has_it_asked_and_once() {
    let o = Owners::default();
    o.own(1, &[10, 11], "a");
    o.own(2, &[20], "b");
    assert!(!o.take(1, &[10], "b"), "another session");
    assert!(!o.take(1, &[10, 12], "a"), "one is not theirs");
    assert!(o.take(1, &[10], "a"));
    assert!(!o.take(1, &[10], "a"), "taken");
    assert_eq!(o.of(1), HashMap::from([(11, "a".to_string())]));
    // Another session sends the message again: it is its own now.
    o.own(1, &[11], "b");
    o.sessions_ended(&["a".to_string()]);
    assert_eq!(o.count(), 2);
    o.sessions_ended(&["b".to_string()]);
    assert_eq!(o.count(), 0);
    o.own(1, &[10, 11], "a");
    o.forget(1, &[10]);
    assert_eq!(o.count(), 1);
    o.forget_chat(1);
    assert_eq!(o.count(), 0);
}
