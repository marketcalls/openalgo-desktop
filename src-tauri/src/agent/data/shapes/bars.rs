//! Shapes of one or two figures a row: a ranking, values in their order, a
//! change, and a before and after.

use super::super::keys::{figure_format, is_change, Format};
use super::super::table::Table;
use super::pick::{figure, figure_named, labelled, pair};
use super::{Chart, Fit, Options, MAX_BARS, MAX_TABLE_ROWS, MOVE_KEY, MOVE_LABEL};
use crate::agent::tools::numbers::py_round;
use serde_json::{json, Value};

/// A previous and a current price, by name: their move is a change.
const MOVES: &[(&str, &str)] = &[
    ("prev_close", "ltp"),
    ("previous_close", "ltp"),
    ("previous", "current"),
];
/// Two columns that make a before and after, or a low and a high.
const PAIRS: &[(&str, &str)] = &[
    ("before", "after"),
    ("previous", "current"),
    ("prev_close", "ltp"),
    ("previous_close", "ltp"),
    ("open", "close"),
    ("start", "end"),
    ("low", "high"),
    ("day_low", "day_high"),
    ("min", "max"),
    ("week52_low", "week52_high"),
    ("low_52w", "high_52w"),
];
/// The share of the axis two marks must sit apart to read as two.
const VISIBLE_GAP: f64 = 0.03;

/// A row's name and its figure.
type Bar = (String, f64);

/// The rows that have a figure.
fn bars(names: Vec<String>, figures: Vec<Option<f64>>) -> Vec<Bar> {
    names
        .into_iter()
        .zip(figures)
        .filter_map(|(name, figure)| Some((name, figure?)))
        .collect()
}

fn highest_first(bars: &mut [Bar]) {
    bars.sort_by(|a, b| b.1.total_cmp(&a.1));
}

/// Whose figures the bars are.
struct Of<'a> {
    label: &'a str,
    key: &'a str,
    row_key: &'a str,
}

fn chart(bars: Vec<Bar>, of: &Of<'_>, more: Value) -> Chart {
    let below_zero = bars.iter().any(|(_, n)| *n < 0.0);
    let (labels, values): (Vec<String>, Vec<f64>) = bars.into_iter().unzip();
    let mut chart = Chart::of(more, Some(figure_format(of.key)));
    chart.below_zero = below_zero;
    for (key, value) in [
        ("labels", json!(labels)),
        ("values", json!(values)),
        ("value_label", json!(of.label)),
        ("value_key", json!(of.key)),
        ("label_key", json!(of.row_key)),
    ] {
        chart.spec.insert(key.into(), value);
    }
    chart
}

/// Every row by one figure. A top N passes every row with its `limit`, so
/// the page can show the rest; a bottom N passes the lowest N and says so.
/// A figure below zero is drawn either side of zero, so its rows are cut as
/// a change's are.
pub fn ranking(table: &Table, options: &Options) -> Fit<Chart> {
    if table.rows.len() < 2 {
        return Err("a ranking needs at least two rows".into());
    }
    let (row_key, names) = labelled(table)?;
    let at = figure(table, options, None)
        .ok_or("it has no single figure to rank by: name one with options.value")?;
    let label = &table.columns[at].label;
    let mut pairs = bars(names, table.figures(at));
    if pairs.len() < 2 {
        return Err(format!("{label} has fewer than two figures"));
    }
    if options.ascending {
        pairs.sort_by(|a, b| a.1.total_cmp(&b.1));
    } else {
        highest_first(&mut pairs);
    }
    let mut limit = None;
    let mut notes = Vec::new();
    if pairs.iter().any(|(_, n)| *n < 0.0) {
        pairs.truncate(options.limit.unwrap_or(MAX_BARS).min(MAX_BARS));
    } else if options.ascending {
        pairs.truncate(options.limit.unwrap_or(usize::MAX));
        let which = match options.limit {
            Some(_) => format!("The {} lowest", pairs.len()),
            None => "Every row".into(),
        };
        notes.push(format!(
            "{which} by {label}, highest first: the arrow turns them lowest first."
        ));
    } else {
        limit = options.limit;
        if pairs.len() > MAX_TABLE_ROWS {
            notes.push(format!(
                "The top {MAX_TABLE_ROWS} of {} by {label}.",
                pairs.len()
            ));
            pairs.truncate(MAX_TABLE_ROWS);
        }
    }
    let of = Of {
        label,
        key: &table.columns[at].key,
        row_key: &row_key,
    };
    Ok(chart(pairs, &of, json!({"limit": limit, "notes": notes})))
}

/// One figure across the rows, in the order they were read.
pub fn values(table: &Table, options: &Options) -> Fit<Chart> {
    if table.rows.len() < 2 {
        return Err("values across categories need at least two rows".into());
    }
    let (row_key, names) = labelled(table)?;
    let at = figure(table, options, None)
        .ok_or("it has no single figure to draw: name one with options.value")?;
    let mut pairs = bars(names, table.figures(at));
    match options.limit {
        Some(limit) => pairs.truncate(limit),
        None if pairs.len() > MAX_BARS => {
            return Err(format!(
                "{} rows are more bars than read well: rank them, or name a limit",
                pairs.len()
            ));
        }
        None => {}
    }
    let label = &table.columns[at].label;
    if pairs.is_empty() {
        return Err(format!("{label} has no figures"));
    }
    let of = Of {
        label,
        key: &table.columns[at].key,
        row_key: &row_key,
    };
    Ok(chart(pairs, &of, json!({})))
}

/// Each row's move in percent from its previous price to its current one,
/// when the table has both. A row without one of them, or with a previous
/// price of zero, has no move.
pub fn moved(table: &Table) -> Option<Vec<Option<f64>>> {
    let (before, after) = pair(table, MOVES)?;
    let moves = table.figures(before).into_iter().zip(table.figures(after));
    Some(
        moves
            .map(|(start, end)| {
                let start = start.filter(|s| *s != 0.0)?;
                Some(py_round((end? / start - 1.0) * 100.0, 2))
            })
            .collect(),
    )
}

pub fn change(table: &Table, options: &Options) -> Fit<Chart> {
    let (row_key, names) = labelled(table)?;
    let found = figure(table, options, Some(is_change));
    let Some(at) = found else {
        let moves = moved(table).filter(|_| options.value.is_none());
        let moves = moves.ok_or("no figure that moves up and down: name one with options.value")?;
        let of = Of {
            label: MOVE_LABEL,
            key: MOVE_KEY,
            row_key: &row_key,
        };
        let mut chart = bars_of_change(names, moves, &of, options)?;
        chart.moved = true;
        return Ok(chart);
    };
    let (label, key) = (&table.columns[at].label, &table.columns[at].key);
    let figures = table.figures(at);
    let held: Vec<f64> = figures.iter().copied().flatten().collect();
    if held.is_empty() {
        return Err(format!("{label} has no figures"));
    }
    let signed = held.iter().any(|n| *n < 0.0) && held.iter().any(|n| *n > 0.0);
    if !signed && !is_change(key) {
        return Err(format!("{label} is not a change: no figure is below zero"));
    }
    let of = Of {
        label,
        key,
        row_key: &row_key,
    };
    bars_of_change(names, figures, &of, options)
}

/// The largest moves either way: past the limit, half from each end.
fn bars_of_change(
    names: Vec<String>,
    figures: Vec<Option<f64>>,
    of: &Of<'_>,
    options: &Options,
) -> Fit<Chart> {
    let mut pairs = bars(names, figures);
    if pairs.is_empty() {
        return Err(format!("{} has no figures", of.label));
    }
    highest_first(&mut pairs);
    let limit = options.limit.unwrap_or(MAX_BARS).min(MAX_BARS);
    if pairs.len() > limit {
        let half = limit / 2;
        let lowest = pairs.split_off(pairs.len() - (limit - half));
        pairs.truncate(half);
        pairs.extend(lowest);
    }
    Ok(chart(pairs, of, json!({})))
}

/// Whether the two marks of at least one row part. Every row is on one axis
/// that starts at zero when no figure is below it, so rows at very different
/// levels squeeze each row's two marks into one.
fn gaps_show(rows: &[(String, f64, f64)]) -> bool {
    let all = rows.iter().flat_map(|(_, start, end)| [*start, *end]);
    let (low, high) = all.fold((0.0_f64, f64::NEG_INFINITY), |(low, high), n| {
        (low.min(n), high.max(n))
    });
    let span = high - low;
    let widest = rows
        .iter()
        .map(|(_, start, end)| (end - start).abs())
        .fold(0.0, f64::max);
    span == 0.0 || widest >= span * VISIBLE_GAP
}

pub fn range(table: &Table, options: &Options) -> Fit<Chart> {
    let (row_key, names) = labelled(table)?;
    let (before, after) = match &options.values[..] {
        [first, second] => figure_named(table, first)
            .zip(figure_named(table, second))
            .ok_or("options.values must name two figures of this result")?,
        _ => pair(table, PAIRS)
            .ok_or("no two figures that make a before and after or a low and a high")?,
    };
    let (before_label, after_label) = (&table.columns[before].label, &table.columns[after].label);
    let figures = table.figures(before).into_iter().zip(table.figures(after));
    let rows: Vec<(String, f64, f64)> = names
        .into_iter()
        .zip(figures)
        .filter_map(|(name, (start, end))| Some((name, start?, end?)))
        .take(options.limit.unwrap_or(MAX_BARS).min(MAX_BARS))
        .collect();
    if rows.is_empty() {
        return Err(format!("no row has both {before_label} and {after_label}"));
    }
    if !gaps_show(&rows) {
        return Err(format!(
            "each row's {before_label} and {after_label} sit too close together, on an axis that holds every row, to tell apart"
        ));
    }
    let format: Format = figure_format(&table.columns[before].key);
    Ok(Chart::of(
        json!({
            "labels": rows.iter().map(|r| &r.0).collect::<Vec<_>>(),
            "before": rows.iter().map(|r| r.1).collect::<Vec<_>>(),
            "after": rows.iter().map(|r| r.2).collect::<Vec<_>>(),
            "before_label": before_label,
            "after_label": after_label,
            "label_key": row_key,
        }),
        Some(format),
    ))
}
