//! A run's figures after charges, from its trades and its account bar by bar.
//!
//! Percentages are in percent, rounded to two places; the rest to four, as the
//! web's `child.py` hands them to the model. Returns are of the account at the
//! last bar of each day in India, a year has 252 of them, and the risk-free rate
//! is nothing.

use super::costs::Costs;
use super::result::{Done, Trade};
use chrono::{DateTime, Datelike, NaiveDate};
use chrono_tz::{Asia::Kolkata, Tz};
use serde::Serialize;
use serde_json::{json, Map, Value};
use std::collections::BTreeMap;

const DAYS_A_YEAR: f64 = 252.0;
/// A yearly rate from less than a month says nothing.
const SHORTEST_YEARLY: f64 = 30.0;
const DAY_MS: f64 = 86_400_000.0;

fn in_india(at: i64) -> Option<DateTime<Tz>> {
    Some(DateTime::from_timestamp_millis(at)?.with_timezone(&Kolkata))
}

/// The day in India of a moment in epoch milliseconds.
pub fn day(at: i64) -> Option<NaiveDate> {
    in_india(at).map(|at| at.date_naive())
}

/// The moment as a result names it.
pub fn stamp(at: i64) -> Option<String> {
    in_india(at).map(|at| at.format("%Y-%m-%d %H:%M").to_string())
}

/// The account at one bar, the charges so far taken off it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Worth {
    pub at: i64,
    pub equity: f64,
    /// Below the highest it was, in rupees; never above nothing.
    pub fall: f64,
    pub fall_pct: f64,
}

/// One trade as a result lists it (the web's `TRADE_COLUMNS`, and its side).
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Listed {
    pub entry_time: String,
    pub exit_time: Option<String>,
    pub side: &'static str,
    pub quantity: f64,
    pub entry_price: f64,
    pub exit_price: Option<f64>,
    /// Before the charges.
    pub gross_pnl: f64,
    pub charges: f64,
    pub net_pnl: f64,
    pub return_pct: Option<f64>,
    pub days_held: Option<f64>,
    pub entry_reason: String,
    pub exit_reason: String,
}

/// What a run comes to.
#[derive(Debug, Clone, Default)]
pub struct Figures {
    /// Named as the web names them.
    pub metrics: Map<String, Value>,
    pub curve: Vec<Worth>,
    pub yearly: BTreeMap<i32, f64>,
    /// By year and month.
    pub monthly: BTreeMap<(i32, u32), f64>,
    pub trades: Vec<Listed>,
    pub by_exit_reason: BTreeMap<String, usize>,
}

/// A figure as JSON: nothing for one that does not exist.
fn plain(value: f64) -> Value {
    match value.is_finite() {
        true => json!((value * 1e4).round() / 1e4),
        false => Value::Null,
    }
}

/// A share of one as a percentage.
pub fn percent(share: f64) -> f64 {
    (share * 1e4).round() / 1e2
}

fn percent_value(share: Option<f64>) -> Value {
    match share.filter(|share| share.is_finite()) {
        Some(share) => json!(percent(share)),
        None => Value::Null,
    }
}

/// The account bar by bar from `from` on, less what had been charged by then.
fn curve(done: &Done, costs: &Costs, from: i64, capital: f64) -> Vec<Worth> {
    let mut charged = costs.at.clone();
    charged.sort_by_key(|(at, _)| *at);
    let mut charged = charged.into_iter().peekable();
    let (mut taken, mut highest) = (0.0, capital);
    let points = done.equity.iter().filter(|point| point.0 >= from);
    points
        .map(|point| {
            while let Some((_, cost)) = charged.next_if(|(at, _)| *at <= point.0) {
                taken += cost;
            }
            let equity = point.1 - taken;
            highest = f64::max(highest, equity);
            let fall = equity - highest;
            Worth {
                at: point.0,
                equity,
                fall,
                fall_pct: if highest > 0.0 { fall / highest } else { 0.0 },
            }
        })
        .collect()
}

/// The account at the end of each `period`, as a return on the one before.
fn returns<K: Ord + Copy>(
    curve: &[Worth],
    capital: f64,
    period: impl Fn(NaiveDate) -> K,
) -> BTreeMap<K, f64> {
    let mut ends: BTreeMap<K, f64> = BTreeMap::new();
    for worth in curve {
        if let Some(day) = day(worth.at) {
            ends.insert(period(day), worth.equity);
        }
    }
    let mut before = capital;
    ends.into_iter()
        .map(|(key, end)| {
            let share = if before > 0.0 {
                end / before - 1.0
            } else {
                0.0
            };
            before = end;
            (key, share)
        })
        .collect()
}

fn listed(trade: &Trade, charges: f64, exit_reason: String) -> Listed {
    let gross = trade.gross();
    let net = gross - trade.own_charges() - charges;
    let paid = trade.entry() * trade.units();
    let held = trade
        .closed()
        .map(|closed| (closed - trade.opened()) as f64 / DAY_MS);
    let places = |value: f64, by: f64| (value * by).round() / by;
    Listed {
        entry_time: stamp(trade.opened()).unwrap_or_default(),
        exit_time: trade.closed().and_then(stamp),
        side: if trade.is_long() { "long" } else { "short" },
        quantity: trade.units(),
        entry_price: places(trade.entry(), 1e4),
        exit_price: trade.exit().map(|price| places(price, 1e4)),
        gross_pnl: places(gross, 1e2),
        charges: places(trade.own_charges() + charges, 1e2),
        net_pnl: places(net, 1e2),
        return_pct: (paid > 0.0).then(|| percent(net / paid)),
        days_held: held.map(|days| places(days, 1e2)),
        entry_reason: trade.tag().to_string(),
        exit_reason,
    }
}

/// Why each trade ended: the tag of its last order out.
fn exit_reasons(done: &Done) -> Vec<String> {
    let mut reasons = vec![String::new(); done.trades.len()];
    for fill in done.fills.iter().filter(|fill| fill.is_exit()) {
        if let Some(reason) = reasons.get_mut(fill.trade()) {
            *reason = fill.tag().to_string();
        }
    }
    for (reason, trade) in reasons.iter_mut().zip(&done.trades) {
        if trade.closed().is_none() {
            *reason = "still open".into();
        } else if reason.is_empty() {
            *reason = "no tag".into();
        }
    }
    reasons
}

/// What a run comes to. `from` is its first moment, `capital` what it began
/// with.
pub fn of(done: &Done, costs: &Costs, from: i64, capital: f64) -> Figures {
    let curve = curve(done, costs, from, capital);
    let reasons = exit_reasons(done);
    let trades: Vec<Listed> = done
        .trades
        .iter()
        .zip(reasons)
        .enumerate()
        .map(|(i, (trade, reason))| {
            let charges = costs.per_trade.get(i).copied().unwrap_or(0.0);
            listed(trade, charges, reason)
        })
        .collect();
    let mut by_exit_reason = BTreeMap::new();
    for trade in trades.iter().filter(|trade| trade.exit_time.is_some()) {
        *by_exit_reason.entry(trade.exit_reason.clone()).or_insert(0) += 1;
    }
    let yearly = returns(&curve, capital, |day| day.year());
    let monthly = returns(&curve, capital, |day| (day.year(), day.month()));
    let daily: Vec<f64> = returns(&curve, capital, |day| day).into_values().collect();
    let mut metrics = Map::new();
    money(&mut metrics, done, costs, &curve, capital);
    risk(&mut metrics, &curve, &daily);
    periods(&mut metrics, &yearly, &monthly);
    closed(&mut metrics, done, costs);
    Figures {
        metrics,
        curve,
        yearly,
        monthly,
        trades,
        by_exit_reason,
    }
}

fn money(into: &mut Map<String, Value>, done: &Done, costs: &Costs, curve: &[Worth], capital: f64) {
    let end = curve.last().map_or(capital, |last| last.equity);
    let days = match (curve.first(), curve.last()) {
        (Some(first), Some(last)) => (last.at - first.at) as f64 / DAY_MS,
        _ => 0.0,
    };
    let grown = end / capital;
    let yearly = (days >= SHORTEST_YEARLY && grown > 0.0).then(|| grown.powf(365.25 / days) - 1.0);
    let own: f64 = done.trades.iter().map(Trade::own_charges).sum();
    let traded: f64 = done
        .fills
        .iter()
        .map(|fill| fill.units() * fill.price())
        .sum();
    for (name, value) in [
        ("start_equity", capital),
        ("end_equity", end),
        // The number the chart's Backtest panel shows, and what is left of it.
        ("net_profit_before_charges", done.summary.net_profit),
        ("net_profit", done.summary.net_profit - costs.total()),
        ("total_costs", costs.total() + own),
        ("turnover", traded),
    ] {
        into.insert(name.into(), plain(value));
    }
    into.insert("total_return_pct".into(), percent_value(Some(grown - 1.0)));
    into.insert("cagr_pct".into(), percent_value(yearly));
    let invested = done
        .equity
        .iter()
        .filter(|point| curve.first().is_some_and(|first| point.0 >= first.at));
    let (held, all) = invested.fold((0usize, 0usize), |(held, all), point| {
        (held + usize::from(point.2.abs() > 0.0), all + 1)
    });
    let exposure = (all > 0).then(|| held as f64 / all as f64);
    into.insert("exposure_pct".into(), percent_value(exposure));
}

/// The deepest fall with its days, and the longest time below a high.
fn falls(curve: &[Worth]) -> (Worth, f64, f64) {
    let mut deepest = Worth {
        at: 0,
        equity: 0.0,
        fall: 0.0,
        fall_pct: 0.0,
    };
    let (mut deepest_days, mut longest) = (0.0, 0.0);
    let mut high = curve.first().map_or(0, |first| first.at);
    let mut holds_deepest = false;
    for worth in curve {
        let days = (worth.at - high) as f64 / DAY_MS;
        if worth.fall < 0.0 {
            if worth.fall_pct < deepest.fall_pct {
                deepest = *worth;
                holds_deepest = true;
            }
        } else {
            high = worth.at;
        }
        longest = f64::max(longest, days);
        if holds_deepest {
            deepest_days = days;
        }
        if worth.fall >= 0.0 {
            holds_deepest = false;
        }
    }
    (deepest, deepest_days, longest)
}

fn risk(into: &mut Map<String, Value>, curve: &[Worth], daily: &[f64]) {
    let (deepest, deepest_days, longest) = falls(curve);
    let n = daily.len() as f64;
    let mean = daily.iter().sum::<f64>() / n;
    let spread = (daily.iter().map(|r| (r - mean).powi(2)).sum::<f64>() / (n - 1.0)).sqrt();
    let below = (daily.iter().map(|r| r.min(0.0).powi(2)).sum::<f64>() / n).sqrt();
    let yearly = DAYS_A_YEAR.sqrt();
    let over = |by: f64| {
        if by > 0.0 {
            mean / by * yearly
        } else {
            f64::NAN
        }
    };
    into.insert(
        "volatility_pct".into(),
        percent_value(Some(spread * yearly)),
    );
    into.insert(
        "max_drawdown_pct".into(),
        percent_value(Some(deepest.fall_pct)),
    );
    let grown = into.get("cagr_pct").and_then(Value::as_f64);
    let calmar = grown.filter(|_| deepest.fall_pct < 0.0);
    let calmar = calmar.map_or(f64::NAN, |pct| pct / 100.0 / -deepest.fall_pct);
    let lowest = curve.iter().map(|worth| worth.fall).fold(0.0, f64::min);
    for (name, value) in [
        ("max_drawdown_amount", lowest),
        ("max_drawdown_days", deepest_days),
        ("longest_drawdown_days", longest),
        ("sharpe", over(spread)),
        ("sortino", over(below)),
        ("calmar", calmar),
    ] {
        into.insert(name.into(), plain(value));
    }
}

fn periods(
    into: &mut Map<String, Value>,
    yearly: &BTreeMap<i32, f64>,
    monthly: &BTreeMap<(i32, u32), f64>,
) {
    for (name, value) in [
        ("best_year_pct", yearly.values().copied().reduce(f64::max)),
        ("worst_year_pct", yearly.values().copied().reduce(f64::min)),
        ("best_month_pct", monthly.values().copied().reduce(f64::max)),
        (
            "worst_month_pct",
            monthly.values().copied().reduce(f64::min),
        ),
    ] {
        into.insert(name.into(), percent_value(value));
    }
}

/// The longest run of trades that won, and of those that did not.
fn in_a_row(nets: &[f64]) -> (usize, usize) {
    let (mut won, mut lost, mut most_won, mut most_lost) = (0, 0, 0, 0);
    for net in nets {
        if *net > 0.0 {
            (won, lost) = (won + 1, 0);
        } else {
            (won, lost) = (0, lost + 1);
        }
        most_won = most_won.max(won);
        most_lost = most_lost.max(lost);
    }
    (most_won, most_lost)
}

/// What the closed trades came to, each after its charges.
fn closed(into: &mut Map<String, Value>, done: &Done, costs: &Costs) {
    let mut nets = Vec::new();
    let mut held = 0.0;
    for (i, trade) in done.trades.iter().enumerate() {
        let Some(at) = trade.closed() else { continue };
        let charges = trade.own_charges() + costs.per_trade.get(i).copied().unwrap_or(0.0);
        nets.push(trade.gross() - charges);
        held += (at - trade.opened()) as f64 / DAY_MS;
    }
    let won: Vec<f64> = nets.iter().copied().filter(|net| *net > 0.0).collect();
    let lost: Vec<f64> = nets.iter().copied().filter(|net| *net <= 0.0).collect();
    let (gain, loss): (f64, f64) = (won.iter().sum(), lost.iter().sum());
    let mean = |sum: f64, n: usize| if n > 0 { sum / n as f64 } else { f64::NAN };
    let (average_win, average_loss) = (mean(gain, won.len()), mean(loss, lost.len()));
    let ratio = |over: f64, under: f64| if under < 0.0 { over / -under } else { f64::NAN };
    let (most_won, most_lost) = in_a_row(&nets);
    for (name, count) in [
        ("trades", nets.len()),
        ("open_trades", done.trades.len() - nets.len()),
        ("winning_trades", won.len()),
        ("losing_trades", lost.len()),
        ("max_consecutive_wins", most_won),
        ("max_consecutive_losses", most_lost),
    ] {
        into.insert(name.into(), json!(count));
    }
    for (name, value) in [
        ("profit_factor", ratio(gain, loss)),
        ("expectancy", mean(gain + loss, nets.len())),
        ("payoff_ratio", ratio(average_win, average_loss)),
        ("average_win", average_win),
        ("average_loss", average_loss),
        ("largest_win", won.iter().copied().fold(f64::NAN, f64::max)),
        (
            "largest_loss",
            lost.iter().copied().fold(f64::NAN, f64::min),
        ),
        ("average_holding_days", mean(held, nets.len())),
    ] {
        into.insert(name.into(), plain(value));
    }
    let share = (!nets.is_empty()).then(|| won.len() as f64 / nets.len() as f64);
    into.insert("win_rate_pct".into(), percent_value(share));
}
