//! The candle chart of one instrument's range (the web's
//! `services/agent/tools/candles_card.py`).
//!
//! `plot_price_chart` draws it and `get_history` shows its range with the
//! same chart, so a chart of one range cannot differ by which tool drew it.

use crate::agent::contract::json::json_safe;
use crate::agent::contract::tool::ToolCtx;
use crate::agent::tools::market::candles::chart_bars;
use crate::agent::tools::market::range::{Candles, ChartRange};
use crate::agent::tools::near_month::NearMonth;
use crate::agent::tools::price_reference::{reference_close, DailyReader};
use crate::agent::tools::viz::TIMEZONE;
use serde_json::{json, Map, Value};

pub const DEFAULT_CHART_TYPE: &str = "candlestick";

/// Most bars one chart carries (newest kept, with a notice).
pub const MAX_CHART_BARS: usize = 1500;

/// How a range is drawn.
pub struct Look<'a> {
    pub chart_type: &'a str,
    pub indicators: &'a [Value],
}

impl Default for Look<'_> {
    fn default() -> Self {
        Look {
            chart_type: DEFAULT_CHART_TYPE,
            indicators: &[],
        }
    }
}

/// The `candles` spec of a range, or `None` when it holds no bar. The
/// chart's own caveats are added to `notices`.
pub async fn candles_spec(
    span: &ChartRange,
    candles: &Candles,
    reader: &DailyReader<'_>,
    look: &Look<'_>,
    notices: &mut Vec<String>,
) -> Option<Map<String, Value>> {
    let mut bars = chart_bars(&candles.records, &candles.columns);
    let total = bars.len();
    if total > MAX_CHART_BARS {
        let omitted = total - MAX_CHART_BARS;
        bars.drain(..omitted);
        notices.push(format!(
            "{} of {} bars were older than the {} the chart carries, so the chart starts later than the range asked for. The summary covers the whole range.",
            omitted, total, MAX_CHART_BARS
        ));
    }
    let reference = reference_close(reader, &span.interval, &bars, notices).await?;
    let resolved: Vec<Value> = span.near.iter().map(NearMonth::wire).collect();
    let mut spec = Map::new();
    spec.insert("symbol".into(), json!(span.symbol));
    spec.insert("exchange".into(), json!(span.exchange));
    spec.insert("interval".into(), json!(span.interval));
    spec.insert("chart_type".into(), json!(look.chart_type));
    spec.insert("start_date".into(), json!(span.start));
    spec.insert("end_date".into(), json!(span.end));
    spec.insert("source".into(), json!(span.source));
    spec.insert("timezone".into(), json!(TIMEZONE));
    spec.insert("bar_count".into(), json!(bars.len()));
    spec.insert("bars".into(), json!(bars));
    spec.insert("indicators".into(), json!(look.indicators));
    spec.insert(
        "summary".into(),
        json_safe(&Value::Object(candles.summary.clone())),
    );
    spec.insert("reference_close".into(), json!(reference.close));
    spec.insert("reference_source".into(), json!(reference.source.as_str()));
    spec.insert(
        "tick_size".into(),
        json!(master_tick(reader.ctx, &span.symbol, &span.exchange)),
    );
    spec.insert("resolved".into(), json!(resolved));
    if !notices.is_empty() {
        spec.insert("notices".into(), json!(notices));
    }
    Some(spec)
}

/// The tick the instrument list gives for an instrument, or `None` when it
/// gives none: a chart then keeps its own decimals rather than a guess.
fn master_tick(ctx: &ToolCtx, symbol: &str, exchange: &str) -> Option<f64> {
    let row = ctx.app.symbols.by_symbol(exchange, symbol)?;
    (row.tick_size.is_finite() && row.tick_size > 0.0).then_some(row.tick_size)
}
