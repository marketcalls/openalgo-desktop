//! What a script may be, who lets it run, and the words of what it found.

use super::found::{Alert, Found, Plot, Since, Strategy, MOST_CHARS};
use super::*;
use crate::agent::bots::store::Owner;
use crate::agent::routines::checks::{asked, on_the_page, Asked, READ_ITS_CODE};
use crate::agent::routines::schedule::from_ist;
use crate::agent::routines::store::{self, Routine};
use crate::agent::routines::{changes, service};
use crate::brokers::BrokerRegistry;
use crate::db::sqlite::DbConn;
use crate::state::testing::{build, TestCtx};
use chrono::{DateTime, NaiveDate, Utc};
use serde_json::{json, Value};

const USER: &str = "trader";
const CODE: &str = "study(\"Cross\")\nif crossUp(close, sma(close, 20))\n    alert(\"Above\")\n";

/// A moment of Friday 9 October 2026 in India.
fn at(hour: u32, minute: u32) -> DateTime<Utc> {
    let day = NaiveDate::from_ymd_opt(2026, 10, 9).unwrap();
    from_ist(day.and_hms_opt(hour, minute, 0).unwrap())
}

fn chart() -> Value {
    json!({"symbol": "NIFTY", "exchange": "NSE_INDEX", "interval": "5m"})
}

fn map(values: Value) -> Map<String, Value> {
    values.as_object().cloned().unwrap()
}

fn script(more: Value) -> Said<Script> {
    let mut values = json!({"code": CODE, "chart": chart()});
    for (field, value) in more.as_object().unwrap() {
        values[field] = value.clone();
    }
    Script::checked(&map(values), None)
}

// -------------------------------------------------------- what a script may be

#[test]
fn a_script_is_kept_as_its_card_shows_it() {
    let kept = script(json!({
        "code": "study(\"A\")\r\nplot(close)\r",
        "chart": {"symbol": " nifty ", "exchange": "nse_index", "interval": "5m"},
    }))
    .unwrap();
    assert_eq!(kept.code, "study(\"A\")\nplot(close)\n");
    assert_eq!(json!(kept.chart), chart());
    assert_eq!((kept.time_limit, kept.seconds()), (None, 60));
    assert_eq!(script(json!({"time_limit": 300})).unwrap().seconds(), 300);
}

#[test]
fn what_cannot_be_a_script_says_why() {
    let long = "a".repeat(CODE_CHARS + 1);
    let key = format!("plot(close) // sk-{}", "AbCdEf0123456789".repeat(3));
    for (more, says) in [
        (json!({"code": null}), "needs its code"),
        (json!({"code": "  \n "}), "needs its code"),
        (json!({"code": long}), "at most 20000 characters"),
        (
            json!({"code": "plot(close)\nplot(\u{202e}open)"}),
            "invisible character (U+202E on line 2)",
        ),
        (json!({"code": key}), "looks like a key"),
        (json!({"chart": null}), "give its symbol"),
        (json!({"chart": {"symbol": "NIFTY"}}), "give its symbol"),
        (
            json!({"chart": {"symbol": "NIF\u{200b}TY", "exchange": "NSE", "interval": "D"}}),
            "symbol is not one",
        ),
        (
            json!({"chart": {"symbol": "INFY", "exchange": "NYSE", "interval": "D"}}),
            "exchange is one of NSE",
        ),
        (
            json!({"chart": {"symbol": "INFY", "exchange": "NSE", "interval": "7m"}}),
            "interval is one of 1m, 2m",
        ),
        (
            json!({"chart": {"symbol": "INFY", "exchange": "NSE", "interval": "30s"}}),
            "3h, 4h, D, W, M.",
        ),
        (json!({"time_limit": 4}), "5 to 300 seconds"),
        (json!({"time_limit": 301}), "5 to 300 seconds"),
        (json!({"time_limit": "60"}), "5 to 300 seconds"),
    ] {
        let why = script(more.clone()).unwrap_err();
        assert!(why.contains(says), "{}: {}", more, why);
    }
    assert_eq!(script(json!({"code": "a".repeat(CODE_CHARS)})).err(), None);
}

/// What the trader approves is the code and its chart; how long it may take is
/// no part of what it does.
#[test]
fn another_code_or_chart_is_another_script() {
    let first = script(json!({})).unwrap();
    let same = script(json!({"time_limit": 30})).unwrap();
    assert_eq!(same.hash(), first.hash());
    for more in [
        json!({"code": format!("{} ", CODE)}),
        json!({"chart": {"symbol": "BANKNIFTY", "exchange": "NSE_INDEX", "interval": "5m"}}),
        json!({"chart": {"symbol": "NIFTY", "exchange": "GLOBAL_INDEX", "interval": "5m"}}),
        json!({"chart": {"symbol": "NIFTY", "exchange": "NSE_INDEX", "interval": "15m"}}),
    ] {
        assert_ne!(
            script(more.clone()).unwrap().hash(),
            first.hash(),
            "{}",
            more
        );
    }
}

// ------------------------------------------------------------ what it found

fn bar(hour: u32, minute: u32) -> i64 {
    at(hour, minute).timestamp()
}

fn found() -> Found {
    Found {
        bar: bar(9, 20),
        can_alert: true,
        alerts: vec![
            Alert {
                bar: bar(9, 15),
                text: "Below".into(),
            },
            Alert {
                bar: bar(9, 20),
                text: "Above\n  24,300".into(),
            },
        ],
        plots: vec![
            Plot {
                title: "SMA".into(),
                value: Some(24310.25),
            },
            Plot {
                title: "Band".into(),
                value: None,
            },
        ],
        strategy: None,
    }
}

fn since(bar: Option<i64>) -> Since {
    Since { bar, asked: false }
}

fn nifty() -> Chart {
    script(json!({})).unwrap().chart
}

#[test]
fn an_alert_is_told_once_and_by_the_run_after_its_bar() {
    let told = |since| found().told(&nifty(), since);
    assert_eq!(
        told(since(Some(bar(9, 15)))).unwrap(),
        "NIFTY on NSE_INDEX, 5m, the bar of 09:20 IST on Fri 9 Oct\n\n\
         Alerts:\n- 09:20 IST on Fri 9 Oct: Above 24,300\n\n\
         Values:\n- SMA: 24,310.25\n- Band: no value on this bar"
    );
    // The first run tells of the newest bar, not of a thousand old ones.
    assert!(!told(since(None)).unwrap().contains("Below"));
    // Two bars closed since: both are told.
    assert!(told(since(Some(bar(9, 10)))).unwrap().contains("Below"));
    assert_eq!(told(since(Some(bar(9, 20)))), None);
    // The trader who asks sees what it finds now.
    let asked = Since {
        bar: Some(bar(9, 20)),
        asked: true,
    };
    let now = told(asked).unwrap();
    assert!(now.contains("Above") && !now.contains("Below"), "{}", now);
}

#[test]
fn a_script_without_alerts_tells_its_values_for_each_new_bar() {
    let quiet = Found {
        can_alert: false,
        alerts: Vec::new(),
        ..found()
    };
    let told = |bar| quiet.told(&nifty(), since(bar));
    assert!(told(None).unwrap().contains("- SMA: 24,310.25"));
    assert!(told(Some(bar(9, 15))).is_some());
    assert_eq!(told(Some(bar(9, 20))), None, "the same bar as before");
    assert!(!quiet.wakes(since(None)), "nothing in it asks for the bot");
    let silent = Found {
        alerts: Vec::new(),
        ..found()
    };
    assert_eq!(silent.told(&nifty(), since(None)), None);
}

#[test]
fn a_strategy_is_called_simulated() {
    let of = |side: &str, orders: &[&str]| Found {
        strategy: Some(Strategy {
            side: side.into(),
            units: 75.0,
            entry: Some(24_250.0),
            profit: Some(-1_250.5),
            orders: orders.iter().map(|o| o.to_string()).collect(),
        }),
        ..found()
    };
    let told = |found: Found| found.told(&nifty(), since(None)).unwrap();
    let long = told(of("long", &["Buy 75"]));
    assert!(
        long.ends_with(
            "The strategy's own position, simulated (no order was placed):\n\
             - Long 75 from 24,250, open profit -1,250.5\n- On this bar: Buy 75"
        ),
        "{}",
        long
    );
    assert!(told(of("flat", &[])).ends_with("- No position"));
}

/// SECURITY: a script's own words may be long, hide something or hold a key.
#[test]
fn what_a_script_says_is_cut_and_reads_as_it_looks() {
    let key = format!("sk-{}", "AbCdEf0123456789".repeat(3));
    let mut odd = found();
    odd.alerts[1].text = format!("Buy\u{202e}now {}", key);
    let told = odd.told(&nifty(), since(None)).unwrap();
    assert!(
        !told.contains('\u{202e}') && !told.contains(&key),
        "{}",
        told
    );

    let many = Found {
        alerts: (0..60)
            .map(|n| Alert {
                bar: bar(9, 20),
                text: format!("Alert {} {}", n, "x".repeat(400)),
            })
            .collect(),
        ..found()
    };
    let told = many.told(&nifty(), since(None)).unwrap();
    assert!(told.chars().count() <= MOST_CHARS);
    assert!(told.ends_with("\n\nIt found more than fits here."));
    assert!(
        told.contains("Alert 59 ") && !told.contains("Alert 39 "),
        "the newest"
    );
}

#[test]
fn a_daily_bar_is_named_by_its_day() {
    let daily = Chart {
        interval: "D".into(),
        ..nifty()
    };
    let told = found().told(&daily, since(None)).unwrap();
    assert!(
        told.starts_with("NIFTY on NSE_INDEX, D, the bar of Fri 9 Oct\n"),
        "{}",
        told
    );
}

// ------------------------------------------------------------ who lets it run

struct Bench {
    t: TestCtx,
}

fn bench() -> Bench {
    Bench {
        t: build(BrokerRegistry::new(), at(9, 0)),
    }
}

fn owner() -> Owner {
    Owner {
        user: USER.into(),
        bot: None,
    }
}

/// What the page sends of an automation made of code; `shown` is what its
/// dialog had.
fn body(more: Value) -> Value {
    let mut values = json!({
        "name": "Cross", "kind": "code", "code": CODE, "chart": chart(),
        "schedule": {"kind": "interval", "at": "09:15", "until": "15:30", "every_minutes": 5},
    });
    for (field, value) in more.as_object().unwrap() {
        values[field] = value.clone();
    }
    values
}

fn shown(code: &str) -> Value {
    json!({"code": code, "symbol": "NIFTY", "exchange": "NSE_INDEX", "interval": "5m"})
}

impl Bench {
    fn conn(&self) -> DbConn {
        self.t.ctx.sqlite.conn().unwrap()
    }

    fn make(&self, asked: &Asked) -> Said<Routine> {
        service::make(&self.conn(), &owner(), asked, at(9, 0)).unwrap()
    }

    fn page_makes(&self, more: Value) -> Said<Routine> {
        self.make(&on_the_page(body(more)).unwrap())
    }

    /// One the trader has read and approved.
    fn approved(&self) -> Routine {
        self.page_makes(json!({"confirm_script": shown(CODE)}))
            .unwrap()
    }

    fn stored(&self, id: i64) -> Routine {
        store::get(&self.conn(), id, USER).unwrap().unwrap()
    }

    fn change(&self, id: i64, asked: &Asked) -> Said<Routine> {
        let stored = self.stored(id);
        service::change(&self.conn(), stored, asked, asked.page.is_some(), at(9, 1)).unwrap()
    }

    fn page_changes(&self, id: i64, values: Value) -> Said<Routine> {
        self.change(id, &on_the_page(values).unwrap())
    }
}

/// SECURITY: nothing but the trader's yes to this very code and chart lets a
/// script run.
#[tokio::test]
async fn a_script_is_made_on_the_page_only_once_it_was_read() {
    let b = bench();
    let other = json!({"code": CODE, "symbol": "INFY", "exchange": "NSE_INDEX", "interval": "5m"});
    for read in [json!({}), json!(true), shown("plot(open)"), other] {
        let why = b.page_makes(json!({"confirm_script": read})).unwrap_err();
        assert_eq!(why, READ_ITS_CODE);
    }
    assert_eq!(b.page_makes(json!({})).unwrap_err(), READ_ITS_CODE);
    let made = b.approved();
    assert!(made.script_is_approved());
    assert!(b.stored(made.id).script_is_approved());
    let card = b.stored(made.id).to_json();
    assert_eq!(
        (
            &card["kind"],
            &card["code"],
            &card["chart"],
            &card["code_approved"]
        ),
        (&json!("code"), &json!(CODE), &chart(), &json!(true))
    );
}

/// What a bot sends is never the trader's yes, whatever it calls it.
#[tokio::test]
async fn a_script_from_anyone_else_does_not_run() {
    let b = bench();
    let sent = body(json!({"confirm_script": shown(CODE)}));
    assert_eq!(b.make(&asked(sent)).unwrap_err(), READ_ITS_CODE);
    let off = body(json!({"confirm_script": shown(CODE), "enabled": false}));
    let made = b.make(&asked(off)).unwrap();
    assert!(!made.script_is_approved() && !b.stored(made.id).script_is_approved());
    // Nobody turns it on without having read it, and then it runs.
    let on = json!({"enabled": true});
    assert_eq!(
        b.change(made.id, &asked(on.clone())).unwrap_err(),
        READ_ITS_CODE
    );
    assert_eq!(b.page_changes(made.id, on).unwrap_err(), READ_ITS_CODE);
    let read = json!({"enabled": true, "confirm_script": shown(CODE)});
    assert!(b.page_changes(made.id, read).unwrap().script_is_approved());
}

#[tokio::test]
async fn another_script_waits_to_be_read_again() {
    let b = bench();
    let id = b.approved().id;
    store::scripts::saw(&b.conn(), id, 42).unwrap();
    let another = "plot(open)";
    let change = json!({"code": another});
    assert_eq!(
        b.page_changes(id, change.clone()).unwrap_err(),
        READ_ITS_CODE
    );
    // A bot's is stored, and does not run.
    assert!(!b.change(id, &asked(change)).unwrap().script_is_approved());
    assert!(!b.stored(id).script_is_approved());
    assert_eq!(store::scripts::seen_bar(&b.conn(), id).unwrap(), None);
    // Other fields of it can still be changed.
    let named = b.page_changes(id, json!({"name": "Crosses"})).unwrap();
    assert!(!named.script_is_approved());
    let read = json!({"code": another, "confirm_script": shown(another)});
    assert!(b.page_changes(id, read).unwrap().script_is_approved());
    // The chart is a part of it, and its time limit is not.
    let chart = json!({"symbol": "INFY", "exchange": "NSE", "interval": "5m"});
    let chart = json!({"chart": chart});
    assert_eq!(b.page_changes(id, chart).unwrap_err(), READ_ITS_CODE);
    store::scripts::saw(&b.conn(), id, 43).unwrap();
    let longer = b.page_changes(id, json!({"time_limit": 120})).unwrap();
    assert!(longer.script_is_approved());
    assert_eq!(longer.fields.script.unwrap().seconds(), 120);
    assert_eq!(store::scripts::seen_bar(&b.conn(), id).unwrap(), Some(43));
}

/// Undo puts no code back: what runs is what the trader read last.
#[tokio::test]
async fn a_change_of_its_code_is_not_undone() {
    let b = bench();
    let id = b.approved().id;
    b.page_changes(id, json!({"name": "Crosses"})).unwrap();
    assert!(b.stored(id).undo.is_some());
    let another = "plot(open)";
    let read = json!({"code": another, "confirm_script": shown(another)});
    b.page_changes(id, read).unwrap();
    let refused = changes::undo(&b.conn(), b.stored(id), at(9, 2)).unwrap();
    assert!(refused.is_err());
    assert_eq!(b.stored(id).fields.script.unwrap().code, another);
}

#[tokio::test]
async fn what_it_does_stays_as_it_was_made_and_code_places_no_orders() {
    let b = bench();
    let id = b.approved().id;
    for (values, says) in [
        (json!({"kind": "ai"}), "when it is made"),
        (json!({"kind": "check"}), "when it is made"),
        (
            json!({"check": {"type": "url", "url": "https://example.com/"}}),
            "Only an automation that checks first",
        ),
        (
            json!({"options": {"trading_enabled": true}}),
            "Code places no orders here",
        ),
        (
            json!({"options": {"may_trade": true}, "confirms_trading_alone": true}),
            "runs its bot on a schedule",
        ),
    ] {
        let why = b.page_changes(id, values.clone()).unwrap_err();
        assert!(why.contains(says), "{}: {}", values, why);
    }
    let options = b.stored(id).fields.options;
    assert!(!options.web_search && !options.trading_enabled && !options.may_trade);

    let read = json!({"confirm_script": shown(CODE)});
    let check = |more: Value| {
        let mut values = json!({"kind": "check", "check": {"type": "code"}, "task": "Look."});
        for one in [&read, &more] {
            for (field, value) in one.as_object().unwrap() {
                values[field] = value.clone();
            }
        }
        b.page_makes(values)
    };
    let made = check(json!({"options": {"trading_enabled": true}})).unwrap();
    assert_eq!(made.fields.kind(), Kind::Check);
    assert!(
        made.fields.options.trading_enabled,
        "its bot may offer orders"
    );
    let alone = json!({"options": {"trading_enabled": true, "may_trade": true},
                       "confirms_trading_alone": true});
    assert!(check(alone)
        .unwrap_err()
        .contains("runs its bot on a schedule"));
    assert!(check(json!({"task": " "}))
        .unwrap_err()
        .contains("needs a task"));
    let called = json!({"trigger": "webhook", "schedule": null});
    assert!(check(called).unwrap_err().contains("on a schedule"));
}

/// SECURITY: a row somebody spoilt must not become a task for the bot, or a
/// script nobody read.
#[tokio::test]
async fn a_script_whose_row_is_broken_does_not_run() {
    let b = bench();
    let id = b.approved().id;
    let sql = "UPDATE ag_routine SET chart = '{broken' WHERE id = ?1";
    b.conn().execute(sql, [id]).unwrap();
    let broken = b.stored(id);
    assert_eq!(broken.fields.kind(), Kind::Code);
    assert!(!broken.script_is_approved());
    let sql = "UPDATE ag_routine SET code = NULL, check_spec = '{\"type\":\"code\"}' WHERE id = ?1";
    b.conn().execute(sql, [id]).unwrap();
    let gone = b.stored(id);
    assert_eq!(gone.fields.kind(), Kind::Check);
    assert!(!gone.script_is_approved());
}
