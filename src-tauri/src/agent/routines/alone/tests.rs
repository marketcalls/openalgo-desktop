//! Who turns the switch on and what turns it off, and which run has it: the
//! cases of the web's `test/test_agent_routine_trading.py` that need no model.
//! What such a run does is in `chat::tests::trades_alone`.

use super::*;
use crate::agent::bots::{self as agent_bots, store::Owner, Bot};
use crate::agent::chat::tests::{harness, Harness};
use crate::agent::reordering::samples::{READS_AS_IT_LOOKS, UNSEEN};
use crate::agent::routines::checks::{self, asked, on_the_page};
use crate::agent::routines::store::Fields;
use crate::agent::routines::{changes, service};
use crate::agent::transfer::store::mark_from_file;
use axum::http::StatusCode;
use serde_json::json;

const USER: &str = "trader";
const PATH: &str = "/agent/api/bots/builtin/routines";

fn of_bot(bot: Option<i64>) -> Owner {
    Owner {
        user: USER.into(),
        bot,
    }
}

/// What the page sends for one that trades on its own, with `more` over it.
fn whole(more: Value) -> Value {
    let mut body = json!({
        "name": "Open", "task": "Buy one at the open.", "schedule": "daily at 10:05",
        "options": {"trading_enabled": true, "may_trade": true},
        "confirms_trading_alone": true,
    });
    for (field, value) in more.as_object().unwrap() {
        body[field] = value.clone();
    }
    body
}

async fn sends(h: &Harness, method: &str, path: &str, body: Value) -> (StatusCode, Value) {
    h.json(method, path, Some(body)).await
}

async fn made(h: &Harness, body: Value) -> i64 {
    let (s, v) = sends(h, "POST", PATH, body).await;
    assert_eq!(s, StatusCode::CREATED, "{}", v);
    v["data"]["id"].as_i64().unwrap()
}

fn stored(h: &Harness, id: i64) -> Routine {
    let conn = h.ctx().sqlite.conn().unwrap();
    store::get(&conn, id, USER).unwrap().unwrap()
}

fn on(h: &Harness, id: i64) -> bool {
    is_on(&stored(h, id))
}

/// Change it as anyone but the page does.
fn changed_by_another(h: &Harness, id: i64, values: Value) -> Routine {
    let (conn, now) = (h.ctx().sqlite.conn().unwrap(), h.ctx().now());
    let changed = service::change(&conn, stored(h, id), &asked(values), false, now);
    changed.unwrap().unwrap()
}

/// The page turns it on with the answer of its dialog, and without that
/// nothing does.
#[tokio::test]
async fn only_the_page_turns_it_on_and_only_once_its_dialog_is_answered() {
    let h = harness(vec![]).await;
    for not_said in [Value::Null, json!(false), json!("yes"), json!(1)] {
        let body = whole(json!({"confirms_trading_alone": not_said}));
        let (s, v) = sends(&h, "POST", PATH, body).await;
        assert_eq!(s, StatusCode::BAD_REQUEST, "{}", v);
        assert!(v["message"].as_str().unwrap().contains("with its switch"));
    }
    let id = made(&h, whole(json!({}))).await;
    assert!(on(&h, id));
    let (_, v) = h.json("GET", PATH, None).await;
    assert_eq!(v["data"][0]["options"]["may_trade"], true);

    // Later changes on the page keep it, with no dialog for what is on.
    let path = format!("/agent/api/routines/{}", id);
    for body in [
        json!({"task": "Buy two."}),
        json!({"schedule": "daily at 10:15"}),
        json!({"options": {"trading_enabled": true, "may_trade": true, "web_search": false}}),
    ] {
        let (s, v) = sends(&h, "PATCH", &path, body).await;
        assert_eq!(s, StatusCode::OK, "{}", v);
        assert!(on(&h, id));
    }
    // Options that do not name it turn it off, as on the web.
    let (s, _) = sends(&h, "PATCH", &path, json!({"options": {"web_search": true}})).await;
    assert_eq!(s, StatusCode::OK);
    assert!(!on(&h, id));
    let again = json!({"options": {"trading_enabled": true, "may_trade": true}});
    let (s, v) = sends(&h, "PATCH", &path, again).await;
    assert_eq!(s, StatusCode::BAD_REQUEST, "{}", v);

    let turned_on = |as_of: Value| {
        json!({"options": {"trading_enabled": true, "may_trade": true},
               "confirms_trading_alone": true, "as_of": as_of})
    };
    let seen = stored(&h, id).version();
    let (s, v) = sends(&h, "PATCH", &path, turned_on(seen)).await;
    assert_eq!(s, StatusCode::OK, "{}", v);
    assert!(on(&h, id));

    // Nobody else names it: no tool, no card, no file.
    let conn = h.ctx().sqlite.conn().unwrap();
    let by_another = service::make(
        &conn,
        &of_bot(None),
        &asked(whole(json!({}))),
        h.ctx().now(),
    );
    assert!(by_another.unwrap().unwrap_err().starts_with("Only you let"));
}

/// The web's `_options` and its `test_only_a_scheduled_routine_has_it`.
#[tokio::test]
async fn what_it_is_not_for_is_refused_and_says_why() {
    let h = harness(vec![]).await;
    let on_a_schedule = "Only an automation that runs its bot on a schedule";
    for (more, says) in [
        (
            json!({"schedule": null, "trigger": "webhook"}),
            on_a_schedule,
        ),
        (
            json!({"schedule": null, "trigger": "event", "event": {"on": "order_filled"}}),
            on_a_schedule,
        ),
        (
            json!({"options": {"trading_enabled": false, "may_trade": true}}),
            "only when it may offer orders",
        ),
        (
            json!({"options": {"trading_enabled": true, "may_trade": "yes"}}),
            "may_trade is true or false.",
        ),
    ] {
        let (s, v) = sends(&h, "POST", PATH, whole(more)).await;
        assert_eq!(s, StatusCode::BAD_REQUEST, "{}", v);
        assert!(v["message"].as_str().unwrap().contains(says), "{}", v);
    }
    let watches = whole(json!({
        "kind": "check", "check": {"type": "url", "url": "https://example.com"},
    }));
    let watches = on_the_page(watches).unwrap();
    let refused = checks::made(&watches, h.ctx().now()).unwrap_err();
    assert!(refused.contains(on_a_schedule), "{}", refused);
}

/// Anything stored that is not plainly `true` is off, and so is a switch
/// whose automation lost what it needs.
#[test]
fn what_cannot_be_read_is_off() {
    let read = |may_trade: Value| {
        let mut options = json!({
            "web_search": true, "trading_enabled": true, "report_to": "main", "send_to": [],
        });
        options["may_trade"] = may_trade;
        serde_json::from_value::<store::Options>(options).unwrap()
    };
    assert!(read(json!(true)).may_trade);
    for not_plainly in [
        json!(null),
        json!(false),
        json!(1),
        json!("true"),
        json!([true]),
    ] {
        let options = read(not_plainly.clone());
        assert!(!options.may_trade, "{}", not_plainly);
        assert!(json!(options).get("may_trade").is_none());
    }
}

/// A change of what it does by anyone but the page turns it off; its name and
/// whether it is on say nothing of that (the web's
/// `test_a_task_changed_from_a_chat_stops_it_trading`).
#[tokio::test]
async fn whoever_else_changes_what_it_does_turns_it_off() {
    let h = harness(vec![]).await;
    for (change, stays) in [
        (json!({"name": "The open"}), true),
        (json!({"enabled": false}), true),
        (json!({"task": "Buy one at the open."}), true),
        (json!({"task": "Buy fifty."}), false),
        (json!({"schedule": "daily at 10:30"}), false),
        (json!({"ai_runs_per_day": 9}), false),
    ] {
        let id = made(&h, whole(json!({}))).await;
        let after = changed_by_another(&h, id, change.clone());
        assert_eq!(is_on(&after), stays, "{}", change);
        assert!(
            after.fields.options.trading_enabled,
            "it may still offer them"
        );
        assert_eq!(on(&h, id), stays);
        let conn = h.ctx().sqlite.conn().unwrap();
        store::delete(&conn, id, USER).unwrap();
    }
}

/// Undo never turns it back on: that takes the switch and its dialog.
#[tokio::test]
async fn undo_never_turns_it_back_on() {
    let h = harness(vec![]).await;
    let id = made(&h, whole(json!({}))).await;
    let path = format!("/agent/api/routines/{}", id);
    let undo = format!("{}/undo", path);
    let off = json!({"task": "Look at NIFTY.", "options": {"trading_enabled": true}});
    assert_eq!(sends(&h, "PATCH", &path, off).await.0, StatusCode::OK);
    let (s, v) = sends(&h, "POST", &undo, json!({})).await;
    assert_eq!(s, StatusCode::OK, "{}", v);
    assert_eq!(v["data"]["task"], "Buy one at the open.");
    assert!(!on(&h, id));

    // A change that only turned it off has nothing else to put back.
    let id = made(&h, whole(json!({}))).await;
    let path = format!("/agent/api/routines/{}", id);
    let off = json!({"options": {"trading_enabled": true}});
    assert_eq!(sends(&h, "PATCH", &path, off).await.0, StatusCode::OK);
    let (s, v) = sends(&h, "POST", &format!("{}/undo", path), json!({})).await;
    assert_eq!(s, StatusCode::CONFLICT, "{}", v);
    assert!(v["message"].as_str().unwrap().contains("with its switch"));
    assert!(!on(&h, id));

    // One that turned it on is taken back whole.
    let id = made(&h, whole(json!({"options": {"trading_enabled": true}}))).await;
    let conn = h.ctx().sqlite.conn().unwrap();
    let turned_on = on_the_page(json!({
        "options": {"trading_enabled": true, "may_trade": true}, "confirms_trading_alone": true,
        "as_of": stored(&h, id).version(),
    }));
    let now = h.ctx().now();
    let change = service::change(&conn, stored(&h, id), &turned_on.unwrap(), true, now);
    assert!(is_on(&change.unwrap().unwrap()));
    assert!(!is_on(
        &changes::undo(&conn, stored(&h, id), now).unwrap().unwrap()
    ));
}

/// The page sends only what the trader changed on it. So a bot that gives the
/// automation another task while its editor is open gets no yes for that: the
/// trader said it to the task they saw.
#[tokio::test]
async fn a_yes_holds_for_the_automation_the_trader_saw() {
    let h = harness(vec![]).await;
    let id = made(&h, whole(json!({"options": {"trading_enabled": true}}))).await;
    let path = format!("/agent/api/routines/{}", id);
    let (_, v) = h.json("GET", PATH, None).await;
    let seen = v["data"][0]["updated_at"].clone();
    let yes = |as_of: &Value| {
        json!({"options": {"trading_enabled": true, "may_trade": true},
               "confirms_trading_alone": true, "as_of": as_of})
    };
    h.t.clock.advance(Duration::seconds(1));
    changed_by_another(&h, id, json!({"task": "Sell everything."}));
    for saw in [&seen, &Value::Null, &json!("yes")] {
        let (s, v) = sends(&h, "PATCH", &path, yes(saw)).await;
        assert_eq!(s, StatusCode::BAD_REQUEST, "{}", v);
        let why = v["message"].as_str().unwrap();
        assert!(why.contains("changed after you opened it"), "{}", why);
        assert!(!on(&h, id));
    }
    let (_, v) = h.json("GET", PATH, None).await;
    assert_eq!(v["data"][0]["task"], "Sell everything.");
    let (s, v) = sends(&h, "PATCH", &path, yes(&v["data"][0]["updated_at"])).await;
    assert_eq!(s, StatusCode::OK, "{}", v);
    assert!(on(&h, id));
}

/// The dialog's text and the save's judgement are one: whatever nobody would
/// see is written out there and refused here, with the same words.
#[tokio::test]
async fn a_text_that_hides_something_does_not_get_it() {
    let h = harness(vec![]).await;
    let reads = |body: Value| sends(&h, "POST", "/agent/api/routines/texts", body);
    let offers = json!({"trading_enabled": true});
    for (hidden, code) in UNSEEN {
        let text = format!("Buy\none{}now", hidden);
        for (field, line) in [("name", 1), ("task", 2)] {
            // A name is one line: a line end in it becomes a space.
            if (field, code) == ("name", "U+2028") {
                continue;
            }
            let place = format!("U+{} on line {}", &code[2..], line);
            let (s, v) = sends(&h, "POST", PATH, whole(json!({field: text}))).await;
            assert_eq!(s, StatusCode::BAD_REQUEST, "{}", v);
            let why = v["message"].as_str().unwrap();
            assert!(why.contains(&place) && why.contains(field), "{}", why);

            // As one that was stored before, and runs on with its orders on a card.
            let id = made(&h, whole(json!({field: text, "options": offers}))).await;
            let mut body = json!({"id": id, "name": "Open", "task": "Buy one at the open."});
            body[field] = json!(text);
            let (_, read) = reads(body).await;
            assert_eq!(read["data"]["refused"], why);
            let shown = read["data"][field].as_str().unwrap();
            assert!(shown.contains(&format!("<{}>now", code)), "{}", shown);
            let path = format!("/agent/api/routines/{}", id);
            let yes = json!({
                "options": {"trading_enabled": true, "may_trade": true},
                "confirms_trading_alone": true, "as_of": stored(&h, id).version(),
            });
            let (s, v) = sends(&h, "PATCH", &path, yes).await;
            assert_eq!(s, StatusCode::BAD_REQUEST, "{}", v);
            assert_eq!(v["message"], why);
            assert!(!on(&h, id));
            let (s, _) = sends(&h, "PATCH", &path, json!({"enabled": false})).await;
            assert_eq!(s, StatusCode::OK, "it is changed as before");
            let (s, _) = sends(&h, "DELETE", &path, json!({})).await;
            assert_eq!(s, StatusCode::OK);
        }
    }
}

/// While it is on, a text of the page that hides something is not taken, and
/// the words of its searches count as well.
#[tokio::test]
async fn one_that_trades_on_its_own_is_given_no_text_that_hides_something() {
    let h = harness(vec![]).await;
    let id = made(&h, whole(json!({}))).await;
    let path = format!("/agent/api/routines/{}", id);
    for field in ["name", "task"] {
        let (s, v) = sends(&h, "PATCH", &path, json!({field: "Sell\u{202e} all"})).await;
        assert_eq!(s, StatusCode::BAD_REQUEST, "{}", v);
        assert!(v["message"].as_str().unwrap().contains("U+202E on line 1"));
    }
    assert!(on(&h, id));
    assert_eq!(stored(&h, id).fields.task, "Buy one at the open.");

    let id = made(&h, whole(json!({"options": {"trading_enabled": true}}))).await;
    let path = format!("/agent/api/routines/{}", id);
    let sql = "UPDATE ag_routine SET search_words = 'nifty' || char(8203) WHERE id = ?1";
    let conn = h.ctx().sqlite.conn().unwrap();
    conn.execute(sql, [id]).unwrap();
    drop(conn);
    let mut yes = json!({
        "options": {"trading_enabled": true, "may_trade": true},
        "confirms_trading_alone": true, "as_of": stored(&h, id).version(),
    });
    let (s, v) = sends(&h, "PATCH", &path, yes.clone()).await;
    assert_eq!(s, StatusCode::BAD_REQUEST, "{}", v);
    let why = v["message"].as_str().unwrap();
    assert!(
        why.contains("search the web") && why.contains("U+200B on line 1"),
        "{}",
        why
    );
    let as_it_was = json!({"id": id, "name": "Open", "task": "Buy one at the open."});
    let (_, v) = sends(&h, "POST", "/agent/api/routines/texts", as_it_was).await;
    assert_eq!(v["data"]["refused"], why);
    // As the sentence says: another task takes their place.
    yes["task"] = json!("Buy one SBIN at the open.");
    let (s, v) = sends(&h, "PATCH", &path, yes).await;
    assert_eq!(s, StatusCode::OK, "{}", v);
    assert!(on(&h, id));
}

/// A script that needs its joiners is no hidden text, and neither is an emoji.
#[tokio::test]
async fn a_text_in_any_script_gets_it_untouched() {
    let h = harness(vec![]).await;
    for text in READS_AS_IT_LOOKS {
        let id = made(&h, whole(json!({"name": text, "task": text}))).await;
        assert!(on(&h, id), "{}", text);
        let fields = stored(&h, id).fields;
        assert_eq!((fields.name.as_str(), fields.task.as_str()), (text, text));
        let body = json!({"id": null, "name": text, "task": text});
        let (_, v) = sends(&h, "POST", "/agent/api/routines/texts", body).await;
        assert_eq!(
            v["data"],
            json!({"name": text, "task": text, "refused": null})
        );
    }
}

/// The dialog reads the texts of the trader's own automations, and says what
/// a save would say of one that cannot be stored.
#[tokio::test]
async fn the_dialog_reads_no_text_that_a_save_would_not_take() {
    let h = harness(vec![]).await;
    let reads = |body: Value| sends(&h, "POST", "/agent/api/routines/texts", body);
    for id in [json!(99), json!("1")] {
        let (s, _) = reads(json!({"id": id, "name": "Open", "task": "Buy."})).await;
        assert_eq!(s, StatusCode::NOT_FOUND);
    }
    let long = json!({"id": null, "name": "Open", "task": "a".repeat(2001)});
    for (body, says) in [
        (long, "at most 2000 characters"),
        (json!({"name": "Open", "task": "  "}), "needs a task"),
    ] {
        let (s, v) = reads(body).await;
        assert_eq!(s, StatusCode::BAD_REQUEST, "{}", v);
        assert!(v["message"].as_str().unwrap().contains(says), "{}", v);
    }
}

/// A change of its bot by anyone but the page, a model that is deleted
/// included, turns it off for that bot's automations and for no other's.
#[tokio::test]
async fn a_bot_that_was_changed_asks_again() {
    let h = harness(vec![]).await;
    let (conn, now) = (h.ctx().sqlite.conn().unwrap(), h.ctx().now());
    let other = Bot {
        name: "Desk".into(),
        ..Bot::blank()
    };
    let other = agent_bots::store::insert(&conn, USER, other, now)
        .unwrap()
        .id;
    let make = |bot: Option<i64>| {
        let asked = on_the_page(whole(json!({}))).unwrap();
        let made = service::make(&conn, &of_bot(bot), &asked, now);
        made.unwrap().unwrap().id
    };
    let (builtin, desks) = (make(None), make(other));
    let later = now + Duration::minutes(1);
    assert_eq!(store::asks_again(&conn, &of_bot(other), later).unwrap(), 1);
    assert!(on(&h, builtin) && !on(&h, desks));
    assert_eq!(stored(&h, desks).updated_at, later, "a run sees the change");
    assert_eq!(store::asks_again(&conn, &of_bot(other), later).unwrap(), 0);

    let id = make(other);
    let sql = "UPDATE ag_bot SET model_id = 7 WHERE id = ?1";
    conn.execute(sql, [other]).unwrap();
    agent_bots::store::forget_model(&conn, 8, later).unwrap();
    assert!(on(&h, id), "another model");
    agent_bots::store::forget_model(&conn, 7, later).unwrap();
    assert!(on(&h, builtin) && !on(&h, id));
    conn.execute("UPDATE ag_builtin_bot SET model_id = 7", [])
        .unwrap();
    agent_bots::store::forget_model(&conn, 7, later).unwrap();
    assert!(!on(&h, builtin));
}

/// What a bot holds from a file may be what asks for its orders, so none of
/// its automations gets the switch.
#[tokio::test]
async fn a_bot_that_holds_what_came_from_a_file_does_not_get_it() {
    let h = harness(vec![]).await;
    let conn = h.ctx().sqlite.conn().unwrap();
    mark_from_file(&conn, &of_bot(None), h.ctx().now()).unwrap();
    drop(conn);
    // The page says so beside the switch.
    let (_, v) = h
        .json("GET", "/agent/api/bots/builtin/automations", None)
        .await;
    assert_eq!(v["data"]["from_file"], json!(["builtin"]));
    let (s, v) = sends(&h, "POST", PATH, whole(json!({}))).await;
    assert_eq!(s, StatusCode::BAD_REQUEST, "{}", v);
    assert!(v["message"]
        .as_str()
        .unwrap()
        .contains("from a file you imported"));
    let id = made(&h, whole(json!({"options": {"trading_enabled": true}}))).await;
    let turned_on = json!({
        "options": {"trading_enabled": true, "may_trade": true}, "confirms_trading_alone": true,
        "as_of": stored(&h, id).version(),
    });
    let path = format!("/agent/api/routines/{}", id);
    let (s, v) = sends(&h, "PATCH", &path, turned_on).await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    assert!(v["message"]
        .as_str()
        .unwrap()
        .contains("from a file you imported"));
    assert!(!on(&h, id));
}

/// The web's `test_trades_alone`: a run of its own schedule, at most five
/// minutes late, and nothing else.
#[tokio::test]
async fn a_run_of_its_schedule_has_it_when_it_is_on_time() {
    let h = harness(vec![]).await;
    let id = made(&h, whole(json!({}))).await;
    let routine = stored(&h, id);
    let of = |routine: &Routine, source: Source, seconds: i64| {
        let due = routine.updated_at;
        Alone::of_a_run(routine, 1, source, (due, due + Duration::seconds(seconds))).is_some()
    };
    for (seconds, has_it) in [
        (0, true),
        (299, true),
        (300, true),
        (301, false),
        (-1, false),
    ] {
        assert_eq!(
            of(&routine, Source::Schedule, seconds),
            has_it,
            "{}",
            seconds
        );
    }
    for source in [Source::Manual, Source::Webhook, Source::Event] {
        assert!(!of(&routine, source, 0), "{:?}", source);
    }
    let with = |change: fn(&mut Routine)| {
        let mut other = routine.clone();
        change(&mut other);
        of(&other, Source::Schedule, 0)
    };
    assert!(!with(|r| r.fields.options.may_trade = false));
    assert!(!with(|r| r.fields.options.trading_enabled = false));
    assert!(!with(|r| r.trigger = Trigger::Webhook));
    let page = json!({"type": "url", "url": "https://example.com"});
    let watching = Fields {
        check: serde_json::from_value(page).unwrap(),
        ..routine.fields.clone()
    };
    let watching = Routine {
        fields: watching,
        ..routine.clone()
    };
    assert!(!of(&watching, Source::Schedule, 0));
}

/// The name its orders carry, and what an alert says of one.
#[test]
fn its_orders_are_told_from_every_other() {
    assert_eq!(strategy_of(7), "OpenAlgo Automation 7");
    assert_eq!(placed_by(&strategy_of(7)), Some(7));
    for other in [
        "OpenAlgo Agent",
        "My EMA",
        "",
        "OpenAlgo Automation ",
        "OpenAlgo Automation x",
    ] {
        assert_eq!(placed_by(other), None, "{}", other);
        assert_eq!(alert_line(other), None);
    }
    assert_eq!(
        alert_line("OpenAlgo Automation 7").unwrap(),
        "Placed by automation #7 on its own: nobody was asked."
    );
}

/// Every reason a card gives is a sentence of its own, in plain words.
#[test]
fn a_card_says_why_it_asks() {
    let all = [
        Stop::Spent,
        Stop::TookLong,
        Stop::ClockSetBack,
        Stop::Changed,
        Stop::Bot,
        Stop::Paused,
        Stop::TradingOff,
        Stop::Moved,
        Stop::OutsideText,
        Stop::Followed,
        Stop::Unread,
    ];
    let mut said: Vec<&str> = all.iter().map(|stop| stop.reason()).collect();
    assert!(said.iter().all(|why| why.ends_with("you are asked.")
        || why.ends_with("about the rest.")
        || why.ends_with("from here on.")));
    said.sort_unstable();
    said.dedup();
    assert_eq!(said.len(), all.len());
    assert!(all
        .iter()
        .all(|stop| stop.not_sent().ends_with("so nothing was sent.")));
}
