//! The card a data tool draws of what it read, so its figures are never
//! retyped (the web's `services/agent/tools/snapshot_cards.py`).
//!
//! `get_quote`, `get_quotes`, `get_depth`, `get_funds`, `get_positions`,
//! `get_holdings` and `get_orderbook` each draw one `snapshot` card of what
//! they read. The card's figures are taken from the tool's own answer, so the
//! card and what the model reads cannot differ, and the page refreshes the
//! card with the same read ([`crate::agent::views`]). `get_history` draws its
//! range as the chart `plot_price_chart` draws, and a range either tool
//! already charted in this answer is not charted again.
//!
//! The tool's answer says a card is on screen only when one is.

use crate::agent::contract::json::json_safe;
use crate::agent::contract::tool::{ToolCtx, ToolOutcome};
use crate::agent::contract::viz::{left_out_message, SNAPSHOT_KIND};
use crate::agent::tools::account::current_mode;
use crate::agent::tools::answer::result_json;
use crate::agent::tools::market::range::ChartRange;
use crate::agent::tools::near_month::NearMonth;
use crate::agent::tools::values::truthy;
use crate::agent::views::registry;
use serde_json::{json, Map, Value};
use std::future::Future;

/// The line a tool's answer ends with when its card is on the trader's
/// screen.
pub const CARD_SHOWN: &str = "The trader already sees these figures in a card shown with your answer. Do not retype them as a markdown table; summarise or interpret them instead.";

/// The line `get_history`'s answer ends with when its range is charted.
pub const CHART_SHOWN: &str = "The trader already sees these candles as a chart shown with your answer. Do not list the bars or retype them as a table; describe what the chart shows instead.";

/// The read a charted range is remembered under.
const HISTORY_READ: &str = "history";

/// What a data tool read: the read its card is refreshed with and its
/// arguments, and each bare underlying read as its near-month future.
pub struct Asked {
    pub tool: &'static str,
    /// The name of the read in the registry of views.
    pub view: &'static str,
    pub args: Map<String, Value>,
    pub resolved: Vec<NearMonth>,
}

/// The field a read must fill for its card to show any figure. A book is
/// drawn even when empty, because an empty book is an answer.
fn figures_field(view: &str) -> Option<&'static str> {
    match view {
        "quotes" => Some("quote"),
        "multi_quotes" => Some("results"),
        "depth" => Some("depth"),
        "funds" => Some("funds"),
        _ => None,
    }
}

/// The key one read with its arguments is remembered under in an answer. A
/// JSON map is written in key order, so equal arguments give equal keys.
fn read_key(view: &str, args: &Map<String, Value>) -> String {
    json!([view, args]).to_string()
}

/// Whether the model asked for a card (`display`, on unless it says not to)
/// on a surface that shows one; a chat app does not.
fn wanted(ctx: &ToolCtx, args: &Map<String, Value>) -> bool {
    ctx.viz.is_present() && !ctx.chat_app && args.get("display").is_none_or(truthy)
}

fn with_line(answer: &ToolOutcome, line: &str) -> ToolOutcome {
    ToolOutcome::Ok(format!("{}\n{}", answer.text(), line))
}

/// A data tool's `answer`, after drawing its card when this answer shows
/// one. `args` are the tool's own, for its `display`.
pub fn show(
    ctx: &ToolCtx,
    asked: Asked,
    answer: ToolOutcome,
    args: &Map<String, Value>,
) -> ToolOutcome {
    if !wanted(ctx, args) {
        return answer;
    }
    let Some((view, checked, data)) = readable(&asked, &answer) else {
        return answer;
    };
    if ctx.viz.claim_card(read_key(asked.view, &checked)) {
        let source = view.subject_of(&checked);
        let title = match asked.resolved.as_slice() {
            [near] if checked.contains_key("symbol") => near.title(),
            _ => source.clone(),
        };
        let resolved: Vec<Value> = asked.resolved.iter().map(NearMonth::wire).collect();
        let mut spec = Map::new();
        spec.insert("read".into(), json!(asked.view));
        spec.insert("args".into(), Value::Object(checked));
        spec.insert("data".into(), data);
        spec.insert("as_of".into(), json!(epoch_seconds(ctx)));
        spec.insert("mode".into(), json!(current_mode(ctx)));
        spec.insert("resolved".into(), json!(resolved));
        ctx.viz
            .emit(asked.tool, SNAPSHOT_KIND, spec, &title, &source);
    }
    with_line(&answer, CARD_SHOWN)
}

/// The read, its checked arguments and its figures, when the answer carries
/// any the card can show.
fn readable(
    asked: &Asked,
    answer: &ToolOutcome,
) -> Option<(&'static registry::View, Map<String, Value>, Value)> {
    let view = registry::view(asked.view)?;
    let checked = view
        .checked_args(Some(&Value::Object(asked.args.clone())))
        .ok()?;
    let data = result_json(answer.text()).filter(Value::is_object)?;
    let filled = figures_field(asked.view).is_none_or(|f| data.get(f).is_some_and(truthy));
    filled.then_some((view, checked, data))
}

/// When the figures were read, in epoch seconds.
fn epoch_seconds(ctx: &ToolCtx) -> f64 {
    ctx.app.now().timestamp_millis() as f64 / 1000.0
}

/// Record that a tool charted `span`, so the answer does not chart it again.
pub fn mark_charted(ctx: &ToolCtx, span: &ChartRange) {
    ctx.viz.claim_card(read_key(HISTORY_READ, &span.args()));
}

/// `get_history`'s `answer`, after charting its range when this answer shows
/// one. `build` makes the chart's spec, `None` when the range holds no bar;
/// it is awaited only when a chart is drawn, since it may read the previous
/// session's close.
pub async fn show_chart(
    ctx: &ToolCtx,
    span: &ChartRange,
    tool: &str,
    answer: ToolOutcome,
    args: &Map<String, Value>,
    build: impl Future<Output = Option<Map<String, Value>>>,
) -> ToolOutcome {
    if !wanted(ctx, args) {
        return answer;
    }
    let key = read_key(HISTORY_READ, &span.args());
    if ctx.viz.has_card(&key) {
        return with_line(&answer, CHART_SHOWN);
    }
    let left_out = || with_line(&answer, &left_out_message("chart", &span.symbol));
    if !ctx.viz.chart_room() {
        return left_out();
    }
    let Some(spec) = build.await else {
        return answer;
    };
    let Value::Object(safe) = json_safe(&Value::Object(spec)) else {
        return answer;
    };
    if !ctx.viz.claim_card(key) {
        return with_line(&answer, CHART_SHOWN);
    }
    if !ctx
        .viz
        .emit(tool, "candles", safe, &span.title(), "history_service")
    {
        return left_out();
    }
    with_line(&answer, CHART_SHOWN)
}

#[cfg(test)]
mod tests;
