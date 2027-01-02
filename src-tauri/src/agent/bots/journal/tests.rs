//! A bot's day: its calls, answers and spend, and nothing of anyone else's
//! (ported from the web's `test_agent_journal.py`).

use super::*;
use crate::agent::bots::Bot;
use crate::agent::chat::tests::harness;
use crate::agent::contract::frames::{Billing, Usage};
use crate::agent::conversations::store::{self as chats, NewConversation};
use crate::agent::safety::approval::abandoned_entry;
use crate::agent::safety::audit::{self, Entry};
use crate::agent::usage::ledger::{self, Booking, Origin, Source};
use crate::brokers::BrokerRegistry;
use crate::state::testing::{build, TestCtx};
use axum::http::StatusCode;
use chrono::{DateTime, TimeZone, Utc};

const USER: &str = "trader";
const OTHER: &str = "someone else";

fn day() -> NaiveDate {
    NaiveDate::from_ymd_opt(2026, 12, 4).unwrap()
}

fn ist(day: NaiveDate, hour: u32, minute: u32) -> DateTime<Utc> {
    let local = day.and_hms_opt(hour, minute, 0).unwrap();
    let there = ist_offset().from_local_datetime(&local).unwrap();
    there.with_timezone(&Utc)
}

/// The app at noon on the day.
fn app() -> TestCtx {
    build(BrokerRegistry::new(), ist(day(), 12, 0))
}

fn order() -> Value {
    json!({
        "symbol": "NIFTY24DECFUT", "exchange": "NFO", "action": "BUY", "quantity": 50,
        "product": "NRML", "price_type": "MARKET", "price": 0.0,
    })
}

fn made(app: &AppState, user: &str, name: &str) -> i64 {
    let bot = Bot {
        name: name.into(),
        ..Bot::blank()
    };
    let conn = app.sqlite.conn().unwrap();
    bots::insert(&conn, user, bot, app.now())
        .unwrap()
        .id
        .unwrap()
}

fn chat(app: &AppState, user: &str, bot: Option<i64>) -> i64 {
    let new = NewConversation {
        user: user.into(),
        title: Some("Morning plan".into()),
        surface: "chat".into(),
        bot_id: bot,
    };
    let conn = app.sqlite.conn().unwrap();
    chats::insert_conversation(&conn, &new, app.now())
        .unwrap()
        .id
}

/// A row of an order call, as the order tools write it.
fn row(phase: Phase, chat: i64) -> Entry {
    Entry {
        conversation_id: Some(chat),
        args: (phase != Phase::Result).then(order),
        ok: (phase != Phase::Attempt).then_some(true),
        sandbox_only: (phase != Phase::Decision).then_some(false),
        ..Entry::new(phase, "place_order")
    }
}

fn wrote(t: &TestCtx, at: DateTime<Utc>, entry: Entry) -> i64 {
    let back = t.ctx.now();
    t.clock.set(at);
    let id = audit::write(&t.ctx, entry).unwrap();
    t.clock.set(back);
    id
}

/// An order that went through: its attempt, and how it ended.
fn ordered(t: &TestCtx, at: DateTime<Utc>, chat: i64) -> i64 {
    let attempt = wrote(t, at, row(Phase::Attempt, chat));
    let ended = Entry {
        attempt_id: Some(attempt),
        response: Some(json!({"status": "success", "orderid": "2612040001"})),
        order_ids: Some(vec!["2612040001".into()]),
        ..row(Phase::Result, chat)
    };
    wrote(t, at, ended)
}

fn replied(t: &TestCtx, at: DateTime<Utc>, chat: i64, text: &str, tools: Value) {
    let conn = t.ctx.sqlite.conn().unwrap();
    chats::add_message(&conn, chat, "assistant", text, Some(&tools), None, at).unwrap();
}

fn spent(t: &TestCtx, at: DateTime<Utc>, chat: i64, cost: Option<f64>) {
    let answer = Booking {
        kind: ledger::TURN,
        conversation_id: Some(chat),
        run_id: Some("r".into()),
        user: USER.into(),
        origin: Origin::Asked(Source::You),
        usage: Usage {
            input_tokens: 1200,
            output_tokens: 300,
            cost_usd: cost,
            billing: Billing::Metered,
            ..Usage::default()
        },
    };
    let conn = t.ctx.sqlite.conn().unwrap();
    assert!(ledger::book(&conn, &answer, at).unwrap());
}

fn of(user: &str, bot: Option<i64>) -> Owner {
    Owner {
        user: user.into(),
        bot,
    }
}

fn shown_of(t: &TestCtx, owner: &Owner, day: NaiveDate, most: usize) -> Value {
    let conn = t.ctx.sqlite.conn().unwrap();
    read(&t.ctx, &conn, owner, day, today(&t.ctx), most).unwrap()
}

fn shown(t: &TestCtx, bot: Option<i64>) -> Value {
    shown_of(t, &of(USER, bot), day(), ROWS)
}

fn each<'a>(day: &'a Value, list: &str, key: &str) -> Vec<&'a Value> {
    let rows = day[list].as_array().unwrap();
    rows.iter().map(|row| &row[key]).collect()
}

fn count(day: &Value, list: &str) -> usize {
    day[list].as_array().unwrap().len()
}

fn paper_of(t: &TestCtx, id: i64) -> Option<bool> {
    audit::store::paper(&t.ctx.logs.conn().unwrap(), id).unwrap()
}

#[tokio::test]
async fn a_day_holds_its_calls_answers_and_spend() {
    let t = app();
    let desk = made(&t.ctx, USER, "Desk");
    let chat = chat(&t.ctx, USER, Some(desk));
    let used = json!([{"id": "1", "name": "place_order"}, {"id": "2", "name": "place_order"}]);
    replied(
        &t,
        ist(day(), 9, 20),
        chat,
        "Bought 50 NIFTY futures.",
        used,
    );
    ordered(&t, ist(day(), 9, 15), chat);
    spent(&t, ist(day(), 9, 20), chat, Some(0.02));

    let found = shown(&t, Some(desk));

    assert_eq!(count(&found, "calls"), 1, "{}", found);
    let call = &found["calls"][0];
    assert_eq!(
        (&call["tool"], &call["outcome"], &call["chat"]),
        (
            &json!("place_order"),
            &json!("done"),
            &json!("Morning plan")
        )
    );
    assert_eq!(
        call["line"],
        "action=BUY quantity=50 symbol=NIFTY24DECFUT exchange=NFO price_type=MARKET product=NRML"
    );
    assert_eq!(
        (&call["order_ids"], &call["chat_deleted"], &call["paper"]),
        (&json!(["2612040001"]), &json!(false), &json!(false))
    );
    assert_eq!(call["conversation_id"], chat);
    assert_eq!(call["at"], "2026-12-04T03:45:00+00:00");
    assert_eq!(
        each(&found, "replies", "text"),
        ["Bought 50 NIFTY futures."]
    );
    assert_eq!(found["replies"][0]["tools"], json!(["place_order"]));
    assert_eq!(
        found["spend"],
        json!([{"kind": "turn", "billing": "metered", "calls": 1, "unpriced": 0,
                "input_tokens": 1200, "output_tokens": 300, "cost_usd": 0.02}])
    );
}

#[tokio::test]
async fn the_day_is_the_one_india_has() {
    let t = app();
    let next = day().succ_opt().unwrap();
    t.clock.set(ist(next, 12, 0));
    let chat = chat(&t.ctx, USER, None);
    for (at, text) in [
        (ist(day(), 0, 5), "Just after midnight"),
        (ist(day(), 23, 55), "Just before the next one"),
        (ist(next, 0, 5), "The next day"),
    ] {
        replied(&t, at, chat, text, json!([]));
        ordered(&t, at, chat);
    }

    let found = shown(&t, None);

    let texts = ["Just after midnight", "Just before the next one"];
    assert_eq!(each(&found, "replies", "text"), texts);
    assert_eq!(count(&found, "calls"), 2);
    assert_eq!(
        (&found["day"], &found["previous"], &found["next"]),
        (
            &json!("2026-12-04"),
            &json!("2026-12-03"),
            &json!("2026-12-05")
        )
    );
    let today = shown_of(&t, &of(USER, None), next, ROWS);
    assert_eq!(today["next"], Value::Null, "today is the last");
}

/// No bot's day shows another bot's, and no trader's another trader's.
#[tokio::test]
async fn each_bot_and_trader_sees_only_their_own() {
    let t = app();
    let desk = made(&t.ctx, USER, "Desk");
    let swing = made(&t.ctx, USER, "Swing");
    let theirs = made(&t.ctx, OTHER, "Theirs");
    for (user, bot) in [
        (USER, Some(desk)),
        (USER, Some(swing)),
        (USER, None),
        (OTHER, Some(theirs)),
        (OTHER, None),
    ] {
        let chat = chat(&t.ctx, user, bot);
        ordered(&t, ist(day(), 10, 0), chat);
        let text = format!("{} {:?}", user, bot);
        replied(&t, ist(day(), 10, 0), chat, &text, json!([]));
    }

    for bot in [Some(desk), Some(swing), None] {
        let found = shown(&t, bot);
        let own = format!("{} {:?}", USER, bot);
        assert_eq!(each(&found, "replies", "text"), [&own]);
        assert_eq!(count(&found, "calls"), 1, "{:?}", bot);
    }
    assert_eq!(count(&shown(&t, Some(theirs)), "calls"), 0);
}

#[tokio::test]
async fn a_deleted_chat_takes_its_answers_and_leaves_its_calls_and_spend() {
    let t = app();
    let chat = chat(&t.ctx, USER, None);
    ordered(&t, ist(day(), 11, 0), chat);
    replied(&t, ist(day(), 11, 0), chat, "Placed it.", json!([]));
    spent(&t, ist(day(), 11, 0), chat, None);
    {
        let conn = t.ctx.sqlite.conn().unwrap();
        assert!(chats::delete_conversation(&conn, chat, USER).unwrap());
    }

    let found = shown(&t, None);

    let call = &found["calls"][0];
    assert_eq!(
        (
            &call["chat"],
            &call["conversation_id"],
            &call["chat_deleted"]
        ),
        (&Value::Null, &Value::Null, &json!(true))
    );
    assert_eq!(count(&found, "replies"), 0);
    assert_eq!(each(&found, "spend", "unpriced"), [1]);
}

/// As its chats and its spend: the built-in bot answers for them from then
/// on.
#[tokio::test]
async fn a_deleted_bots_day_is_the_builtin_bots() {
    let t = app();
    let desk = made(&t.ctx, USER, "Desk");
    let swing = made(&t.ctx, USER, "Swing");
    for bot in [desk, swing] {
        let chat = chat(&t.ctx, USER, Some(bot));
        ordered(&t, ist(day(), 11, 0), chat);
        spent(&t, ist(day(), 11, 0), chat, None);
    }
    {
        let conn = t.ctx.sqlite.conn().unwrap();
        assert!(bots::delete(&conn, desk, USER, t.ctx.now())
            .unwrap()
            .is_some());
    }

    let builtin = shown(&t, None);

    assert_eq!(count(&builtin, "calls"), 1, "and not the bot's still there");
    assert_eq!(count(&builtin, "spend"), 1);
    assert_eq!(count(&shown(&t, Some(swing)), "calls"), 1);
}

#[tokio::test]
async fn each_ending_of_a_call_reads_as_what_happened() {
    let t = app();
    let chat = chat(&t.ctx, USER, None);
    let ended = |ok: bool, response: Value| Entry {
        ok: Some(ok),
        response: Some(response),
        ..row(Phase::Result, chat)
    };
    let decided = |ok: bool, verdict: &str| Entry {
        ok: Some(ok),
        risk_verdict: Some(verdict.into()),
        args: Some(json!({"tool_call_id": "c1", "arguments": order()})),
        ..row(Phase::Decision, chat)
    };
    let rows = [
        ended(true, json!({"status": "success"})),
        ended(false, json!({"status": "error", "message": "No funds"})),
        ended(false, json!({"status": "blocked", "code": "kill_switch"})),
        ended(false, json!({"status": "unknown"})),
        decided(true, "decision:approved"),
        decided(false, "decision:rejected"),
        abandoned_entry("r", Some(chat)),
    ];
    for (minute, entry) in (0..).zip(rows) {
        wrote(&t, ist(day(), 9, minute), entry);
    }

    let found = shown(&t, None);

    let words = [
        "done",
        "failed",
        "blocked",
        "unknown",
        "approved",
        "declined",
        "unanswered",
    ];
    assert_eq!(each(&found, "calls", "outcome"), words);
    let approved = &found["calls"][4];
    let line = approved["line"].as_str().unwrap();
    assert!(
        line.starts_with("action=BUY quantity=50 symbol="),
        "what was decided on, not the call's id: {}",
        line
    );
    assert_eq!(found["calls"][6]["tool"], "approval");
}

/// A key a model repeats in an answer, or hands to a tool, is not on the
/// page.
#[tokio::test]
async fn a_line_is_masked_and_cut() {
    let t = app();
    let chat = chat(&t.ctx, USER, None);
    let key = ["sk-", "a1B2c3D4e5F6g7H8", "i9J0k1L2m3N4o5P6"].concat();
    let text = format!("Your key is {}\n\n{}", key, "word ".repeat(100));
    replied(&t, ist(day(), 11, 0), chat, &text, json!([]));
    let entry = Entry {
        args: Some(
            json!({"strategy": format!("first\nsecond {}", key), "none": null,
                          "off": false, "legs": [1], "note": "x".repeat(60)}),
        ),
        ..row(Phase::Result, chat)
    };
    wrote(&t, ist(day(), 11, 0), entry);

    let found = shown(&t, None);

    let text = found["replies"][0]["text"].as_str().unwrap();
    assert!(!text.contains(&key) && !text.contains('\n'), "{}", text);
    assert_eq!(text.chars().count(), REPLY_CHARS + 3);
    let line = found["calls"][0]["line"].as_str().unwrap();
    assert!(!line.contains(&key) && !line.contains('\n'), "{}", line);
    assert!(
        line.contains("strategy=first second") && !line.contains("legs"),
        "{}",
        line
    );
    assert!(line.contains(&format!("note={}...", "x".repeat(ARG_CHARS))));
}

#[tokio::test]
async fn a_long_day_says_there_is_more() {
    let t = app();
    let chat = chat(&t.ctx, USER, None);
    for minute in 0..3 {
        ordered(&t, ist(day(), 11, minute), chat);
        replied(&t, ist(day(), 11, minute), chat, "Done.", json!([]));
    }

    let two = shown_of(&t, &of(USER, None), day(), 2);
    let all = shown_of(&t, &of(USER, None), day(), 3);

    for (found, held, more) in [(&two, 2, true), (&all, 3, false)] {
        assert_eq!(
            (count(found, "calls"), count(found, "replies")),
            (held, held)
        );
        assert_eq!(
            (&found["more_calls"], &found["more_replies"]),
            (&json!(more), &json!(more))
        );
    }
}

/// A call says where it ran: the sandbox when analyzer mode was on, when its
/// bot trades there only, or when the answer says so. A row of no account
/// says nothing, and so does one whose mode moved on the way.
#[tokio::test]
async fn a_call_says_whether_it_ran_in_the_sandbox() {
    let t = app();
    let chat = chat(&t.ctx, USER, None);
    let at = ist(day(), 10, 0);
    let live = wrote(&t, at, row(Phase::Attempt, chat));
    let only = Entry {
        sandbox_only: Some(true),
        ..row(Phase::Attempt, chat)
    };
    let only = wrote(&t, at, only);
    t.ctx.sqlite.set_analyze_mode(true).unwrap();
    let analyzer = wrote(&t, at, row(Phase::Attempt, chat));
    let after = |attempt: i64, response: Value| Entry {
        attempt_id: Some(attempt),
        response: Some(response),
        ..row(Phase::Result, chat)
    };
    let moved = wrote(&t, at, after(live, json!({"status": "success"})));
    let stayed = wrote(&t, at, after(analyzer, json!({"status": "success"})));
    let decision = wrote(&t, at, row(Phase::Decision, chat));
    t.ctx.sqlite.set_analyze_mode(false).unwrap();
    let told = wrote(&t, at, after(live, json!({"mode": "analyze"})));

    for (id, paper) in [
        (live, Some(false)),
        (only, Some(true)),
        (analyzer, Some(true)),
        (moved, None),
        (stayed, Some(true)),
        (decision, None),
        (told, Some(true)),
    ] {
        assert_eq!(paper_of(&t, id), paper, "row {}", id);
    }
}

/// The update on an app in use: what the trail already holds stays, and each
/// row gets the owner and the bot of its chat.
#[tokio::test]
async fn earlier_rows_get_their_owner_and_bot() {
    let t = app();
    let desk = made(&t.ctx, USER, "Desk");
    let mine = chat(&t.ctx, USER, Some(desk));
    let theirs = chat(&t.ctx, OTHER, None);
    let gone = 900;
    {
        let logs = t.ctx.logs.conn().unwrap();
        logs.execute_batch(
            "DROP INDEX ix_ag_audit_owner_ts;
             ALTER TABLE ag_audit DROP COLUMN user_id;
             ALTER TABLE ag_audit DROP COLUMN bot_id;
             ALTER TABLE ag_audit DROP COLUMN paper;
             DELETE FROM migrations WHERE name = '015_agent_audit_owner';",
        )
        .unwrap();
        for chat in [mine, theirs, gone] {
            logs.execute(
                "INSERT INTO ag_audit (ts, phase, tool, conversation_id, args, ok)
                 VALUES (?1, 'result', 'place_order', ?2, '{\"symbol\":\"SBIN\"}', 1)",
                rusqlite::params![stamp(ist(day(), 10, 0)), chat],
            )
            .unwrap();
        }
        for _ in 0..2 {
            audit::store::migrate(&logs).unwrap();
        }
    }
    for _ in 0..2 {
        audit::own_earlier_rows(&t.ctx).unwrap();
    }

    let found = shown(&t, Some(desk));
    assert_eq!(each(&found, "calls", "line"), ["symbol=SBIN"]);
    assert_eq!(found["calls"][0]["paper"], Value::Null, "it did not say");
    assert_eq!(count(&shown(&t, None), "calls"), 0);
    let other = shown_of(&t, &of(OTHER, None), day(), ROWS);
    assert_eq!(count(&other, "calls"), 1);
    let logs = t.ctx.logs.conn().unwrap();
    assert_eq!(audit::store::chats_without_owner(&logs).unwrap(), [gone]);
}

#[test]
fn a_day_is_a_date_no_later_than_today() {
    let today = day();
    for none in [None, Some("")] {
        assert_eq!(asked(none, today), Some(today));
    }
    assert_eq!(asked(Some("2026-12-04"), today), Some(today));
    for refused in [
        "2026-13-01",
        "yesterday",
        "04-12-2026",
        "2026-12-05",
        "2026-12-4",
        "+2026-12-4",
    ] {
        assert_eq!(asked(Some(refused), today), None, "{}", refused);
    }
}

#[tokio::test]
async fn the_page_reads_a_day_of_a_bot_of_its_own() {
    let h = harness(vec![]).await;
    let desk = made(h.ctx(), USER, "Desk");
    let theirs = made(h.ctx(), OTHER, "Theirs");
    let chat = chat(h.ctx(), USER, Some(desk));
    audit::write(h.ctx(), row(Phase::Result, chat)).unwrap();
    let of = |bot: &str, query: &str| format!("/agent/api/bots/{}/journal{}", bot, query);

    let (s, v) = h.json("GET", &of(&desk.to_string(), ""), None).await;
    assert_eq!((s, &v["status"]), (StatusCode::OK, &json!("success")));
    let today = today(h.ctx()).to_string();
    assert_eq!(
        (&v["data"]["day"], count(&v["data"], "calls")),
        (&json!(today), 1)
    );
    let query = format!("?day={}", today);
    let (s, v) = h.json("GET", &of("builtin", &query), None).await;
    assert_eq!((s, count(&v["data"], "calls")), (StatusCode::OK, 0));
    let (s, v) = h.json("GET", &of("builtin", "?day=tomorrow"), None).await;
    assert_eq!(
        (s, &v["message"]),
        (StatusCode::BAD_REQUEST, &json!(BAD_DAY))
    );
    let (s, _) = h.json("GET", &of(&theirs.to_string(), ""), None).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
}
