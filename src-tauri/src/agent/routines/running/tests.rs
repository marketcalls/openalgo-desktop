//! What comes due, and what becomes of it, without a model: the cases of the
//! web's `test/test_agent_routines.py` (`TestClock`) and
//! `test/test_agent_routine_schedules.py` (`TestEveryMinute`,
//! `TestDailyLimit`).

use super::*;
use crate::agent::bots::store::Owner;
use crate::agent::conversations::store::{list_conversations, OfBot};
use crate::agent::routines::checks::asked;
use crate::agent::routines::schedule::from_ist;
use crate::agent::routines::store::runs::Run;
use crate::agent::routines::{bot_deleted, service};
use crate::agent::unattended::line::Lane;
use crate::brokers::BrokerRegistry;
use crate::state::testing::{build, TestCtx};
use serde_json::{json, Value};

const USER: &str = "trader";

/// A moment of October 2026 in India. The 9th is a Friday.
fn at(day: u32, hour: u32, minute: u32) -> DateTime<Utc> {
    let day = NaiveDate::from_ymd_opt(2026, 10, day).unwrap();
    from_ist(day.and_hms_opt(hour, minute, 0).unwrap())
}

struct Bench {
    t: TestCtx,
}

/// A run that asks the bot at once, as all of these do.
fn asks(claim: Claim) -> Claimed {
    match claim {
        Claim::Asks(run) => *run,
        Claim::Reads(look) => panic!("{:?} reads a page first", look),
        Claim::Runs(look) => panic!("{:?} runs code first", look),
    }
}

fn owner() -> Owner {
    Owner {
        user: USER.into(),
        bot: None,
    }
}

fn bench() -> Bench {
    Bench {
        t: build(BrokerRegistry::new(), at(9, 9, 0)),
    }
}

impl Bench {
    fn conn(&self) -> crate::db::sqlite::DbConn {
        self.t.ctx.sqlite.conn().unwrap()
    }

    /// An automation made at `now`.
    fn made(&self, schedule: Value, more: Value, now: DateTime<Utc>) -> i64 {
        let mut values = json!({"name": "Brief", "task": "Say how NIFTY opened."});
        values["schedule"] = schedule;
        for (field, value) in more.as_object().unwrap() {
            values[field] = value.clone();
        }
        let conn = self.conn();
        service::make(&conn, &owner(), &asked(values), now)
            .unwrap()
            .unwrap()
            .id
    }

    /// Change it as the page does.
    fn change(&self, id: i64, values: Value, now: DateTime<Utc>) -> Routine {
        let conn = self.conn();
        let stored = store::get(&conn, id, USER).unwrap().unwrap();
        service::change(&conn, stored, &asked(values), true, now)
            .unwrap()
            .unwrap()
    }

    /// The times found due now; those that do not run are recorded.
    fn due(&self, now: DateTime<Utc>) -> Vec<DateTime<Utc>> {
        let found = find_due(&self.t.ctx, USER, now).unwrap();
        found.work.iter().map(|work| work.due).collect()
    }

    fn claim(&self, id: i64, due: DateTime<Utc>, now: DateTime<Utc>) -> Option<Claimed> {
        let conn = self.conn();
        let tx = write_transaction(&conn).unwrap();
        let claimed = claim(&tx, USER, id, By::Schedule, due, now).unwrap();
        tx.commit().unwrap();
        claimed.map(asks)
    }

    /// Claim a time and have asking for its answer go as `asked`.
    fn start(&self, id: i64, due: DateTime<Utc>, asked: TurnStart) -> i64 {
        let run = self.claim(id, due, due).expect("it is claimed");
        settle(&self.conn(), &run, &asked, due).unwrap();
        run.run
    }

    fn answers(&self, id: i64, due: DateTime<Utc>) -> i64 {
        let run_id = format!("run of {} at {}", id, due);
        self.start(id, due, TurnStart::Started { run_id })
    }

    /// The answer of a run ends.
    fn ends(&self, row: i64, now: DateTime<Utc>) {
        let run = runs::get(&self.conn(), row).unwrap().unwrap();
        let end = TurnEnd {
            started_for: StartedFor {
                origin: TurnOrigin::Routine,
                row,
            },
            user: USER.into(),
            conversation: run.chat.unwrap(),
            run_id: run.run_id.unwrap(),
            ended: Ended::Answered,
            answer: "Flat.".into(),
            tables: Vec::new(),
        };
        assert!(close(&self.conn(), &end, now).unwrap().is_some());
    }

    /// Found due at `now`, and answered to the end.
    fn runs_through(&self, id: i64, now: DateTime<Utc>) {
        let due = self.due(now);
        assert_eq!(due.len(), 1, "one is due");
        let row = self.answers(id, due[0]);
        self.ends(row, now);
    }

    /// Its runs, the oldest first.
    fn history(&self, id: i64) -> Vec<Run> {
        let mut all = runs::newest(&self.conn(), id, 500).unwrap();
        all.reverse();
        all
    }

    fn statuses(&self, id: i64) -> Vec<String> {
        self.history(id).into_iter().map(|run| run.status).collect()
    }

    fn routine(&self, id: i64) -> Routine {
        store::get(&self.conn(), id, USER).unwrap().unwrap()
    }

    /// What is open in the Inbox about automations.
    fn inbox(&self) -> Vec<String> {
        let conn = self.conn();
        let sql = "SELECT text FROM ag_inbox WHERE state = 'open' AND routine_id IS NOT NULL
                   ORDER BY id";
        let mut read = conn.prepare(sql).unwrap();
        let rows = read.query_map([], |r| r.get(0)).unwrap();
        rows.collect::<rusqlite::Result<_>>().unwrap()
    }

    fn chats(&self) -> i64 {
        let sql = "SELECT COUNT(*) FROM ag_conversation";
        self.conn().query_row(sql, [], |r| r.get(0)).unwrap()
    }
}

fn daily() -> Value {
    json!({"kind": "daily", "at": "09:20", "days": "12345"})
}

fn every_minute() -> Value {
    json!({"kind": "interval", "at": "09:15", "until": "15:30", "every_minutes": 1, "days": "12345"})
}

#[tokio::test]
async fn a_due_time_runs_once_in_a_chat_of_its_own() {
    let b = bench();
    let id = b.made(daily(), json!({}), at(9, 9, 0));
    assert!(b.due(at(9, 9, 19)).is_empty());
    assert_eq!(b.due(at(9, 9, 20)), [at(9, 9, 20)]);
    let row = b.answers(id, at(9, 9, 20));
    b.ends(row, at(9, 9, 21));
    assert!(b.due(at(9, 9, 21)).is_empty(), "its time has run");
    // A second look that had found it before gets nothing.
    assert!(b.claim(id, at(9, 9, 20), at(9, 9, 21)).is_none());
    let run = &b.history(id)[0];
    assert_eq!((run.status.as_str(), &run.outcome), ("started", &None));
    assert_eq!(run.finished_at, Some(at(9, 9, 21)));
    let conn = b.conn();
    let (kind, title): (String, String) = conn
        .query_row(
            "SELECT kind, title FROM ag_conversation WHERE id = ?1",
            [run.chat.unwrap()],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert_eq!(
        (kind.as_str(), title.as_str()),
        ("run", "Brief, Fri 9 Oct 09:20")
    );
    // The sidebar has the chat its report went to, and leaves it out.
    let listed = list_conversations(&conn, USER, &[], OfBot::Any, None, 50).unwrap();
    let listed: Vec<i64> = listed.iter().map(|chat| chat.id).collect();
    assert_eq!(listed.len(), 1);
    assert!(!listed.contains(&run.chat.unwrap()));
}

#[tokio::test]
async fn what_the_trader_turned_off_since_it_was_found_does_not_start() {
    type TurnOff = fn(&Bench, i64, DateTime<Utc>);
    let ways: [TurnOff; 5] = [
        |b, id, now| {
            b.change(id, json!({"enabled": false}), now);
        },
        |b, _, now| switches::set_all_paused(&b.conn(), true, now).unwrap(),
        |b, _, now| {
            switches::set_bot(&b.conn(), &owner(), false, now).unwrap();
        },
        |b, id, _| {
            store::delete(&b.conn(), id, USER).unwrap();
        },
        // Another schedule: the time that was found is behind it now.
        |b, id, now| {
            b.change(id, json!({"schedule": "daily at 9:20"}), now);
        },
    ];
    for turn_off in ways {
        let (b, due) = (bench(), at(9, 9, 20));
        let id = b.made(daily(), json!({}), at(9, 9, 0));
        assert_eq!(b.due(due), [due]);
        turn_off(&b, id, due);
        assert!(b.claim(id, due, due).is_none());
        assert!(b.due(due).is_empty());
        assert_eq!((b.history(id).len(), b.chats()), (0, 0));
    }
}

/// A switch turned on again brings back no time that passed meanwhile.
#[tokio::test]
async fn no_time_that_passed_while_it_was_off_runs() {
    type Switch = fn(&Bench, i64, bool, DateTime<Utc>);
    let switches: [Switch; 3] = [
        |b, id, on, now| {
            b.change(id, json!({"enabled": on}), now);
        },
        |b, _, on, now| switches::set_all_paused(&b.conn(), !on, now).unwrap(),
        |b, _, on, now| {
            switches::set_bot(&b.conn(), &owner(), on, now).unwrap();
        },
    ];
    for switch in switches {
        let b = bench();
        let id = b.made(daily(), json!({}), at(9, 9, 0));
        switch(&b, id, false, at(9, 9, 10));
        assert!(b.due(at(9, 9, 30)).is_empty());
        switch(&b, id, true, at(9, 9, 30));
        assert!(b.due(at(9, 9, 31)).is_empty());
        assert_eq!(b.due(at(12, 9, 20)), [at(12, 9, 20)], "Monday's runs");
    }
}

#[tokio::test]
async fn a_time_before_it_was_made_never_runs() {
    let b = bench();
    b.made(daily(), json!({}), at(9, 9, 30));
    assert!(b.due(at(9, 9, 31)).is_empty());
}

#[tokio::test]
async fn after_a_stop_the_newest_time_runs_once_and_one_too_late_is_missed() {
    let b = bench();
    let id = b.made(every_minute(), json!({}), at(9, 9, 0));
    // Found at 15:45: 15:30 runs, and none of the 375 before it.
    assert_eq!(b.due(at(9, 15, 45)), [at(9, 15, 30)]);
    let row = b.answers(id, at(9, 15, 30));
    b.ends(row, at(9, 15, 46));
    assert!(b.due(at(9, 15, 46)).is_empty());
    // Monday's last time, found on Tuesday at 04:00, is over 12 hours late.
    assert!(b.due(at(13, 4, 0)).is_empty());
    let missed = b.history(id).pop().unwrap();
    assert_eq!(missed.status, "missed");
    assert_eq!(missed.scheduled_for, at(12, 15, 30));
    assert_eq!(
        missed.outcome.as_deref(),
        Some("Missed: OpenAlgo was closed, or you were signed out, at 15:30 IST on Mon 12 Oct.")
    );
    assert!(b.due(at(13, 4, 1)).is_empty());
    assert_eq!(b.history(id).len(), 2, "it is said once");
}

#[tokio::test]
async fn times_behind_a_run_that_answers_share_one_row() {
    let b = bench();
    let id = b.made(every_minute(), json!({}), at(9, 9, 0));
    b.due(at(9, 9, 15));
    let row = b.answers(id, at(9, 9, 15));
    for minute in 16..19 {
        assert!(b.due(at(9, 9, minute)).is_empty());
    }
    let skipped = &b.history(id)[1];
    assert_eq!((skipped.status.as_str(), skipped.times), ("skipped", 3));
    assert_eq!(skipped.outcome.as_deref(), Some(BUSY));
    assert_eq!(skipped.first_for, Some(at(9, 9, 16)));
    assert_eq!(skipped.scheduled_for, at(9, 9, 18));
    b.ends(row, at(9, 9, 18));
    assert!(b.due(at(9, 9, 18)).is_empty(), "a time passed by is gone");
    assert_eq!(b.due(at(9, 9, 19)), [at(9, 9, 19)]);
}

/// A run with its row and no answer yet holds the next one back as well.
#[tokio::test]
async fn a_run_that_is_being_started_is_not_overlapped() {
    let b = bench();
    let id = b.made(every_minute(), json!({}), at(9, 9, 0));
    b.due(at(9, 9, 15));
    let first = b.claim(id, at(9, 9, 15), at(9, 9, 15));
    assert!(first.is_some());
    assert!(b.due(at(9, 9, 16)).is_empty());
    assert!(b.claim(id, at(9, 9, 16), at(9, 9, 16)).is_none());
    assert_eq!(b.statuses(id), ["starting", "skipped"]);
}

/// A card nobody answers holds up no later run.
#[tokio::test]
async fn a_run_that_waits_for_the_trader_holds_no_other_up() {
    let b = bench();
    let id = b.made(every_minute(), json!({}), at(9, 9, 0));
    b.due(at(9, 9, 15));
    b.answers(id, at(9, 9, 15));
    let conn = b.conn();
    let run = b.history(id)[0].clone();
    let (run_id, chat) = (run.run_id.unwrap(), run.chat.unwrap());
    conn.execute(
        "INSERT INTO ag_paused_run (run_id, conversation_id, session_id, user_id, state,
             pending, paused_at, expires_at)
         VALUES (?1, ?2, 's', ?3, 'paused', '{}', '2026-10-09 03:45:00.000000',
             '2026-10-09 04:45:00.000000')",
        rusqlite::params![run_id, chat, USER],
    )
    .unwrap();
    assert!(runs::waits_for_approval(&conn, id).unwrap());
    assert_eq!(b.due(at(9, 9, 16)), [at(9, 9, 16)]);
}

#[tokio::test]
async fn a_start_that_found_no_room_gives_its_time_back() {
    let b = bench();
    let id = b.made(daily(), json!({}), at(9, 9, 0));
    b.due(at(9, 9, 20));
    b.start(id, at(9, 9, 20), TurnStart::Busy);
    assert_eq!((b.history(id).len(), b.chats()), (0, 0));
    assert_eq!(b.due(at(9, 9, 21)), [at(9, 9, 20)], "it is due still");
}

#[tokio::test]
async fn a_refused_run_says_why_and_leaves_one_item_until_it_runs() {
    let b = bench();
    let id = b.made(daily(), json!({}), at(9, 9, 0));
    let no_model = || TurnStart::Refused("No model is configured.".into());
    b.due(at(9, 9, 20));
    b.start(id, at(9, 9, 20), no_model());
    let run = &b.history(id)[0];
    assert_eq!(run.status, "failed");
    assert_eq!(run.outcome.as_deref(), Some("No model is configured."));
    assert_eq!((run.chat, b.chats()), (None, 0));
    assert_eq!(
        b.inbox(),
        ["It could not run (once). No model is configured."]
    );
    b.due(at(12, 9, 20));
    b.start(id, at(12, 9, 20), no_model());
    assert_eq!(
        b.inbox(),
        ["It could not run (2 times in a row). No model is configured."]
    );
    b.due(at(13, 9, 20));
    b.answers(id, at(13, 9, 20));
    assert!(b.inbox().is_empty(), "it runs again");
    assert_eq!(b.routine(id).failures, 0);
}

#[tokio::test]
async fn three_failures_in_a_row_space_out_the_next_run() {
    let b = bench();
    let id = b.made(every_minute(), json!({}), at(9, 9, 0));
    let fails = |now| {
        assert_eq!(b.due(now), [now]);
        b.start(id, now, TurnStart::Refused("No.".into()));
    };
    fails(at(9, 9, 15));
    fails(at(9, 9, 16));
    fails(at(9, 9, 17));
    assert!(b.due(at(9, 9, 18)).is_empty());
    assert!(b.due(at(9, 10, 16)).is_empty(), "an hour");
    fails(at(9, 10, 17));
    assert!(b.due(at(9, 14, 16)).is_empty(), "then four");
    assert_eq!(b.due(at(9, 14, 17)), [at(9, 14, 17)]);
    assert_eq!(b.statuses(id), ["failed"; 4], "nothing is said of the wait");
    // The trader changes it, and it is tried at its next time.
    b.change(
        id,
        json!({"task": "Say how BANKNIFTY opened."}),
        at(9, 14, 17),
    );
    assert_eq!(b.routine(id).failures, 0);
}

fn once() -> Value {
    json!({"kind": "once", "at": "2026-10-09T09:20"})
}

#[tokio::test]
async fn a_one_time_automation_turns_off_however_its_time_goes() {
    // It ran, and it was refused.
    let refused = TurnStart::Refused("No.".into());
    let started = TurnStart::Started { run_id: "r".into() };
    for asked in [started, refused] {
        let b = bench();
        let id = b.made(once(), json!({}), at(9, 9, 0));
        b.due(at(9, 9, 20));
        b.start(id, at(9, 9, 20), asked);
        assert!(!b.routine(id).fields.enabled);
    }
    // It is found a day late.
    let b = bench();
    let id = b.made(once(), json!({}), at(9, 9, 0));
    assert!(b.due(at(10, 9, 20)).is_empty());
    assert_eq!(b.statuses(id), ["missed"]);
    assert!(!b.routine(id).fields.enabled);
    // It found no room, and stays on for its next try.
    let b = bench();
    let id = b.made(once(), json!({}), at(9, 9, 0));
    b.due(at(9, 9, 20));
    b.start(id, at(9, 9, 20), TurnStart::Busy);
    assert!(b.routine(id).fields.enabled);
}

/// A new time set while its run was starting is kept.
#[tokio::test]
async fn a_new_time_set_meanwhile_keeps_a_one_time_automation_on() {
    let b = bench();
    let id = b.made(once(), json!({}), at(9, 9, 0));
    b.due(at(9, 9, 20));
    let run = b.claim(id, at(9, 9, 20), at(9, 9, 20)).unwrap();
    b.change(id, json!({"schedule": "2026-10-12 09:30"}), at(9, 9, 20));
    let run_id = "r".to_string();
    settle(
        &b.conn(),
        &run,
        &TurnStart::Started { run_id },
        at(9, 9, 20),
    )
    .unwrap();
    assert!(b.routine(id).fields.enabled);
    b.ends(run.run, at(9, 9, 21));
    assert_eq!(b.due(at(12, 9, 30)), [at(12, 9, 30)]);
}

#[tokio::test]
async fn a_repeat_stops_after_its_runs_and_turning_it_on_starts_them_again() {
    let b = bench();
    let mut schedule = every_minute();
    schedule["repeat"] = json!(2);
    let id = b.made(schedule.clone(), json!({}), at(9, 9, 0));
    b.runs_through(id, at(9, 9, 15));
    assert_eq!(b.routine(id).runs_left, Some(1));
    // The same schedule saved again keeps what is left.
    b.change(
        id,
        json!({"schedule": schedule, "name": "Open"}),
        at(9, 9, 15),
    );
    assert_eq!(b.routine(id).runs_left, Some(1));
    b.runs_through(id, at(9, 9, 16));
    let done = b.routine(id);
    assert_eq!((done.runs_left, done.fields.enabled), (Some(0), false));
    assert!(b.due(at(9, 9, 17)).is_empty());
    b.change(id, json!({"enabled": true}), at(9, 9, 17));
    assert_eq!(b.routine(id).runs_left, Some(2));
    b.runs_through(id, at(9, 9, 18));
}

/// A count set while its run was starting is not spent by that run.
#[tokio::test]
async fn a_repeat_set_meanwhile_keeps_its_own_count() {
    let b = bench();
    let mut schedule = every_minute();
    schedule["repeat"] = json!(1);
    let id = b.made(schedule.clone(), json!({}), at(9, 9, 0));
    let run = b.claim(id, at(9, 9, 15), at(9, 9, 15)).unwrap();
    schedule["repeat"] = json!(3);
    b.change(id, json!({"schedule": schedule}), at(9, 9, 15));
    let asked = TurnStart::Started { run_id: "r".into() };
    settle(&b.conn(), &run, &asked, at(9, 9, 15)).unwrap();
    let kept = b.routine(id);
    assert_eq!((kept.runs_left, kept.fields.enabled), (Some(3), true));
}

#[tokio::test]
async fn past_the_daily_limit_it_skips_and_tells_the_trader_once_a_day() {
    let b = bench();
    let id = b.made(every_minute(), json!({"ai_runs_per_day": 2}), at(9, 9, 0));
    b.runs_through(id, at(9, 9, 15));
    b.runs_through(id, at(9, 9, 16));
    for minute in 17..20 {
        assert!(b.due(at(9, 9, minute)).is_empty());
    }
    let skipped = b.history(id).pop().unwrap();
    assert_eq!((skipped.status.as_str(), skipped.times), ("skipped", 3));
    assert_eq!(skipped.outcome, Some(limits::reason(2)));
    assert_eq!(b.inbox(), [limits::notice(2)]);
    // Dismissed, it is not said again that day.
    let dismiss = "UPDATE ag_inbox SET state = 'settled'";
    b.conn().execute(dismiss, []).unwrap();
    assert!(b.due(at(9, 9, 20)).is_empty());
    assert!(b.inbox().is_empty());
    // Monday opens it again, and tells again.
    b.runs_through(id, at(12, 9, 15));
    b.runs_through(id, at(12, 9, 16));
    assert!(b.due(at(12, 9, 17)).is_empty());
    assert_eq!(b.inbox().len(), 1);
}

/// What was claimed counts at once: of two automations of one limit each
/// holds its own, and a claim past the limit gets nothing.
#[tokio::test]
async fn a_claim_past_the_daily_limit_gets_nothing() {
    let b = bench();
    let id = b.made(every_minute(), json!({"ai_runs_per_day": 1}), at(9, 9, 0));
    b.runs_through(id, at(9, 9, 15));
    assert!(b.claim(id, at(9, 9, 16), at(9, 9, 16)).is_none());
}

/// A time is found before the transaction that records it, and what the
/// trader did in between holds: nothing is said of a time that is not the
/// automation's any more, and none is skipped for a limit that was raised.
#[tokio::test]
async fn what_changed_since_a_time_was_found_is_not_recorded() {
    let now = at(9, 9, 17);
    let found = |why: Why, meanwhile: &dyn Fn(&Bench, i64)| {
        let b = bench();
        let id = b.made(every_minute(), json!({"ai_runs_per_day": 1}), at(9, 9, 0));
        b.runs_through(id, at(9, 9, 15));
        meanwhile(&b, id);
        pass_by(&b.conn(), USER, id, now, &why, now).unwrap();
        (b.history(id).len(), b.inbox().len())
    };
    let whys = || [Why::Missed, Why::Limit(1), Why::Line("No.".into())];
    for why in whys() {
        assert_eq!(found(why.clone(), &|_, _| {}).0, 2, "{:?}", why);
        let paused = found(why.clone(), &|b, id| {
            b.change(id, json!({"enabled": false}), now);
        });
        let moved = found(why.clone(), &|b, id| {
            b.change(id, json!({"schedule": "weekdays at 9:20"}), now);
        });
        let all_paused = found(why.clone(), &|b, _| {
            switches::set_all_paused(&b.conn(), true, now).unwrap();
        });
        assert_eq!([paused, moved, all_paused], [(1, 0); 3], "{:?}", why);
        let deleted = found(why, &|b, id| {
            store::delete(&b.conn(), id, USER).unwrap();
        });
        assert_eq!(deleted, (0, 0));
    }
    let raised = found(Why::Limit(1), &|b, id| {
        b.change(id, json!({"ai_runs_per_day": 5}), now);
    });
    assert_eq!(raised, (1, 0));
    // The run before it has ended by now.
    assert_eq!(found(Why::Running, &|_, _| {}), (1, 0));
}

/// Run now neither counts nor is held back, and waits for the run before it.
#[tokio::test]
async fn a_run_the_trader_starts_is_outside_the_daily_limit() {
    let b = bench();
    let id = b.made(every_minute(), json!({"ai_runs_per_day": 1}), at(9, 9, 0));
    let by_hand = |now| {
        let conn = b.conn();
        let run = claim(&conn, USER, id, By::Manual, now, now)
            .unwrap()
            .map(asks);
        run.inspect(|run| {
            let run_id = format!("by hand at {}", now);
            settle(&conn, run, &TurnStart::Started { run_id }, now).unwrap();
        })
    };
    let first = by_hand(at(9, 9, 10)).unwrap();
    assert!(by_hand(at(9, 9, 11)).is_none(), "one at a time");
    b.ends(first.run, at(9, 9, 12));
    assert_eq!(limits::used_today(&b.conn(), id, at(9, 9, 15)).unwrap(), 0);
    b.runs_through(id, at(9, 9, 15));
    assert!(
        by_hand(at(9, 9, 16)).is_some(),
        "the day is full, and it runs"
    );
}

/// A run caught by a stop while it started: closed after a while, said so,
/// and a one-time automation is over with it.
#[tokio::test]
async fn a_run_that_never_began_is_closed_and_says_so() {
    let b = bench();
    let id = b.made(once(), json!({}), at(9, 9, 0));
    b.due(at(9, 9, 20));
    b.claim(id, at(9, 9, 20), at(9, 9, 20)).unwrap();
    close_broken(&b.t.ctx, USER, at(9, 9, 25)).await.unwrap();
    assert_eq!(b.statuses(id), ["starting"], "it may begin yet");
    close_broken(&b.t.ctx, USER, at(9, 9, 26)).await.unwrap();
    let run = &b.history(id)[0];
    assert_eq!(run.status, "failed");
    assert_eq!(run.outcome.as_deref(), Some(INTERRUPTED));
    assert_eq!((run.chat, b.chats()), (None, 0));
    assert!(!b.routine(id).fields.enabled);
    assert_eq!(b.inbox().len(), 1);
}

/// One that began between the look and the write is left alone.
#[tokio::test]
async fn a_run_that_began_since_it_was_looked_at_is_not_closed() {
    let b = bench();
    let id = b.made(daily(), json!({}), at(9, 9, 0));
    let run = b.claim(id, at(9, 9, 20), at(9, 9, 20)).unwrap();
    let open = runs::open(&b.conn(), USER).unwrap();
    let asked = TurnStart::Started { run_id: "r".into() };
    settle(&b.conn(), &run, &asked, at(9, 9, 26)).unwrap();
    close_all(&b.conn(), USER, &open, at(9, 9, 26)).unwrap();
    assert_eq!(b.statuses(id), ["started"]);
    assert_eq!((b.history(id)[0].chat, b.chats()), (Some(run.chat), 1));
    assert!(b.inbox().is_empty());
}

#[tokio::test]
async fn an_archived_bots_automations_wait_and_a_deleted_ones_go() {
    let b = bench();
    let conn = b.conn();
    let bot = crate::agent::bots::store::insert(
        &conn,
        USER,
        crate::agent::bots::Bot {
            name: "Scout".into(),
            automations_on: true,
            ..Default::default()
        },
        at(9, 9, 0),
    );
    let of = Owner {
        user: USER.into(),
        bot: bot.unwrap().id,
    };
    let values = json!({"name": "Brief", "task": "Look.", "schedule": daily()});
    let values = asked(values);
    let made = service::make(&conn, &of, &values, at(9, 9, 0));
    let id = made.unwrap().unwrap().id;
    let archive = "UPDATE ag_bot SET archived = ?1";
    conn.execute(archive, [true]).unwrap();
    assert!(b.due(at(9, 9, 20)).is_empty());
    conn.execute(archive, [false]).unwrap();
    b.due(at(9, 9, 20));
    b.start(id, at(9, 9, 20), TurnStart::Refused("No.".into()));
    assert_eq!(b.inbox().len(), 1);
    bot_deleted(&conn, &of, at(9, 9, 21)).unwrap();
    assert!(store::get(&conn, id, USER).unwrap().is_none());
    assert!(b.history(id).is_empty() && b.inbox().is_empty());
    // Nor is one made for a bot that was deleted while it was being made.
    conn.execute("DELETE FROM ag_bot", []).unwrap();
    let late = service::make(&conn, &of, &values, at(9, 9, 22));
    assert!(late.unwrap().is_err());
    // Its number is never another's.
    let next = service::make(&conn, &owner(), &values, at(9, 9, 22));
    assert!(next.unwrap().unwrap().id > id);
}

/// Dussehra, 20 October, is a Tuesday on which NSE does not trade.
#[tokio::test]
async fn on_trading_days_only_it_passes_a_holiday_by() {
    let b = bench();
    let mut schedule = daily();
    schedule["trading_days"] = json!(true);
    b.made(schedule, json!({}), at(19, 9, 30));
    assert!(b.due(at(20, 9, 20)).is_empty());
    b.made(daily(), json!({}), at(19, 9, 30));
    assert_eq!(b.due(at(20, 9, 20)), [at(20, 9, 20)], "only the other's");
    assert_eq!(b.due(at(21, 9, 20)), [at(21, 9, 20); 2]);
}

/// What a long history leaves: the newest runs with their chats, and a chat
/// the trader wrote in.
#[tokio::test]
async fn old_runs_go_with_their_chats_but_not_one_the_trader_wrote_in() {
    let b = bench();
    let id = b.made(
        every_minute(),
        json!({"ai_runs_per_day": 1440}),
        at(9, 9, 0),
    );
    let mut first_chats = Vec::new();
    for minute in 0..3 {
        b.runs_through(id, at(9, 9, 15) + Duration::minutes(minute));
        first_chats.push(b.history(id).pop().unwrap().chat.unwrap());
    }
    b.conn()
        .execute(
            "INSERT INTO ag_message (conversation_id, role, content, created_at)
             VALUES (?1, 'user', 'and now?', '2026-10-09 04:00:00.000000')",
            [first_chats[1]],
        )
        .unwrap();
    for minute in 0..210 {
        b.runs_through(id, at(12, 9, 15) + Duration::minutes(minute));
    }
    // Three days on, none of Friday's counts for a day any more.
    b.runs_through(id, at(12, 12, 45));
    let kept = b.history(id);
    assert!(kept.iter().all(|run| run.scheduled_for >= at(12, 9, 15)));
    let sql = "SELECT EXISTS (SELECT 1 FROM ag_conversation WHERE id = ?1)";
    let there = |chat: i64| b.conn().query_row(sql, [chat], |r| r.get::<_, bool>(0));
    let there: Vec<bool> = first_chats
        .iter()
        .map(|chat| there(*chat).unwrap())
        .collect();
    assert_eq!(there, [false, true, false]);
}

/// SECURITY: an automation made of code that the trader has not approved has
/// no run. Its times go by in one row, and the trader is told once.
#[tokio::test]
async fn code_nobody_read_goes_by_and_is_told_once() {
    let b = bench();
    let code = json!({
        "kind": "code", "code": "plot(close)", "enabled": false,
        "chart": {"symbol": "NIFTY", "exchange": "NSE_INDEX", "interval": "5m"},
    });
    let id = b.made(every_minute(), code, at(9, 9, 0));
    let sql = "UPDATE ag_routine SET enabled = 1 WHERE id = ?1";
    b.conn().execute(sql, [id]).unwrap();
    for minute in [15, 16, 17] {
        assert!(b.due(at(9, 9, minute)).is_empty());
    }
    let all = b.history(id);
    assert_eq!((all.len(), all[0].times), (1, 3));
    assert_eq!(
        (all[0].status.as_str(), all[0].outcome.as_deref()),
        ("skipped", Some(UNREAD))
    );
    assert_eq!(b.inbox(), [crate::agent::routines::checks::READ_ITS_CODE]);
    // Once it was read, it takes a place of its own.
    let script = b.routine(id).fields.script.unwrap();
    store::scripts::approve(&b.conn(), id, &script).unwrap();
    let found = find_due(&b.t.ctx, USER, at(9, 9, 18)).unwrap();
    let lanes: Vec<Lane> = found.work.iter().map(|work| work.lane).collect();
    assert_eq!(lanes, [Lane::Script]);
}
