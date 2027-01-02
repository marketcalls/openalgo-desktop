//! The web's `TestCron` and `TestWords` of
//! `test/test_agent_routine_schedules.py`, and the schedules of
//! `test/test_agent_routines.py`.

use super::{checked, cron, from_ist, ist, parsed, Schedule, TEXT_CHARS};
use chrono::{DateTime, Duration, NaiveDate, NaiveDateTime, TimeZone, Utc};
use serde_json::{json, Value};

const MARKET_MINUTES: &str = "every minute from 9:15 to 15:30 on trading days";

/// Monday 7 December 2026, 10:00 IST.
fn now() -> DateTime<Utc> {
    Utc.with_ymd_and_hms(2026, 12, 7, 4, 30, 0).unwrap()
}

fn at(text: &str) -> DateTime<Utc> {
    from_ist(NaiveDateTime::parse_from_str(text, "%Y-%m-%d %H:%M").unwrap())
}

fn day(text: &str) -> NaiveDate {
    text.parse().unwrap()
}

fn open_every_day(_: NaiveDate) -> bool {
    true
}

fn read(raw: impl Into<Value>) -> Schedule {
    let raw = raw.into();
    parsed(&raw, now()).unwrap_or_else(|why| panic!("{}: {}", raw, why))
}

fn refusal(raw: impl Into<Value>) -> String {
    let raw = raw.into();
    parsed(&raw, now()).expect_err(&raw.to_string())
}

/// The next times of a schedule, as the clock in India shows them.
fn next(schedule: &Schedule, count: usize) -> Vec<String> {
    schedule
        .upcoming(now(), &open_every_day, count)
        .into_iter()
        .map(|time| ist(time).format("%Y-%m-%d %H:%M").to_string())
        .collect()
}

#[test]
fn names_ranges_steps_and_both_sundays_are_read() {
    let rule = cron::parse("*/15 9-15 * * mon-fri").unwrap();
    assert_eq!(rule.text, "*/15 9-15 * * MON-FRI");
    assert!(rule.minutes.iter().eq(&[0, 15, 30, 45]));
    assert!(rule.hours.iter().copied().eq(9..=15));
    assert!(rule.weekdays.iter().copied().eq(1..=5));
    let sunday = |line| cron::parse(line).unwrap().weekdays;
    assert_eq!(sunday("0 9 * * 0"), sunday("0 9 * * 7"));
    let months = cron::parse("0 9 * JAN,dec *").unwrap().months;
    assert!(months.iter().eq(&[1, 12]));
}

#[test]
fn a_restricted_day_and_weekday_run_on_either_as_in_a_crontab() {
    let either = cron::parse("0 9 1 * MON").unwrap();
    let only_the_first = cron::parse("0 9 1 * *").unwrap();
    let (first, monday) = (day("2026-12-01"), day("2026-12-07"));
    assert!(either.runs_on(first) && either.runs_on(monday));
    assert!(only_the_first.runs_on(first) && !only_the_first.runs_on(monday));
}

#[test]
fn a_cron_line_that_cannot_be_one_says_why() {
    for (line, says) in [
        ("0 8 * *", "five fields"),
        ("0 8 * * * *", "five fields"),
        ("60 8 * * *", "minute of a cron line is 0 to 59, so 60"),
        ("0 8 * 0 *", "month of a cron line is 1 to 12, so 0 is"),
        ("0 8 W * *", "not a day of the month"),
        ("0 8 L-2 * *", "not a day of the month"),
        ("0 8 * * L", "not a weekday"),
        ("0 8 * * MOX", "MOX is not a weekday"),
        ("*/0 8 * * *", "at least 1"),
        ("0 8 * * FRI-MON", "low to high"),
        ("0 8, * * *", "is not a hour"),
    ] {
        let why = refusal(line);
        assert!(why.contains(says), "{}: {}", line, why);
    }
}

#[test]
fn a_leap_day_is_kept_and_its_next_time_found_years_ahead() {
    let leap_day = read("0 9 29 2 *");
    assert_eq!(next(&leap_day, 2), ["2028-02-29 09:00", "2032-02-29 09:00"]);
}

#[test]
fn l_is_the_last_day_of_each_month_however_long() {
    assert_eq!(
        next(&read("0 9 L * *"), 3),
        ["2026-12-31 09:00", "2027-01-31 09:00", "2027-02-28 09:00"]
    );
    assert_eq!(
        next(&read("0 9 L FEB *"), 2),
        ["2027-02-28 09:00", "2028-02-29 09:00"]
    );
    assert_eq!(cron::parse("0 9 1,l * *").unwrap().text, "0 9 1,L * *");
}

#[test]
fn a_date_no_month_has_is_told_from_one_another_field_lets_run() {
    for line in [
        "0 9 31 2 *",
        "0 9 30 2 *",
        "0 9 31 4,6,9,11 *",
        "0 9 30 2 */2",
    ] {
        assert!(!read(line).has_dates(), "{}", line);
    }
    for line in ["0 9 31 2 MON", "0 9 31 */2 *", "0 9 30 2 MON,FRI"] {
        let schedule = read(line);
        assert!(schedule.has_dates(), "{}", line);
        assert_eq!(next(&schedule, 1).len(), 1, "{}", line);
    }
}

#[test]
fn a_line_is_said_plainly_only_when_its_fields_allow_it() {
    for (line, words) in [
        ("0 9 * * *", "Every day at 09:00 IST"),
        ("0 9 1-31 * MON", "Every day at 09:00 IST"),
        ("0 9 * * */2", "Tue, Thu, Sat, Sun at 09:00 IST"),
        (
            "30 */6 * * *",
            "Every day at 00:30, 06:30, 12:30 and 18:30 IST",
        ),
        (
            "5-50/15 9-15 * * MON-FRI",
            "Every 15 minutes from 09:05 to 15:50 IST, weekdays",
        ),
        ("0 9 1,15 * *", "Monthly on day 1 and 15 at 09:00 IST"),
        ("0 9 L * *", "Monthly on the last day at 09:00 IST"),
        (
            "0 9 1,L * *",
            "Monthly on day 1 and the last day at 09:00 IST",
        ),
        ("30 15 15 3 *", "Yearly on 15 Mar at 15:30 IST"),
        ("0 9 L FEB *", "Yearly on the last day of Feb at 09:00 IST"),
        ("0 9 30,L 2 *", "Yearly on the last day of Feb at 09:00 IST"),
        ("0 9 29,30 2 *", "Yearly on 29 Feb at 09:00 IST"),
        ("0 9 1 1,7 *", "Cron 0 9 1 1,7 *, in IST"),
        ("0 9 L * MON", "Cron 0 9 L * MON, in IST"),
        ("0 9 */2 * *", "Cron 0 9 */2 * *, in IST"),
        ("0 9 * */2 *", "Cron 0 9 * */2 *, in IST"),
        ("0 9 1 * */2", "Cron 0 9 1 * */2, in IST"),
        ("0 9 1 * MON", "Cron 0 9 1 * MON, in IST"),
        ("0 */2 * * *", "Cron 0 */2 * * *, in IST"),
        ("*/15 */2 * * *", "Cron */15 */2 * * *, in IST"),
        ("*/25 9-10 * * *", "Cron */25 9-10 * * *, in IST"),
    ] {
        assert_eq!(read(line).describe(), words);
    }
}

#[test]
fn a_date_on_trading_days_says_it_is_skipped_when_the_market_is_closed() {
    for (line, words) in [
        (
            "0 15 L * *",
            "Monthly on the last day at 15:00 IST, skipped when the market is closed that day",
        ),
        (
            "30 15 15 3 *",
            "Yearly on 15 Mar at 15:30 IST, skipped when the market is closed that day",
        ),
        ("0 9 * * MON-FRI", "Weekdays at 09:00 IST, on trading days"),
    ] {
        let schedule = read(json!({"text": line, "trading_days": true}));
        assert_eq!(schedule.describe(), words);
    }
}

#[test]
fn a_phrase_or_cron_line_is_kept_said_and_timed() {
    for (text, words, first) in [
        (
            "every 15m",
            "Every 15 minutes, all day, every day",
            "2026-12-07 10:15",
        ),
        (
            "every 2h",
            "Every 2 hours, all day, every day",
            "2026-12-07 12:00",
        ),
        (
            MARKET_MINUTES,
            "Every minute from 09:15 to 15:30 IST, on trading days",
            "2026-12-07 10:01",
        ),
        (
            "0 8 * * MON-FRI",
            "Weekdays at 08:00 IST",
            "2026-12-08 08:00",
        ),
        (
            "weekdays at 9:15",
            "Weekdays at 09:15 IST",
            "2026-12-08 09:15",
        ),
        ("every monday 9am", "Mon at 09:00 IST", "2026-12-14 09:00"),
        ("daily at 7am", "Every day at 07:00 IST", "2026-12-08 07:00"),
        (
            "monday, wednesday at 9am",
            "Mon, Wed at 09:00 IST",
            "2026-12-09 09:00",
        ),
        (
            "in 30m",
            "Once, at 10:30 IST on Mon 7 Dec 2026",
            "2026-12-07 10:30",
        ),
        (
            "2026-12-15 09:15",
            "Once, at 09:15 IST on Tue 15 Dec 2026",
            "2026-12-15 09:15",
        ),
        (
            "2026-12-15T03:45Z",
            "Once, at 09:15 IST on Tue 15 Dec 2026",
            "2026-12-15 09:15",
        ),
        (
            "2026-12-15T09:14:30.5+05:30",
            "Once, at 09:15 IST on Tue 15 Dec 2026",
            "2026-12-15 09:15",
        ),
        (
            "tomorrow at 9:15",
            "Once, at 09:15 IST on Tue 8 Dec 2026",
            "2026-12-08 09:15",
        ),
        (
            "*/15 9-15 * * MON-FRI",
            "Every 15 minutes from 09:00 to 15:45 IST, weekdays",
            "2026-12-07 10:15",
        ),
        (
            "0 9,17 * * 1-5",
            "Weekdays at 09:00 and 17:00 IST",
            "2026-12-07 17:00",
        ),
        (
            "30 8 1 * *",
            "Monthly on day 1 at 08:30 IST",
            "2027-01-01 08:30",
        ),
        (
            "every 5 minutes from 9:15am to 3:30pm mon-fri, 3 times",
            "Every 5 minutes from 09:15 to 15:30 IST, weekdays, stops after 3 runs",
            "2026-12-07 10:05",
        ),
        (
            "every friday to monday at noon",
            "Mon, Fri, Sat, Sun at 12:00 IST",
            "2026-12-07 12:00",
        ),
        ("at 18:00.", "Every day at 18:00 IST", "2026-12-07 18:00"),
    ] {
        let schedule = read(text);
        assert_eq!(schedule.describe(), words, "{}", text);
        assert_eq!(next(&schedule, 1), [first], "{}", text);
        let kept = schedule.to_json();
        assert_eq!(checked(kept.as_object().unwrap()).unwrap(), schedule);
        let read_back: Schedule = serde_json::from_value(kept).unwrap();
        assert_eq!(read_back, schedule);
    }
}

#[test]
fn words_it_cannot_read_are_refused_with_what_it_reads() {
    for text in [
        "banana",
        "9:15",
        "every day",
        "every 2 days",
        "",
        "2026-02-30 09:15",
        "in 99999999999999999999m",
        "in 999999999999m",
        "every day at 25:00",
    ] {
        let why = refusal(text);
        let (words, line) = (why.find("every 15m"), why.find("0 8 * * MON-FRI"));
        assert!(words.is_some() && words < line, "{}: {}", text, why);
    }
}

#[test]
fn a_typed_schedule_takes_the_page_s_switches() {
    let schedule = read(json!({"text": "weekdays at 9:15", "trading_days": true, "repeat": 4}));
    assert_eq!(schedule.to_json()["kind"], "daily");
    assert_eq!((schedule.trading_days, schedule.repeat), (true, 4));
}

#[test]
fn a_schedule_that_cannot_be_one_says_why() {
    let interval = |with: Value| {
        let mut raw = json!({"kind": "interval", "at": "09:15", "until": "15:30",
            "every_minutes": 5});
        let fields = raw.as_object_mut().unwrap();
        fields.extend(with.as_object().unwrap().clone());
        raw
    };
    for (raw, says) in [
        (json!({"text": "every 15m", "kind": "interval"}), "not both"),
        (
            json!({"text": "every 15m", "trading_days": "yes"}),
            "true or false",
        ),
        (json!({"text": "every 15m", "repeat": "4"}), "how many runs"),
        (json!({"text": "every 15m", "repeat": 1001}), "1 to 1000"),
        (json!("in 30m, 3 times"), "runs once"),
        (
            json!(format!("every 15m {}", "x".repeat(TEXT_CHARS))),
            "at most",
        ),
        (json!(15), "not a schedule"),
        (json!({"kind": "hourly"}), "once, daily, interval or cron"),
        (json!({"kind": "cron"}), "needs its line"),
        (
            json!({"kind": "once", "at": "tomorrow"}),
            "YYYY-MM-DD HH:MM",
        ),
        (
            json!({"kind": "once", "at": "2026-02-30 09:15"}),
            "not a day",
        ),
        (json!({"kind": "daily", "at": "24:00"}), "at is a time"),
        (
            json!({"kind": "daily", "at": "09:15", "days": ""}),
            "at least one day",
        ),
        (
            json!({"kind": "daily", "at": "09:15", "days": "18"}),
            "1 for Monday",
        ),
        (interval(json!({"every_minutes": 0})), "every 1 to 720"),
        (interval(json!({"every_minutes": 721})), "every 1 to 720"),
        (interval(json!({"every_minutes": 2.5})), "every 1 to 720"),
        (interval(json!({"until": "09:15"})), "later in the day"),
    ] {
        let why = refusal(raw.clone());
        assert!(why.contains(says), "{}: {}", raw, why);
    }
}

#[test]
fn the_busiest_day_and_the_shortest_gap_count_a_day_s_times() {
    for (text, runs, gap) in [
        (MARKET_MINUTES, 376, Some(1)),
        ("every 15m", 96, Some(15)),
        ("0 8 * * MON-FRI", 1, None),
        ("0 9,17 * * 1-5", 2, Some(480)),
        ("30 8 1 * *", 1, None),
        ("in 30m", 1, None),
        ("every 12h from 9:00 to 15:00", 1, None),
    ] {
        let schedule = read(text);
        assert_eq!(schedule.busiest_day(), runs, "{}", text);
        assert_eq!(schedule.shortest_gap_minutes(), gap, "{}", text);
    }
}

/// The newest time since something, and nothing that had passed by then.
#[test]
fn the_latest_due_time_is_the_newest_since_it_was_looked_for() {
    let minutes = read(MARKET_MINUTES);
    let holiday = day("2026-12-07");
    let open = |day: NaiveDate| day != holiday && day.to_string() != "2026-12-05";
    let due = |schedule: &Schedule, since: &str| {
        let found = schedule.latest_due(now(), at(since), &open);
        found.map(|time| ist(time).format("%Y-%m-%d %H:%M").to_string())
    };
    assert_eq!(
        minutes.latest_due(now(), at("2026-12-07 09:00"), &open_every_day),
        Some(now())
    );
    // A Monday and a Saturday on which the market is closed.
    assert_eq!(
        due(&minutes, "2026-12-04 09:00").as_deref(),
        Some("2026-12-06 15:30")
    );
    let morning = read("weekdays at 9:15");
    assert_eq!(
        due(&morning, "2026-12-01 00:00").as_deref(),
        Some("2026-12-07 09:15")
    );
    assert_eq!(due(&morning, "2026-12-07 09:15"), None, "it has run");
    // A repeating one looks back a week and a day; a single time is found.
    let monthly = read("0 9 1 11 *");
    assert_eq!(due(&monthly, "2026-10-01 00:00"), None);
    let once = read("2026-11-01 09:00");
    assert_eq!(
        due(&once, "2026-10-01 00:00").as_deref(),
        Some("2026-11-01 09:00")
    );
    assert_eq!(due(&once, "2026-11-01 09:00"), None);
    assert!(once.has_passed(now()) && !once.has_passed(at("2026-11-01 08:59")));
    assert!(!morning.has_passed(now()));
}

/// Nothing that recurs is later than it is asked for, and no day is left out
/// across a month's end.
#[test]
fn the_days_of_a_schedule_are_those_it_runs_on() {
    let schedule = read("weekdays at 9:15");
    let days: Vec<(NaiveDate, usize)> = schedule
        .days(day("2026-12-30"), day("2027-01-04"), &open_every_day)
        .map(|(day, times)| (day, times.len()))
        .filter(|(_, times)| *times > 0)
        .collect();
    let runs = ["2026-12-30", "2026-12-31", "2027-01-01", "2027-01-04"];
    assert_eq!(days, runs.map(|text| (day(text), 1)));
    let once = read("2026-12-31 09:00");
    let on = |first: &str, last: &str| {
        let days = once.days(day(first), day(last), &open_every_day);
        days.map(|(_, times)| times.len()).sum::<usize>()
    };
    assert_eq!(on("2026-12-01", "2027-01-31"), 1);
    assert_eq!(on("2027-01-01", "2027-01-31"), 0);
    let later = now() + Duration::days(40);
    assert!(once.upcoming(later, &open_every_day, 1).is_empty());
}
