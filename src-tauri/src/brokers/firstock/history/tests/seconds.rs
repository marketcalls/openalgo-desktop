//! Seconds candles: request windows, the two-day limit and failures (web
//! `test/test_firstock_seconds_history.py`).

use super::*;

fn tuesday() -> NaiveDate {
    day(12, 29)
}

fn too_old() -> Reply {
    let reason = "Seconds-level intervals are only available for the last 2 market days \
                  (28-12-2026 to 29-12-2026)";
    let error = json!({"field": "startTime", "message": reason});
    Reply::Json(
        400,
        json!({"status": "failed", "code": "400", "name": "BAD_REQUEST", "error": error}),
    )
}

fn failure(field: &str, reason: &str) -> Reply {
    let error = json!({"field": field, "message": reason});
    Reply::Json(400, json!({"status": "failed", "error": error}))
}

/// Answers like Firstock: refuses a day before 28 December and a request over
/// the 1000 candle cap.
fn firstock(body: &Value) -> Reply {
    let at = |k: &str| {
        let text = body[k].as_str().unwrap();
        NaiveDateTime::parse_from_str(text, "%H:%M:%S %d-%m-%Y")
            .unwrap()
            .and_local_timezone(ist_offset())
            .unwrap()
    };
    let (start, end) = (at("startTime"), at("endTime"));
    if start.date_naive() < day(12, 28) {
        return too_old();
    }
    let api = body["interval"].as_str().unwrap();
    let step: i64 = api.trim_end_matches('s').parse().unwrap();
    let count = ((end - start).num_seconds() + step) / step;
    if count > 1000 {
        return failure("timeRange", "too many");
    }
    let row = |n: i64| {
        json!({"time": "", "epochTime": start.timestamp() + n * step, "open": 10, "high": 12,
            "low": 9, "close": 11, "volume": 5, "oi": 7})
    };
    success((0..count).map(row).collect())
}

/// Seconds candles at 18:00 on Tuesday.
fn asked(interval: &'static str, start: NaiveDate, end: NaiveDate) -> Asked {
    let asked = Asked::of("NSE", interval, end).since(start);
    asked.at(time(tuesday(), "18:00"))
}

fn window(sent: &Value) -> (&str, &str) {
    let text = |k: &str| sent[k].as_str().unwrap();
    (text("startTime"), text("endTime"))
}

/// web test_a_full_nse_day_of_1s_is_22500_candles_in_23_requests and
/// test_longer_seconds_intervals_need_fewer_requests.
#[tokio::test]
async fn a_full_nse_day_of_1s_is_22500_candles_in_23_requests() {
    let (answer, sent) = asked("1s", tuesday(), tuesday()).answered(firstock).await;
    let candles = answer.unwrap();
    assert_eq!((candles.len(), sent.len()), (22500, 23));
    assert_eq!(sent[0]["interval"], "1s");
    assert_eq!(
        window(&sent[0]),
        ("09:15:00 29-12-2026", "09:31:39 29-12-2026")
    );
    assert_eq!(window(&sent[22]).1, "15:29:59 29-12-2026");
    assert_eq!(candles[0].timestamp, 1_798_515_900);
    assert_eq!((candles[0].volume, candles[0].oi), (5, 7));
    let step = |w: &[Candle]| w[1].timestamp - w[0].timestamp;
    assert!(candles.windows(2).all(|w| step(w) == 1));

    for (interval, candles, calls) in [("5s", 4500, 5), ("15s", 1500, 2), ("30s", 750, 1)] {
        let (answer, sent) = asked(interval, tuesday(), tuesday())
            .answered(firstock)
            .await;
        assert_eq!((answer.unwrap().len(), sent.len()), (candles, calls));
    }
}

/// web test_the_walk_back_stops_at_the_day_firstock_calls_too_old and
/// test_dates_older_than_firstock_keeps_give_an_empty_frame: Tuesday, Monday,
/// then Friday refused; the weekend is never asked for.
#[tokio::test]
async fn the_walk_back_stops_at_the_day_firstock_calls_too_old() {
    let (answer, sent) = asked("30s", day(1, 1), tuesday()).answered(firstock).await;
    let candles = answer.unwrap();
    assert_eq!(candles.len(), 1500);
    assert!(candles.windows(2).all(|w| w[0].timestamp < w[1].timestamp));
    let days: Vec<&str> = sent.iter().map(|b| &window(b).0[9..]).collect();
    assert_eq!(days, ["29-12-2026", "28-12-2026", "25-12-2026"]);

    let (answer, sent) = asked("1s", day(12, 1), day(12, 2)).answered(firstock).await;
    assert_eq!((answer.unwrap(), sent.len()), (vec![], 1));
}

/// web test_nothing_is_asked_for_after_the_current_second and
/// test_nothing_is_asked_for_before_the_open.
#[tokio::test]
async fn nothing_is_asked_for_outside_the_session_so_far() {
    let asked = |now| {
        let asked = Asked::of("NSE", "1s", NaiveDate::from_ymd_opt(2027, 1, 5).unwrap());
        asked.since(tuesday()).at(time(tuesday(), now))
    };
    let (_, sent) = asked("09:20").answered(firstock).await;
    let windows: Vec<_> = sent.iter().map(window).collect();
    assert_eq!(windows, [("09:15:00 29-12-2026", "09:19:59 29-12-2026")]);

    let (answer, sent) = asked("08:00").answered(firstock).await;
    assert_eq!((answer.unwrap(), sent.len()), (vec![], 0));
}

/// web test_a_failed_window_is_an_error_and_not_a_day_with_a_hole and
/// test_get_history_reports_a_seconds_failure.
#[tokio::test]
async fn a_failed_window_is_an_error_and_not_a_day_with_a_hole() {
    let answered = AtomicUsize::new(0);
    let (answer, sent) = asked("1s", tuesday(), tuesday())
        .answered(move |body| match answered.fetch_add(1, Ordering::SeqCst) {
            1 => failure("x", "Try later"),
            _ => firstock(body),
        })
        .await;
    assert_eq!(
        message(answer),
        "Firstock did not return 1s candles: Try later"
    );
    assert_eq!(sent.len(), 2);
}

/// web test_an_unreadable_candle_is_an_error; a volume below zero is 0.
#[tokio::test]
async fn an_unreadable_candle_is_an_error() {
    let row = |open: Value, volume: i64| {
        json!({"epochTime": 1_798_515_900, "open": open, "high": 12, "low": 9, "close": 11,
            "volume": volume})
    };
    let with = |row: Value| {
        asked("30s", tuesday(), tuesday()).answered(move |_| success(vec![row.clone()]))
    };
    let (answer, _) = with(row(Value::Null, 5)).await;
    assert!(message(answer).contains("could not read"));
    let (answer, _) = with(row(json!("10.5"), -4)).await;
    let c = answer.unwrap()[0];
    assert_eq!((c.open, c.volume, c.oi), (10.5, 0, 0));
}

/// web test_an_index_is_asked_for_on_its_cash_exchange.
#[tokio::test]
async fn an_index_is_asked_for_on_its_cash_exchange() {
    let index = Asked::of("NSE_INDEX", "30s", tuesday()).at(time(tuesday(), "18:00"));
    let (answer, sent) = index
        .answered(|_| Reply::Json(200, json!({"status": "success", "data": null})))
        .await;
    assert_eq!(answer.unwrap(), vec![]);
    assert_eq!(sent[0]["exchange"], "NSE");
    assert_eq!(sent[0]["tradingSymbol"], "SYM-EQ");
}
