//! The 2027 holidays reach an install once, and leave what the trader
//! entered or deleted alone (web `test/test_holidays_2027.py`,
//! openalgo#2968). What each day answers is held by
//! `services::market_calendar_service::web_answers_tests`.

use super::*;
use crate::db::sqlite::migrations::run_migrations;

/// How many holidays of 2027 the app ships.
const SHIPPED: usize = 15;

/// A calendar as a build before 2027 was known left it, not started since.
fn before_2027() -> Connection {
    let c = Connection::open_in_memory().unwrap();
    run_migrations(&c).unwrap();
    c.execute_batch(
        "DELETE FROM market_holiday_exchanges WHERE holiday_id IN
            (SELECT id FROM market_holidays WHERE year = 2027);
         DELETE FROM market_holidays WHERE year = 2027;
         DELETE FROM migrations WHERE name = '110_market_holidays_2027';",
    )
    .unwrap();
    c
}

fn date(text: &str) -> NaiveDate {
    NaiveDate::parse_from_str(text, "%Y-%m-%d").unwrap()
}

/// The stored holidays of 2027 as (date, description).
fn stored(c: &Connection) -> Vec<(String, String)> {
    holidays_by_year(c, 2027)
        .unwrap()
        .into_iter()
        .map(|h| (h.date, h.description))
        .collect()
}

fn dates(c: &Connection) -> Vec<String> {
    stored(c).into_iter().map(|(date, _)| date).collect()
}

fn enter(c: &Connection, day: &str, description: &str, closed: &[&str]) {
    let closed: Vec<String> = closed.iter().map(|e| e.to_string()).collect();
    let new = NewHoliday {
        date: date(day),
        description,
        holiday_type: "TRADING_HOLIDAY",
        closed: &closed,
        open: &[],
    };
    assert!(add_holiday(c, &new).unwrap().is_some(), "{day} was taken");
}

fn delete(c: &Connection, day: &str) {
    let id = holidays_by_year(c, 2027)
        .unwrap()
        .into_iter()
        .find(|h| h.date == day)
        .map(|h| h.id)
        .unwrap();
    assert!(delete_holiday(c, id).unwrap().is_some());
}

/// Web `test_a_new_install_has_all_three_years`.
#[test]
fn a_new_install_has_all_three_years() {
    let c = Connection::open_in_memory().unwrap();
    run_migrations(&c).unwrap();
    assert_eq!(holiday_years(&c).unwrap(), [2025, 2026, 2027]);
    assert_eq!(stored(&c).len(), SHIPPED);
}

/// Web `test_a_second_start_changes_nothing`, and what the first start adds
/// is what a new install has.
#[test]
fn an_existing_install_gets_2027_once() {
    let new = Connection::open_in_memory().unwrap();
    run_migrations(&new).unwrap();
    let c = before_2027();
    assert_eq!(holiday_years(&c).unwrap(), [2025, 2026]);
    let earlier = holiday_count(&c).unwrap();

    run_migrations(&c).unwrap();
    assert_eq!(stored(&c), stored(&new));
    for (added, shipped) in holidays_by_year(&c, 2027)
        .unwrap()
        .into_iter()
        .zip(holidays_by_year(&new, 2027).unwrap())
    {
        assert_eq!(added.closed, shipped.closed, "{}", added.date);
        assert_eq!(added.open, shipped.open, "{}", added.date);
    }

    run_migrations(&c).unwrap();
    assert_eq!(
        holiday_count(&c).unwrap(),
        earlier + i64::try_from(SHIPPED).unwrap()
    );
}

/// Web `test_a_holiday_the_admin_deletes_stays_deleted`.
#[test]
fn a_holiday_the_trader_deletes_stays_deleted() {
    let c = before_2027();
    run_migrations(&c).unwrap();
    delete(&c, "2027-03-22");
    run_migrations(&c).unwrap();
    assert_eq!(dates(&c).len(), SHIPPED - 1);
    assert!(!dates(&c).contains(&"2027-03-22".to_string()));

    for day in dates(&c) {
        delete(&c, &day);
    }
    run_migrations(&c).unwrap();
    assert!(stored(&c).is_empty());
}

/// Web `test_what_the_admin_entered_for_2027_is_kept`.
#[test]
fn what_the_trader_entered_for_2027_is_kept() {
    let c = before_2027();
    enter(&c, "2027-01-26", "Republic Day", &["NSE", "BSE"]);
    enter(&c, "2027-12-31", "Office closed", &["NSE"]);

    run_migrations(&c).unwrap();

    assert_eq!(dates(&c).len(), SHIPPED + 1);
    assert_eq!(
        stored(&c).last(),
        Some(&("2027-12-31".into(), "Office closed".into()))
    );
    let republic = date("2027-01-26");
    assert!(effective_session_window(&c, republic, "NSE").is_none());
    assert!(effective_session_window(&c, republic, "NFO").is_some());
}

/// Web `test_one_entry_typed_as_shipped_does_not_stop_the_others`.
#[test]
fn one_entry_typed_as_shipped_does_not_stop_the_others() {
    let c = before_2027();
    enter(&c, "2027-04-01", "Annual Bank Closing", &["CDS", "BCD"]);
    run_migrations(&c).unwrap();
    assert_eq!(dates(&c).len(), SHIPPED);
}

/// Web `test_a_year_the_admin_filled_completely_stays_theirs`.
#[test]
fn a_year_the_trader_filled_completely_stays_theirs() {
    let c = before_2027();
    let shipped = Connection::open_in_memory().unwrap();
    run_migrations(&shipped).unwrap();
    for day in dates(&shipped) {
        enter(&c, &day, "Entered by hand", &["NSE"]);
    }
    run_migrations(&c).unwrap();
    delete(&c, "2027-03-22");
    run_migrations(&c).unwrap();
    assert_eq!(stored(&c).len(), SHIPPED - 1);
    assert!(stored(&c).iter().all(|(_, d)| d == "Entered by hand"));
}

/// The web seeds an emptied calendar again at its next start, 2027 included.
/// The desktop never does, so 2027 is added to an emptied one too: the trader
/// deleted other years, never this one.
#[test]
fn an_emptied_calendar_still_gets_2027() {
    let c = before_2027();
    c.execute_batch("DELETE FROM market_holiday_exchanges; DELETE FROM market_holidays;")
        .unwrap();
    run_migrations(&c).unwrap();
    assert_eq!(holiday_years(&c).unwrap(), [2027]);
    assert_eq!(stored(&c).len(), SHIPPED);
}

/// Web `test_a_failed_addition_stores_nothing_and_does_not_stop_the_start`:
/// nothing is stored and the next start adds them. On the desktop the start
/// that failed says so, as for every migration.
#[test]
fn a_failed_addition_stores_nothing_and_the_next_start_adds_them() {
    let c = before_2027();
    c.execute_batch(
        "CREATE TRIGGER disk_full BEFORE INSERT ON market_holidays WHEN NEW.date = '2027-03-26'
         BEGIN SELECT RAISE(ABORT, 'disk full'); END;",
    )
    .unwrap();
    assert!(run_migrations(&c).is_err());
    assert!(stored(&c).is_empty());

    c.execute_batch("DROP TRIGGER disk_full").unwrap();
    run_migrations(&c).unwrap();
    assert_eq!(stored(&c).len(), SHIPPED);
}

/// Web `test_a_day_nse_is_closed_lists_only_what_the_holiday_opens`: scripts
/// read an empty list as a full holiday.
#[test]
fn a_day_nse_is_closed_lists_only_what_the_holiday_opens() {
    let c = Connection::open_in_memory().unwrap();
    run_migrations(&c).unwrap();
    let mut checked = 0;
    for year in [2025, 2026, 2027] {
        for h in holidays_by_year(&c, year).unwrap() {
            if h.closed.iter().any(|e| e == "NSE") {
                assert_eq!(
                    timings_for_date(&c, date(&h.date)).unwrap(),
                    h.open,
                    "{}",
                    h.date
                );
                checked += 1;
            }
        }
    }
    assert!(checked > 30, "{checked}");
}

/// Web `test_a_partial_holiday_on_a_weekend_opens_nothing`.
#[test]
fn a_partial_holiday_on_a_weekend_opens_nothing() {
    let c = before_2027();
    run_migrations(&c).unwrap();
    enter(&c, "2027-07-03", "Settlement run", &["CDS"]);
    assert!(timings_for_date(&c, date("2027-07-03")).unwrap().is_empty());
}

/// A holiday the trader enters for currency alone leaves the others their
/// usual hours, the ones the trader set included.
#[test]
fn a_holiday_that_closes_only_currency_leaves_the_others_open() {
    let c = before_2027();
    run_migrations(&c).unwrap();
    update_timing(&c, "NSE", "09:20", "15:25").unwrap();
    enter(&c, "2027-08-17", "Currency only", &["CDS", "BCD"]);
    let day = date("2027-08-17");
    let windows = timings_for_date(&c, day).unwrap();
    let listed: Vec<&str> = windows.iter().map(|w| w.exchange.as_str()).collect();
    assert_eq!(listed, ["NSE", "BSE", "NFO", "BFO", "MCX", "NCO", "CRYPTO"]);
    assert_eq!(
        hhmm(windows[0].start_time - ist_midnight_ms(day)),
        "09:20",
        "the trader's own hours"
    );
}
