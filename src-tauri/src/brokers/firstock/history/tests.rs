//! The web's cases (`test/test_firstock_candle_history.py` and
//! `test_firstock_seconds_history.py`, openalgo#3009) with the same inputs and
//! expectations, against a local fake Firstock.

use super::*;
use crate::brokers::firstock::testkit::{auth, row as master_row, Fake, Reply};
use crate::clock::ist_offset;
use chrono::{Datelike, NaiveDateTime, Weekday};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

mod seconds;

fn day(month: u32, day: u32) -> NaiveDate {
    NaiveDate::from_ymd_opt(2026, month, day).unwrap()
}

/// Wednesday 30 December 2026.
fn wednesday() -> NaiveDate {
    day(12, 30)
}

/// Muhurat trading, a Sunday: 14:20 to 15:30.
fn muhurat() -> NaiveDate {
    day(11, 8)
}

/// Epoch seconds of an IST `HH:MM`.
fn at(on: NaiveDate, clock: &str) -> i64 {
    let time = NaiveTime::parse_from_str(clock, "%H:%M").unwrap();
    let local = on.and_time(time).and_local_timezone(ist_offset());
    local.unwrap().timestamp()
}

fn time(on: NaiveDate, clock: &str) -> DateTime<Utc> {
    DateTime::from_timestamp(at(on, clock), 0).unwrap()
}

/// 09:15 to 15:30 on weekdays, and the Muhurat session.
fn calendar() -> SessionReader {
    Arc::new(|on| {
        let open = match on {
            on if on == muhurat() => "14:20",
            on if matches!(on.weekday(), Weekday::Sat | Weekday::Sun) => return Ok(None),
            _ => "09:15",
        };
        Ok(Some((at(on, open), at(on, "15:30"))))
    })
}

type Prices = [f64; 4];
const PRICES: Prices = [10.0, 12.0, 9.0, 11.0];

fn candle_row(on: NaiveDate, clock: &str, prices: Prices, volume: i64, oi: i64) -> Value {
    let [open, high, low, close] = prices;
    json!({"epochTime": at(on, clock), "open": open, "high": high, "low": low,
        "close": close, "volume": volume, "oi": oi})
}

fn usual(on: NaiveDate, clock: &str) -> Value {
    candle_row(on, clock, PRICES, 5, 7)
}

fn success(rows: Vec<Value>) -> Reply {
    Reply::Json(200, json!({"status": "success", "data": rows}))
}

/// What Firstock's `/getQuote` answers in these tests.
fn quote() -> Value {
    json!({"dayOpenPrice": "20", "dayHighPrice": "25", "dayLowPrice": "19",
        "lastTradedPrice": "24", "volume": "900", "openInterest": "3"})
}

/// The history of a symbol on `exchange`, asked for at `now`, from a
/// Firstock that answers every history request with `history`.
struct Asked {
    exchange: &'static str,
    interval: &'static str,
    days: (NaiveDate, NaiveDate),
    now: DateTime<Utc>,
    lot_size: i32,
    quote: Value,
}

impl Asked {
    fn of(exchange: &'static str, interval: &'static str, on: NaiveDate) -> Self {
        Self {
            exchange,
            interval,
            days: (on, on),
            now: time(day(12, 31), "20:00"),
            lot_size: 1,
            quote: quote(),
        }
    }

    fn since(mut self, start: NaiveDate) -> Self {
        self.days.0 = start;
        self
    }

    fn at(mut self, now: DateTime<Utc>) -> Self {
        self.now = now;
        self
    }

    /// The candles and the bodies of the history requests.
    async fn answered(
        self,
        history: impl Fn(&Value) -> Reply + Send + Sync + 'static,
    ) -> (Result<Vec<Candle>>, Vec<Value>) {
        let quote = self.quote.clone();
        let fake = Fake::start(move |path, body| match path {
            "timePriceSeries" => history(body),
            "getQuote" => Reply::Json(200, json!({"status": "success", "data": quote})),
            other => panic!("unexpected request to {other}"),
        })
        .await;
        let mut row = master_row(self.exchange, "SYM", "SYM-EQ", "1");
        row.lot_size = self.lot_size;
        let b = fake.broker(vec![row]);
        let req = HistoryRequest {
            key: QuoteKey::new(self.exchange, "SYM"),
            interval: self.interval.into(),
            start: self.days.0,
            end: self.days.1,
        };
        let candles = history_at(&b, &auth(), &req, calendar(), self.now).await;
        (candles, fake.sent("timePriceSeries"))
    }

    async fn given(self, rows: Vec<Value>) -> Vec<Candle> {
        self.answered(move |_| success(rows.clone()))
            .await
            .0
            .unwrap()
    }
}

/// `HH:MM close volume` of each candle.
fn drawn(candles: &[Candle]) -> Vec<String> {
    let one = |c: &Candle| {
        let at = DateTime::from_timestamp(c.timestamp, 0).unwrap();
        let clock = at.with_timezone(&ist_offset()).format("%H:%M");
        format!("{} {} {}", clock, c.close, c.volume)
    };
    candles.iter().map(one).collect()
}

/// The `HH:MM` of each candle.
fn times(candles: &[Candle]) -> Vec<String> {
    let clock = |line: String| line[..5].to_string();
    drawn(candles).into_iter().map(clock).collect()
}

fn closes(candles: &[Candle]) -> Vec<f64> {
    candles.iter().map(|c| c.close).collect()
}

fn message(answer: Result<Vec<Candle>>) -> String {
    answer.unwrap_err().client_message()
}

/// web test_a_daily_candle_is_dated_the_day_it_traded: the date in UTC and in
/// IST alike.
#[tokio::test]
async fn a_daily_candle_is_dated_the_day_it_traded() {
    let rows = vec![usual(wednesday(), "00:00")];
    let candles = Asked::of("NSE", "D", wednesday()).given(rows).await;
    let stamp = candles[0].timestamp;
    assert_eq!(stamp.rem_euclid(DAY_SECONDS), 0);
    let utc = DateTime::from_timestamp(stamp, 0).unwrap().date_naive();
    assert_eq!((utc, ist_day(stamp)), (wednesday(), Some(wednesday())));
}

/// web test_a_range_is_split_only_past_what_firstock_allows, with the names
/// Firstock publishes (test_intervals_use_the_names_firstock_publishes).
#[tokio::test]
async fn a_range_is_split_only_past_what_firstock_allows() {
    for (interval, api, days, requests) in [
        ("1m", "1mi", 30, 1),
        ("1m", "1mi", 31, 2),
        ("2m", "2mi", 31, 2),
        ("15m", "15mi", 199, 1),
        ("1h", "1hr", 399, 1),
        ("2h", "2hr", 400, 2),
        ("3h", "3hr", 1, 1),
        ("D", "1d", 1999, 1),
        ("D", "1d", 9000, 5),
    ] {
        let start = wednesday() - Days::new(days - 1);
        let asked = Asked::of("NSE", interval, wednesday()).since(start);
        let (_, sent) = asked.answered(|_| success(vec![])).await;
        assert_eq!(sent.len(), requests, "{interval} over {days} days");
        assert!(sent.iter().all(|b| b["interval"] == api), "{interval}");

        let read = |v: &Value| {
            NaiveDateTime::parse_from_str(v.as_str().unwrap(), "%H:%M:%S %d-%m-%Y").unwrap()
        };
        let ranges: Vec<_> = sent
            .iter()
            .map(|b| (read(&b["startTime"]), read(&b["endTime"])))
            .collect();
        // A daily request leaves out its own first date, so it starts a day
        // earlier.
        let early = Days::new(u64::from(interval == "D"));
        let midnight = |d: NaiveDate| d.and_time(NaiveTime::MIN);
        assert_eq!(ranges[0].0, midnight(start - early));
        let until = ranges[requests - 1].1;
        assert_eq!(until.date(), wednesday());
        assert_eq!(until == midnight(wednesday()), interval == "D");
        for pair in ranges.windows(2) {
            let next = pair[0].1.date() + Days::new(1) - early;
            assert_eq!(pair[1].0, midnight(next), "{interval}");
        }
    }
}

/// web test_a_refused_range_is_an_error_and_not_a_gap. The desktop used to
/// answer the other ranges, so a refused one looked like days without trades.
#[tokio::test]
async fn a_refused_range_is_an_error_and_not_a_gap() {
    let refused = |field: &'static str, reason: &'static str| async move {
        let answered = AtomicUsize::new(0);
        let asked = Asked::of("NSE", "1m", wednesday()).since(day(11, 15));
        let (answer, _) = asked
            .answered(move |_| match answered.fetch_add(1, Ordering::SeqCst) {
                0 => success(vec![usual(wednesday(), "09:15")]),
                _ => Reply::Json(
                    400,
                    json!({"status": "failed", "error": {"field": field, "message": reason}}),
                ),
            })
            .await;
        message(answer)
    };
    assert_eq!(
        refused("timeRange", "Range is too long").await,
        "Firstock did not return 1m candles: Range is too long"
    );
    assert_eq!(
        refused("timeRange", "").await,
        "Firstock did not return 1m candles: no reason was given"
    );
    assert_eq!(
        refused("jKey", "session expired").await,
        "Your Firstock session has expired. Log in to Firstock again."
    );
}

/// web test_a_range_of_closed_days_is_empty_and_not_an_error, whatever HTTP
/// status Firstock gives its database error.
#[tokio::test]
async fn a_range_of_closed_days_is_empty_and_not_an_error() {
    for status in [200, 400, 500] {
        let asked = Asked::of("NSE", "15m", day(12, 27)).since(day(12, 26));
        let (answer, _) = asked
            .answered(move |_| {
                let reason = "(Location40169) the $facet specification must be a non-empty object";
                let error = json!({"field": "internal", "message": reason});
                Reply::Json(status, json!({"status": "failed", "error": error}))
            })
            .await;
        assert_eq!(answer.unwrap(), vec![], "HTTP {status}");
    }
}

/// web test_an_unreadable_reply_is_an_error.
#[tokio::test]
async fn an_unreadable_reply_is_an_error() {
    let mut row = usual(wednesday(), "09:15");
    row["epochTime"] = Value::Null;
    for data in [json!([row]), json!(["09:15"]), json!("no candles")] {
        let asked = Asked::of("NSE", "1m", wednesday());
        let (answer, _) = asked
            .answered(move |_| Reply::Json(200, json!({"status": "success", "data": data})))
            .await;
        assert_eq!(
            message(answer),
            "Firstock sent 1m candles OpenAlgo could not read. Try again in a moment."
        );
    }
}

/// web test_a_day_without_trades_is_left_out,
/// test_a_negative_volume_becomes_zero_and_keeps_its_prices and
/// test_open_interest_is_passed_on.
#[tokio::test]
async fn a_candle_a_chart_would_refuse_never_reaches_it() {
    let quiet = candle_row(day(12, 29), "00:00", [0.0, 0.0, 0.0, 45.4], 0, 0);
    let rows = vec![quiet, usual(wednesday(), "00:00")];
    let asked = Asked::of("NSE", "D", wednesday()).since(day(12, 29));
    assert_eq!(closes(&asked.given(rows).await), [11.0]);

    let rows = vec![candle_row(wednesday(), "15:25", PRICES, -67188, 7)];
    let candles = Asked::of("NSE", "1m", wednesday()).given(rows).await;
    assert_eq!(drawn(&candles), ["15:25 11 0"]);

    let rows = vec![candle_row(
        wednesday(),
        "09:15",
        [10.0, 9.5, 9.8, 11.0],
        5,
        450,
    )];
    let candles = Asked::of("NSE", "5m", wednesday()).given(rows).await;
    let c = candles[0];
    assert_eq!((c.high, c.low, c.oi), (11.0, 9.5, 450));
}

/// web test_a_candle_at_the_close_joins_the_last_one_of_the_day and
/// test_a_candle_at_the_close_never_joins_another_day.
#[tokio::test]
async fn a_candle_at_the_close_joins_the_last_one_of_its_day() {
    let rows = vec![
        candle_row(wednesday(), "15:15", PRICES, 100, 7),
        candle_row(wednesday(), "15:30", [11.0, 13.0, 8.0, 12.0], 51, 9),
    ];
    let candles = Asked::of("NSE", "15m", wednesday()).given(rows).await;
    assert_eq!(drawn(&candles), ["15:15 12 151"]);
    let c = candles[0];
    assert_eq!((c.high, c.low, c.oi), (13.0, 8.0, 9));

    let tuesday = day(12, 29);
    let rows = vec![usual(tuesday, "15:15"), usual(wednesday(), "15:30")];
    let asked = Asked::of("NSE", "15m", wednesday()).since(tuesday);
    assert_eq!(drawn(&asked.given(rows).await), ["15:15 11 5"]);
}

/// web test_a_candle_before_the_open_is_left_out and
/// test_equal_candles_that_do_not_overlap_are_all_kept. A day the calendar has
/// no session for is passed on as received (`fit_to_session`).
#[tokio::test]
async fn candles_before_the_open_go_and_equal_ones_stay() {
    let one_minute = || Asked::of("NSE", "1m", wednesday());
    let rows = vec![usual(wednesday(), "09:14"), usual(wednesday(), "09:15")];
    let candles = one_minute().given(rows).await;
    assert_eq!(drawn(&candles), ["09:15 11 5"]);

    let rows = vec![usual(wednesday(), "15:14"), usual(wednesday(), "15:15")];
    assert_eq!(one_minute().given(rows).await.len(), 2);

    let sunday = day(12, 27);
    let rows = vec![usual(sunday, "08:00"), usual(sunday, "18:00")];
    let candles = Asked::of("NSE", "1m", sunday).given(rows).await;
    assert_eq!(candles.len(), 2);
}

/// web test_muhurat_candles_start_at_the_open_and_come_once.
#[tokio::test]
async fn muhurat_candles_start_at_the_open_and_come_once() {
    let (first, second) = (PRICES, [11.0, 14.0, 10.0, 13.0]);
    let last = [13.0; 4];
    let rows = [
        ("14:15", first, 600),
        ("14:20", first, 0),
        ("14:30", second, 400),
        ("14:35", second, 0),
        ("15:15", last, 300),
        ("15:20", last, 0),
        ("15:30", last, 0),
    ]
    .map(|(clock, prices, volume)| candle_row(muhurat(), clock, prices, volume, 0));
    let asked = Asked::of("NSE", "15m", muhurat());
    assert_eq!(
        drawn(&asked.given(rows.to_vec()).await),
        ["14:20 11 600", "14:30 13 400", "15:15 13 300"]
    );
}

/// web test_todays_daily_candle_comes_from_the_quote_once_the_market_opens,
/// test_no_daily_candle_is_made_up_on_a_closed_day and
/// test_todays_own_candle_is_not_replaced_by_the_quote.
#[tokio::test]
async fn todays_daily_candle_comes_from_the_quote_once_the_market_opens() {
    let tuesday = day(12, 29);
    for (now, expected) in [("11:00", vec![11.0, 24.0]), ("09:00", vec![11.0])] {
        let asked = Asked::of("NSE", "D", wednesday()).since(tuesday);
        let candles = asked
            .at(time(wednesday(), now))
            .given(vec![usual(tuesday, "00:00")])
            .await;
        assert_eq!(closes(&candles), expected, "at {now}");
        let dates: Vec<_> = candles.iter().map(|c| ist_day(c.timestamp)).collect();
        assert_eq!(dates[0], Some(tuesday));
        assert!(dates.len() < 2 || dates[1] == Some(wednesday()));
    }

    let sunday = day(12, 27);
    let closed = Asked::of("NSE", "D", sunday).at(time(sunday, "11:00"));
    assert_eq!(closed.given(vec![]).await, vec![]);

    let own = Asked::of("NSE", "D", wednesday()).at(time(wednesday(), "15:45"));
    let candles = own.given(vec![usual(wednesday(), "00:00")]).await;
    assert_eq!(closes(&candles), [11.0]);
}

/// web test_an_unusable_quote_leaves_today_out; a day that is not asked for
/// gets no candle either.
#[tokio::test]
async fn an_unusable_quote_leaves_today_out() {
    let now = time(wednesday(), "11:00");
    for unusable in [
        json!({}),
        json!({"dayOpenPrice": "0", "lastTradedPrice": "24"}),
    ] {
        let mut asked = Asked::of("NSE", "D", wednesday()).at(now);
        asked.quote = unusable;
        assert_eq!(asked.given(vec![]).await, vec![]);
    }
    let yesterday = Asked::of("NSE", "D", day(12, 29)).at(now);
    assert_eq!(yesterday.given(vec![]).await, vec![]);
}

/// web test_an_interval_firstock_does_not_have_is_refused.
#[tokio::test]
async fn an_interval_firstock_does_not_have_is_refused() {
    let (answer, sent) = Asked::of("NSE", "4h", wednesday())
        .answered(|_| success(vec![]))
        .await;
    assert_eq!(
        message(answer),
        "Firstock has no 4h candles. Use one of: 1s, 5s, 15s, 30s, 1m, 2m, 3m, 5m, 10m, 15m, \
         30m, 1h, 2h, 3h, D."
    );
    assert!(sent.is_empty());
}

/// web test_daily_volume_is_in_units_on_every_exchange,
/// test_todays_volume_from_the_quote_is_not_multiplied_by_the_lot and
/// test_daily_candles_are_refused_when_the_lot_size_is_unknown.
#[tokio::test]
async fn daily_volume_is_in_units_on_every_exchange() {
    let daily = |exchange, lot_size| {
        let mut asked = Asked::of(exchange, "D", wednesday());
        asked.lot_size = lot_size;
        asked
    };
    for (exchange, volume) in [("NFO", 325), ("BFO", 5), ("NSE", 5)] {
        let rows = vec![usual(wednesday(), "00:00")];
        let candles = daily(exchange, 65).given(rows).await;
        assert_eq!(candles[0].volume, volume, "{exchange}");
    }

    let open = daily("NFO", 65).at(time(wednesday(), "11:00"));
    assert_eq!(open.given(vec![]).await[0].volume, 900);

    let (answer, sent) = daily("NFO", 0).answered(|_| success(vec![])).await;
    assert!(message(answer).contains("lot size"));
    assert!(sent.is_empty());
}

/// web test_contract_candles_are_built_from_minutes_with_the_last_open_interest
/// and test_shares_use_the_interval_firstock_has.
#[tokio::test]
async fn contract_candles_are_built_from_minutes_with_the_last_open_interest() {
    let minutes: Vec<Value> = (0..7)
        .map(|n| {
            let x = f64::from(n);
            let prices = [10.0 + x, 20.0 + x, 5.0 - x / 2.0, 11.0 + x];
            let oi = 100 + i64::from(n);
            candle_row(wednesday(), &format!("09:{}", 15 + n), prices, 2, oi)
        })
        .collect();
    for exchange in ["NFO", "BFO"] {
        let rows = minutes.clone();
        let (answer, sent) = Asked::of(exchange, "5m", wednesday())
            .answered(move |_| success(rows.clone()))
            .await;
        assert_eq!(sent.len(), 1);
        assert_eq!(sent[0]["interval"], "1mi", "{exchange}");
        let candles = answer.unwrap();
        assert_eq!(drawn(&candles), ["09:15 15 10", "09:20 17 4"]);
        let shape = |c: &Candle| (c.open, c.high, c.low, c.oi);
        assert_eq!(shape(&candles[0]), (10.0, 24.0, 3.0, 104));
        assert_eq!(shape(&candles[1]), (15.0, 26.0, 2.0, 106));
    }
    let shares = Asked::of("NSE", "5m", wednesday());
    let (_, sent) = shares.answered(|_| success(vec![])).await;
    assert_eq!(sent[0]["interval"], "5mi");
}

/// web test_a_new_day_starts_a_new_contract_candle and
/// test_contract_candles_count_from_the_muhurat_open.
#[tokio::test]
async fn contract_candles_count_from_each_days_open() {
    let tuesday = day(12, 29);
    let rows = vec![usual(tuesday, "15:29"), usual(wednesday(), "09:15")];
    let asked = Asked::of("NFO", "3h", wednesday()).since(tuesday);
    assert_eq!(times(&asked.given(rows).await), ["15:15", "09:15"]);

    let rows = ["14:20", "14:34", "14:35"].map(|clock| usual(muhurat(), clock));
    let asked = Asked::of("NFO", "15m", muhurat());
    assert_eq!(times(&asked.given(rows.to_vec()).await), ["14:20", "14:35"]);

    // A day without a session counts from its first minute.
    let sunday = day(12, 27);
    let rows = ["10:02", "10:06", "10:07"].map(|clock| usual(sunday, clock));
    let asked = Asked::of("NFO", "5m", sunday);
    assert_eq!(times(&asked.given(rows.to_vec()).await), ["10:02", "10:07"]);
}

/// Desktop: a calendar that cannot be read costs a chart its session, not its
/// candles, and no daily candle is made for a day it cannot vouch for.
#[tokio::test]
async fn an_unreadable_calendar_keeps_the_candles_as_sent() {
    let fake = Fake::start(|_, _| success(vec![usual(wednesday(), "09:10")])).await;
    let b = fake.broker(vec![master_row("NSE", "SYM", "SYM-EQ", "1")]);
    let unreadable: SessionReader = Arc::new(|_| Err(AppError::Internal("locked".into())));
    let mut req = HistoryRequest {
        key: QuoteKey::new("NSE", "SYM"),
        interval: "1m".into(),
        start: wednesday(),
        end: wednesday(),
    };
    let now = time(wednesday(), "11:00");
    let candles = history_at(&b, &auth(), &req, unreadable.clone(), now).await;
    assert_eq!(drawn(&candles.unwrap()), ["09:10 11 5"]);

    req.interval = "D".into();
    let candles = history_at(&b, &auth(), &req, unreadable.clone(), now).await;
    assert_eq!(candles.unwrap().len(), 1);
    assert_eq!(fake.sent("getQuote").len(), 0);

    // The seconds requests follow the sessions: without them, an error.
    req.interval = "1s".into();
    assert!(history_at(&b, &auth(), &req, unreadable, now)
        .await
        .is_err());
}

/// Firstock allows three history requests a second.
#[test]
fn history_requests_are_spaced_out() {
    let b = FirstockBroker::new(crate::brokers::common::symbols::SymbolResolver::new());
    let spacing = b.history_pacer.interval();
    assert!(spacing.as_millis() * 3 > 1000, "{spacing:?}");
}
