use super::*;

fn d(y: i32, m: u32, day: u32) -> NaiveDate {
    NaiveDate::from_ymd_opt(y, m, day).unwrap()
}

const TODAY: (i32, u32, u32) = (2026, 12, 22);

fn asked(exchange: &str, resolution: &str, days: i64, start: NaiveDate) -> Requests {
    let today = d(TODAY.0, TODAY.1, TODAY.2);
    requests(exchange, resolution, days, (start, today), today)
}

/// Ten years of daily candles, the first load of the AmiBroker plugin
/// (web test_ten_years_of_daily_data_takes_ten_requests, one request more
/// for the cuts at the plan's edge): the last five years first, then the
/// older ones, each day once.
#[test]
fn ten_years_of_daily_candles_ask_for_the_served_years_first() {
    let r = asked("NSE", "1D", 366, d(2016, 12, 24));
    assert_eq!(r.served.len(), 5);
    assert_eq!(r.served[0], (d(2021, 12, 23), d(2022, 12, 23)));
    assert_eq!(r.served[4].1, d(2026, 12, 22));
    assert_eq!(r.older.len(), 6);
    assert_eq!(r.older[0], (d(2021, 1, 1), d(2021, 12, 22)));
    assert_eq!(r.older[1].1, d(2020, 12, 31));
    assert_eq!(r.older[5].0, d(2016, 12, 24));
    let mut all: Vec<_> = r.older.iter().rev().chain(&r.served).copied().collect();
    all.sort();
    for pair in all.windows(2) {
        assert_eq!(pair[0].1 + Days::new(1), pair[1].0, "no gap, no overlap");
    }
}

#[test]
fn a_range_inside_the_plan_has_no_older_part() {
    let r = asked("NFO", "5", 60, d(2026, 9, 1));
    assert_eq!(r.served[0], (d(2026, 9, 1), d(2026, 10, 30)));
    assert_eq!(r.served.len(), 2);
    assert!(r.older.is_empty());
}

#[test]
fn intraday_candles_are_cut_a_year_back_and_at_the_first_day_fyers_has() {
    let r = asked("NSE", "5", 60, d(2010, 1, 1));
    assert_eq!(r.served[0].0, d(2025, 12, 23));
    assert_eq!(r.older[0].1, d(2025, 12, 22));
    assert_eq!(r.older.last().unwrap().0, d(2017, 12, 4));
    let bse = asked("BSE", "5", 60, d(2010, 1, 1));
    assert_eq!(bse.older.last().unwrap().0, d(2019, 5, 28));
    // The page names no first day for MCX: asked for as given.
    let mcx = asked("MCX", "1D", 366, d(2010, 1, 1));
    assert_eq!(mcx.older.last().unwrap().0, d(2010, 1, 1));
}

/// A range that ends before Fyers has any candles asks for nothing; one
/// older than the plan's years is all `older`; seconds are not cut.
#[test]
fn ranges_outside_the_plan_and_seconds() {
    let today = d(2026, 12, 22);
    let range = |from, to| requests("NSE", "5", 60, (from, to), today);
    let before = range(d(2016, 1, 1), d(2017, 1, 1));
    assert!(before.served.is_empty() && before.older.is_empty());
    let old = range(d(2024, 1, 1), d(2024, 2, 1));
    assert!(old.served.is_empty());
    assert_eq!(old.older, [(d(2024, 1, 1), d(2024, 2, 1))]);
    let seconds = asked("NSE", "5S", 25, d(2026, 11, 22));
    assert_eq!(seconds.served.len(), 2);
    assert!(seconds.older.is_empty());
}
