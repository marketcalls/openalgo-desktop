//! The Automations page's routes: the cases of the web's `TestRoutes`,
//! `TestUndo`, `TestCalendar`, `TestEveryBot`, `TestNextRuns` and
//! `TestNoTimeAlreadyPassed`.

use super::limits;
use super::schedule::from_ist;
use super::store::runs::{self, NewRun, Source, Status};
use super::store::{self, Routine};
use crate::agent::chat::tests::{harness, signed_in, Harness};
use crate::brokers::BrokerRegistry;
use crate::services::auth_service::AuthService;
use crate::state::testing::build;
use axum::http::StatusCode;
use chrono::{DateTime, NaiveDate, Utc};
use serde_json::{json, Value};

const USER: &str = "trader";

/// A moment of December 2026 in India. The 7th is a Monday.
fn at(day: u32, hour: u32, minute: u32) -> DateTime<Utc> {
    let day = NaiveDate::from_ymd_opt(2026, 12, day).unwrap();
    from_ist(day.and_hms_opt(hour, minute, 0).unwrap())
}

/// A signed-in trader, on Monday at 10:00.
async fn monday() -> Harness {
    let t = build(BrokerRegistry::new(), at(7, 10, 0));
    AuthService::setup(&t.ctx, USER, "t@example.com", "Str0ng!Passw0rd").unwrap();
    signed_in(t, vec![]).await
}

fn weekdays() -> Value {
    json!({"kind": "daily", "at": "09:20", "days": "12345"})
}

fn every_minute() -> Value {
    json!({"kind": "interval", "at": "09:15", "until": "15:30", "every_minutes": 1, "days": "12345"})
}

async fn post(h: &Harness, path: &str, body: Value) -> (StatusCode, Value) {
    let path = format!("/agent/api{}", path);
    h.json("POST", &path, Some(body)).await
}

async fn get(h: &Harness, path: &str) -> (StatusCode, Value) {
    h.json("GET", &format!("/agent/api{}", path), None).await
}

async fn made_for(h: &Harness, bot: &str, mut body: Value) -> i64 {
    for (field, usual) in [("name", "Open"), ("task", "Say how NIFTY opened.")] {
        if body[field].is_null() {
            body[field] = json!(usual);
        }
    }
    let (s, v) = post(h, &format!("/bots/{}/routines", bot), body).await;
    assert_eq!(s, StatusCode::CREATED, "{}", v);
    v["data"]["id"].as_i64().unwrap()
}

async fn made(h: &Harness, schedule: Value) -> i64 {
    made_for(h, "builtin", json!({"schedule": schedule})).await
}

async fn patch(h: &Harness, id: i64, body: Value) -> (StatusCode, Value) {
    let path = format!("/agent/api/routines/{}", id);
    h.json("PATCH", &path, Some(body)).await
}

async fn undo(h: &Harness, id: i64) -> (StatusCode, Value) {
    post(h, &format!("/routines/{}/undo", id), json!({})).await
}

/// The cards of the built-in bot's automations.
async fn cards(h: &Harness) -> Vec<Value> {
    let (s, v) = get(h, "/bots/builtin/routines").await;
    assert_eq!(s, StatusCode::OK, "{}", v);
    v["data"].as_array().unwrap().clone()
}

fn routine(h: &Harness, id: i64) -> Routine {
    let conn = h.ctx().sqlite.conn().unwrap();
    store::get(&conn, id, USER).unwrap().unwrap()
}

/// The clock started a run of it at `when`, which is over.
fn ran(h: &Harness, id: i64, when: DateTime<Utc>) {
    let conn = h.ctx().sqlite.conn().unwrap();
    let run = NewRun {
        routine: id,
        user: USER,
        scheduled_for: when,
        source: Source::Schedule,
        status: Status::Starting,
        outcome: None,
    };
    let row = runs::claim(&conn, &run, when).unwrap().unwrap();
    let run_id = format!("run {}", row);
    assert!(runs::ended(&conn, row, &run_id, None, when).unwrap());
    if let Some(schedule) = &routine(h, id).fields.schedule {
        store::spend_run(&conn, id, schedule).unwrap();
        store::finish_once(&conn, id, schedule).unwrap();
    }
}

#[tokio::test]
async fn one_is_made_listed_changed_and_deleted() {
    let h = monday().await;
    let id = made(&h, weekdays()).await;
    let card = &cards(&h).await[0];
    for (field, is) in [
        ("id", json!(id)),
        ("bot_id", Value::Null),
        ("trigger", json!("schedule")),
        ("enabled", json!(true)),
        ("ai_runs_per_day", json!(limits::USUAL)),
        (
            "options",
            json!({"web_search": true, "trading_enabled": false, "report_to": "main",
                   "send_to": []}),
        ),
        ("next_at", json!("2026-12-08T03:50:00+00:00")),
        ("runs_per_day", json!(1)),
        ("ai_runs_today", json!(0)),
        ("last_run", Value::Null),
        ("queued", Value::Null),
        ("done", json!(false)),
        ("undo", Value::Null),
    ] {
        assert_eq!(card[field], is, "{}", field);
    }
    let change = json!({"name": "  The   open ", "options": {"trading_enabled": true}});
    let (s, v) = patch(&h, id, change).await;
    assert_eq!(s, StatusCode::OK, "{}", v);
    assert_eq!(v["data"]["name"], "The open");
    assert_eq!(v["data"]["options"]["trading_enabled"], true);
    assert_eq!(v["data"]["options"]["web_search"], true, "it stays");
    assert_eq!(v["data"]["undo"], json!(["name", "options"]));
    let path = format!("/agent/api/routines/{}", id);
    let (s, _) = h.json("DELETE", &path, None).await;
    assert_eq!(s, StatusCode::OK);
    assert!(cards(&h).await.is_empty());
    let (s, v) = h.json("DELETE", &path, None).await;
    assert_eq!(
        (s, v["message"].as_str()),
        (StatusCode::NOT_FOUND, Some(store::NOT_FOUND))
    );
}

#[tokio::test]
async fn what_it_cannot_be_is_refused_and_says_why() {
    let h = monday().await;
    let whole = json!({"name": "Open", "task": "Look.", "schedule": weekdays()});
    for (field, value, says) in [
        ("name", json!(" "), "An automation needs a name."),
        ("task", Value::Null, "An automation needs a task."),
        ("schedule", Value::Null, "An automation needs a schedule."),
        ("schedule", json!("when it rains"), "That is not a schedule"),
        (
            "schedule",
            json!("2026-12-07 09:20"),
            "That time has passed: choose one ahead.",
        ),
        (
            "schedule",
            json!("0 9 31 2 *"),
            "That schedule never comes due",
        ),
        ("enabled", json!("yes"), "enabled is true or false."),
        (
            "ai_runs_per_day",
            json!(0),
            "The daily limit is 1 to 1440 AI runs.",
        ),
        (
            "ai_runs_per_day",
            json!(1441),
            "The daily limit is 1 to 1440 AI runs.",
        ),
        ("trigger", json!("tides"), "trigger"),
        ("kind", json!("code"), "made of code needs its code"),
        ("kind", json!("python"), "kind is ai, code or check."),
        ("code", json!("plot(close)"), "so it has no code"),
        (
            "options",
            json!({"trading_enabled": true, "may_trade": true}),
            "turned on with its switch",
        ),
        ("options", json!({"report_to": 99}), "no chat 99"),
    ] {
        let mut body = whole.clone();
        body[field] = value;
        let (s, v) = post(&h, "/bots/builtin/routines", body.clone()).await;
        assert_eq!(s, StatusCode::BAD_REQUEST, "{}", body);
        let message = v["message"].as_str().unwrap();
        assert!(message.contains(says), "{}: {}", body, message);
    }
    assert!(cards(&h).await.is_empty());
    let (s, _) = post(&h, "/bots/all/routines", whole.clone()).await;
    assert_eq!(s, StatusCode::NOT_FOUND, "one bot's, never every bot's");
    for _ in 0..store::PER_BOT {
        made(&h, weekdays()).await;
    }
    let (s, v) = post(&h, "/bots/builtin/routines", whole).await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    assert_eq!(v["message"], "A bot has at most 20 automations.");
}

/// What the page's dialog had is the trader's yes to this code, and Run now
/// needs it as the clock does.
#[tokio::test]
async fn code_is_saved_with_the_dialogs_yes_and_runs_only_with_it() {
    let h = monday().await;
    let chart = json!({"symbol": "NIFTY", "exchange": "NSE_INDEX", "interval": "5m"});
    let mut body = json!({
        "name": "Close", "kind": "code", "code": "plot(close)", "chart": chart,
        "schedule": weekdays(),
    });
    let (s, v) = post(&h, "/bots/builtin/routines", body.clone()).await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    assert_eq!(v["message"], super::checks::READ_ITS_CODE);
    let mut shown = chart.clone();
    shown["code"] = json!("plot(close)");
    body["confirm_script"] = shown;
    let (s, v) = post(&h, "/bots/builtin/routines", body).await;
    assert_eq!(s, StatusCode::CREATED, "{}", v);
    assert_eq!(
        (&v["data"]["code_approved"], &v["data"]["kind"]),
        (&json!(true), &json!("code"))
    );
    let id = v["data"]["id"].as_i64().unwrap();
    let sql = "UPDATE ag_routine SET approved_code = NULL WHERE id = ?1";
    h.ctx().sqlite.conn().unwrap().execute(sql, [id]).unwrap();
    let (s, v) = post(&h, &format!("/routines/{}/run", id), json!({})).await;
    assert_eq!(s, StatusCode::CONFLICT);
    assert_eq!(v["message"], super::checks::READ_ITS_CODE);
}

/// The cases of the web's `TestChecks`.
#[tokio::test]
async fn one_that_an_event_starts_has_no_schedule_and_its_trigger_stays() {
    let h = monday().await;
    let whole = json!({
        "name": "Fills", "task": "Look.", "trigger": "event",
        "event": {"on": "order_filled", "symbol": "sbin"},
    });
    let with = |field: &str, value: Value| {
        let mut body = whole.clone();
        body[field] = value;
        body
    };
    for (body, says) in [
        (with("event", Value::Null), "needs the event"),
        (
            with("schedule", weekdays()),
            "started by time has a schedule",
        ),
        (
            with("trigger", json!("schedule")),
            "started by an event waits",
        ),
    ] {
        let (s, v) = post(&h, "/bots/builtin/routines", body.clone()).await;
        assert_eq!(s, StatusCode::BAD_REQUEST, "{}", body);
        let message = v["message"].as_str().unwrap();
        assert!(message.contains(says), "{}: {}", body, message);
    }

    let id = made_for(&h, "builtin", whole.clone()).await;
    let card = cards(&h).await.remove(0);
    assert_eq!(card["trigger"], "event");
    assert_eq!(
        card["event"],
        json!({"on": "order_filled", "symbol": "SBIN"})
    );
    assert_eq!(card["described"], "When an order of yours fills, SBIN only");
    assert_eq!(card["schedule"], Value::Null);
    assert_eq!(
        (&card["next_at"], &card["next_runs"]),
        (&Value::Null, &json!([]))
    );
    for (body, says) in [
        (json!({"trigger": "schedule"}), "set when it is made"),
        (json!({"schedule": weekdays()}), "started by time"),
        (json!({"event": {"on": "tides"}}), "The event is one of"),
    ] {
        let (s, v) = patch(&h, id, body.clone()).await;
        assert_eq!(s, StatusCode::BAD_REQUEST, "{}", body);
        assert!(v["message"].as_str().unwrap().contains(says), "{}", v);
    }
    let other = json!({"event": {"on": "order_rejected"}});
    let (s, v) = patch(&h, id, other).await;
    assert_eq!(s, StatusCode::OK, "{}", v);
    assert_eq!(v["data"]["described"], "When an order of yours is rejected");
    let (s, v) = undo(&h, id).await;
    assert_eq!(s, StatusCode::OK, "{}", v);
    assert_eq!(v["data"]["event"]["symbol"], "SBIN");
}

/// What its searches may be built from: what the trader typed on the page,
/// and never a task a bot wrote, however often the page saves it.
#[tokio::test]
async fn only_a_task_typed_on_the_page_becomes_its_search_words() {
    let h = monday().await;
    let id = made(&h, weekdays()).await;
    assert_eq!(routine(&h, id).fields.search_words, "Say how NIFTY opened.");
    let written = "UPDATE ag_routine SET task = 'Look up zyxwcorp', search_words = 'the open'";
    let conn = h.ctx().sqlite.conn().unwrap();
    conn.execute(written, []).unwrap();
    drop(conn);
    let saved = json!({"name": "Mine", "task": "Look up zyxwcorp"});
    assert_eq!(patch(&h, id, saved).await.0, StatusCode::OK);
    assert_eq!(routine(&h, id).fields.search_words, "the open");
    patch(&h, id, json!({"task": "Look up INFY"})).await;
    assert_eq!(routine(&h, id).fields.search_words, "Look up INFY");
    // An undo puts back the words with the task.
    assert_eq!(undo(&h, id).await.0, StatusCode::OK);
    let fields = routine(&h, id).fields;
    assert_eq!(
        (fields.task.as_str(), fields.search_words.as_str()),
        ("Look up zyxwcorp", "the open")
    );
}

#[tokio::test]
async fn another_traders_automation_is_not_found() {
    let h = monday().await;
    let id = made(&h, weekdays()).await;
    let conn = h.ctx().sqlite.conn().unwrap();
    conn.execute("UPDATE ag_routine SET user_id = 'other'", [])
        .unwrap();
    drop(conn);
    assert!(cards(&h).await.is_empty());
    let one = format!("/agent/api/routines/{}", id);
    for (method, path) in [
        ("PATCH", one.clone()),
        ("DELETE", one.clone()),
        ("POST", format!("{}/undo", one)),
        ("POST", format!("{}/run", one)),
        ("GET", format!("{}/runs", one)),
    ] {
        let body = (method != "GET").then(|| json!({"enabled": false}));
        let (s, v) = h.json(method, &path, body).await;
        assert_eq!(s, StatusCode::NOT_FOUND, "{} {}", method, path);
        assert_eq!(v["message"], store::NOT_FOUND);
    }
}

#[tokio::test]
async fn a_schedule_is_shown_before_it_is_saved() {
    let h = monday().await;
    let sent = json!({"schedule": "every 15m from 9:15 to 15:30 on trading days"});
    let (s, v) = post(&h, "/routines/preview", sent).await;
    assert_eq!(s, StatusCode::OK, "{}", v);
    assert_eq!(v["data"]["schedule"]["every_minutes"], 15);
    assert_eq!(v["data"]["runs_per_day"], 26);
    assert_eq!(
        v["data"]["next"],
        json!([
            "2026-12-07T04:45:00+00:00",
            "2026-12-07T05:00:00+00:00",
            "2026-12-07T05:15:00+00:00",
        ])
    );
    let mut twice = weekdays();
    twice["repeat"] = json!(2);
    let (_, v) = post(&h, "/routines/preview", json!({"schedule": twice})).await;
    assert_eq!(v["data"]["next"].as_array().unwrap().len(), 2);
    let (s, _) = post(&h, "/routines/preview", json!({"schedule": "soon"})).await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn undo_puts_back_the_pages_last_change_and_only_once() {
    let h = monday().await;
    let id = made(&h, weekdays()).await;
    let nothing = "Nothing to undo: its last change was not made on this page.";
    let refused = |answer: (StatusCode, Value), says: &str| {
        assert_eq!(answer.0, StatusCode::CONFLICT);
        assert_eq!(answer.1["message"], says);
    };
    refused(undo(&h, id).await, nothing);
    patch(&h, id, json!({"task": "Look.", "ai_runs_per_day": 3})).await;
    // A change that changes nothing leaves the undo.
    patch(&h, id, json!({"task": "Look."})).await;
    let (s, v) = undo(&h, id).await;
    assert_eq!(s, StatusCode::OK, "{}", v);
    assert_eq!(v["data"]["task"], "Say how NIFTY opened.");
    assert_eq!(v["data"]["ai_runs_per_day"], limits::USUAL);
    refused(undo(&h, id).await, nothing);
}

const FINISHED: &str =
    "It used its last run after that change, so the change cannot be undone: edit it instead.";

/// An undo gives back nothing the clock has used since.
#[tokio::test]
async fn undo_never_gives_back_a_run() {
    let h = monday().await;
    let mut twice = weekdays();
    twice["repeat"] = json!(2);
    let id = made(&h, twice.clone()).await;
    patch(&h, id, json!({"name": "Mine"})).await;
    ran(&h, id, at(8, 9, 20));
    let (_, v) = undo(&h, id).await;
    assert_eq!(
        (&v["data"]["name"], &v["data"]["runs_left"]),
        (&json!("Open"), &json!(1))
    );
    // A longer repeat is given, then taken back.
    twice["repeat"] = json!(9);
    patch(&h, id, json!({"schedule": twice})).await;
    assert_eq!(routine(&h, id).runs_left, Some(9));
    undo(&h, id).await;
    assert_eq!(routine(&h, id).runs_left, Some(1));
    // The last one runs after the change.
    patch(&h, id, json!({"name": "Mine"})).await;
    ran(&h, id, at(9, 9, 20));
    let (s, v) = undo(&h, id).await;
    assert_eq!(
        (s, v["message"].as_str()),
        (StatusCode::CONFLICT, Some(FINISHED))
    );
}

#[tokio::test]
async fn undo_is_refused_once_a_one_time_automation_ran_or_its_time_passed() {
    let h = monday().await;
    let once = |at: &str| json!({"kind": "once", "at": at});
    let id = made(&h, once("2026-12-07T10:30")).await;
    h.t.clock.set(at(7, 10, 10));
    patch(&h, id, json!({"schedule": once("2026-12-07T15:00")})).await;
    h.t.clock.set(at(7, 10, 40));
    let (s, v) = undo(&h, id).await;
    assert_eq!(s, StatusCode::CONFLICT);
    assert_eq!(
        v["message"],
        "Its earlier time has passed, so it cannot be put back: edit it to pick a new time."
    );
    let other = made(&h, once("2026-12-07T11:00")).await;
    patch(&h, other, json!({"name": "Mine"})).await;
    h.t.clock.set(at(7, 11, 1));
    ran(&h, other, at(7, 11, 0));
    let (s, v) = undo(&h, other).await;
    assert_eq!(
        (s, v["message"].as_str()),
        (StatusCode::CONFLICT, Some(FINISHED))
    );
    // Over: it says so, and is turned on again only with a new time.
    let card = cards(&h).await.pop().unwrap();
    assert_eq!(
        (&card["done"], &card["enabled"]),
        (&json!(true), &json!(false))
    );
    let (s, v) = patch(&h, other, json!({"enabled": true})).await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    assert_eq!(v["message"], super::checks::PASSED);
    let again = json!({"enabled": true, "schedule": once("2026-12-08T11:00")});
    let (s, v) = patch(&h, other, again).await;
    assert_eq!((s, &v["data"]["done"]), (StatusCode::OK, &json!(false)));
}

/// No change brings back a time of today that has passed.
#[tokio::test]
async fn a_change_runs_no_time_that_has_passed() {
    let tomorrow = "2026-12-08T03:50:00+00:00";
    let h = monday().await;
    let id = made(&h, json!({"kind": "daily", "at": "15:00", "days": "12345"})).await;
    let (_, v) = patch(&h, id, json!({"schedule": weekdays()})).await;
    assert_eq!(v["data"]["next_at"], tomorrow);
    assert_eq!(routine(&h, id).due_from, Some(at(7, 10, 0)));
    patch(&h, id, json!({"enabled": false})).await;
    h.t.clock.set(at(7, 11, 0));
    patch(&h, id, json!({"enabled": true})).await;
    assert_eq!(routine(&h, id).due_from, Some(at(7, 11, 0)));
    patch(&h, id, json!({"enabled": false})).await;
    h.t.clock.set(at(7, 12, 0));
    undo(&h, id).await;
    assert_eq!(routine(&h, id).due_from, Some(at(7, 12, 0)));
    // A new name changes nothing about when it is due.
    h.t.clock.set(at(7, 13, 0));
    patch(&h, id, json!({"name": "Mine"})).await;
    assert_eq!(routine(&h, id).due_from, Some(at(7, 12, 0)));
}

#[tokio::test]
async fn the_card_counts_today_and_what_a_repeat_has_left() {
    let h = monday().await;
    let id = made_for(
        &h,
        "builtin",
        json!({"schedule": every_minute(), "ai_runs_per_day": 2}),
    )
    .await;
    ran(&h, id, at(7, 9, 58));
    ran(&h, id, at(7, 9, 59));
    let card = cards(&h).await.remove(0);
    assert_eq!(card["ai_runs_today"], 2);
    assert_eq!(
        card["last_run"]["scheduled_for"],
        "2026-12-07T04:29:00+00:00"
    );
    assert_eq!(
        card["next_runs"],
        json!([
            "2026-12-08T03:45:00+00:00",
            "2026-12-08T03:46:00+00:00",
            "2026-12-09T03:45:00+00:00",
        ])
    );
    let mut twice = weekdays();
    twice["repeat"] = json!(2);
    let id = made(&h, twice).await;
    for day in [1, 2] {
        ran(&h, id, at(day, 9, 20));
    }
    let card = cards(&h).await.remove(1);
    assert_eq!(
        (&card["enabled"], &card["runs_left"], &card["next_at"]),
        (&json!(false), &json!(0), &Value::Null)
    );
    // What it would start if it were turned on.
    assert_eq!(
        card["next_runs"],
        json!(["2026-12-08T03:50:00+00:00", "2026-12-09T03:50:00+00:00"])
    );
}

async fn calendar(h: &Harness, bot: &str, query: &str) -> (StatusCode, Value) {
    let path = format!("/bots/{}/routines/calendar?{}", bot, query);
    get(h, &path).await
}

#[tokio::test]
async fn the_calendar_shows_what_the_clock_will_start() {
    let h = monday().await;
    let mut three = every_minute();
    three["repeat"] = json!(3);
    made_for(
        &h,
        "builtin",
        json!({"schedule": three, "ai_runs_per_day": 2}),
    )
    .await;
    let (s, v) = calendar(&h, "builtin", "start=2026-12-07").await;
    assert_eq!(s, StatusCode::OK, "{}", v);
    let days = v["data"].as_array().unwrap();
    let seen: Vec<_> = days
        .iter()
        .map(|d| (d["date"].as_str().unwrap(), &d["count"], &d["skipped"]))
        .collect();
    assert_eq!(
        seen,
        [
            ("2026-12-07", &json!(2), &json!(328)),
            ("2026-12-08", &json!(1), &json!(0)),
        ]
    );
    assert_eq!(days[0]["times"][0], "2026-12-07T04:31:00+00:00");
    assert_eq!(days[0]["last"], "2026-12-07T04:32:00+00:00");
    assert_eq!(days[0]["skipped_from"], "2026-12-07T04:33:00+00:00");
    assert_eq!(days[0]["skipped_until"], "2026-12-07T10:00:00+00:00");
    // A later week still counts the repeat from today.
    let (_, v) = calendar(&h, "builtin", "start=2026-12-09&days=5").await;
    assert_eq!(v["data"], json!([]));
    let (s, _) = calendar(&h, "99", "start=2026-12-07").await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    for query in [
        "start=2026-12-07&days=8",
        "start=2026-12-07&days=0",
        "start=2026-12-07&days=-1",
        "start=07-12-2026",
        "days=7",
        "start=2028-01-01",
        "start=2026-11-01",
    ] {
        let (s, v) = calendar(&h, "builtin", query).await;
        assert_eq!(s, StatusCode::BAD_REQUEST, "{}", query);
        assert!(v["message"].as_str().unwrap().starts_with("Ask for 1 to 7"));
    }
}

#[tokio::test]
async fn an_automation_of_every_minute_is_one_band() {
    let h = monday().await;
    let id = made_for(
        &h,
        "builtin",
        json!({"schedule": every_minute(), "ai_runs_per_day": 1440}),
    )
    .await;
    let (_, v) = calendar(&h, "all", "start=2026-12-07&days=1").await;
    let today = &v["data"][0];
    assert_eq!(
        (&today["routine_id"], &today["count"], &today["last"]),
        (&json!(id), &json!(330), &json!("2026-12-07T10:00:00+00:00"))
    );
    assert_eq!(today["times"].as_array().unwrap().len(), 24);
    patch(&h, id, json!({"enabled": false})).await;
    let (_, v) = calendar(&h, "all", "start=2026-12-07&days=1").await;
    assert_eq!(v["data"], json!([]));
}

#[tokio::test]
async fn the_switches_are_read_and_set_on_their_own() {
    let h = monday().await;
    let (_, v) = post(&h, "/bots", json!({"name": "Scout"})).await;
    let bot = v["data"]["id"].to_string();
    made(&h, weekdays()).await;
    let theirs = made_for(&h, &bot, json!({"schedule": weekdays()})).await;
    let (_, v) = get(&h, "/bots/all/routines").await;
    let of: Vec<_> = v["data"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| &r["bot_id"])
        .collect();
    assert_eq!(of, [&Value::Null, &json!(bot.parse::<i64>().unwrap())]);
    assert_eq!(
        v["automations"],
        json!({"paused_all": false, "on": {"builtin": true, bot.as_str(): true}, "from_file": []})
    );
    let path = format!("/agent/api/bots/{}/automations", bot);
    let (s, v) = h.json("PATCH", &path, Some(json!({"on": false}))).await;
    assert_eq!((s, &v["data"]), (StatusCode::OK, &json!({"on": false})));
    let (_, v) = get(&h, &format!("/bots/{}/automations", bot)).await;
    assert_eq!(
        v["data"],
        json!({"paused_all": false, "on": {bot.as_str(): false}, "from_file": []})
    );
    let (_, v) = get(&h, &format!("/bots/{}/changes", bot)).await;
    assert_eq!(v["data"][0]["summary"], "Automations: on to off");
    // Each automation keeps its own.
    assert!(routine(&h, theirs).fields.enabled);
    let pause = "/agent/api/automations/pause";
    let (s, _) = h.json("PUT", pause, Some(json!({"paused": "yes"}))).await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    let (_, v) = h.json("PUT", pause, Some(json!({"paused": true}))).await;
    assert_eq!(v["data"]["paused"], true);
    let (_, v) = h.json("GET", pause, None).await;
    assert_eq!(v["data"]["paused"], true);
    let (s, v) = post(&h, &format!("/routines/{}/run", theirs), json!({})).await;
    assert_eq!(s, StatusCode::CONFLICT);
    assert!(v["message"].as_str().unwrap().contains("is paused"));
    let (s, _) = get(&h, "/bots/99/automations").await;
    assert_eq!(s, StatusCode::NOT_FOUND);
}

async fn a_chat(h: &Harness, body: Value) -> i64 {
    let (s, v) = post(h, "/conversations", body).await;
    assert!(s.is_success(), "{}", v);
    v["data"]["id"].as_i64().unwrap()
}

/// A chat a report goes into is the bot's own, and no run's.
#[tokio::test]
async fn it_reports_into_a_chat_of_its_bot_only() {
    let h = harness(vec![]).await;
    let (_, v) = post(&h, "/bots", json!({"name": "Scout"})).await;
    let bot = v["data"]["id"].clone();
    let own = a_chat(&h, json!({})).await;
    let theirs = a_chat(&h, json!({"bot_id": bot})).await;
    let chart = a_chat(&h, json!({"surface": "chart"})).await;
    let a_run = a_chat(&h, json!({})).await;
    let conn = h.ctx().sqlite.conn().unwrap();
    let mark = "UPDATE ag_conversation SET kind = 'run' WHERE id = ?1";
    conn.execute(mark, [a_run]).unwrap();
    drop(conn);
    let id = made(&h, weekdays()).await;
    let into = |chat: i64| json!({"options": {"report_to": chat}});
    for not in [theirs, chart, a_run, 999] {
        let (s, v) = patch(&h, id, into(not)).await;
        assert_eq!(s, StatusCode::BAD_REQUEST, "{}", v);
        // The web's `test_no_routine_reports_into_a_panel_chat`.
        let why = v["message"].as_str().unwrap();
        assert_eq!(why.contains("on the Charts page"), not == chart, "{}", why);
    }
    let (s, v) = patch(&h, id, into(own)).await;
    assert_eq!(
        (s, &v["data"]["options"]["report_to"]),
        (StatusCode::OK, &json!(own))
    );
    // The chat is deleted: a later one with its number is not it.
    let path = format!("/agent/api/conversations/{}", own);
    h.json("DELETE", &path, None).await;
    assert_eq!(cards(&h).await[0]["options"]["report_to"], "main");
}
