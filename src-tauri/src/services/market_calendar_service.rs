//! Market calendar service (web `services/market_calendar_service.py` and
//! the admin holiday / timing routes): response shapes for
//! `/api/v1/market/{holidays,timings}` and the admin pages.

use crate::cache::TtlCache;
use crate::db::sqlite::market_calendar::{self as cal, Holiday, OpenWindow, SessionWindow};
use crate::error::Result;
use crate::sandbox::TradingDayFn;
use crate::state::AppState;
use chrono::{DateTime, Datelike, NaiveDate, TimeZone, Utc, Weekday};
use chrono_tz::Asia::Kolkata;
use serde_json::{json, Value};
use std::sync::{Arc, Weak};
use std::time::{Duration, Instant};

/// One exchange's session window by (date, exchange), for a minute (web
/// `_session_windows`, openalgo#2774): the option tools read the MCX and NCO
/// expiry cut-off from it once a leg. An admin edit clears it at once.
pub type SessionWindowCache = TtlCache<(NaiveDate, String), SessionWindow>;

pub fn session_window_cache() -> SessionWindowCache {
    TtlCache::new(1000, Duration::from_secs(60))
}

/// The calendar's window for `exchange` on `date` (web
/// `get_effective_session_window`), `None` when it is shut or the calendar
/// cannot be read. A window read is kept a minute, filled through the
/// generation read before the query so an edit in between is never undone.
/// A shut day and a failed read are not kept: the calendar answers both
/// alike, and only a failure must never be kept (the web keeps a shut day).
pub fn session_window(ctx: &AppState, date: NaiveDate, exchange: &str) -> Option<SessionWindow> {
    let key = (date, exchange.to_ascii_uppercase());
    let now = Instant::now();
    let (hit, generation) = ctx.session_windows.get_with_generation(&key, now);
    if hit.is_some() {
        return hit;
    }
    let conn = match ctx.sqlite.conn() {
        Ok(conn) => conn,
        Err(e) => {
            tracing::debug!("Market calendar read for {} {} failed: {}", key.1, date, e);
            return None;
        }
    };
    let window = cal::effective_session_window(&conn, date, &key.1)?;
    drop(conn);
    ctx.session_windows.fill(key, window, generation, now);
    Some(window)
}

/// When `exchange`'s session ends on `date` (web `session_close`): the
/// calendar's window, else, on a day it holds no session for, the
/// exchange's regular close. `None` for an exchange the calendar does not
/// know (NCDEX).
pub fn session_close(ctx: &AppState, date: NaiveDate, exchange: &str) -> Option<DateTime<Utc>> {
    let end_ms = match session_window(ctx, date, exchange) {
        Some(w) => w.end_ms,
        None => cal::ist_midnight_ms(date) + regular_close_offset(ctx, exchange)?,
    };
    DateTime::from_timestamp_millis(end_ms)
}

/// The exchange's configured close, ms after IST midnight, else its default.
fn regular_close_offset(ctx: &AppState, exchange: &str) -> Option<i64> {
    let ex = exchange.to_ascii_uppercase();
    let stored = ctx
        .sqlite
        .conn()
        .ok()
        .and_then(|conn| cal::all_timings(&conn).ok())
        .and_then(|all| all.into_iter().find(|t| t.exchange == ex))
        .map(|t| t.end_offset);
    stored.or_else(|| {
        cal::DEFAULT_TIMINGS
            .iter()
            .find(|(e, _, _)| *e == ex)
            .map(|(_, _, end)| *end)
    })
}

/// Today's date in IST from the app clock.
pub fn today_ist(now: DateTime<Utc>) -> NaiveDate {
    now.with_timezone(&Kolkata).date_naive()
}

fn window_json(w: &OpenWindow) -> Value {
    json!({"exchange": w.exchange, "start_time": w.start_time, "end_time": w.end_time})
}

fn holiday_api_json(h: &Holiday) -> Value {
    json!({
        "date": h.date,
        "description": h.description,
        "holiday_type": h.holiday_type,
        "closed_exchanges": h.closed,
        "open_exchanges": h.open.iter().map(window_json).collect::<Vec<_>>(),
    })
}

/// `POST /api/v1/market/holidays` body (web `get_holidays`).
pub fn holidays_api(ctx: &AppState, year: Option<i32>) -> Result<Value> {
    let year = year.unwrap_or_else(|| today_ist(ctx.now()).year());
    let conn = ctx.sqlite.conn()?;
    let list = cal::holidays_by_year(&conn, year)?;
    Ok(json!({
        "status": "success",
        "year": year,
        "timezone": "Asia/Kolkata",
        "data": list.iter().map(holiday_api_json).collect::<Vec<_>>(),
    }))
}

/// Trading windows for a date, epoch ms (web `get_market_timings_for_date`).
pub fn timings_for(ctx: &AppState, date: NaiveDate) -> Result<Vec<OpenWindow>> {
    let conn = ctx.sqlite.conn()?;
    cal::timings_for_date(&conn, date)
}

/// The sandbox's trading days, for its dated P&L snapshot (web
/// `sandbox/catch_up_processor.is_pnl_snapshot_day` on an install whose
/// session expires daily): every day that is not a market holiday, so a
/// weekday holiday gets no snapshot and a weekend special session does. A
/// calendar that cannot be read falls back to weekdays, as the web's check
/// does. Holds the app weakly: the sandbox lives inside it.
pub fn sandbox_trading_day(app: Weak<AppState>) -> TradingDayFn {
    Arc::new(move |date: NaiveDate| {
        let weekday = !matches!(date.weekday(), Weekday::Sat | Weekday::Sun);
        let Some(ctx) = app.upgrade() else {
            return weekday;
        };
        let holiday = ctx
            .sqlite
            .conn()
            .and_then(|conn| cal::is_market_holiday(&conn, date));
        match holiday {
            Ok(h) => !h,
            Err(e) => {
                tracing::error!(
                    "Could not read the market calendar for the sandbox P&L snapshot of {}: {}",
                    date,
                    e
                );
                weekday
            }
        }
    })
}

pub fn timings_api_json(list: &[OpenWindow]) -> Value {
    Value::Array(list.iter().map(window_json).collect())
}

/// Epoch ms windows as IST `HH:MM` (the admin page's display rows).
pub fn windows_hhmm(list: &[OpenWindow]) -> Vec<Value> {
    let fmt = |ms: i64| {
        Kolkata
            .timestamp_millis_opt(ms)
            .single()
            .map(|d| d.format("%H:%M").to_string())
            .unwrap_or_default()
    };
    list.iter()
        .map(|w| {
            json!({
                "exchange": w.exchange,
                "start_time": fmt(w.start_time),
                "end_time": fmt(w.end_time),
            })
        })
        .collect()
}

/// Supported date range for the API (web `_is_supported_date`).
pub fn supported_date(d: NaiveDate) -> bool {
    d >= NaiveDate::from_ymd_opt(2020, 1, 1).unwrap_or_default()
        && d <= NaiveDate::from_ymd_opt(2050, 12, 31).unwrap_or_default()
}

/// `GET /admin/api/holidays` body.
pub fn admin_holidays(ctx: &AppState, year: Option<i32>) -> Result<Value> {
    let current = today_ist(ctx.now()).year();
    let year = year.unwrap_or(current);
    let conn = ctx.sqlite.conn()?;
    let list = cal::holidays_by_year(&conn, year)?;
    let mut years = cal::holiday_years(&conn)?;
    drop(conn);
    if years.is_empty() {
        years.push(current);
    }
    for y in [current, current + 1] {
        if !years.contains(&y) {
            years.push(y);
        }
    }
    years.sort_unstable();
    let data: Vec<Value> = list
        .iter()
        .map(|h| {
            let day = NaiveDate::parse_from_str(&h.date, "%Y-%m-%d")
                .map(|d| d.format("%A").to_string())
                .unwrap_or_default();
            json!({
                "id": h.id,
                "date": h.date,
                "day_name": day,
                "description": h.description,
                "holiday_type": h.holiday_type,
                "closed_exchanges": h.closed,
            })
        })
        .collect();
    Ok(json!({
        "status": "success",
        "data": data,
        "current_year": year,
        "years": years,
        "exchanges": cal::SUPPORTED_EXCHANGES,
    }))
}

/// How many holidays are listed.
pub fn holiday_count(ctx: &AppState) -> Result<i64> {
    let conn = ctx.sqlite.conn()?;
    cal::holiday_count(&conn)
}

/// List a holiday. `None`: one is already listed on that date.
pub fn add_holiday(ctx: &AppState, new: &cal::NewHoliday) -> Result<Option<i64>> {
    let conn = ctx.sqlite.conn()?;
    let added = cal::add_holiday(&conn, new);
    ctx.session_windows.clear();
    added
}

/// Remove the holiday `id`, answering its description. `None`: no such
/// holiday.
pub fn delete_holiday(ctx: &AppState, id: i64) -> Result<Option<String>> {
    let conn = ctx.sqlite.conn()?;
    let deleted = cal::delete_holiday(&conn, id);
    ctx.session_windows.clear();
    deleted
}

/// Set an exchange's regular trading hours (`HH:MM`, IST).
pub fn update_timing(ctx: &AppState, exchange: &str, start: &str, end: &str) -> Result<()> {
    let conn = ctx.sqlite.conn()?;
    let updated = cal::update_timing(&conn, exchange, start, end);
    // After the commit, never before: a reader in between would load the old
    // row with the new generation.
    ctx.session_windows.clear();
    updated
}

/// `GET /admin/api/timings` body.
pub fn admin_timings(ctx: &AppState) -> Result<Value> {
    let today = today_ist(ctx.now());
    let conn = ctx.sqlite.conn()?;
    let all = cal::all_timings(&conn)?;
    let today_windows = cal::timings_for_date(&conn, today)?;
    drop(conn);
    let data: Vec<Value> = all
        .iter()
        .map(|t| {
            json!({
                "id": t.id,
                "exchange": t.exchange,
                "start_time": t.start_time,
                "end_time": t.end_time,
                "start_offset": t.start_offset,
                "end_offset": t.end_offset,
            })
        })
        .collect();
    Ok(json!({
        "status": "success",
        "data": data,
        "market_status": timings_api_json(&today_windows),
        "today_timings": windows_hhmm(&today_windows),
        "today": today.format("%Y-%m-%d").to_string(),
        "exchanges": cal::SUPPORTED_EXCHANGES,
    }))
}

#[cfg(test)]
mod session_tests;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ist_formatting_of_windows() {
        let w = OpenWindow {
            exchange: "NSE".into(),
            start_time: 1_790_826_300_000,
            end_time: 1_790_848_800_000,
        };
        let v = windows_hhmm(&[w]);
        assert_eq!(v[0]["start_time"], "09:15");
        assert_eq!(v[0]["end_time"], "15:30");
        assert!(supported_date(NaiveDate::from_ymd_opt(2026, 1, 1).unwrap()));
        assert!(!supported_date(
            NaiveDate::from_ymd_opt(2019, 12, 31).unwrap()
        ));
    }
}
