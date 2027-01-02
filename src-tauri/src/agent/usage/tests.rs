//! The web's `test/test_agent_usage_ledger.py` and
//! `test_agent_usage_meters.py`, as far as the desktop has their parts:
//! what is booked, the month, the week. What a whole answer books, and the
//! spend limit, are in `turns`. The web's cases of a billing kind it does
//! not know and of counts below zero cannot be written here: the usage
//! frame's types have neither.

use super::ledger::{self, book, month, month_start, Booking, Origin, Source, COMPACTION, TURN};
use super::report::{monday_of, week, weeks_ago_of, Week};
use super::text::text;
use crate::agent::contract::frames::{Billing, Usage};
use crate::agent::conversations::store;
use chrono::{DateTime, Duration, TimeZone, Utc};
use rusqlite::Connection;
use serde_json::{json, Value};

mod turns;

const USER: &str = "trader";

fn db() -> Connection {
    let c = Connection::open_in_memory().unwrap();
    c.execute_batch("PRAGMA foreign_keys=ON;").unwrap();
    store::migrate(&c).unwrap();
    store::migrate_identity(&c).unwrap();
    store::beside_chart::migrate(&c).unwrap();
    ledger::migrate(&c).unwrap();
    crate::agent::apps::store::migrate(&c).unwrap();
    crate::agent::bots::store::migrate(&c).unwrap();
    crate::agent::follow_ups::store::migrate(&c).unwrap();
    crate::agent::media::store::migrate(&c).unwrap();
    crate::agent::unattended::store::migrate(&c).unwrap();
    crate::agent::inbox::store::migrate(&c).unwrap();
    crate::agent::routines::store::migrate(&c).unwrap();
    crate::agent::routines::store::reports::migrate(&c).unwrap();
    crate::agent::check_backs::store::migrate(&c).unwrap();
    crate::agent::watches::store::migrate(&c).unwrap();
    c
}

/// An instant by its IST wall clock.
fn ist(y: i32, m: u32, d: u32, h: u32, min: u32) -> DateTime<Utc> {
    crate::clock::ist_offset()
        .with_ymd_and_hms(y, m, d, h, min, 0)
        .unwrap()
        .with_timezone(&Utc)
}

fn chat(c: &Connection, now: DateTime<Utc>) -> i64 {
    store::create_conversation(c, USER, None, "chat", now)
        .unwrap()
        .id
}

fn metered(cost_usd: Option<f64>) -> Usage {
    Usage {
        input_tokens: 1000,
        output_tokens: 200,
        cost_usd,
        ..Default::default()
    }
}

fn plan(input_tokens: u64, output_tokens: u64) -> Usage {
    Usage {
        input_tokens,
        output_tokens,
        billing: Billing::Subscription,
        ..Default::default()
    }
}

fn answer(conversation_id: i64, run_id: &str, origin: Origin, usage: Usage) -> Booking {
    Booking {
        kind: TURN,
        conversation_id: Some(conversation_id),
        run_id: Some(run_id.into()),
        user: USER.into(),
        origin,
        usage,
    }
}

const YOU: Origin = Origin::Asked(Source::You);

/// The `source` of every row, oldest first.
fn sources(c: &Connection) -> Vec<Option<String>> {
    c.prepare("SELECT source FROM ag_usage ORDER BY id")
        .unwrap()
        .query_map([], |r| r.get(0))
        .unwrap()
        .collect::<rusqlite::Result<_>>()
        .unwrap()
}

#[test]
fn a_frame_is_booked_with_its_tokens_cost_and_billing() {
    let c = db();
    let now = ist(2026, 12, 15, 11, 30);
    let id = chat(&c, now);
    c.execute("UPDATE ag_conversation SET bot_id = 4", [])
        .unwrap();
    let used = Usage {
        input_tokens: 1200,
        output_tokens: 300,
        cached_tokens: 200,
        reasoning_tokens: 40,
        cost_usd: Some(0.0042),
        model: Some("openai/gpt-4o-mini".into()),
        ..Default::default()
    };
    assert!(book(&c, &answer(id, "run-1", YOU, used), now).unwrap());
    let row: Value = c
        .query_row(
            "SELECT json_object('ts', ts, 'kind', kind, 'billing', billing, 'model', model,
                 'chat', conversation_id, 'run', run_id, 'in', input_tokens,
                 'out', output_tokens, 'cached', cached_tokens, 'reasoning', reasoning_tokens,
                 'cost', cost_usd, 'user', user_id, 'bot', bot_id, 'source', source)
             FROM ag_usage",
            [],
            |r| r.get::<_, String>(0),
        )
        .map(|t| serde_json::from_str(&t).unwrap())
        .unwrap();
    assert_eq!(
        row,
        json!({"ts": "2026-12-15 06:00:00.000000", "kind": "turn", "billing": "metered",
               "model": "openai/gpt-4o-mini", "chat": id, "run": "run-1", "in": 1200,
               "out": 300, "cached": 200, "reasoning": 40, "cost": 0.0042, "user": USER,
               "bot": 4, "source": "you"})
    );
}

#[test]
fn nothing_is_booked_for_an_answer_that_reported_nothing() {
    let c = db();
    let now = ist(2026, 12, 15, 11, 30);
    let id = chat(&c, now);
    assert!(!book(&c, &answer(id, "r", YOU, Usage::default()), now).unwrap());
    assert!(sources(&c).is_empty());
}

#[test]
fn a_cost_that_is_not_a_price_is_booked_as_unknown() {
    let c = db();
    let now = ist(2026, 12, 15, 11, 30);
    let id = chat(&c, now);
    for cost in [f64::NAN, f64::INFINITY, -1.0] {
        assert!(book(&c, &answer(id, "r", YOU, metered(Some(cost))), now).unwrap());
    }
    let m = month(&c, now).unwrap();
    assert_eq!((m.unpriced, m.spent_usd), (3, 0.0));
}

#[test]
fn the_month_is_the_ist_calendar_month() {
    assert_eq!(
        month_start(ist(2026, 12, 1, 0, 10)),
        Utc.with_ymd_and_hms(2026, 11, 30, 18, 30, 0).unwrap()
    );
    let c = db();
    let start = ist(2026, 12, 1, 0, 0);
    let id = chat(&c, start);
    for (at, cost) in [
        (start - Duration::seconds(1), 5.0),
        (start, 1.25),
        (start + Duration::days(20), 0.75),
    ] {
        book(&c, &answer(id, "r", YOU, metered(Some(cost))), at).unwrap();
    }
    let m = month(&c, start + Duration::days(21)).unwrap();
    assert_eq!((m.month.as_str(), m.spent_usd), ("2026-12", 2.0));
}

#[test]
fn only_usage_paid_per_token_is_money_spent() {
    let c = db();
    let now = ist(2026, 12, 15, 11, 30);
    let id = chat(&c, now);
    for used in [metered(Some(0.3)), metered(None), plan(9000, 500)] {
        book(&c, &answer(id, "r", YOU, used), now).unwrap();
    }
    assert_eq!(
        serde_json::to_value(month(&c, now).unwrap()).unwrap(),
        json!({"month": "2026-12", "spent_usd": 0.3, "unpriced": 1, "by_billing": {
            "metered": {"rows": 2, "unpriced": 1, "input_tokens": 2000,
                        "output_tokens": 400, "cost_usd": 0.3},
            "subscription": {"rows": 1, "unpriced": 1, "input_tokens": 9000,
                             "output_tokens": 500, "cost_usd": 0.0},
        }})
    );
}

/// An answer on a plan may come with what it would have cost: that is told
/// with the plan, and is no money spent, nor does it count toward the limit.
#[test]
fn the_cost_of_an_answer_on_a_plan_is_not_money_spent() {
    let c = db();
    let now = ist(2026, 12, 15, 11, 30);
    let id = chat(&c, now);
    let on_the_plan = |cost_usd| Usage {
        cost_usd,
        ..plan(9000, 500)
    };
    for used in [
        metered(Some(0.3)),
        metered(None),
        on_the_plan(Some(4.0)),
        on_the_plan(None),
    ] {
        assert!(book(&c, &answer(id, "r", YOU, used), now).unwrap());
    }
    let m = month(&c, now).unwrap();
    assert_eq!((m.spent_usd, m.unpriced), (0.3, 1));
    let plan = &m.by_billing["subscription"];
    assert_eq!((plan.rows, plan.unpriced, plan.cost_usd), (2, 1, 4.0));
}

#[test]
fn deleting_a_chat_leaves_what_it_spent_in_the_month() {
    let c = db();
    let now = ist(2026, 12, 15, 11, 30);
    let id = chat(&c, now);
    book(&c, &answer(id, "r", YOU, metered(Some(0.9))), now).unwrap();
    assert!(store::delete_conversation(&c, id, USER).unwrap());
    // The migration again, over a ledger with rows.
    ledger::migrate(&c).unwrap();
    assert_eq!(month(&c, now).unwrap().spent_usd, 0.9);
}

#[test]
fn an_empty_month_spent_nothing() {
    let m = month(&db(), ist(2026, 12, 15, 11, 30)).unwrap();
    assert_eq!((m.spent_usd, m.unpriced, m.by_billing.len()), (0.0, 0, 0));
}

/// The web's `test_the_resumed_part_of_a_run_counts_as_the_source_that_started_it`
/// and its cases of a chat with no answer booked.
#[test]
fn an_approved_part_counts_as_the_source_that_started_the_run() {
    let c = db();
    let now = ist(2026, 12, 15, 11, 30);
    let (id, quiet) = (chat(&c, now), chat(&c, now));
    let routine = Origin::Asked(Source::Routine);
    for (chat, run, origin) in [
        (id, "r1", routine),
        (id, "r2", YOU),
        (id, "r1", Origin::Follows),
        (id, "never booked", Origin::Follows),
        (quiet, "never booked either", Origin::Follows),
    ] {
        book(&c, &answer(chat, run, origin, metered(None)), now).unwrap();
    }
    let got: Vec<Option<String>> = sources(&c);
    let got: Vec<Option<&str>> = got.iter().map(Option::as_deref).collect();
    assert_eq!(
        got,
        [
            Some("routine"),
            Some("you"),
            Some("routine"),
            Some("routine"),
            None
        ]
    );
}

/// A summary costs the month what it costs, for whom the answer before it
/// was, and is no answer of its own.
#[test]
fn a_summary_counts_with_the_answer_it_follows() {
    let c = db();
    let now = ist(2026, 12, 15, 11, 30);
    let id = chat(&c, now);
    let routine = Origin::Asked(Source::Routine);
    book(&c, &answer(id, "r1", routine, metered(Some(0.5))), now).unwrap();
    let summary = Booking {
        kind: COMPACTION,
        run_id: None,
        ..answer(id, "", Origin::Follows, metered(Some(0.25)))
    };
    assert!(book(&c, &summary, now).unwrap());
    let by = [Some("routine".to_string()), Some("routine".to_string())];
    assert_eq!(sources(&c), by);
    assert_eq!(month(&c, now).unwrap().spent_usd, 0.75);
    let read = week(&c, 0, now).unwrap();
    assert_eq!((read.total.cost_usd, read.total.runs), (0.75, 1));
}

#[test]
fn a_week_starts_on_monday_at_midnight_ist() {
    let monday = chrono::NaiveDate::from_ymd_opt(2026, 12, 14).unwrap();
    assert_eq!(monday_of(ist(2026, 12, 16, 12, 0), 0), monday);
    assert_eq!(monday_of(ist(2026, 12, 14, 0, 1), 0), monday);
    assert_eq!(monday_of(ist(2026, 12, 20, 23, 59), 0), monday);
    // Back across a month and a year.
    let back = chrono::NaiveDate::from_ymd_opt(2026, 11, 30).unwrap();
    assert_eq!(monday_of(ist(2027, 1, 6, 12, 0), 5), back);
}

#[test]
fn a_week_is_asked_for_by_a_whole_number_in_range() {
    assert_eq!(weeks_ago_of("0"), Some(0));
    assert_eq!(weeks_ago_of("52"), Some(52));
    let nines = "9".repeat(5000);
    for asked in [
        "-1",
        "53",
        "one",
        "1.5",
        "",
        "true",
        "+1",
        "\u{0967}",
        nines.as_str(),
    ] {
        assert_eq!(weeks_ago_of(asked), None, "{}", asked);
    }
}

/// The web's `week_of_usage`, without the engine's rows.
fn week_of_usage() -> (Connection, Week) {
    let c = db();
    let monday = ist(2026, 12, 14, 0, 0);
    let (builtin, desk) = (chat(&c, monday), chat(&c, monday));
    c.execute(
        "UPDATE ag_conversation SET bot_id = 9 WHERE id = ?1",
        [desk],
    )
    .unwrap();
    let at = |d: i64, h: i64, m: i64| {
        monday + Duration::days(d) + Duration::hours(h) + Duration::minutes(m)
    };
    let routine = Origin::Asked(Source::Routine);
    let chat_app = Origin::Asked(Source::ChatApp);
    for (when, chat, run, origin, used) in [
        (at(0, 0, -1), builtin, "r0", YOU, metered(Some(9.0))),
        (at(0, 0, 10), builtin, "r1", YOU, metered(Some(0.01))),
        (
            at(0, 0, 20),
            builtin,
            "r1",
            Origin::Follows,
            metered(Some(0.02)),
        ),
        (at(1, 9, 0), desk, "r2", routine, plan(5000, 500)),
        (at(1, 10, 0), desk, "r3", chat_app, metered(Some(0.5))),
        (at(7, 0, 0), builtin, "r5", YOU, metered(Some(9.0))),
    ] {
        book(&c, &answer(chat, run, origin, used), when).unwrap();
    }
    // Sunday night: the resumed part of a chat with nothing booked.
    let quiet = chat(&c, monday);
    let late = answer(quiet, "r4", Origin::Follows, metered(None));
    book(&c, &late, at(6, 23, 59)).unwrap();
    let read = week(&c, 0, ist(2026, 12, 16, 12, 0)).unwrap();
    (c, read)
}

#[test]
fn a_week_counts_its_own_rows_by_day_and_source() {
    let (_c, w) = week_of_usage();
    assert_eq!(w.total.tokens, 1200 * 4 + 5500);
    assert_eq!((w.total.billed_tokens, w.total.plan_tokens), (4800, 5500));
    assert_eq!((w.total.cost_usd, w.total.unpriced), (0.53, 1));
    assert_eq!(w.total.runs, 4, "the approved run counts once");
    let v = serde_json::to_value(&w).unwrap();
    let day = |n: usize| {
        (
            v["days"][n]["date"].clone(),
            v["days"][n]["by_source"].clone(),
        )
    };
    assert_eq!(day(0), (json!("2026-12-14"), json!({"you": 2400})));
    assert_eq!(
        day(1),
        (
            json!("2026-12-15"),
            json!({"routine": 5500, "chat_app": 1200})
        )
    );
    assert_eq!(day(2), (json!("2026-12-16"), json!({})));
    assert_eq!(day(6), (json!("2026-12-20"), json!({"unknown": 1200})));
    assert_eq!(
        v["days"][1],
        json!({"date": "2026-12-15", "by_source": {"routine": 5500, "chat_app": 1200},
               "billed_tokens": 1200, "plan_tokens": 5500, "cost_usd": 0.5})
    );
}

#[test]
fn a_week_lists_its_sources_in_order_and_its_bots_by_size() {
    let (_c, w) = week_of_usage();
    let v = serde_json::to_value(&w).unwrap();
    let names: Vec<&str> = w.sources.iter().map(|s| s.label).collect();
    assert_eq!(
        names,
        ["You", "Routines", "Chat apps", "Bots", "Not recorded"]
    );
    assert_eq!(
        v["sources"][0],
        json!({"source": "you", "label": "You", "tokens": 2400, "billed_tokens": 2400,
               "plan_tokens": 0, "cost_usd": 0.03, "unpriced": 0, "runs": 1})
    );
    assert_eq!(
        v["bots"],
        json!([
            {"key": "bot:9", "name": "A deleted bot", "tokens": 6700, "billed_tokens": 1200,
             "plan_tokens": 5500, "cost_usd": 0.5, "unpriced": 0, "runs": 2},
            {"key": "builtin", "name": "OpenAlgo", "tokens": 3600, "billed_tokens": 3600,
             "plan_tokens": 0, "cost_usd": 0.03, "unpriced": 1, "runs": 2},
        ])
    );
    // The month beside it holds the rows outside the week too.
    assert_eq!(
        (w.month.month.as_str(), w.month.spent_usd),
        ("2026-12", 18.53)
    );
}

#[test]
fn an_empty_week_reads_as_nothing_used_and_names_its_days() {
    let c = db();
    let now = ist(2026, 12, 16, 12, 0);
    let w = week(&c, 0, now).unwrap();
    assert_eq!(w.total, Default::default());
    assert_eq!((w.sources.len(), w.bots.len(), w.days.len()), (4, 0, 7));
    let label = |weeks_ago, now| week(&c, weeks_ago, now).unwrap().label;
    assert_eq!(w.label, "14 to 20 Dec 2026");
    assert_eq!(label(2, now), "30 Nov to 6 Dec 2026");
    assert_eq!(label(0, ist(2027, 1, 1, 9, 0)), "28 Dec 2026 to 3 Jan 2027");
}

/// The web's `test_the_report_names_the_week_its_sources_and_its_bots`, over
/// the rows the desktop has.
#[test]
fn a_week_reads_as_plain_text() {
    let (_c, w) = week_of_usage();
    assert_eq!(
        text(&w),
        "Agent usage, 14 to 20 Dec 2026 (IST)\n\
         \n\
         Total: 10,300 tokens in 4 runs. API spend: $0.5300.\n\
         On your plan: 5,500 tokens, with no per-token cost.\n\
         One answer used a model with no published price, so its cost is not counted.\n\
         \n\
         By source\n\
         You: 2,400 tokens, $0.0300\n\
         Routines: 5,500 tokens, on your plan\n\
         Chat apps: 1,200 tokens, $0.5000\n\
         Not recorded: 1,200 tokens, price unknown\n\
         \n\
         By bot\n\
         A deleted bot: 6,700 tokens, $0.5000, 5,500 on your plan, 2 runs\n\
         OpenAlgo: 3,600 tokens, $0.0300, 2 runs\n\
         \n\
         December so far: $18.53 API spend."
    );
}

/// The web's `test_an_empty_week_says_nothing_was_used`.
#[test]
fn an_empty_week_says_so() {
    let w = week(&db(), 1, ist(2026, 12, 16, 12, 0)).unwrap();
    assert_eq!(
        text(&w),
        "Agent usage, 7 to 13 Dec 2026 (IST)\n\nNo agent usage.\n\n\
         December so far: $0.00 API spend."
    );
}

#[test]
fn a_week_lists_ten_bots_and_counts_the_others() {
    let (_c, mut w) = week_of_usage();
    let one = w.bots[0].clone();
    w.bots = vec![one; 11];
    w.total.unpriced = 1200;
    let said = text(&w);
    assert_eq!(said.matches("A deleted bot").count(), 10);
    assert!(said.contains("\nAnd 1 more bot.\n"), "{}", said);
    let many = "1,200 answers used models with no published price, so their cost is not counted.";
    assert!(said.contains(many), "{}", said);
}
