//! The session window cache the option tools read the MCX and NCO expiry
//! cut-off from (web `_session_windows`, openalgo#2774).

use super::*;
use crate::brokers::BrokerRegistry;
use crate::state::testing::{build, TestCtx};

fn harness() -> TestCtx {
    let now = DateTime::from_timestamp(1_797_000_000, 0).unwrap_or_default();
    build(BrokerRegistry::with(vec![]), now)
}

fn monday() -> NaiveDate {
    NaiveDate::from_ymd_opt(2026, 12, 21).unwrap_or_default()
}

fn ist(date: NaiveDate, h: u32, m: u32) -> DateTime<Utc> {
    let ms = cal::ist_midnight_ms(date) + i64::from(h * 3_600_000 + m * 60_000);
    DateTime::from_timestamp_millis(ms).unwrap_or_default()
}

/// A window read is kept: a row written behind the service's back is not
/// seen until an edit through the service clears the cache.
#[tokio::test]
async fn a_window_is_read_once_and_an_edit_clears_it() {
    let t = harness();
    let first = session_window(&t.ctx, monday(), "mcx").map(|w| w.end_ms);
    assert_eq!(first, Some(ist(monday(), 23, 55).timestamp_millis()));
    {
        let conn = t.ctx.sqlite.conn().unwrap();
        cal::update_timing(&conn, "MCX", "09:00", "23:30").unwrap();
    }
    assert_eq!(
        session_window(&t.ctx, monday(), "MCX").map(|w| w.end_ms),
        first
    );
    update_timing(&t.ctx, "MCX", "09:00", "23:30").unwrap();
    assert_eq!(
        session_close(&t.ctx, monday(), "MCX"),
        Some(ist(monday(), 23, 30))
    );
}

/// A holiday added through the admin page shuts the day at once, and the
/// session close falls back to the exchange's regular close.
#[tokio::test]
async fn a_holiday_added_shuts_the_day_and_the_regular_close_stands_in() {
    let t = harness();
    assert!(session_window(&t.ctx, monday(), "MCX").is_some());
    let closed = vec!["MCX".to_string()];
    let new = cal::NewHoliday {
        date: monday(),
        description: "Test holiday",
        holiday_type: "TRADING_HOLIDAY",
        closed: &closed,
        open: &[],
    };
    add_holiday(&t.ctx, &new).unwrap();
    assert!(session_window(&t.ctx, monday(), "MCX").is_none());
    assert_eq!(
        session_close(&t.ctx, monday(), "MCX"),
        Some(ist(monday(), 23, 55))
    );
    // NCDEX is not in the calendar: no close at all.
    assert_eq!(session_close(&t.ctx, monday(), "NCDEX"), None);
}

/// Deleting a special session through the admin page brings the regular
/// window back at once: the special one read before is not kept for its
/// minute (openalgo#2774).
#[tokio::test]
async fn a_holiday_deleted_brings_the_regular_window_back() {
    let t = harness();
    let open = vec![OpenWindow {
        exchange: "MCX".into(),
        start_time: ist(monday(), 18, 0).timestamp_millis(),
        end_time: ist(monday(), 19, 0).timestamp_millis(),
    }];
    let new = cal::NewHoliday {
        date: monday(),
        description: "Test special session",
        holiday_type: "SPECIAL_SESSION",
        closed: &[],
        open: &open,
    };
    let id = add_holiday(&t.ctx, &new).unwrap().unwrap();
    assert_eq!(
        session_close(&t.ctx, monday(), "MCX"),
        Some(ist(monday(), 19, 0))
    );
    assert!(delete_holiday(&t.ctx, id).unwrap().is_some());
    assert_eq!(
        session_close(&t.ctx, monday(), "MCX"),
        Some(ist(monday(), 23, 55))
    );
}

/// A reader that read the generation before an edit cleared the cache does
/// not keep the window it read: it could be the old row.
#[tokio::test]
async fn an_edit_during_the_read_is_not_kept() {
    let t = harness();
    let key = (monday(), "MCX".to_string());
    let now = Instant::now();
    let (hit, generation) = t.ctx.session_windows.get_with_generation(&key, now);
    assert!(hit.is_none());
    let stale = {
        let conn = t.ctx.sqlite.conn().unwrap();
        cal::effective_session_window(&conn, monday(), "MCX").unwrap()
    };
    update_timing(&t.ctx, "MCX", "09:00", "23:30").unwrap();
    assert!(!t
        .ctx
        .session_windows
        .fill(key.clone(), Some(stale), generation, now));
    assert_eq!(
        session_window(&t.ctx, monday(), "MCX").map(|w| w.end_ms),
        Some(ist(monday(), 23, 30).timestamp_millis())
    );
}

/// A shut day is kept for its minute, as the web keeps it: a holiday lifted
/// behind the service's back is not seen until a calendar edit through the
/// service clears the cache.
#[tokio::test]
async fn a_shut_day_is_kept_like_a_window() {
    let t = harness();
    let closed = vec!["MCX".to_string()];
    let new = cal::NewHoliday {
        date: monday(),
        description: "Test holiday",
        holiday_type: "TRADING_HOLIDAY",
        closed: &closed,
        open: &[],
    };
    let id = {
        let conn = t.ctx.sqlite.conn().unwrap();
        cal::add_holiday(&conn, &new).unwrap().unwrap()
    };
    assert_eq!(read_session_window(&t.ctx, monday(), "MCX").unwrap(), None);
    {
        let conn = t.ctx.sqlite.conn().unwrap();
        assert!(cal::delete_holiday(&conn, id).unwrap().is_some());
    }
    assert_eq!(
        read_session_window(&t.ctx, monday(), "MCX").unwrap(),
        None,
        "the shut day read a moment ago is kept"
    );
    update_timing(&t.ctx, "MCX", "09:00", "23:55").unwrap();
    assert_eq!(
        session_window(&t.ctx, monday(), "MCX").map(|w| w.end_ms),
        Some(ist(monday(), 23, 55).timestamp_millis())
    );
}

/// A calendar that cannot be read is answered as the error and never kept:
/// once it reads again, the window is there.
#[tokio::test]
async fn a_failed_read_is_never_kept() {
    let t = harness();
    let rename = |from: &str, to: &str| {
        let conn = t.ctx.sqlite.conn().unwrap();
        conn.execute_batch(&format!("ALTER TABLE {from} RENAME TO {to}"))
            .unwrap();
    };
    rename("market_holidays", "market_holidays_gone");
    assert!(read_session_window(&t.ctx, monday(), "MCX").is_err());
    assert_eq!(session_window(&t.ctx, monday(), "MCX"), None);
    rename("market_holidays_gone", "market_holidays");
    assert_eq!(
        read_session_window(&t.ctx, monday(), "MCX")
            .unwrap()
            .map(|w| w.end_ms),
        Some(ist(monday(), 23, 55).timestamp_millis())
    );
}
