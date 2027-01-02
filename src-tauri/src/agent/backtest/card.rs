//! A backtest's result card, and the lines a chat app sends in its place (the
//! web's `services/agent/backtest/card.py`).
//!
//! Every number on the card comes from the run's own result, never from the
//! model. It names the result before charges, which is the one the chart's
//! Backtest panel shows, beside the one after them.

use super::benchmark::Benchmark;
use super::costs::Costs;
use super::figures::{day, percent, Figures, Listed, Worth};
use super::order::Order;
use super::result::Done;
use serde_json::{json, Map, Value};

/// The `viz` kind of the card.
pub const KIND: &str = "backtest";
/// The app's own page of one run, and where its data comes from.
const PAGE: &str = "/agent/backtests";
const ROUTE: &str = "/agent/api/backtests";

/// Points of the card's curve, and trades it marks on a chart (the web's
/// `CURVE_POINTS` and `MARKED_TRADES`).
pub const CURVE_POINTS: usize = 400;
const MARKED_TRADES: usize = 400;
/// Fills marked in all: a trade may be built and closed in many.
const MARKED_FILLS: usize = 1_600;
/// Best and worst trades named.
const TRADES_SHOWN: usize = 3;

/// The figures of the card's strip, in its order.
const STRIP: [&str; 14] = [
    "net_profit_before_charges",
    "net_profit",
    "total_return_pct",
    "cagr_pct",
    "max_drawdown_pct",
    "max_drawdown_amount",
    "trades",
    "open_trades",
    "win_rate_pct",
    "profit_factor",
    "sharpe",
    "exposure_pct",
    "total_costs",
    "end_equity",
];

/// Where the trader opens a run.
pub fn page(run_id: &str) -> String {
    format!("{}/{}", PAGE, run_id)
}

/// Where its trades are downloaded.
pub fn trades_url(run_id: &str) -> String {
    format!("{}/{}/trades", ROUTE, run_id)
}

/// Whole digits in the Indian grouping: `1,06,069`.
pub fn in_groups(digits: String) -> String {
    let Some(head) = digits.len().checked_sub(3).filter(|n| *n > 0) else {
        return digits;
    };
    let mut out = String::with_capacity(digits.len() + head / 2 + 1);
    for (i, c) in digits.chars().enumerate() {
        let left = head.saturating_sub(i);
        if i > 0 && i <= head && left.is_multiple_of(2) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

/// Whole rupees, a half going to the even one: `Rs 1,06,069`, `Rs -4,32,562`.
pub fn rupees(value: Option<&Value>) -> String {
    let Some(value) = value.and_then(Value::as_f64) else {
        return "Rs -".into();
    };
    let whole = value.round_ties_even();
    let sign = if whole < 0.0 { "-" } else { "" };
    format!("Rs {}{}", sign, in_groups(format!("{:.0}", whole.abs())))
}

fn in_percent(value: Option<&Value>) -> String {
    match value.and_then(Value::as_f64) {
        Some(value) => format!("{:.2}%", value),
        None => "-".into(),
    }
}

/// How the strategy sizes a trade, in words.
pub fn position_size(order: &Order, done: &Done) -> String {
    let n = order.size.unwrap_or(done.declared.qty);
    let shares = matches!(order.exchange.as_str(), "NSE" | "BSE");
    let unit = match (done.declared.qty_type.as_str(), shares) {
        ("lots", _) => "lot",
        (_, true) => "share",
        _ => "unit",
    };
    let plural = if n == 1.0 { "" } else { "s" };
    format!("{} {}{} per trade", n, unit, plural)
}

/// At most `most` of them, evenly spread, the first and the last among them.
pub fn thinned(curve: &[Worth], most: usize) -> Vec<Worth> {
    if curve.len() <= most || most < 2 {
        return curve.to_vec();
    }
    (0..most)
        .filter_map(|i| curve.get(i * (curve.len() - 1) / (most - 1)).copied())
        .collect()
}

/// A curve as the card and the run's page draw it: times in epoch seconds.
pub fn points(curve: &[Worth], capital: f64, benchmark: Option<&Benchmark>) -> Vec<Value> {
    let two = |value: f64| (value * 1e2).round() / 1e2;
    curve
        .iter()
        .map(|worth| {
            let index = benchmark.zip(day(worth.at));
            let index = index.and_then(|(one, day)| one.worth(capital, day));
            json!({
                "time": worth.at / 1000,
                "equity": two(worth.equity),
                "drawdown_pct": percent(worth.fall_pct),
                "benchmark": index.map(two),
            })
        })
        .collect()
}

/// Each year and its return, as the card and the run's page draw them.
pub fn yearly(found: &Figures) -> Vec<Value> {
    let yearly = found.yearly.iter();
    yearly
        .map(|(year, share)| json!([year.to_string(), percent(*share)]))
        .collect()
}

/// The best and the worst trades that were closed, by what they left.
pub fn best_and_worst(trades: &[Listed]) -> (Vec<&Listed>, Vec<&Listed>) {
    let mut closed: Vec<&Listed> = trades.iter().filter(|t| t.exit_time.is_some()).collect();
    closed.sort_by(|a, b| b.net_pnl.total_cmp(&a.net_pnl));
    let best = closed.iter().take(TRADES_SHOWN).copied().collect();
    closed.sort_by(|a, b| a.net_pnl.total_cmp(&b.net_pnl));
    closed.truncate(TRADES_SHOWN);
    (best, closed)
}

/// The fills of the last trades, as the chart's own backtest marks them.
fn markers(done: &Done) -> Vec<Value> {
    let from = done.trades.len().saturating_sub(MARKED_TRADES);
    let earlier = done.fills.len().saturating_sub(MARKED_FILLS);
    done.fills
        .iter()
        .skip(earlier)
        .filter(|fill| fill.trade() >= from)
        .map(|fill| {
            json!({
                "time": fill.at(),
                "kind": if fill.is_exit() { "exit" } else { "entry" },
                "side": if fill.is_buy() { "buy" } else { "sell" },
                "units": fill.units(),
                "price": fill.price(),
                "tag": fill.tag(),
                "tradeIndex": fill.trade(),
            })
        })
        .collect()
}

/// What a run was asked, as the card's header, the kept run and the model read
/// it.
pub fn header(order: &Order, done: &Done, benchmark: Option<&Benchmark>) -> Map<String, Value> {
    let name = match done.title.trim() {
        "" => "Strategy",
        title => title,
    };
    let mut header = Map::new();
    for (key, value) in [
        ("strategy", json!(name)),
        ("symbol", json!(order.symbol)),
        ("exchange", json!(order.exchange)),
        ("interval", json!(order.interval)),
        ("period", json!({"start": order.start, "end": order.end})),
        ("capital", json!(order.capital)),
        ("position_size", json!(position_size(order, done))),
        (
            "benchmark",
            json!(benchmark.map_or("", |one| one.name.as_str())),
        ),
    ] {
        header.insert(key.into(), value);
    }
    header
}

/// Everything a card is drawn from, beside the run's figures.
pub struct Shown<'a> {
    pub run_id: &'a str,
    pub order: &'a Order,
    pub done: &'a Done,
    pub costs: &'a Costs,
    pub found: &'a Figures,
    pub benchmark: Option<&'a Benchmark>,
    pub warnings: &'a [String],
}

impl Shown<'_> {
    /// The card's `spec`.
    pub fn spec(&self) -> Map<String, Value> {
        let figures = &self.found.metrics;
        let strip: Map<String, Value> = STRIP
            .iter()
            .map(|name| {
                let value = figures.get(*name).cloned();
                (name.to_string(), value.unwrap_or_default())
            })
            .collect();
        let capital = self.order.capital;
        let curve = thinned(&self.found.curve, CURVE_POINTS);
        let (best, worst) = best_and_worst(&self.found.trades);
        let mut spec = header(self.order, self.done, self.benchmark);
        for (key, value) in [
            ("run_id", json!(self.run_id)),
            ("metrics", Value::Object(strip)),
            ("rate_card", json!(self.costs.card)),
            ("warnings", json!(self.warnings)),
            (
                "benchmark_return_pct",
                json!(self.benchmark.and_then(Benchmark::grown).map(percent)),
            ),
            ("curve", json!(points(&curve, capital, self.benchmark))),
            ("yearly", json!(yearly(self.found))),
            ("best_trades", json!(best)),
            ("worst_trades", json!(worst)),
            ("markers", json!(markers(self.done))),
            ("tearsheet_url", json!(page(self.run_id))),
            ("trades_url", json!(trades_url(self.run_id))),
            ("code", json!(self.order.code)),
        ] {
            spec.insert(key.into(), value);
        }
        spec
    }
}

/// What a chat app sends for the card: the run in two lines, and where its page
/// is on `host`.
pub fn chat_line(shown: &Map<String, Value>, host: &str) -> String {
    let text = |key: &str| shown.get(key).and_then(Value::as_str).unwrap_or("-");
    let day = |key: &str| {
        let period = shown.get("period").and_then(|period| period.get(key));
        period.and_then(Value::as_str).unwrap_or("-")
    };
    let figure = |key: &str| shown.get("metrics").and_then(|all| all.get(key));
    let trades = figure("trades").and_then(Value::as_u64).unwrap_or(0);
    format!(
        "Backtest of {} on {}:{}, {}, {} to {}, capital {}.\nNet profit {} ({}), CAGR {}, max drawdown {}, {} trades, win rate {}.\nTearsheet: {}{}",
        text("strategy"),
        text("exchange"),
        text("symbol"),
        text("interval"),
        day("start"),
        day("end"),
        rupees(shown.get("capital")),
        rupees(figure("net_profit")),
        in_percent(figure("total_return_pct")),
        in_percent(figure("cagr_pct")),
        in_percent(figure("max_drawdown_pct")),
        trades,
        in_percent(figure("win_rate_pct")),
        host.trim_end_matches('/'),
        text("tearsheet_url"),
    )
}
