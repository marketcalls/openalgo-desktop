use super::*;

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
