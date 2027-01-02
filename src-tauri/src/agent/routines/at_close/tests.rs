//! What a restart or a quit leaves undone of the automations.

use super::*;
use crate::agent::bots::store::Owner;
use crate::agent::routines::checks::asked;
use crate::agent::routines::schedule::from_ist;
use crate::agent::routines::service;
use crate::agent::routines::store::runs::{self, Source};
use crate::brokers::BrokerRegistry;
use crate::security::Unlocked;
use crate::state::testing::{build, TestCtx};
use chrono::{DateTime, NaiveDate, Utc};
use serde_json::{json, Value};

const USER: &str = "trader";

/// 10:00 on Friday 9 October 2026 in India.
fn now() -> DateTime<Utc> {
    let day = NaiveDate::from_ymd_opt(2026, 10, 9).unwrap();
    from_ist(day.and_hms_opt(10, 0, 0).unwrap())
}

fn app() -> TestCtx {
    let t = build(BrokerRegistry::new(), now());
    t.ctx.security.install(&Unlocked::random().unwrap());
    let s = t.ctx.sessions.create(now());
    t.ctx.sessions.update(&s.id, |x| x.user = Some(USER.into()));
    t
}

fn owner() -> Owner {
    Owner {
        user: USER.into(),
        bot: None,
    }
}

fn makes(t: &TestCtx, name: &str, more: Value) -> i64 {
    let mut values = json!({"name": name, "task": "Say how it is.", "schedule": "daily at 15:00"});
    for (field, value) in more.as_object().unwrap() {
        values[field] = value.clone();
    }
    let conn = t.ctx.sqlite.conn().unwrap();
    let made = service::make(&conn, &owner(), &asked(values), now());
    made.unwrap().unwrap().id
}

/// A restart takes minutes, so an automation of this afternoon is not in the
/// way of an update now; one of five minutes from now is.
#[tokio::test]
async fn what_runs_and_what_is_due_within_minutes_is_counted() {
    let t = app();
    let close = || close_to_now(&t.ctx).unwrap();
    let later = makes(&t, "Later", json!({}));
    assert_eq!(close(), Close::default());
    makes(&t, "Soon", json!({"schedule": "daily at 10:05"}));
    makes(
        &t,
        "Off",
        json!({"schedule": "daily at 10:05", "enabled": false}),
    );
    assert_eq!(close(), Close { running: 0, due: 1 });
    {
        let conn = t.ctx.sqlite.conn().unwrap();
        let claimed = running::claim(&conn, USER, later, Source::Manual, now(), now());
        assert!(claimed.unwrap().is_some());
    }
    assert_eq!(close(), Close { running: 1, due: 1 });
    {
        let conn = t.ctx.sqlite.conn().unwrap();
        let run = runs::newest(&conn, later, 1).unwrap().remove(0);
        runs::started(&conn, run.id, "run-1", now()).unwrap();
        runs::ended(&conn, run.id, "run-1", None, now()).unwrap();
        switches::set_all_paused(&conn, true, now()).unwrap();
    }
    assert_eq!(
        close(),
        Close::default(),
        "none is due while all are paused"
    );
}

/// Signed out nothing runs, so nothing is in the way.
#[tokio::test]
async fn nothing_is_in_the_way_while_nobody_is_signed_in() {
    let t = app();
    makes(&t, "Soon", json!({"schedule": "daily at 10:05"}));
    t.ctx.sessions.clear();
    assert_eq!(close_to_now(&t.ctx).unwrap(), Close::default());
}

#[tokio::test]
async fn a_quit_names_those_that_are_on() {
    let t = app();
    makes(&t, "Open", json!({}));
    makes(&t, "Off", json!({"enabled": false}));
    makes(
        &t,
        "Fills",
        json!({"schedule": null, "trigger": "event", "event": {"on": "order_filled"}}),
    );
    let conn = t.ctx.sqlite.conn().unwrap();
    assert_eq!(that_are_on(&conn).unwrap(), ["Open", "Fills"]);
    switches::set_bot(&conn, &owner(), false, now()).unwrap();
    assert!(that_are_on(&conn).unwrap().is_empty());
}
