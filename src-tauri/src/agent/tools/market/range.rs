//! One instrument's range of candles, as `get_history` and
//! `plot_price_chart` both read it: the contract, the interval the broker
//! serves it in, the dates, and the trading sessions kept.

use super::candles::{
    candle_columns, history_records, roll_up_candles, summarise_candles, Columns,
};
use super::contract::{read_contract, Contract};
use super::normalise::{daily_interval, history_range, normalise_source, plan_interval, today};
use super::{BrokerIntervals, DEFAULT_HISTORY_BARS};
use crate::agent::contract::tool::{ToolCtx, ToolOutcome};
use crate::agent::tools::near_month::NearMonth;
use crate::agent::tools::numbers::epoch_seconds;
use crate::agent::tools::price_reference::DailyReader;
use crate::agent::tools::trading_sessions::{last_sessions, session_count};
use serde_json::{json, Map, Value};

/// The range as a chart of it is named and known.
#[derive(Debug, Clone)]
pub struct ChartRange {
    pub symbol: String,
    pub exchange: String,
    /// The interval charted: the roll-up target when daily candles are rolled
    /// up, which is also what the default range is sized in.
    pub interval: String,
    pub start: String,
    pub end: String,
    /// `api` or `db`.
    pub source: String,
    pub sessions: Option<usize>,
    pub near: Option<NearMonth>,
}

impl ChartRange {
    pub fn title(&self) -> String {
        let named = match &self.near {
            Some(near) => near.title(),
            None => self.symbol.clone(),
        };
        format!("{} {} {}", named, self.exchange, self.interval)
    }

    /// What the range is known by: one charted in this answer is not charted
    /// again.
    pub fn args(&self) -> Map<String, Value> {
        let mut args = Map::new();
        args.insert("symbol".into(), json!(self.symbol));
        args.insert("exchange".into(), json!(self.exchange));
        args.insert("interval".into(), json!(self.interval));
        args.insert("start_date".into(), json!(self.start));
        args.insert("end_date".into(), json!(self.end));
        args.insert("source".into(), json!(self.source));
        args.insert("sessions".into(), json!(self.sessions));
        args
    }
}

/// A range's candles, oldest first, and the summary of all of them.
pub struct Candles {
    pub records: Vec<Map<String, Value>>,
    pub columns: Columns,
    pub summary: Map<String, Value>,
}

/// A range checked and ready to be read.
pub struct RangeRead {
    pub span: ChartRange,
    /// What was corrected, for the answer.
    pub notices: Vec<String>,
    contract: Contract,
    /// The interval fetched from the broker.
    fetched: String,
    rollup: Option<String>,
    /// The broker's spelling of the daily interval.
    daily: String,
}

impl RangeRead {
    /// Check the `interval`, `start_date`, `end_date`, `source` and
    /// `sessions` a tool was given for `contract`.
    pub async fn plan(
        ctx: &ToolCtx,
        args: &Map<String, Value>,
        intervals: &BrokerIntervals,
        contract: Contract,
    ) -> Result<RangeRead, ToolOutcome> {
        let mut notices = contract.notices.clone();
        let source = normalise_source(args.get("source"))?;
        let accepted = intervals.accepted(ctx).await;
        let default_interval = Value::from("D");
        let asked = args.get("interval").unwrap_or(&default_interval);
        let (fetched, interval_notice, rollup) =
            plan_interval(Some(asked), &source, accepted.as_deref())?;
        notices.extend(interval_notice);
        let interval = rollup.clone().unwrap_or_else(|| fetched.clone());
        let (start, end) = history_range(
            &interval,
            args.get("start_date"),
            args.get("end_date"),
            DEFAULT_HISTORY_BARS,
            today(&ctx.app),
        )?;
        Ok(RangeRead {
            span: ChartRange {
                symbol: contract.symbol.clone(),
                exchange: contract.exchange.clone(),
                interval,
                start,
                end,
                source,
                sessions: session_count(args.get("sessions"))?,
                near: contract.near.clone(),
            },
            notices,
            contract,
            fetched,
            rollup,
            daily: daily_interval(accepted.as_deref()),
        })
    }

    /// Read the candles: rolled up when the broker serves only daily ones,
    /// then the last sessions kept, then summarised.
    pub async fn fetch(&self, ctx: &ToolCtx) -> Result<Candles, ToolOutcome> {
        let mut request = self.contract.request();
        request.insert("interval".into(), json!(self.fetched));
        request.insert("start_date".into(), json!(self.span.start));
        request.insert("end_date".into(), json!(self.span.end));
        request.insert("source".into(), json!(self.span.source));
        let response = read_contract(
            ctx,
            &self.contract,
            "history_service.get_history",
            "history",
            request,
        )
        .await?;
        let mut records = history_records(response);
        let columns = records.first().map(candle_columns).unwrap_or_default();
        if let Some(target) = self.rollup.as_deref() {
            records = roll_up_candles(&records, &columns, target);
        }
        if let Some(kept) = self.span.sessions {
            let time = columns.get("timestamp").unwrap_or_default();
            records = last_sessions(records, kept, |row| row.get(time).and_then(epoch_seconds));
        }
        let summary = summarise_candles(&records, &columns);
        Ok(Candles {
            records,
            columns,
            summary,
        })
    }

    /// Reads this instrument's daily candles from the range's own source.
    pub fn daily<'a>(&'a self, ctx: &'a ToolCtx) -> DailyReader<'a> {
        DailyReader {
            ctx,
            symbol: &self.span.symbol,
            exchange: &self.span.exchange,
            source: &self.span.source,
            daily: &self.daily,
        }
    }
}
