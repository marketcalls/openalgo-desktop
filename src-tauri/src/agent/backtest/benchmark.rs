//! The index a run is compared with: its daily closes over the same days, read
//! as the strategy's own bars are.

use super::job::day_of;
use super::order::Order;
use crate::agent::tools::numbers::as_number;
use crate::state::AppState;
use crate::trading::script_jobs::{read_bars, Series, Span};
use chrono::NaiveDate;
use serde_json::Value;

/// What a run is compared with when nothing is said.
pub const DEFAULT: &str = "NIFTY";
/// The indices of BSE the web knows; every other one is NSE's.
const OF_BSE: [&str; 3] = ["SENSEX", "BANKEX", "SENSEX50"];

/// Its closes by day, oldest first.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Benchmark {
    pub name: String,
    closes: Vec<(NaiveDate, f64)>,
}

impl Benchmark {
    /// From the closes it has; nothing with fewer than two to compare.
    pub fn of(name: &str, rows: &[Value]) -> Option<Benchmark> {
        let mut closes: Vec<(NaiveDate, f64)> = rows
            .iter()
            .filter_map(|row| Some((day_of(row)?, as_number(row.get("close")?)?)))
            .filter(|(_, close)| *close > 0.0)
            .collect();
        closes.sort_by_key(|(day, _)| *day);
        (closes.len() > 1).then(|| Benchmark {
            name: name.to_string(),
            closes,
        })
    }

    /// Its return over the period, as a share.
    pub fn grown(&self) -> Option<f64> {
        let (first, last) = (self.closes.first()?, self.closes.last()?);
        Some(last.1 / first.1 - 1.0)
    }

    /// What `capital` put into it on its first day is worth on `day`.
    pub fn worth(&self, capital: f64, day: NaiveDate) -> Option<f64> {
        let (_, first) = self.closes.first()?;
        let known = self.closes.partition_point(|(at, _)| *at <= day);
        let (_, close) = self.closes.get(known.checked_sub(1)?)?;
        Some(capital * close / first)
    }
}

/// What `order` is compared with, or a sentence on why with nothing.
pub async fn read(app: &AppState, order: &Order) -> Result<Option<Benchmark>, String> {
    let Some(name) = order.benchmark.as_deref() else {
        return Ok(None);
    };
    let exchange = match OF_BSE.contains(&name) {
        true => "BSE_INDEX",
        false => "NSE_INDEX",
    };
    let series = Series {
        symbol: name.to_string(),
        exchange: exchange.to_string(),
        interval: "D".into(),
    };
    let span = Span {
        from: order.start,
        to: order.end,
    };
    let rows = match read_bars(app, &series, span).await {
        Ok(bars) => bars.rows,
        Err(why) => {
            tracing::info!("No bars of the benchmark {}: {}", name, why);
            Vec::new()
        }
    };
    Benchmark::of(name, &rows).map(Some).ok_or_else(|| {
        format!(
            "The benchmark {} had no daily bars for the period, so the run has none.",
            name
        )
    })
}
