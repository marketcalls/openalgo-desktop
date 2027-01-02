//! What an event or a call comes to, without a model: the cases of the web's
//! `test/test_agent_routine_triggers.py` (`TestAdmission`, `TestQueue`).

use super::*;
use crate::agent::bots::store::Owner;
use crate::agent::routines::checks::asked;
use crate::agent::routines::reports::reading::RULES;
use crate::agent::routines::schedule::from_ist;
use crate::agent::routines::service;
use crate::agent::routines::store::calls::{Delivery, Said};
use crate::agent::routines::store::runs::{Run, Source as By};
use crate::brokers::BrokerRegistry;
use crate::db::sqlite::DbConn;
use crate::state::testing::{build, TestCtx};
use chrono::NaiveDate;
use serde_json::{json, Value};

const USER: &str = "trader";

/// A moment of Friday 9 October 2026 in India.
fn at(hour: u32, minute: u32) -> DateTime<Utc> {
    let day = NaiveDate::from_ymd_opt(2026, 10, 9).unwrap();
    from_ist(day.and_hms_opt(hour, minute, 0).unwrap())
}

struct Bench {
    t: TestCtx,
    routine: i64,
}

/// An automation that waits for an order to fill, made at 9:00.
fn bench(more: Value) -> Bench {
    let t = build(BrokerRegistry::new(), at(9, 0));
    let mut values = json!({
        "name": "Fills", "task": "Say what filled.",
        "trigger": "event", "event": {"on": "order_filled"},
    });
    for (field, value) in more.as_object().unwrap() {
        values[field] = value.clone();
    }
    let owner = Owner {
        user: USER.into(),
        bot: None,
    };
    let conn = t.ctx.sqlite.conn().unwrap();
    let made = service::make(&conn, &owner, &asked(values), at(9, 0));
    let routine = made.unwrap().unwrap().id;
    Bench { t, routine }
}

fn said() -> Said {
    Said {
        happened: "order 2504 (BUY 50 SBIN) filled".into(),
        text: "order: 2504\nsymbol: SBIN".into(),
    }
}

impl Bench {
    fn conn(&self) -> DbConn {
        self.t.ctx.sqlite.conn().unwrap()
    }

    fn routine(&self) -> Routine {
        let conn = self.conn();
        store::get(&conn, self.routine, USER).unwrap().unwrap()
    }

    fn admits(&self, delivery: &str, now: DateTime<Utc>) -> Admitted {
        let call = NewCall {
            source: By::Event,
            delivery: &Delivery::Named(delivery.into()),
            said: &said(),
        };
        admit(&self.conn(), &self.routine(), call, now).unwrap().0
    }

    /// It is admitted, as this run.
    fn accepted(&self, delivery: &str, now: DateTime<Utc>) -> i64 {
        match self.admits(delivery, now) {
            Admitted::Accepted(run) => run,
            other => panic!("{:?}", other),
        }
    }

    /// The runs the clock finds waiting.
    fn finds(&self, now: DateTime<Utc>) -> Vec<Key> {
        let (work, _) = find(&self.conn(), USER, now).unwrap();
        work.into_iter().map(|work| work.key).collect()
    }

    fn takes(&self, run: i64, now: DateTime<Utc>) -> Option<Claimed> {
        let taken = take(&self.t.ctx, &self.conn(), USER, run, now).unwrap();
        taken.map(|claim| match claim {
            Claim::Asks(run) => *run,
            _ => panic!("it asks the bot at once"),
        })
    }

    /// Its turn comes and its answer ends at once.
    fn runs_through(&self, run: i64, now: DateTime<Utc>) {
        assert!(self.takes(run, now).is_some(), "it is taken");
        let conn = self.conn();
        runs::started(&conn, run, &format!("run {}", run), now).unwrap();
        runs::ended(&conn, run, &format!("run {}", run), None, now).unwrap();
    }

    fn change(&self, values: Value, now: DateTime<Utc>) {
        let changed = service::change(&self.conn(), self.routine(), &asked(values), true, now);
        changed.unwrap().unwrap();
    }

    fn row(&self, run: i64) -> Run {
        runs::get(&self.conn(), run).unwrap().unwrap()
    }

    /// Its runs as `status: outcome`, the newest first.
    fn rows(&self) -> Vec<String> {
        let all = runs::newest(&self.conn(), self.routine, 500).unwrap();
        let line = |r: Run| format!("{}: {}", r.status, r.outcome.unwrap_or_default());
        all.into_iter().map(line).collect()
    }

    fn told_of_the_limit(&self) -> i64 {
        let sql = "SELECT COUNT(*) FROM ag_inbox WHERE routine_id = ?1 AND text = ?2";
        let of = rusqlite::params![self.routine, limits::notice(1)];
        self.conn().query_row(sql, of, |r| r.get(0)).unwrap()
    }

    fn kept_said(&self, run: i64) -> Option<String> {
        let sql = "SELECT said FROM ag_routine_run WHERE id = ?1";
        self.conn().query_row(sql, [run], |r| r.get(0)).unwrap()
    }
}

#[tokio::test]
async fn it_waits_as_a_row_and_has_its_turn_in_a_chat_of_its_own() {
    let b = bench(json!({"options": {"trading_enabled": true}}));
    let run = b.accepted("order_filled:a:2504", at(10, 0));
    assert_eq!(b.row(run).status, "waiting");
    assert_eq!(b.finds(at(10, 1)), [key(run)]);
    let taken = b.takes(run, at(10, 1)).unwrap();
    assert!(taken.trading && taken.carries_outside);
    assert!(
        taken.message.starts_with(
            "[Routine] Fills, started because order 2504 (BUY 50 SBIN) filled at 10:00 IST on \
             Fri 9 Oct. Task: Say what filled.\n\n<"
        ),
        "{}",
        taken.message
    );
    assert!(taken.message.contains("order: 2504\nsymbol: SBIN"));
    assert!(taken.message.contains("trust=\"outside\""));
    assert!(taken.message.ends_with(RULES), "{}", taken.message);
    assert_eq!(b.row(run).chat, Some(taken.chat));
    // Two looks reach for it: one gets it.
    assert!(b.takes(run, at(10, 1)).is_none());
    assert!(b.finds(at(10, 1)).is_empty());
}

#[tokio::test]
async fn the_same_thing_told_again_finds_its_run() {
    let b = bench(json!({}));
    let run = b.accepted("one", at(10, 0));
    assert_eq!(b.admits("one", at(10, 0)), Admitted::Repeated(run));
    b.runs_through(run, at(10, 1));
    assert_eq!(b.admits("one", at(12, 0)), Admitted::Repeated(run));
    assert_eq!(b.rows(), ["started: "]);
}

#[tokio::test]
async fn what_comes_while_a_run_waits_or_answers_is_skipped() {
    let b = bench(json!({}));
    let run = b.accepted("one", at(10, 0));
    let skipped = Admitted::Skipped {
        why: running::BUSY.into(),
        limited: false,
    };
    assert_eq!(b.admits("two", at(10, 0)), skipped);
    b.takes(run, at(10, 1)).unwrap();
    assert_eq!(b.admits("three", at(10, 1)), skipped);
    let conn = b.conn();
    runs::started(&conn, run, "an answer", at(10, 1)).unwrap();
    runs::ended(&conn, run, "an answer", None, at(10, 2)).unwrap();
    b.accepted("four", at(10, 3));
}

#[tokio::test]
async fn past_thirty_an_hour_it_is_skipped() {
    let b = bench(json!({"ai_runs_per_day": 100}));
    for n in 0..RUNS_PER_HOUR {
        let run = b.accepted(&format!("call {}", n), at(10, 0));
        b.runs_through(run, at(10, 0));
    }
    let Admitted::Skipped { why, limited } = b.admits("one more", at(10, 30)) else {
        panic!("it is past the limit");
    };
    assert_eq!((why.as_str(), limited), (LIMITED, true));
    b.accepted("an hour later", at(11, 1));
}

#[tokio::test]
async fn past_the_daily_limit_it_is_skipped_and_the_trader_told_once() {
    let b = bench(json!({"ai_runs_per_day": 1}));
    let run = b.accepted("one", at(10, 0));
    b.runs_through(run, at(10, 0));
    for (n, minute) in [(2, 1), (3, 2)] {
        let now = at(10, minute);
        let why = limits::reason(1);
        let limited = true;
        let delivery = format!("call {}", n);
        assert_eq!(b.admits(&delivery, now), Admitted::Skipped { why, limited });
    }
    assert_eq!(b.told_of_the_limit(), 1);
}

/// Each was true when it was found waiting, and not when its turn came.
#[tokio::test]
async fn what_the_trader_turned_off_since_does_not_start() {
    type Off = fn(&Bench);
    let offs: [(&str, Off); 4] = [
        ("paused", |b| b.change(json!({"enabled": false}), at(10, 1))),
        ("paused and on again", |b| {
            b.change(json!({"enabled": false}), at(10, 1));
            b.change(json!({"enabled": true}), at(10, 2));
        }),
        ("Pause all", |b| {
            switches::set_all_paused(&b.conn(), true, at(10, 1)).unwrap();
        }),
        ("a lower limit", |b| {
            let conn = b.conn();
            let time = NewRun {
                routine: b.routine,
                user: USER,
                scheduled_for: at(9, 30),
                source: By::Event,
                status: Status::Starting,
                outcome: None,
            };
            let before = runs::claim(&conn, &time, at(9, 30)).unwrap().unwrap();
            runs::started(&conn, before, "before", at(9, 30)).unwrap();
            runs::ended(&conn, before, "before", None, at(9, 31)).unwrap();
            b.change(json!({"ai_runs_per_day": 1}), at(10, 1));
        }),
    ];
    for (what, off) in offs {
        let b = bench(json!({}));
        let run = b.accepted("one", at(10, 0));
        assert_eq!(b.finds(at(10, 0)), [key(run)], "{}", what);
        off(&b);
        assert!(b.takes(run, at(10, 3)).is_none(), "{}", what);
    }
}

#[tokio::test]
async fn one_that_was_turned_off_is_passed_by_at_the_next_look() {
    let b = bench(json!({}));
    let run = b.accepted("one", at(10, 0));
    b.change(json!({"enabled": false}), at(10, 1));
    assert!(b.finds(at(10, 2)).is_empty());
    assert_eq!(b.rows(), [format!("skipped: {}", PAUSED)]);
    assert_eq!(b.kept_said(run), None);
}

/// OpenAlgo was closed, or the trader signed out, before its turn came.
#[tokio::test]
async fn one_found_long_after_it_came_is_passed_by() {
    let b = bench(json!({}));
    b.accepted("one", at(10, 0));
    assert_eq!(b.finds(at(10, 11)).len(), 1);
    assert!(b.finds(at(10, 12)).is_empty());
    assert_eq!(b.rows(), [format!("skipped: {}", TOO_LATE)]);
    b.accepted("two", at(10, 13));
}

/// The day it would start on is full by now.
#[tokio::test]
async fn one_past_a_lower_limit_is_passed_by_and_the_trader_told() {
    let b = bench(json!({}));
    let first = b.accepted("one", at(10, 0));
    b.runs_through(first, at(10, 0));
    b.accepted("two", at(10, 1));
    b.change(json!({"ai_runs_per_day": 1}), at(10, 1));
    let (work, told) = find(&b.conn(), USER, at(10, 2)).unwrap();
    assert!(work.is_empty() && told.is_some());
    assert_eq!(b.rows()[0], format!("skipped: {}", limits::reason(1)));
    assert_eq!(b.told_of_the_limit(), 1);
}

/// Run now of it answers meanwhile.
#[tokio::test]
async fn one_waits_while_another_run_of_it_answers() {
    let b = bench(json!({}));
    let run = b.accepted("one", at(10, 0));
    let conn = b.conn();
    let by_hand = NewRun {
        routine: b.routine,
        user: USER,
        scheduled_for: at(10, 0),
        source: By::Manual,
        status: Status::Starting,
        outcome: None,
    };
    let other = runs::claim(&conn, &by_hand, at(10, 0)).unwrap().unwrap();
    runs::started(&conn, other, "by hand", at(10, 0)).unwrap();
    let (work, _) = find(&conn, USER, at(10, 1)).unwrap();
    assert!(work[0].held, "it keeps its place");
    assert!(b.takes(run, at(10, 1)).is_none());
    runs::ended(&conn, other, "by hand", None, at(10, 2)).unwrap();
    assert!(b.takes(run, at(10, 2)).is_some());
}

/// A busy run leaves many skipped rows: none of them pushes the waiting one
/// out.
#[tokio::test]
async fn skipped_calls_never_trim_away_the_one_that_waits() {
    let b = bench(json!({}));
    let run = b.accepted("one", at(10, 0));
    for n in 0..300 {
        b.admits(&format!("call {}", n), at(10, 0) + Duration::seconds(n));
    }
    assert_eq!(b.row(run).status, "waiting");
    assert!(b.takes(run, at(10, 6)).is_some());
}

/// The trigger is not in the schedules the clock reads.
#[tokio::test]
async fn the_schedules_clock_never_reads_it() {
    let b = bench(json!({}));
    assert!(store::scheduled(&b.conn(), USER).unwrap().is_empty());
}

#[tokio::test]
async fn a_waiting_run_is_not_taken_for_one_whose_answer_died() {
    let b = bench(json!({}));
    let run = b.accepted("one", at(10, 0));
    assert!(runs::open(&b.conn(), USER).unwrap().is_empty());
    b.takes(run, at(10, 1)).unwrap();
    assert_eq!(runs::open(&b.conn(), USER).unwrap().len(), 1);
}

#[tokio::test]
async fn another_traders_runs_are_not_found() {
    let b = bench(json!({}));
    let run = b.accepted("one", at(10, 0));
    let conn = b.conn();
    assert!(find(&conn, "another", at(10, 1)).unwrap().0.is_empty());
    let taken = take(&b.t.ctx, &conn, "another", run, at(10, 1));
    assert!(taken.unwrap().is_none());
}

/// An event starts code as it starts a bot, in the places of code, and the
/// code is told nothing of the order.
#[tokio::test]
async fn an_event_starts_code() {
    let b = bench(json!({
        "kind": "code", "code": "plot(close)", "enabled": false,
        "chart": {"symbol": "NIFTY", "exchange": "NSE_INDEX", "interval": "5m"},
    }));
    let sql = "UPDATE ag_routine SET enabled = 1 WHERE id = ?1";
    b.conn().execute(sql, [b.routine]).unwrap();
    let unread = b.accepted("a", at(10, 0));
    assert!(b.finds(at(10, 0)).is_empty());
    assert_eq!(b.row(unread).outcome.as_deref(), Some(running::UNREAD));
    let script = b.routine().fields.script.unwrap();
    store::scripts::approve(&b.conn(), b.routine, &script).unwrap();
    let run = b.accepted("b", at(10, 1));
    let (work, _) = find(&b.conn(), USER, at(10, 1)).unwrap();
    assert_eq!(work.len(), 1);
    assert_eq!(work[0].lane, crate::agent::unattended::line::Lane::Script);
    let taken = take(&b.t.ctx, &b.conn(), USER, run, at(10, 1)).unwrap();
    assert!(matches!(taken, Some(Claim::Runs(_))));
    assert!(b.row(run).chat.is_none(), "nobody is asked");
}
