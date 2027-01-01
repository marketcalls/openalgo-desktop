//! The price a chart of one instrument is coloured against (the web's
//! `services/agent/tools/price_reference.py`).
//!
//! A line, area or baseline chart is green at or above its reference and red
//! below it. The price chart, the candles a view draws and the instrument
//! card's intraday strip all take the reference from [`reference_close`], so
//! two charts of one instrument never disagree about the day's return:
//!
//! - intraday, the close of the session before the chart's last one, read as
//!   one daily candle;
//! - daily and longer, the first bar's close;
//! - when the previous close cannot be read, the first bar's close, with a
//!   notice saying so.

use crate::agent::contract::tool::ToolCtx;
use crate::agent::tools::market::candles::{candle_columns, chart_bars, history_records};
use crate::agent::tools::numbers::as_number;
use crate::agent::tools::trading_sessions::session_of;
use crate::agent::tools::values::Pattern;
use crate::cache::TtlCache;
use chrono::{Duration, NaiveDate};
use serde_json::{json, Map, Value};
use std::time::Instant;

pub const FALLBACK_NOTICE: &str = "The previous session's close could not be read, so the line is coloured against the first bar's close instead of the day's return.";

/// An intraday interval: seconds, minutes or hours, such as `5m` or `1h`.
static INTRADAY: Pattern = Pattern::new(r"\A\d+[smh]\z");

/// Calendar days searched back for the session before a chart's last one.
const PREVIOUS_SESSION_DAYS: i64 = 10;

/// Which close a chart is coloured against.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReferenceSource {
    PreviousClose,
    FirstBar,
}

impl ReferenceSource {
    pub fn as_str(self) -> &'static str {
        match self {
            ReferenceSource::PreviousClose => "previous_close",
            ReferenceSource::FirstBar => "first_bar",
        }
    }
}

/// The reference price and which close it is.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Reference {
    pub close: f64,
    pub source: ReferenceSource,
}

/// One previous close: broker, symbol, exchange, the session it came before,
/// and where the candles were read from (`api` or `db`).
type CloseKey = (String, String, String, NaiveDate, String);

/// The previous sessions' closes read lately, so several charts of one
/// instrument cost one daily read. A close does not change once its session
/// has ended; the broker is part of the key, and a sign-out clears it.
pub struct PreviousCloses(TtlCache<CloseKey, f64>);

impl Default for PreviousCloses {
    fn default() -> Self {
        PreviousCloses(TtlCache::new(512, std::time::Duration::from_secs(6 * 3600)))
    }
}

impl PreviousCloses {
    pub fn clear(&self) {
        self.0.clear();
    }
}

/// Reads one instrument's daily candles as the chart's own were read.
pub struct DailyReader<'a> {
    pub ctx: &'a ToolCtx,
    pub symbol: &'a str,
    pub exchange: &'a str,
    /// `api` or `db`.
    pub source: &'a str,
    /// The broker's spelling of the daily interval.
    pub daily: &'a str,
}

impl DailyReader<'_> {
    /// The close of the last session before `day`, or `None` when it cannot
    /// be read.
    async fn close_before(&self, day: NaiveDate) -> Option<f64> {
        let broker = self.ctx.app.get_broker_session().map(|s| s.broker_id);
        let key = (
            broker.unwrap_or_default(),
            self.symbol.to_string(),
            self.exchange.to_string(),
            day,
            self.source.to_string(),
        );
        let kept = &self.ctx.app.agent.previous_closes().0;
        let now = Instant::now();
        let (hit, generation) = kept.get_with_generation(&key, now);
        if hit.is_some() {
            return hit;
        }
        let response = self
            .ctx
            .service_read("history_service.get_history", "history", self.request(day))
            .await
            .ok()?;
        let records = history_records(response);
        let columns = records.first().map(candle_columns).unwrap_or_default();
        let close = chart_bars(&records, &columns)
            .iter()
            .rev()
            .find(|bar| bar_session(bar).is_some_and(|session| session < day))
            .and_then(|bar| bar.get("close").and_then(as_number))?;
        kept.fill(key, close, generation, now);
        Some(close)
    }

    fn request(&self, day: NaiveDate) -> Map<String, Value> {
        let mut request = Map::new();
        request.insert("symbol".into(), json!(self.symbol));
        request.insert("exchange".into(), json!(self.exchange));
        request.insert("interval".into(), json!(self.daily));
        let date = |d: NaiveDate| json!(d.format("%Y-%m-%d").to_string());
        request.insert(
            "start_date".into(),
            date(day - Duration::days(PREVIOUS_SESSION_DAYS)),
        );
        request.insert("end_date".into(), date(day - Duration::days(1)));
        request.insert("source".into(), json!(self.source));
        request
    }
}

/// The trading session a chart bar belongs to.
pub fn bar_session(bar: &Map<String, Value>) -> Option<NaiveDate> {
    bar.get("time").and_then(Value::as_i64).and_then(session_of)
}

/// The price a chart of `bars` (oldest first, each with `time` and `close`)
/// is coloured against; `None` for no bars. A previous close that cannot be
/// read is said in `notices`.
pub async fn reference_close(
    reader: &DailyReader<'_>,
    interval: &str,
    bars: &[Map<String, Value>],
    notices: &mut Vec<String>,
) -> Option<Reference> {
    let first_bar = Reference {
        close: bars.first()?.get("close").and_then(as_number)?,
        source: ReferenceSource::FirstBar,
    };
    let last_session = bars.last().and_then(bar_session);
    let Some(day) = last_session.filter(|_| INTRADAY.is_match(interval)) else {
        return Some(first_bar);
    };
    match reader.close_before(day).await {
        Some(close) => Some(Reference {
            close,
            source: ReferenceSource::PreviousClose,
        }),
        None => {
            notices.push(FALLBACK_NOTICE.into());
            Some(first_bar)
        }
    }
}

#[cfg(test)]
mod tests;
