use super::*;
use crate::brokers::nubra::NubraBroker;
use tokio::time::Instant;

fn day(month: u32, day: u32) -> NaiveDate {
    NaiveDate::from_ymd_opt(2026, month, day).unwrap()
}

fn midnight(day: NaiveDate) -> DateTime<Utc> {
    day.and_time(NaiveTime::MIN).and_utc()
}

/// Web test_windows_join_without_a_gap_and_cover_the_last_day.
#[test]
fn windows_join_without_a_gap_and_cover_the_last_day() {
    let now = midnight(day(12, 24));
    let windows = split_days("1m", day(6, 1), day(9, 30), now);
    assert_eq!(windows.len(), 3);
    assert_eq!(windows[0].0, midnight(day(6, 1)));
    assert_eq!(windows[2].1, midnight(day(10, 1)));
    assert!(windows.windows(2).all(|w| w[0].1 == w[1].0));

    let requests = |interval| split_days(interval, day(1, 1), day(12, 24), now).len();
    let counts = ["1m", "2m", "3m", "5m", "15m", "30m", "1h", "D", "W", "M"].map(requests);
    assert_eq!(counts, [6, 6, 6, 2, 1, 1, 1, 1, 1, 1]);
}

/// Web test_a_future_range_asks_for_nothing.
#[test]
fn a_future_range_asks_for_nothing() {
    let now = midnight(day(12, 24));
    assert_eq!(split_days("1m", day(12, 29), day(12, 29), now), []);
    let session = (now.timestamp() + 60, now.timestamp() + 7200);
    assert_eq!(session_hours(session, now), []);
}

/// The web sends 25 requests at once and more at one a second. Here a history
/// leaves 5 requests of a minute for the open interest of quotes, and once it
/// is long 15 for the other charts, which then wait for nothing.
#[tokio::test(start_paused = true)]
async fn a_long_history_leaves_room_for_other_charts_and_for_quotes() {
    let b = std::sync::Arc::new(NubraBroker::new(Default::default()));
    let start = Instant::now();
    let long = tokio::spawn({
        let b = b.clone();
        async move {
            for sent in 0..100 {
                turn(&b.history_budget, sent).await.unwrap();
            }
        }
    });
    for second in [10, 25, 40] {
        tokio::time::sleep_until(start + std::time::Duration::from_secs(second)).await;
        let asked = Instant::now();
        for sent in 0..3 {
            turn(&b.history_budget, sent).await.unwrap();
        }
        assert_eq!(asked.elapsed(), std::time::Duration::ZERO, "at {second} s");
    }
    assert_eq!(b.history_budget.recent(), 54);
    // One more chart, and quotes still find a request at once.
    turn(&b.history_budget, 0).await.unwrap();
    b.history_budget.acquire(Instant::now()).await.unwrap();
    long.await.unwrap();
    assert!(start.elapsed() < std::time::Duration::from_secs(190));
}

/// The open interest of a future counts towards the same minute, and a quote
/// is answered without it rather than kept waiting.
#[tokio::test(start_paused = true)]
async fn a_minute_with_no_request_left_refuses_and_never_waits_for_open_interest() {
    let b = NubraBroker::new(Default::default());
    for _ in 0..60 {
        b.history_budget.acquire(Instant::now()).await.unwrap();
    }
    let start = Instant::now();
    assert!(b.history_budget.acquire(Instant::now()).await.is_err());
    assert_eq!(start.elapsed(), std::time::Duration::ZERO);
    // A chart waits for the minute to pass.
    turn(&b.history_budget, 0).await.unwrap();
    assert_eq!(start.elapsed(), std::time::Duration::from_secs(60));
}
