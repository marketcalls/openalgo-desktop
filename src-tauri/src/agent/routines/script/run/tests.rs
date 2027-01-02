//! The runs of a script, without the engine: what each comes to, and what was
//! changed while it ran.

use super::*;
use crate::agent::bots::store::Owner;
use crate::agent::conversations::store::list_messages;
use crate::agent::routines::checks::on_the_page;
use crate::agent::routines::schedule::from_ist;
use crate::agent::routines::script::found::{Alert, Plot};
use crate::agent::routines::store::runs::Run;
use crate::agent::routines::store::{self, reports as held};
use crate::agent::routines::{limits, service, switches};
use crate::agent::unattended::TurnStart;
use crate::brokers::BrokerRegistry;
use crate::db::sqlite::DbConn;
use crate::state::testing::{build, TestCtx};
use chrono::NaiveDate;
use serde_json::{json, Value};

const USER: &str = "trader";
const CODE: &str = "study(\"Cross\")\nalert(close > open, \"Up\")\nplot(close)\n";

/// A moment of Friday 9 October 2026 in India.
fn at(hour: u32, minute: u32) -> DateTime<Utc> {
    let day = NaiveDate::from_ymd_opt(2026, 10, 9).unwrap();
    from_ist(day.and_hms_opt(hour, minute, 0).unwrap())
}

struct Bench {
    t: TestCtx,
    id: i64,
}

fn values(more: Value) -> Value {
    let mut values = json!({
        "name": "Cross", "kind": "code", "code": CODE, "task": "Say whether it matters.",
        "chart": {"symbol": "NIFTY", "exchange": "NSE_INDEX", "interval": "5m"},
        "schedule": {"kind": "interval", "at": "09:15", "until": "15:30", "every_minutes": 5},
        "confirm_script": {"code": CODE, "symbol": "NIFTY", "exchange": "NSE_INDEX",
                           "interval": "5m"},
    });
    for (field, value) in more.as_object().unwrap() {
        values[field] = value.clone();
    }
    values
}

/// A script every five minutes from 09:15 that the trader has approved.
fn bench(more: Value) -> Bench {
    let t = build(BrokerRegistry::new(), at(9, 0));
    let s = t.ctx.sessions.create(at(9, 0));
    t.ctx.sessions.update(&s.id, |x| x.user = Some(USER.into()));
    let id = {
        let owner = Owner {
            user: USER.into(),
            bot: None,
        };
        let asked = on_the_page(values(more)).unwrap();
        let made = service::make(&t.ctx.sqlite.conn().unwrap(), &owner, &asked, at(9, 0));
        made.unwrap().unwrap().id
    };
    Bench { t, id }
}

fn check() -> Bench {
    bench(json!({"kind": "check", "check": {"type": "code"},
                 "options": {"trading_enabled": true}}))
}

fn found(minute: u32, alert: Option<&str>) -> std::result::Result<Found, Failed> {
    let bar = at(9, minute).timestamp();
    let alerts = alert.map(|text| Alert {
        bar,
        text: text.into(),
    });
    Ok(Found {
        bar,
        can_alert: true,
        alerts: alerts.into_iter().collect(),
        plots: vec![Plot {
            title: "Close".into(),
            value: Some(24_300.0),
        }],
        strategy: None,
    })
}

impl Bench {
    fn conn(&self) -> DbConn {
        self.t.ctx.sqlite.conn().unwrap()
    }

    fn claims(&self, source: Source, due: DateTime<Utc>) -> Option<Look> {
        let claimed = running::claim(&self.conn(), USER, self.id, source, due, due).unwrap();
        claimed.map(|claim| match claim {
            running::Claim::Runs(look) => look,
            _ => panic!("it runs its code first"),
        })
    }

    fn comes_to(
        &self,
        look: &Look,
        found: std::result::Result<Found, Failed>,
        now: DateTime<Utc>,
    ) -> Next {
        let ran = Ran {
            found,
            took_ms: 420,
        };
        look.settle(&self.t.ctx, ran, now).unwrap()
    }

    /// The script runs for the time `minute` past nine.
    fn runs(&self, minute: u32, found: std::result::Result<Found, Failed>) -> Next {
        let due = at(9, minute);
        let look = self.claims(Source::Schedule, due).expect("it is claimed");
        self.comes_to(&look, found, due)
    }

    fn history(&self) -> Vec<Run> {
        let mut all = runs::newest(&self.conn(), self.id, 50).unwrap();
        all.reverse();
        all
    }

    fn seen(&self) -> Option<i64> {
        rows::seen_bar(&self.conn(), self.id).unwrap()
    }

    fn inbox(&self) -> Vec<String> {
        let sql = "SELECT text FROM ag_inbox WHERE state = 'open' ORDER BY id";
        let conn = self.conn();
        let mut rows = conn.prepare(sql).unwrap();
        let texts = rows.query_map([], |r| r.get(0)).unwrap();
        texts.map(|text| text.unwrap()).collect()
    }

    fn change(&self, values: Value) {
        let conn = self.conn();
        let stored = store::get(&conn, self.id, USER).unwrap().unwrap();
        let asked = on_the_page(values).unwrap();
        let changed = service::change(&conn, stored, &asked, true, at(9, 16));
        changed.unwrap().unwrap();
    }
}

/// Web `test_what_it_prints_is_delivered_as_a_turns_answer_is`: a chat of the
/// run's own, a report, and no model asked.
#[tokio::test]
async fn what_its_code_found_is_told_and_nobody_was_asked() {
    let b = bench(json!({}));
    let Next::Told { report, .. } = b.runs(15, found(15, Some("Up"))) else {
        panic!("it has something to tell");
    };
    assert!(report.is_none(), "it sends to no channel");
    let run = b.history().pop().unwrap();
    assert_eq!(
        (run.status.as_str(), run.ai, run.duration_ms),
        ("ran", false, Some(420))
    );
    let output = run.output.unwrap();
    assert!(
        output.contains("- 09:15 IST on Fri 9 Oct: Up"),
        "{}",
        output
    );
    let chat = run.chat.expect("a chat of its own");
    let said = list_messages(&b.conn(), chat, 10).unwrap();
    assert_eq!(
        (said.len(), said[0].origin.as_deref()),
        (1, Some("routine"))
    );
    let opening = "[Routine] Cross, the run for 09:15 IST on Fri 9 Oct. Its code ran.\n\n\
                   <outside_event source=\"code\" trust=\"outside\" routine=\"Cross\">";
    assert!(said[0].content.starts_with(opening), "{}", said[0].content);
    assert!(crate::agent::bots::lasting::has_read_outside(&b.conn(), chat).unwrap());
    let waits = held::held(&b.conn(), USER).unwrap();
    assert_eq!((waits.len(), &waits[0].text), (1, &output));
    assert_eq!(waits[0].question, None);
    assert_eq!(limits::used_today(&b.conn(), b.id, at(9, 30)).unwrap(), 0);
    assert_eq!(b.seen(), Some(at(9, 15).timestamp()));
}

/// An alert that reads like an answer's last line is an alert.
#[tokio::test]
async fn no_line_of_a_script_asks_the_trader_or_keeps_it_quiet() {
    for text in ["NOTHING NEW", "NEEDS INPUT: may I?"] {
        let b = bench(json!({}));
        b.runs(15, found(15, Some(text)));
        let waits = held::held(&b.conn(), USER).unwrap();
        assert_eq!((waits.len(), waits[0].question.as_deref()), (1, None));
    }
}

/// Web `test_a_run_that_prints_nothing_says_nothing`, and quiet runs share a
/// row.
#[tokio::test]
async fn a_run_that_found_nothing_new_is_quiet() {
    let b = bench(json!({}));
    for minute in [15, 20, 25] {
        assert!(matches!(b.runs(minute, found(minute, None)), Next::Over(_)));
    }
    let all = b.history();
    assert_eq!(all.len(), 1);
    assert_eq!(
        (
            all[0].status.as_str(),
            all[0].times,
            all[0].outcome.as_deref()
        ),
        ("ran", 3, Some(NOTHING))
    );
    assert_eq!((all[0].chat, &all[0].report), (None, &None));
    // The same bar tells nothing twice, and the trader's own run shows it.
    b.runs(30, found(30, Some("Up")));
    assert!(matches!(b.runs(35, found(30, Some("Up"))), Next::Over(_)));
    let look = b.claims(Source::Manual, at(9, 36)).unwrap();
    let shown = b.comes_to(&look, found(30, Some("Up")), at(9, 36));
    assert!(matches!(shown, Next::Told { .. }));
}

/// Web `test_a_check_wakes_the_bot_with_what_it_found`: it never trades on its
/// own, and its bar counts once its answer began.
#[tokio::test]
async fn an_alert_wakes_the_bot_and_its_orders_wait() {
    let b = check();
    assert!(matches!(b.runs(15, found(15, None)), Next::Over(_)));
    assert_eq!(b.history()[0].outcome.as_deref(), Some(NOT_WOKEN));
    let Next::Asks(run) = b.runs(20, found(20, Some("Up"))) else {
        panic!("the bot is asked");
    };
    assert!(run.trading && run.carries_outside);
    assert!(
        run.alone.is_none(),
        "every order of it waits for the trader"
    );
    let block = "<outside_event source=\"check\" trust=\"outside\" routine=\"Cross\">";
    let (task, rest) = run.message.split_once(block).expect("it is marked");
    assert!(task.contains("Task: Say whether it matters."), "{}", task);
    assert!(rest.contains(": Up"), "{}", rest);
    assert_eq!(limits::used_today(&b.conn(), b.id, at(9, 30)).unwrap(), 1);
    assert_eq!(
        b.seen(),
        Some(at(9, 15).timestamp()),
        "not before it answers"
    );
    // It could not start yet: the alert is found again.
    running::settle(&b.conn(), &run, &TurnStart::Busy, at(9, 20)).unwrap();
    assert_eq!(b.seen(), Some(at(9, 15).timestamp()));
    let Next::Asks(run) = b.runs(20, found(20, Some("Up"))) else {
        panic!("it is asked again");
    };
    let began = TurnStart::Started {
        run_id: "run-1".into(),
    };
    running::settle(&b.conn(), &run, &began, at(9, 20)).unwrap();
    assert_eq!(b.seen(), Some(at(9, 20).timestamp()));
}

#[tokio::test]
async fn a_check_that_can_never_ask_says_so() {
    let b = check();
    let mut silent = found(15, None);
    if let Ok(found) = &mut silent {
        found.can_alert = false;
    }
    b.runs(15, silent);
    let run = b.history().pop().unwrap();
    assert_eq!(
        (run.status.as_str(), run.outcome.as_deref()),
        ("failed", Some(NO_ALERT))
    );
}

/// Web `test_a_failure_is_told_from_the_third_in_a_row`.
#[tokio::test]
async fn a_script_that_fails_is_told_from_the_third_time_in_a_row() {
    let b = bench(json!({}));
    let fails = || Err(Failed::Why("It took longer than 60 seconds.".into()));
    b.runs(15, fails());
    b.runs(20, fails());
    assert!(b.inbox().is_empty());
    b.runs(25, fails());
    let told = "It could not run (3 times in a row). It took longer than 60 seconds.";
    assert_eq!(b.inbox(), [told]);
    let run = b.history().pop().unwrap();
    assert_eq!(
        (run.status.as_str(), run.duration_ms),
        ("failed", Some(420))
    );
    assert_eq!(b.seen(), None);
    let look = b.claims(Source::Manual, at(9, 26)).unwrap();
    b.comes_to(&look, found(25, None), at(9, 26));
    assert!(b.inbox().is_empty(), "it ran again");
}

/// No place for it: its time is due again. Who pressed Run now is told.
#[tokio::test]
async fn a_run_with_no_place_waits_for_its_turn() {
    let b = bench(json!({}));
    let later = || Err(Failed::Later("Others are running.".into()));
    assert!(matches!(b.runs(15, later()), Next::Over(_)));
    assert!(b.history().is_empty());
    assert!(b.claims(Source::Schedule, at(9, 15)).is_some());
    let b = bench(json!({}));
    let look = b.claims(Source::Manual, at(9, 15)).unwrap();
    b.comes_to(&look, later(), at(9, 15));
    assert_eq!(
        b.history()[0].outcome.as_deref(),
        Some("Others are running.")
    );
}

/// SECURITY: a script the trader has not approved as it is now has no run,
/// whoever starts it.
#[tokio::test]
async fn code_nobody_read_does_not_run() {
    let b = bench(json!({}));
    let sql = "UPDATE ag_routine SET code = 'plot(open)' WHERE id = ?1";
    b.conn().execute(sql, [b.id]).unwrap();
    for source in [Source::Schedule, Source::Manual, Source::Webhook] {
        assert!(b.claims(source, at(9, 15)).is_none(), "{:?}", source);
    }
    assert!(b.history().is_empty());
}

/// Everything is read again once the script has run.
#[tokio::test]
async fn what_changed_while_it_ran_gives_the_run_back() {
    let switched_off = |b: &Bench| {
        let owner = Owner {
            user: USER.into(),
            bot: None,
        };
        switches::set_bot(&b.conn(), &owner, false, at(9, 16)).unwrap();
    };
    let paused = |b: &Bench| b.change(json!({"enabled": false}));
    let all_paused = |b: &Bench| switches::set_all_paused(&b.conn(), true, at(9, 16)).unwrap();
    let other_code = |b: &Bench| {
        let code = "plot(open)";
        let read = json!({"code": code, "symbol": "NIFTY", "exchange": "NSE_INDEX",
                          "interval": "5m"});
        b.change(json!({"code": code, "confirm_script": read}));
    };
    let unapproved = |b: &Bench| {
        let sql = "UPDATE ag_routine SET approved_code = NULL WHERE id = ?1";
        b.conn().execute(sql, [b.id]).unwrap();
    };
    let signed_out = |b: &Bench| b.t.ctx.sessions.clear();
    let changes: [(&str, &dyn Fn(&Bench)); 6] = [
        ("bot's switch", &switched_off),
        ("paused", &paused),
        ("pause all", &all_paused),
        ("other code", &other_code),
        ("unapproved", &unapproved),
        ("signed out", &signed_out),
    ];
    for (what, changed) in changes {
        for b in [bench(json!({})), check()] {
            let look = b.claims(Source::Schedule, at(9, 15)).unwrap();
            changed(&b);
            let next = b.comes_to(&look, found(15, Some("Up")), at(9, 17));
            assert!(matches!(next, Next::Over(_)), "{}", what);
            assert!(b.history().is_empty(), "{}: given back", what);
            assert!(held::held(&b.conn(), USER).unwrap().is_empty(), "{}", what);
        }
    }
}
