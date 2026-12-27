//! The market calendar day by day, through every reader of it: the answers
//! OpenAlgo web gives for 2025 to 2027 (recorded from it by
//! `scripts/record_market_calendar_answers.py`), and the published list of
//! the 2027 holidays (web `test/test_holidays_2027.py`, openalgo#2968).

use super::*;
use crate::brokers::BrokerRegistry;
use crate::flow::nodes::calendar::{AppCalendar, TradingDays};
use crate::mcp::tools::check_holiday;
use crate::state::testing::{build, TestCtx};
use crate::trading::runner::services::{AppServices, RunnerServices};
use serde::Deserialize;
use std::collections::{BTreeMap, BTreeSet};

const WEB_ANSWERS: &str = include_str!("../../../tests/fixtures/market_calendar/web_answers.json");

/// Hours as IST `HH:MM`, the open and the close.
type Hours = (String, String);

/// What the calendar says about one day.
#[derive(Debug, Clone, PartialEq, Deserialize)]
struct Answers {
    /// `/api/v1/market/timings`.
    timings: BTreeMap<String, Hours>,
    /// The session window of each exchange, a shut one left out.
    windows: BTreeMap<String, Hours>,
    /// The exchanges the holiday check calls closed.
    holiday_for: BTreeSet<String>,
    /// The holiday check without an exchange.
    holiday: bool,
    /// Flow's Calendar node.
    flow_trading_day: bool,
}

#[derive(Deserialize)]
struct Recorded {
    weekday: Answers,
    weekend: Answers,
    /// The days that are neither.
    days: BTreeMap<String, Answers>,
}

fn app() -> TestCtx {
    let now = Utc
        .with_ymd_and_hms(2026, 12, 28, 6, 0, 0)
        .single()
        .unwrap_or_default();
    build(BrokerRegistry::with(vec![]), now)
}

fn days_of(year: i32) -> impl Iterator<Item = NaiveDate> {
    NaiveDate::from_ymd_opt(year, 1, 1)
        .into_iter()
        .flat_map(|first| first.iter_days())
        .take_while(move |d| d.year() == year)
}

fn weekend(day: NaiveDate) -> bool {
    matches!(day.weekday(), Weekday::Sat | Weekday::Sun)
}

fn hours(start_ms: i64, end_ms: i64) -> Hours {
    let clock = |ms: i64| {
        Kolkata
            .timestamp_millis_opt(ms)
            .single()
            .map(|t| t.format("%H:%M").to_string())
            .unwrap_or_default()
    };
    (clock(start_ms), clock(end_ms))
}

fn timings(ctx: &AppState, day: NaiveDate) -> BTreeMap<String, Hours> {
    timings_for(ctx, day)
        .unwrap()
        .into_iter()
        .map(|w| (w.exchange, hours(w.start_time, w.end_time)))
        .collect()
}

fn is_holiday(ctx: &AppState, day: NaiveDate, exchange: Option<&str>) -> bool {
    let answer = check_holiday(ctx, &day.to_string(), exchange.map(str::to_string));
    answer["data"]["is_holiday"].as_bool().unwrap()
}

fn answers(ctx: &AppState, flow: &TradingDays, day: NaiveDate) -> Answers {
    Answers {
        timings: timings(ctx, day),
        windows: cal::SUPPORTED_EXCHANGES
            .iter()
            .filter_map(|ex| {
                let w = session_window(ctx, day, ex)?;
                Some((ex.to_string(), hours(w.start_ms, w.end_ms)))
            })
            .collect(),
        holiday_for: cal::SUPPORTED_EXCHANGES
            .iter()
            .filter(|ex| is_holiday(ctx, day, Some(ex)))
            .map(|ex| ex.to_string())
            .collect(),
        holiday: is_holiday(ctx, day, None),
        flow_trading_day: flow.is_trading_day(day),
    }
}

/// Every day of `years` answers as the web recorded it.
fn assert_as_recorded(years: std::ops::RangeInclusive<i32>) {
    let recorded: Recorded = serde_json::from_str(WEB_ANSWERS).unwrap();
    let t = app();
    let source = AppCalendar(Arc::downgrade(&t.ctx));
    let flow = TradingDays::new(&source);
    let mut wrong = Vec::new();
    for day in years.flat_map(days_of) {
        let expected = recorded
            .days
            .get(&day.to_string())
            .unwrap_or(if weekend(day) {
                &recorded.weekend
            } else {
                &recorded.weekday
            });
        let found = answers(&t.ctx, &flow, day);
        if found != *expected {
            wrong.push(format!(
                "{day}\n  web     {expected:?}\n  desktop {found:?}"
            ));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// Adding 2027 changed no answer of the years before it.
#[tokio::test]
async fn every_answer_for_2025_and_2026_is_the_webs() {
    assert_as_recorded(2025..=2026);
}

#[tokio::test]
async fn every_answer_for_2027_is_the_webs() {
    assert_as_recorded(2027..=2027);
}

const SHARES: [&str; 4] = ["NSE", "BSE", "NFO", "BFO"];
const CURRENCY: [&str; 2] = ["CDS", "BCD"];
const COMMODITY: [&str; 2] = ["MCX", "NCO"];

/// Whether shares, currency, the commodity morning and the commodity evening
/// trade on a listed weekday (web `DAYS`):
/// <https://www.marketcalls.in/stock-market-holidays>, read on 27 December 2026.
/// On 29 October the Muhurat session's timings are not announced yet.
const PUBLISHED: [(&str, [bool; 4]); 15] = [
    ("2027-01-01", [true, true, true, false]),
    ("2027-01-26", [false; 4]),
    ("2027-02-19", [true, false, true, true]),
    ("2027-03-10", [false, false, false, true]),
    ("2027-03-22", [false, false, false, true]),
    ("2027-03-26", [false; 4]),
    ("2027-04-01", [true, false, true, true]),
    ("2027-04-07", [true, false, true, true]),
    ("2027-04-14", [false, false, false, true]),
    ("2027-04-15", [false, false, false, true]),
    ("2027-04-19", [false, false, false, true]),
    ("2027-05-17", [false, false, false, true]),
    ("2027-05-20", [true, false, true, true]),
    ("2027-06-16", [false, false, false, true]),
    ("2027-10-29", [false; 4]),
];

/// What the published list says `exchange` trades on `day` (web `_hours_on`).
fn published_hours(day: NaiveDate, exchange: &str) -> Option<Hours> {
    if weekend(day) {
        return None;
    }
    let [shares, currency, morning, evening] = PUBLISHED
        .iter()
        .find(|(date, _)| *date == day.to_string())
        .map_or([true; 4], |(_, open)| *open);
    let (open, close) = match exchange {
        "NSE" | "BSE" if shares => ("09:15", "15:30"),
        "NFO" | "BFO" if shares => ("09:15", "15:45"),
        "CDS" | "BCD" if currency => ("09:00", "17:00"),
        "MCX" | "NCO" => match (morning, evening) {
            (true, true) => ("09:00", "23:55"),
            (true, false) => ("09:00", "17:00"),
            (false, true) => ("17:00", "23:55"),
            (false, false) => return None,
        },
        _ => return None,
    };
    Some((open.into(), close.into()))
}

/// Web `test_every_day_of_2027_on_every_exchange`, with the desktop's own
/// readers beside the web's: the sandbox's expiry window and P&L day, the
/// history's session and the OpenScript schedule.
#[tokio::test]
async fn every_day_of_2027_on_every_exchange() {
    let t = app();
    let app = Arc::downgrade(&t.ctx);
    let source = AppCalendar(app.clone());
    let flow = TradingDays::new(&source);
    let sandbox_day = sandbox_trading_day(app.clone());
    let sandbox_window = sandbox_session_window(app.clone());
    let openscript = AppServices::new(app);
    let window = |w: Option<SessionWindow>| w.map(|w| hours(w.start_ms, w.end_ms));
    let mut wrong = Vec::new();
    for day in days_of(2027) {
        let timings = timings(&t.ctx, day);
        for exchange in SHARES.into_iter().chain(CURRENCY).chain(COMMODITY) {
            let expected = published_hours(day, exchange);
            let session = session_reader(&t.ctx, exchange)(day).unwrap();
            for (reader, found) in [
                ("window", window(session_window(&t.ctx, day, exchange))),
                ("timings", timings.get(exchange).cloned()),
                ("sandbox", window(sandbox_window(day, exchange))),
                (
                    "history",
                    session.map(|(open, close)| hours(open * 1000, close * 1000)),
                ),
            ] {
                if found != expected {
                    wrong.push(format!(
                        "{day} {exchange} {reader}: {found:?}, not {expected:?}"
                    ));
                }
            }
            if is_holiday(&t.ctx, day, Some(exchange)) == expected.is_some() {
                wrong.push(format!("{day} {exchange} the holiday check"));
            }
            if openscript.is_trading_day(exchange, day) != expected.is_some() {
                wrong.push(format!("{day} {exchange} the OpenScript schedule"));
            }
        }
        let open = published_hours(day, "NSE").is_some();
        for (reader, trades) in [
            ("holiday check", !is_holiday(&t.ctx, day, None)),
            ("Flow", flow.is_trading_day(day)),
            ("the sandbox's P&L", sandbox_day(day)),
        ] {
            if trades != open {
                wrong.push(format!("{day} {reader} without an exchange"));
            }
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// Crypto trades every day. The timings of a day NSE is closed leave it out,
/// as the web's do, and a crypto script on a schedule did not start on an
/// Indian holiday because of it.
#[tokio::test]
async fn crypto_trades_on_every_day_of_2027() {
    let t = app();
    let openscript = AppServices::new(Arc::downgrade(&t.ctx));
    for day in days_of(2027) {
        assert!(openscript.is_trading_day("CRYPTO", day), "{day}");
        assert!(session_window(&t.ctx, day, "CRYPTO").is_some(), "{day}");
        assert!(!is_holiday(&t.ctx, day, Some("CRYPTO")), "{day}");
    }
}
