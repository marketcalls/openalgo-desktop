//! A backtest as a short script job: the bars it may read, and what was read.

use super::limits;
use super::order::{warm_up_days, Order};
use crate::state::AppState;
use crate::trading::script_jobs::{Asked, Bars, Bounds, JobKind, Places, Series, Span};
use chrono::{DateTime, Days, NaiveDate};
use chrono_tz::Asia::Kolkata;
use parking_lot::Mutex;
use serde::Serialize;
use serde_json::Value;
use std::time::Duration;

/// Calendar days in a row with no bar that are said: longer than any holiday
/// the exchanges had.
const A_GAP: i64 = 7;
/// The most gaps that are named.
const GAPS: usize = 3;

/// The strategy's own bars, as they were read.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Read {
    pub source: &'static str,
    pub bars: usize,
    /// The day of the first and the last bar.
    pub first: Option<NaiveDate>,
    pub last: Option<NaiveDate>,
    /// Stretches inside the period with no bar: the last day before and the
    /// first after.
    #[serde(skip)]
    pub gaps: Vec<(NaiveDate, NaiveDate)>,
    /// Why they were not handed to the run.
    #[serde(skip)]
    pub refused: Option<String>,
}

pub struct BacktestKind {
    order: Order,
    facts: Value,
    read: Mutex<Read>,
}

impl BacktestKind {
    pub fn new(app: &AppState, order: &Order) -> Self {
        let today = app.now().with_timezone(&Kolkata).date_naive();
        let facts = app
            .trading
            .facts
            .get(app, &order.symbol, &order.exchange, today);
        Self {
            order: order.clone(),
            facts,
            read: Mutex::default(),
        }
    }

    /// What was read of the strategy's own bars.
    pub fn read(&self) -> Read {
        self.read.lock().clone()
    }
}

impl JobKind for BacktestKind {
    fn places(&self) -> Places {
        Places::Backtest
    }

    fn bounds(&self) -> Bounds {
        Bounds {
            time: limits::TIME,
            bars: limits::most_bars(),
            other_series: limits::OTHER_SERIES,
            answer_bytes: limits::ANSWER_BYTES,
            // The web's answer to a third one is that there is no place.
            wait: Duration::ZERO,
        }
    }

    fn series(&self) -> Series {
        Series {
            symbol: self.order.symbol.clone(),
            exchange: self.order.exchange.clone(),
            interval: self.order.interval.clone(),
        }
    }

    fn job(&self) -> Value {
        let mut facts = self.facts.clone();
        if let Some(body) = facts.as_object_mut() {
            body.insert("status".into(), Value::from("success"));
        }
        self.order.to_json(facts)
    }

    fn span(&self, asked: &Asked) -> Result<Span, String> {
        let earlier = match asked.warm {
            true => u64::try_from(warm_up_days(&asked.series.interval)).unwrap_or(0),
            false => 0,
        };
        let from = self.order.start.checked_sub_days(Days::new(earlier));
        Ok(Span {
            from: from.unwrap_or(self.order.start),
            to: self.order.end,
        })
    }

    fn take(&self, asked: &Asked, bars: Bars) -> Result<Vec<Value>, String> {
        let most = limits::most_bars();
        let too_many = (bars.rows.len() > most)
            .then(|| limits::does_not_fit(bars.rows.len(), &asked.series.interval));
        if asked.own {
            let mut read = about(&bars, &self.order);
            read.refused = too_many.clone();
            *self.read.lock() = read;
        }
        too_many.map_or(Ok(bars.rows), Err)
    }
}

/// The day in India of a bar of `/api/v1/history`.
pub fn day_of(row: &Value) -> Option<NaiveDate> {
    let at = row.get("timestamp").and_then(Value::as_i64)?;
    Some(
        DateTime::from_timestamp(at, 0)?
            .with_timezone(&Kolkata)
            .date_naive(),
    )
}

fn about(bars: &Bars, order: &Order) -> Read {
    let mut days: Vec<NaiveDate> = bars.rows.iter().filter_map(day_of).collect();
    days.dedup();
    let inside = days.iter().copied().filter(|day| *day >= order.start);
    let mut edges = vec![order.start];
    edges.extend(inside);
    edges.push(order.end);
    let gaps = edges
        .windows(2)
        .filter(|two| (two[1] - two[0]).num_days() > A_GAP)
        .map(|two| (two[0], two[1]))
        .take(GAPS)
        .collect();
    Read {
        source: bars.source,
        bars: bars.rows.len(),
        first: days.first().copied(),
        last: days.last().copied(),
        gaps,
        refused: None,
    }
}
