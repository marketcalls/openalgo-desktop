//! Candles (web `test/test_nubra_history.py`).

use super::{auth, key, nubra, Nubra, Reply, FUTURE, TIMESERIES};
use chrono::{DateTime, Duration, NaiveDate, NaiveTime, Utc};
use openalgo_desktop_lib::brokers::common::history::SessionReader;
use openalgo_desktop_lib::brokers::types::{Candle, HistoryRequest};
use openalgo_desktop_lib::brokers::Broker;
use openalgo_desktop_lib::error::AppError;
use parking_lot::Mutex;
use serde_json::{json, Value};
use std::sync::Arc;

fn day(month: u32, day: u32) -> NaiveDate {
    NaiveDate::from_ymd_opt(2026, month, day).unwrap()
}

/// Epoch seconds of an IST time.
fn ist(day: NaiveDate, hour: u32, minute: u32) -> i64 {
    let time = NaiveTime::from_hms_opt(hour, minute, 0).unwrap();
    day.and_time(time).and_utc().timestamp() - 19_800
}

fn request(exchange: &str, symbol: &str, interval: &str, days: [NaiveDate; 2]) -> HistoryRequest {
    HistoryRequest {
        key: key(exchange, symbol),
        interval: interval.into(),
        start: days[0],
        end: days[1],
    }
}

/// Nubra with one candle, at 09:15 on 11 December unless a test moves it.
#[derive(Clone)]
struct Timeseries {
    at: i64,
    /// Open, high, low, close and volume.
    candle: [i64; 5],
    /// Names answered as unknown.
    unknown: &'static [&'static str],
}

const CANDLE: [i64; 5] = [2_600_000, 2_610_000, 2_590_000, 2_605_000, 150];

impl Default for Timeseries {
    fn default() -> Self {
        Self {
            at: ist(day(12, 11), 9, 15),
            candle: CANDLE,
            unknown: &[],
        }
    }
}

impl Timeseries {
    fn answer(&self, path: &str, body: &Value) -> Reply {
        assert_eq!(path, TIMESERIES);
        let mut rows = Vec::new();
        let (start, end) = (time(body, "startTime"), time(body, "endTime"));
        // Nubra includes the end time.
        if (start.timestamp()..=end.timestamp()).contains(&self.at) {
            let stamp = self.at * 1_000_000_000;
            let fields = body["fields"].as_array().unwrap();
            if fields == &[json!("openInterest")] {
                // It also comes for a minute without a trade.
                rows.push(json!([stamp - 60_000_000_000, 11_561_000]));
                rows.push(json!([stamp, 11_561_160]));
            } else {
                let mut row = vec![json!(stamp)];
                row.extend(self.candle[..fields.len()].iter().map(|v| json!(v)));
                rows.push(json!(row));
            }
        }
        let names: Vec<String> = match body["tickers"].as_array() {
            Some(names) => names.iter().map(|n| n.as_str().unwrap().into()).collect(),
            None => vec![body["refIds"][0].to_string()],
        };
        let series: Vec<Value> = names
            .iter()
            .map(|name| match self.unknown.contains(&name.as_str()) {
                true => json!({"ticker": name, "values": null,
                               "error": format!("unknown index \"{name}\"")}),
                false => json!({"ticker": name, "values": rows}),
            })
            .collect();
        Some((200, json!({"series": series})))
    }

    async fn start(self) -> Nubra {
        nubra(move |path, body| self.answer(path, body)).await
    }
}

fn time(body: &Value, k: &str) -> DateTime<Utc> {
    let text = body[k].as_str().unwrap();
    DateTime::parse_from_rfc3339(text).unwrap().to_utc()
}

async fn history(n: &Nubra, req: &HistoryRequest) -> Vec<Candle> {
    n.broker.get_history(&auth(), req).await.unwrap()
}

async fn refusal(n: &Nubra, req: &HistoryRequest) -> String {
    let e = n.broker.get_history(&auth(), req).await.unwrap_err();
    e.client_message()
}

/// Web test_a_future_history_carries_its_open_interest: asked for together
/// with prices, the prices come back changed.
#[tokio::test]
async fn a_future_history_carries_its_open_interest() {
    let n = Timeseries::default().start().await;

    let candles = history(&n, &request("NFO", FUTURE, "1m", [day(12, 11); 2])).await;

    assert_eq!(
        candles,
        [Candle {
            timestamp: ist(day(12, 11), 9, 15),
            open: 26000.0,
            high: 26100.0,
            low: 25900.0,
            close: 26050.0,
            volume: 150,
            oi: 11_561_160,
        }]
    );
    let sent = n.requests();
    assert_eq!(sent.len(), 2);
    assert_eq!(
        sent[0].1,
        json!({
            "resolution": "1m",
            "fields": ["openPrice", "highPrice", "lowPrice", "closePrice", "bucketVolumeQuantity"],
            "startTime": "2026-12-11T00:00:00+00:00",
            "endTime": "2026-12-11T23:59:59+00:00",
            "refIds": [103],
        })
    );
    assert_eq!(sent[1].1["fields"], json!(["openInterest"]));
}

/// Web test_a_cash_history_is_one_request_without_open_interest.
#[tokio::test]
async fn a_cash_history_is_one_request_without_open_interest() {
    let n = Timeseries::default().start().await;

    let candles = history(&n, &request("NSE", "RELIANCE", "1m", [day(12, 11); 2])).await;

    assert_eq!((candles.len(), candles[0].oi), (1, 0));
    let sent = n.requests();
    assert_eq!((sent.len(), &sent[0].1["refIds"]), (1, &json!([71878])));
}

/// Web test_an_index_is_asked_for_by_name_and_without_volume and
/// test_an_index_nubra_does_not_know_is_an_error.
#[tokio::test]
async fn an_index_is_asked_for_by_name_and_without_volume() {
    let req = request("NSE_INDEX", "NIFTYMIDCAP100", "1m", [day(12, 11); 2]);
    let n = Timeseries {
        unknown: &["NIFTYMIDCAP100"],
        ..Default::default()
    };
    let n = n.start().await;

    let candles = history(&n, &req).await;

    let sent = &n.requests()[0].1;
    assert_eq!(
        (&sent["type"], &sent["exchange"], &sent["tickers"]),
        (
            &json!("INDEX"),
            &json!("NSE"),
            &json!(["NIFTYMIDCAP", "NIFTYMIDCAP100"])
        )
    );
    assert_eq!(sent["fields"].as_array().unwrap().len(), 4);
    assert_eq!((candles[0].close, candles[0].volume), (26050.0, 0));

    let n = Timeseries {
        unknown: &["NIFTYMIDCAP", "NIFTYMIDCAP100"],
        ..Default::default()
    };
    let e = refusal(&n.start().await, &req).await;
    assert!(e.contains("no history for NIFTYMIDCAP100 on NSE_INDEX: unknown index"));
}

/// Web test_a_range_without_candles_is_an_empty_history.
#[tokio::test]
async fn a_range_without_candles_is_an_empty_history() {
    let n = Timeseries::default().start().await;
    let req = request("NFO", FUTURE, "1h", [day(6, 17), day(6, 20)]);
    assert_eq!(history(&n, &req).await, []);
}

/// Web test_a_window_that_fails_fails_the_history: the desktop left it out of
/// a history that had other candles. Every way of failing, the open interest
/// included, and an answer without the instrument's series.
#[tokio::test]
async fn a_window_that_fails_fails_the_history() {
    for (status, answer, says) in [
        (
            200,
            json!({"error": "service unavailable"}),
            "service unavailable",
        ),
        (500, Value::Null, "not responding normally"),
        (400, json!({"error": "bad window"}), "bad window"),
        (200, json!({}), "sent no answer"),
        (
            200,
            json!({"series": [{"values": [["x", 1]]}]}),
            "could not be read",
        ),
    ] {
        // Three windows of prices, or two requests for the future's one.
        for req in [
            request("NSE", "RELIANCE", "1m", [day(8, 1), day(12, 11)]),
            request("NFO", FUTURE, "1m", [day(12, 11); 2]),
        ] {
            let (market, answer) = (Timeseries::default(), answer.clone());
            let sent = Mutex::new(0);
            let n = nubra(move |path, body| {
                let mut sent = sent.lock();
                *sent += 1;
                match *sent == 2 {
                    true => Some((status, answer.clone())),
                    false => market.answer(path, body),
                }
            })
            .await;
            let e = refusal(&n, &req).await;
            assert!(e.contains(says), "{status}: {e}");
            assert_eq!(n.requests().len(), 2, "{status}");
        }
    }
}

/// The session's end, 440 and on V2 401 (web `get_api_response`).
#[tokio::test]
async fn an_ended_session_asks_for_a_new_login() {
    for status in [401, 403, 440] {
        let n = nubra(move |_, _| Some((status, json!({"error": "x"})))).await;
        let req = request("NSE", "RELIANCE", "1m", [day(12, 11); 2]);
        let got = n.broker.get_history(&auth(), &req).await;
        assert!(matches!(got, Err(AppError::Auth(_))), "{status}: {got:?}");
    }
}

/// A lost answer is asked for once more, so a dropped connection does not
/// leave a chart empty.
#[tokio::test]
async fn a_window_whose_answer_is_lost_is_asked_for_once_more() {
    let market = Timeseries::default();
    let first = Mutex::new(true);
    let n = nubra(
        move |path, body| match std::mem::replace(&mut *first.lock(), false) {
            true => None,
            false => market.answer(path, body),
        },
    )
    .await;

    let req = request("NSE", "RELIANCE", "1m", [day(12, 11); 2]);
    assert_eq!(history(&n, &req).await.len(), 1);
    assert_eq!(n.requests().len(), 2);
}

/// Web test_a_negative_volume_is_zero_and_a_candle_without_a_price_is_left_out.
#[tokio::test]
async fn a_negative_volume_is_zero_and_a_candle_without_a_price_is_left_out() {
    let req = request("NSE", "RELIANCE", "5m", [day(12, 11); 2]);
    let mut market = Timeseries::default();
    market.candle[4] = -1_387_600;
    let candles = history(&market.clone().start().await, &req).await;
    assert_eq!((candles[0].volume, candles[0].close), (0, 26050.0));

    market.candle[0] = 0;
    assert_eq!(history(&market.start().await, &req).await, []);
}

/// Web test_a_symbol_or_interval_that_does_not_exist_is_an_error.
#[tokio::test]
async fn a_symbol_or_interval_that_does_not_exist_is_an_error() {
    let n = Timeseries::default().start().await;
    let e = refusal(&n, &request("NSE", "NOTLISTED", "1m", [day(12, 11); 2])).await;
    assert!(e.contains("not in the symbol list"), "{e}");
    let e = refusal(&n, &request("NSE", "RELIANCE", "7m", [day(12, 11); 2])).await;
    assert!(
        e.starts_with("Nubra has no 7m candles. Choose one of: 1s, 1m,"),
        "{e}"
    );
    assert_eq!(n.requests().len(), 0);
}

/// Web test_a_daily_history_leaves_out_the_day_after_its_last_one: a daily
/// candle is stamped at midnight UTC, exactly where the range ends.
#[tokio::test]
async fn a_daily_history_leaves_out_the_day_after_its_last_one() {
    let midnight = day(12, 12).and_time(NaiveTime::MIN).and_utc().timestamp();
    let market = Timeseries {
        at: midnight,
        ..Default::default()
    };
    let n = market.start().await;

    let req = |last| request("NSE", "RELIANCE", "D", [day(12, 1), day(12, last)]);
    assert_eq!(history(&n, &req(11)).await, []);
    let candles = history(&n, &req(12)).await;
    assert_eq!((candles.len(), candles[0].timestamp), (1, midnight));
    assert_eq!(n.requests()[0].1["resolution"], "1d");
}

/// A calendar with the NSE session every day it is asked about.
fn every_day() -> SessionReader {
    Arc::new(|day| Ok(Some((ist(day, 9, 15), ist(day, 15, 30)))))
}

async fn seconds(n: &Nubra, days: [NaiveDate; 2], session: SessionReader) -> Vec<Candle> {
    let req = request("NSE", "RELIANCE", "1s", days);
    n.broker
        .get_history_in_sessions(&auth(), &req, session)
        .await
        .unwrap()
}

/// Web test_second_candles_are_read_an_hour_at_a_time_within_the_session.
#[tokio::test]
async fn second_candles_are_read_an_hour_at_a_time_within_the_session() {
    let n = Timeseries::default().start().await;
    assert_eq!(
        seconds(&n, [day(12, 11); 2], Arc::new(|_| Ok(None))).await,
        []
    );
    assert_eq!(n.requests().len(), 0, "a day without a session");

    assert_eq!(seconds(&n, [day(12, 11); 2], every_day()).await.len(), 1);

    let clock = |body: &Value, k: &str| {
        let ist = time(body, k) + Duration::seconds(19_800);
        ist.format("%H:%M:%S").to_string()
    };
    let spans: Vec<[String; 2]> = n
        .requests()
        .iter()
        .rev()
        .map(|(_, body)| [clock(body, "startTime"), clock(body, "endTime")])
        .collect();
    assert_eq!(
        spans,
        [
            ["09:15:00", "10:14:59"],
            ["10:15:00", "11:14:59"],
            ["11:15:00", "12:14:59"],
            ["12:15:00", "13:14:59"],
            ["13:15:00", "14:14:59"],
            ["14:15:00", "15:14:59"],
            ["15:15:00", "15:29:59"],
        ]
    );
}

/// Web test_a_long_second_history_stops_where_nubras_data_ends.
#[tokio::test]
async fn a_long_second_history_stops_where_nubras_data_ends() {
    let n = Timeseries::default().start().await;

    let candles = seconds(&n, [day(1, 1), day(12, 14)], every_day()).await;

    // The candle on the 11th is found past three empty days, then the days
    // before it are given up after the sixth empty one.
    assert_eq!(candles.len(), 1);
    let requests = n.requests();
    let asked = requests
        .iter()
        .map(|(_, b)| time(b, "startTime").date_naive());
    assert_eq!(asked.clone().max(), Some(day(12, 14)));
    assert_eq!(asked.min(), Some(day(12, 5)));
}

/// A day the calendar could not be asked about is not a day without trades.
#[tokio::test]
async fn a_second_history_fails_when_the_calendar_cannot_be_read() {
    let n = Timeseries::default().start().await;
    let req = request("NSE", "RELIANCE", "1s", [day(12, 10), day(12, 11)]);
    let session: SessionReader = Arc::new(|d| match d == day(12, 11) {
        true => every_day()(d),
        false => Err(AppError::Internal("the calendar is damaged".into())),
    });
    let got = n
        .broker
        .get_history_in_sessions(&auth(), &req, session)
        .await;
    assert!(got.is_err(), "{got:?}");
}

/// A 1 second history of a future leaves its open interest out: it would
/// double requests that are already one an hour.
#[tokio::test]
async fn a_second_history_of_a_future_leaves_its_open_interest_out() {
    let n = Timeseries::default().start().await;
    let req = request("NFO", FUTURE, "1s", [day(12, 11); 2]);
    let candles = n
        .broker
        .get_history_in_sessions(&auth(), &req, every_day())
        .await
        .unwrap();
    assert_eq!(candles[0].oi, 0);
    assert_eq!(n.requests().len(), 7);
}
