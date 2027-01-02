//! Market calendar service (web `services/market_calendar_service.py` and
//! the admin holiday / timing routes): response shapes for
//! `/api/v1/market/{holidays,timings}` and the admin pages.

use crate::brokers::common::history::SessionReader;
use crate::cache::TtlCache;
use crate::db::sqlite::market_calendar::{self as cal, Holiday, OpenWindow, SessionWindow};
use crate::error::Result;
use crate::sandbox::{SessionWindowFn, TradingDayFn};
use crate::services::contract_session::{terms_session_window, ContractTerms};
use crate::state::AppState;
use chrono::{DateTime, Datelike, NaiveDate, TimeZone, Utc, Weekday};
use chrono_tz::Asia::Kolkata;
use serde_json::{json, Value};
use std::sync::{Arc, Weak};
use std::time::{Duration, Instant};

/// One exchange's session window by (date, exchange), for a minute (web
/// `_session_windows`, openalgo#2774), a shut day (`None`) included: the
/// option tools read the MCX and NCO expiry cut-off from it once a leg, the
/// sandbox its expiry settlement and OpenScript its `today`. Every calendar
/// write clears it after its commit.
pub type SessionWindowCache = TtlCache<(NaiveDate, String), Option<SessionWindow>>;

pub fn session_window_cache() -> SessionWindowCache {
    TtlCache::new(1000, Duration::from_secs(60))
}

/// The calendar's window for `exchange` on `date` (web
/// `get_effective_session_window`), `Ok(None)` when it is shut: the one
/// reader of the session window outside the calendar itself. A window and a
/// shut day are kept a minute, as the web keeps both, filled through the
/// generation read before the query so an edit in between is never undone.
/// A failed read is answered as the error and never kept.
pub fn read_session_window(
    ctx: &AppState,
    date: NaiveDate,
    exchange: &str,
) -> Result<Option<SessionWindow>> {
    let key = (date, exchange.to_ascii_uppercase());
    let now = Instant::now();
    let (hit, generation) = ctx.session_windows.get_with_generation(&key, now);
    if let Some(window) = hit {
        return Ok(window);
    }
    let window = {
        let conn = ctx.sqlite.conn()?;
        cal::read_session_window(&conn, date, &key.1)?
    };
    ctx.session_windows.fill(key, window, generation, now);
    Ok(window)
}

/// [`read_session_window`] for a caller that reads a failed read as a shut
/// day, as the web's `get_effective_session_window` does.
pub fn session_window(ctx: &AppState, date: NaiveDate, exchange: &str) -> Option<SessionWindow> {
    read_session_window(ctx, date, exchange).unwrap_or_else(|e| {
        tracing::debug!(
            "Market calendar read for {} {} failed: {}",
            exchange,
            date,
            e
        );
        None
    })
}

/// The window one contract trades in on `date` (web
/// `contract_session_window`): its exchange's, cut short where its own terms
/// end it sooner (an index contract on its expiry day). `None` on a day it
/// does not trade and when the calendar cannot be read, so a caller never
/// takes `None` for a session that has ended.
pub(crate) fn contract_window(
    ctx: &AppState,
    symbol: &str,
    exchange: &str,
    date: NaiveDate,
) -> Option<SessionWindow> {
    let contract = ctx.symbols.by_symbol(exchange, symbol);
    terms_session_window(
        session_window(ctx, date, exchange),
        exchange,
        contract.as_ref().map(ContractTerms::from_row).as_ref(),
        date,
    )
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

/// Reads `exchange`'s session on a day, its earliest open and latest close
/// (special sessions included); `None` when the calendar has none for it.
pub fn session_reader(ctx: &AppState, exchange: &str) -> SessionReader {
    let db = ctx.sqlite.clone();
    let exchange = exchange.to_string();
    Arc::new(move |day| {
        let conn = db.conn()?;
        let windows = cal::timings_for_date(&conn, day)?;
        let mine = || windows.iter().filter(|w| w.exchange == exchange);
        let open = mine().map(|w| w.start_time.div_euclid(1000)).min();
        let close = mine().map(|w| w.end_time.div_euclid(1000)).max();
        Ok(open.zip(close))
    })
}

/// The sandbox's trading days, for its dated P&L snapshot (web
/// `sandbox/catch_up_processor.is_pnl_snapshot_day` on an install whose
/// session expires daily): every day that is not a holiday on NSE, so a
/// weekday holiday gets no snapshot, while a weekend special session and a
/// day on which only currency or commodities close do. A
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
            .and_then(|conn| cal::is_market_holiday(&conn, date, None));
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

/// The sandbox's market calendar for expiry-day settlement (web
/// `get_effective_session_window`, which its `contract_session_window`
/// reads): one exchange's window on a date, with the trader's hours,
/// holidays and special sessions. A calendar that cannot be read stands in
/// the default hours, so an expiring contract still settles on its expiry
/// day. Holds the app weakly: the sandbox lives inside it.
pub fn sandbox_session_window(app: Weak<AppState>) -> SessionWindowFn {
    Arc::new(move |date: NaiveDate, exchange: &str| {
        let Some(ctx) = app.upgrade() else {
            return cal::default_session_window(date, exchange);
        };
        match read_session_window(&ctx, date, exchange) {
            Ok(w) => w,
            Err(e) => {
                tracing::error!(
                    "Could not read the market calendar for sandbox expiry settlement on {} {}: {}; using the default hours",
                    exchange,
                    date,
                    e
                );
                cal::default_session_window(date, exchange)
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
mod ist_clock_tests;
#[cfg(test)]
mod session_tests;
#[cfg(test)]
mod web_answers_tests;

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

    /// The app hands the sandbox the trader's market calendar: with the NFO
    /// close set to 15:35 on Admin > Market Timings, an expiring stock option
    /// settles at 15:35, not at the default 15:45.
    #[tokio::test]
    async fn the_sandbox_settles_at_the_close_the_trader_set() {
        use crate::sandbox::clock::{ist_to_utc, TS_SECONDS};
        let at =
            |ist: &str| ist_to_utc(chrono::NaiveDateTime::parse_from_str(ist, TS_SECONDS).unwrap());
        let t = crate::state::testing::build(
            crate::brokers::BrokerRegistry::with(vec![]),
            at("2026-10-27 10:00:00"),
        );
        let ctx = &t.ctx;
        let conn = ctx.sqlite.conn().unwrap();
        cal::update_timing(&conn, "NFO", "09:15", "15:35").unwrap();
        drop(conn);
        let user = ctx.sandbox.user_id().to_string();
        ctx.sandbox
            .db()
            .with_conn(|c| {
                c.execute(
                    "INSERT INTO sandbox_positions (user_id, symbol, exchange, product, quantity,
                        average_price, ltp, pnl, pnl_percent, accumulated_realized_pnl,
                        today_realized_pnl, margin_blocked, created_at, updated_at)
                     VALUES (?1, 'RELIANCE27OCT261400CE', 'NFO', 'NRML', 500, '15', '15', '0',
                        '0', '0', '0', '0', '2026-10-27 10:00:00', '2026-10-27 10:00:00')",
                    [user],
                )
            })
            .unwrap();
        let open = || async {
            ctx.sandbox
                .position_row("RELIANCE27OCT261400CE", "NFO", "NRML")
                .await
                .unwrap()
                .map(|p| p.quantity.whole())
        };

        t.clock.set(at("2026-10-27 15:34:59"));
        ctx.sandbox.square_off_now().await.unwrap();
        assert_eq!(open().await, Some(500));
        t.clock.set(at("2026-10-27 15:35:00"));
        let r = ctx.sandbox.square_off_now().await.unwrap();
        assert_eq!(r.settled_expired, 1);
        assert_eq!(open().await, Some(0));
    }

    /// A calendar that cannot be read stands in the default hours, so an
    /// expiring contract still settles on its day (the web reads it as shut
    /// and settles the next day); the app gone, the same.
    #[tokio::test]
    async fn the_sandbox_calendar_falls_back_to_the_default_hours() {
        let day = NaiveDate::from_ymd_opt(2026, 10, 27).unwrap();
        let default = cal::default_session_window(day, "NFO");
        assert!(default.is_some());
        let gone = sandbox_session_window(Weak::new());
        assert_eq!(gone(day, "NFO"), default);

        let t = crate::state::testing::build(
            crate::brokers::BrokerRegistry::with(vec![]),
            chrono::Utc::now(),
        );
        let conn = t.ctx.sqlite.conn().unwrap();
        cal::update_timing(&conn, "NFO", "09:15", "15:35").unwrap();
        let read = sandbox_session_window(Arc::downgrade(&t.ctx));
        assert_ne!(read(day, "NFO"), default, "the trader's hours are read");
        conn.execute_batch("ALTER TABLE market_holidays RENAME TO market_holidays_gone")
            .unwrap();
        drop(conn);
        // The window read above is kept for its minute; a later read fails.
        t.ctx.session_windows.clear();
        assert_eq!(read(day, "NFO"), default);
    }
}
