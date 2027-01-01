//! What each read is drawn as: the same as the web for every case of
//! `tests/fixtures/agent/data_views.json`, and figures worked by hand.

use super::*;
use crate::agent::data::table::{currency_of, exchange_of, read_table};
use crate::agent::indicators::json::Json;
use std::collections::HashMap;

/// Recorded from the web by `scripts/agent/capture_web_views.py`.
const WEB: &str = include_str!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/tests/fixtures/agent/data_views.json"
));

/// The reads in the order their keys stand, which a `Value` loses.
#[derive(serde::Deserialize)]
struct Recorded {
    now: String,
    reads: HashMap<String, Read>,
    cases: Vec<Case>,
}

#[derive(serde::Deserialize)]
struct Read {
    payload: Json,
    #[serde(default)]
    tool: Option<String>,
    #[serde(default)]
    arguments: Map<String, Value>,
    #[serde(default)]
    cut: Option<String>,
}

#[derive(serde::Deserialize)]
struct Case {
    reads: Vec<String>,
    shape: String,
    #[serde(default)]
    options: Value,
    #[serde(default)]
    now: Option<String>,
    #[serde(default)]
    sessions: Vec<String>,
    drawn: Value,
    chart: Value,
    table: Value,
    /// A defect of the web in this case that the desktop does not copy.
    #[serde(default)]
    web_defect: Option<String>,
}

fn instant(text: &str) -> DateTime<Utc> {
    DateTime::parse_from_rfc3339(text)
        .unwrap_or_else(|e| panic!("{text}: {e}"))
        .with_timezone(&Utc)
}

/// `NSE 2026-12-16 09:15 15:30`, times in IST.
fn sessions(listed: &[String]) -> HashMap<(NaiveDate, String), Session> {
    let read = |entry: &String| {
        let parts: Vec<&str> = entry.split(' ').collect();
        let [exchange, day, opens, closes] = parts[..] else {
            panic!("{entry}")
        };
        let at = |clock: &str| instant(&format!("{day}T{clock}:00+05:30"));
        let date: NaiveDate = day.parse().unwrap_or_else(|e| panic!("{day}: {e}"));
        ((date, exchange.to_string()), (at(opens), at(closes)))
    };
    listed.iter().map(read).collect()
}

fn options(given: &Value) -> Options {
    let text = |value: &Value| value.as_str().map(str::to_string);
    Options {
        value: text(&given["value"]),
        values: given["values"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(text)
            .collect(),
        limit: given["limit"].as_u64().map(|n| n as usize),
        ascending: given["sort"] == "asc",
    }
}

fn named(name: &str, read: &Read, asked: &Options) -> Named {
    let mut keep = asked.values.clone();
    keep.extend(asked.value.clone());
    let mut table = read_table(&read.payload, &keep).unwrap_or_else(|| panic!("{name}"));
    table.cut = read.cut.clone();
    let tool = read.tool.as_deref().unwrap_or("call_mcp_tool");
    let told = |key: &str| read.arguments.get(key).and_then(Value::as_str);
    Named {
        name: told("symbol")
            .or_else(|| told("underlying"))
            .unwrap_or(name)
            .to_string(),
        currency: currency_of(&table, &read.payload, tool, &read.arguments),
        exchange: exchange_of(&table, &read.arguments),
        table,
    }
}

/// Equal in every key, text, flag and number. A figure is one to the last
/// place or so (a number read from JSON text may sit one unit off), and a
/// whole number is never a float.
fn same(ours: &Value, web: &Value) -> bool {
    match (ours, web) {
        (Value::Number(a), Value::Number(b)) if a.is_f64() && b.is_f64() => {
            let (a, b) = (a.as_f64().unwrap_or(0.0), b.as_f64().unwrap_or(1.0));
            (a - b).abs() <= 1e-12 * a.abs().max(b.abs())
        }
        (Value::Array(a), Value::Array(b)) => {
            a.len() == b.len() && a.iter().zip(b).all(|(a, b)| same(a, b))
        }
        (Value::Object(a), Value::Object(b)) => {
            a.len() == b.len() && a.iter().all(|(k, v)| b.get(k).is_some_and(|w| same(v, w)))
        }
        _ => ours == web,
    }
}

fn recorded() -> Recorded {
    serde_json::from_str(WEB).unwrap_or_else(|e| panic!("data_views.json: {e}"))
}

#[test]
fn every_read_is_drawn_as_the_web_draws_it() {
    let web = recorded();
    let mut wrong = Vec::new();
    for case in &web.cases {
        let asked = options(&case.options);
        let sources: Vec<Named> = case
            .reads
            .iter()
            .map(|name| named(name, &web.reads[name], &asked))
            .collect();
        let held = sessions(&case.sessions);
        let session =
            |day: NaiveDate, exchange: &str| held.get(&(day, exchange.to_string())).copied();
        let market = Market {
            now: instant(case.now.as_deref().unwrap_or(&web.now)),
            session: &session,
        };
        let drawn = choose(Shape::named(&case.shape), &sources, &asked, &market);
        let chosen = json!({
            "shape": drawn.shape.name(), "view": drawn.view, "reason": drawn.reason,
        });
        let plain = Value::Object(table_spec(&sources));
        let table = match (&case.table, &case.web_defect) {
            (Value::String(_), _) | (_, Some(_)) => &plain,
            (table, None) => table,
        };
        let told = format!("{:?} as {} {}", case.reads, case.shape, case.options);
        for (what, ours, web) in [
            ("view", &chosen, &case.drawn),
            ("chart", &drawn.chart, &case.chart),
            ("table", &drawn.table, table),
        ] {
            if !same(ours, web) {
                wrong.push(format!("{told}: {what}\n  ours {ours}\n  web  {web}"));
            }
        }
    }
    let first: Vec<&String> = wrong.iter().take(8).collect();
    assert!(wrong.is_empty(), "{} differ: {first:#?}", wrong.len());
}

/// The record covers each view, and its `auto` cases every shape `auto` can
/// find, so the test above proves something for each.
#[test]
fn the_record_holds_every_view() {
    let web = recorded();
    assert_eq!(web.cases.len(), 456);
    let drawn = |view: &str| web.cases.iter().any(|c| c.drawn["view"] == view);
    for view in Shape::ALL.into_iter().map(Shape::view) {
        assert!(drawn(view), "{view}");
    }
    assert!(drawn("small_multiples"));
    assert_eq!(
        web.cases.iter().filter(|c| c.web_defect.is_some()).count(),
        3
    );
}

fn read(name: &str, payload: Value) -> Named {
    Named {
        name: name.into(),
        table: read_table(&Json::from_value(&payload), &[]).unwrap_or_else(|| panic!("{name}")),
        currency: None,
        exchange: None,
    }
}

fn draw(shape: Option<Shape>, sources: &[Named], asked: &Options) -> Drawn {
    let market = Market {
        now: instant("2026-12-16T11:00:00+05:30"),
        session: &|_, _| None,
    };
    choose(shape, sources, asked, &market)
}

/// 1520.50 from 1510.00 is up 0.70 percent, 4088.00 from 4120.50 down 0.79;
/// a contract without a previous price has no move, never one of zero.
#[test]
fn a_move_is_worked_out_from_the_reads_own_two_prices() {
    let quotes = read(
        "quotes",
        json!([
            {"symbol": "INFY", "ltp": 1520.5, "prev_close": 1510.0},
            {"symbol": "TCS", "ltp": 4088.0, "prev_close": 4120.5},
            {"symbol": "NEW", "ltp": 99.0, "prev_close": 0},
            {"symbol": "GONE", "ltp": null, "prev_close": 10.0},
        ]),
    );
    let drawn = draw(Some(Shape::Change), &[quotes], &Options::default());
    assert_eq!(drawn.chart["labels"], json!(["INFY", "TCS"]));
    assert_eq!(drawn.chart["values"], json!([0.7, -0.79]));
    assert_eq!(drawn.chart["value_label"], "Change %");
    let moves: Vec<&Value> = drawn.table["rows"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|row| &row[3])
        .collect();
    assert_eq!(
        moves,
        [&json!(0.7), &json!(-0.79), &Value::Null, &Value::Null]
    );
}

/// The table shows 200 rows of each read, so a move of the second read's
/// first row is not put beside a row of the first read.
#[test]
fn a_move_stays_beside_its_own_rows_prices() {
    let many: Vec<Value> = (0..201)
        .map(|i| json!({"symbol": format!("S{i}"), "prev_close": 100.0, "ltp": 101.0}))
        .collect();
    let other = json!([{"symbol": "X", "prev_close": 100.0, "ltp": 150.0}]);
    let drawn = draw(
        Some(Shape::Change),
        &[read("one", json!(many)), read("two", other)],
        &Options::default(),
    );
    let rows = drawn.table["rows"].as_array().cloned().unwrap_or_default();
    assert_eq!(rows.len(), 201);
    assert_eq!(rows[200][3], "X");
    assert_eq!((&rows[199][4], &rows[200][4]), (&json!(1.0), &json!(50.0)));
}

/// Two instruments start at 100: 1500 to 1530 is 102, 4000 to 3900 is 97.5.
/// Each keeps its own prices beside the index.
#[test]
fn instruments_are_indexed_from_the_first_time_they_share() {
    let closes = |from: u32, prices: &[f64]| -> Value {
        prices
            .iter()
            .zip(from..)
            .map(|(close, day)| json!({"date": format!("2026-12-{day:02}"), "close": close}))
            .collect()
    };
    let infy = read("INFY", closes(8, &[1490.0, 1500.0, 1530.0]));
    let tcs = read("TCS", closes(9, &[4000.0, 3900.0]));
    let drawn = draw(None, &[infy, tcs], &Options::default());
    assert_eq!((drawn.shape, drawn.view), (Shape::Series, "lines"));
    assert_eq!(drawn.chart["labels"], json!(["2026-12-09", "2026-12-10"]));
    assert_eq!(drawn.chart["indexed_at"], "2026-12-09");
    let lines = &drawn.chart["series"];
    assert_eq!(lines[0]["values"], json!([100.0, 102.0]));
    assert_eq!(lines[1]["values"], json!([100.0, 97.5]));
    assert_eq!(lines[0]["raw"], json!([1500.0, 1530.0]));
}

/// A read without its open interest draws no bar for it: a missing figure
/// is not a zero.
#[test]
fn a_missing_open_interest_is_no_bar_of_zero() {
    let chain = read(
        "NIFTY",
        json!([
            {"strike": 24000, "oi": 5000}, {"strike": 24100, "oi": null},
            {"strike": 24200, "oi": 0}, {"strike": 24300, "oi": 900},
        ]),
    );
    let drawn = draw(Some(Shape::Values), &[chain], &Options::default());
    assert_eq!(drawn.chart["labels"], json!(["24000", "24200", "24300"]));
    assert_eq!(drawn.chart["values"], json!([5000.0, 0.0, 900.0]));
    assert_eq!(drawn.table["rows"][1], json!([null, 24100]));
}

/// A read that left rows out is never ranked or totalled, and says so.
#[test]
fn a_read_that_left_rows_out_is_a_table() {
    let mut cut = read(
        "A",
        json!([{"symbol": "A", "pct": 60}, {"symbol": "B", "pct": 40}]),
    );
    cut.table.cut = Some("the read left 3 rows out".into());
    for shape in [Shape::Ranking, Shape::Composition] {
        let drawn = draw(Some(shape), &[cut.clone()], &Options::default());
        assert_eq!((drawn.shape, &drawn.chart), (Shape::Table, &Value::Null));
        let why = drawn.reason.unwrap_or_default();
        assert!(why.starts_with("the read left 3 rows out, so it is not drawn as"));
    }
    let drawn = draw(Some(Shape::Values), &[cut], &Options::default());
    assert_eq!(drawn.shape, Shape::Values);
    assert_eq!(drawn.table["cut"], "the read left 3 rows out");
}
