//! Web `test/test_shoonya_history_aggregation.py`'s session cases
//! (marketcalls/openalgo#3001, 65e564522), end to end through Shoonya's
//! adapter, the history service and the app's own market calendar: BSE 09:15
//! to 15:30, Muhurat on 8 Nov 2026 from 14:20 to 15:30, closed on 25 Dec
//! 2026. The web runs them on a calendar it fakes.

use super::config;
use crate::brokers::common::symbols::tests::row;
use crate::brokers::families::noren::testkit::{at, HistoryKit, Row};
use chrono::{NaiveDate, NaiveDateTime, TimeZone};
use chrono_tz::Asia::Kolkata;
use serde_json::{json, Value};

/// A TPSeries bar at `time` IST (`YYYY-MM-DD HH:MM`), as Shoonya sends it.
fn bar(time: &str, [o, h, l, c]: [&str; 4], volume: i64) -> Value {
    let naive = NaiveDateTime::parse_from_str(time, "%Y-%m-%d %H:%M").unwrap();
    let ssboe = Kolkata.from_local_datetime(&naive).unwrap().timestamp();
    json!({"stat": "Ok", "ssboe": ssboe.to_string(), "into": o, "inth": h, "intl": l,
           "intc": c, "intv": volume.to_string(), "oi": "0"})
}

/// The app signed in to Shoonya, TPSeries answering `rows`.
async fn signed_in(rows: Vec<Value>) -> HistoryKit {
    let master = vec![
        row("RELIANCE", "RELIANCE", "BSE", "500325"),
        row("SENSEX", "SENSEX", "BSE_INDEX", "1"),
        row("USDINR27NOV26FUT", "USDINR27NOV26F", "CDS", "1201"),
    ];
    HistoryKit::new(config(), master, rows).await
}

fn day(year: i32, month: u32, day: u32) -> NaiveDate {
    NaiveDate::from_ymd_opt(year, month, day).unwrap()
}

const RELIANCE: (&str, &str) = ("BSE", "RELIANCE");

/// Web `test_a_pre_open_bar_without_volume_is_left_out`: the 09:14 bar only
/// repeats an old price, so the session keeps its own open. Index bars never
/// have volume, and SENSEX follows BSE's session.
#[tokio::test]
async fn a_pre_open_bar_without_volume_is_left_out() {
    let kit = signed_in(vec![
        bar("2026-12-28 09:14", ["1228.00"; 4], 0),
        bar(
            "2026-12-28 09:15",
            ["1227.80", "1227.80", "1221.45", "1225.70"],
            2654,
        ),
    ])
    .await;
    let monday = (day(2026, 12, 28), day(2026, 12, 28));
    for symbol in [RELIANCE, ("BSE_INDEX", "SENSEX")] {
        assert_eq!(
            kit.read(symbol, "1m", monday).await,
            [at("28 09:15:00", 1227.8, 1227.8, 1221.45, 1225.7, 2654)],
            "{symbol:?}"
        );
    }
}

/// Web `test_a_traded_pre_open_price_becomes_the_open`: the 2,700 matched at
/// 14:13 on Muhurat set the open; the 14:14 bar without volume does not.
#[tokio::test]
async fn a_traded_pre_open_price_becomes_the_open() {
    let kit = signed_in(vec![
        bar("2026-11-08 14:13", ["1323.80"; 4], 2700),
        bar("2026-11-08 14:14", ["1323.05"; 4], 0),
        bar(
            "2026-11-08 14:20",
            ["1323.05", "1323.10", "1322.00", "1322.60"],
            8342,
        ),
    ])
    .await;
    let muhurat = (day(2026, 11, 8), day(2026, 11, 8));
    assert_eq!(
        kit.read(RELIANCE, "1m", muhurat).await,
        [at("08 14:20:00", 1323.8, 1323.8, 1322.0, 1322.6, 8342)]
    );
}

/// Web `test_a_bar_across_the_open_moves_to_it_and_one_after_the_close_folds_in`.
#[tokio::test]
async fn a_bar_across_the_open_moves_to_it_and_one_after_the_close_folds_in() {
    let kit = signed_in(vec![
        bar(
            "2026-11-08 14:15",
            ["1323.80", "1324.00", "1317.00", "1317.15"],
            100,
        ),
        bar(
            "2026-11-08 15:15",
            ["1322.00", "1323.00", "1321.00", "1323.00"],
            10,
        ),
        bar(
            "2026-11-08 15:30",
            ["1323.00", "1325.00", "1323.00", "1324.00"],
            5,
        ),
    ])
    .await;
    let muhurat = (day(2026, 11, 8), day(2026, 11, 8));
    assert_eq!(
        kit.read(RELIANCE, "15m", muhurat).await,
        [
            at("08 14:20:00", 1323.8, 1324.0, 1317.0, 1317.15, 100),
            at("08 15:15:00", 1322.0, 1325.0, 1321.0, 1324.0, 15),
        ]
    );
}

/// The CDS bar Shoonya sent at 15:30 on Muhurat, in the scaled form of its
/// currency prices: read in rupees first, then folded into the session.
#[tokio::test]
async fn a_currency_bar_at_the_close_folds_in_at_its_price_in_rupees() {
    let kit = signed_in(vec![
        bar(
            "2026-11-08 15:15",
            ["9390000.00", "9391000.00", "9388000.00", "9390250.00"],
            40,
        ),
        bar(
            "2026-11-08 15:30",
            ["9390250.00", "9392500.00", "9390250.00", "9391250.00"],
            2,
        ),
    ])
    .await;
    let muhurat = (day(2026, 11, 8), day(2026, 11, 8));
    assert_eq!(
        kit.read(("CDS", "USDINR27NOV26FUT"), "15m", muhurat).await,
        [at("08 15:15:00", 93.9, 93.925, 93.88, 93.9125, 42)]
    );
}

/// The app signed in to Shoonya, which answers the one bar it sent on
/// Friday 25 Dec 2026 (web #3001).
async fn on_christmas() -> HistoryKit {
    signed_in(vec![bar(
        "2026-12-25 09:45",
        ["1300.00", "1330.00", "1300.00", "1330.00"],
        17,
    )])
    .await
}

/// RELIANCE's 15m bars on 25 Dec 2026.
async fn christmas_bars(kit: &HistoryKit) -> Vec<Row> {
    let christmas = (day(2026, 12, 25), day(2026, 12, 25));
    kit.read(RELIANCE, "15m", christmas).await
}

/// `sql` run on the app's market calendar.
fn change_calendar(kit: &HistoryKit, sql: &str) {
    let conn = kit.app.ctx.sqlite.conn().unwrap();
    conn.execute_batch(sql).unwrap();
}

/// Web `test_holiday_bars_go_but_an_unknown_weekend_session_stays`: BSE was
/// closed on Christmas. The calendar holds no session for Sunday 1 Feb 2026,
/// the Budget session, and says nothing against one.
#[tokio::test]
async fn holiday_bars_go_but_an_unknown_weekend_session_stays() {
    assert!(christmas_bars(&on_christmas().await).await.is_empty());

    let budget = bar("2026-02-01 09:15", ["1.00", "2.00", "1.00", "2.00"], 5);
    let kit = signed_in(vec![budget]).await;
    let sunday = (day(2026, 2, 1), day(2026, 2, 1));
    assert_eq!(
        kit.read(RELIANCE, "15m", sunday).await,
        [at("01 09:15:00", 1.0, 2.0, 1.0, 2.0, 5)]
    );
}

/// A settlement holiday that names BSE does not close it: its bars stay.
#[tokio::test]
async fn a_settlement_holiday_keeps_its_bars() {
    let kit = on_christmas().await;
    change_calendar(
        &kit,
        "UPDATE market_holidays SET holiday_type = 'SETTLEMENT_HOLIDAY'
         WHERE holiday_date = '2026-12-25'",
    );
    assert_eq!(christmas_bars(&kit).await.len(), 1);
}

/// A calendar that cannot be read is no reason to lose a bar.
#[tokio::test]
async fn a_calendar_read_failure_keeps_every_bar() {
    let kit = on_christmas().await;
    change_calendar(
        &kit,
        "ALTER TABLE market_holidays RENAME TO market_holidays_gone",
    );
    assert_eq!(christmas_bars(&kit).await.len(), 1);
}
