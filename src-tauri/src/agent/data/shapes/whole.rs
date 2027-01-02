//! Shapes of a few figures: parts of a whole, a value within its range, two
//! to four rows side by side, and one headline number.

use super::super::keys::{figure_format, is_change, Format};
use super::super::table::{number, Table};
use super::pick::{exact_sum, figure, figure_named, is_share, labelled, measures, pair};
use super::{Chart, Fit, Options, PERCENT_SLACK};
use serde_json::{json, Value};
use std::ops::RangeInclusive;

/// The rows a comparison takes.
pub const COMPARED: RangeInclusive<usize> = 2..=4;
const MAX_METRICS: usize = 8;
/// The value a meter shows: the first of these its row has.
const METER_VALUES: &[&str] = &["ltp", "last", "value", "close", "price", "current"];
const METER_BOUNDS: &[(&str, &str)] = &[
    ("low", "high"),
    ("day_low", "day_high"),
    ("min", "max"),
    ("week52_low", "week52_high"),
    ("low_52w", "high_52w"),
];

pub fn composition(table: &Table, options: &Options) -> Fit<Chart> {
    if table.rows.len() < 2 {
        return Err("parts of a whole need at least two parts".into());
    }
    let (row_key, names) = labelled(table)?;
    let at = figure(table, options, Some(is_share))
        .ok_or("no single figure for the size of each part: name one with options.value")?;
    let (label, key) = (&table.columns[at].label, &table.columns[at].key);
    if is_change(key) {
        return Err(format!("{label} is a change, not a share of a whole"));
    }
    let parts: Vec<f64> = table
        .figures(at)
        .into_iter()
        .collect::<Option<_>>()
        .ok_or_else(|| format!("a part has no {label}"))?;
    let above: Vec<f64> = parts.iter().copied().filter(|n| *n > 0.0).collect();
    let total = exact_sum(&above);
    if total <= 0.0 {
        return Err("the parts add up to nothing".into());
    }
    let format = figure_format(key);
    let mut notes = Vec::new();
    if format == Format::Percent && (total - 100.0).abs() > PERCENT_SLACK {
        notes.push(format!("The shares add up to {total:.2} percent, not 100."));
    }
    Ok(Chart::of(
        json!({
            "labels": names,
            "values": parts,
            "total": total,
            "value_label": label,
            "value_key": key,
            "label_key": row_key,
            "notes": notes,
        }),
        Some(format),
    ))
}

pub fn meter(table: &Table, options: &Options) -> Fit<Chart> {
    let [row] = &table.rows[..] else {
        return Err("a meter shows one value, and this result has several rows".into());
    };
    let named = |key: &str| pair(table, &[(key, key)]).map(|(at, _)| at);
    let value = options
        .value
        .as_deref()
        .and_then(named)
        .or_else(|| METER_VALUES.iter().find_map(|key| named(key)));
    let (value, (low, high)) = value
        .zip(pair(table, METER_BOUNDS))
        .ok_or("no value with a low and a high around it")?;
    let read = |at: usize| row.get(at).and_then(number);
    let (Some(reading), Some(floor), Some(ceiling)) = (read(value), read(low), read(high)) else {
        return Err("the value or its range is missing".into());
    };
    let label = |at: usize| &table.columns[at].label;
    if !(floor..=ceiling).contains(&reading) || floor == ceiling {
        return Err(format!("{} is outside its range", label(value)));
    }
    Ok(Chart::of(
        json!({
            "value": reading,
            "low": floor,
            "high": ceiling,
            "value_label": label(value),
            "low_label": label(low),
            "high_label": label(high),
        }),
        Some(figure_format(&table.columns[value].key)),
    ))
}

pub fn compare(table: &Table, options: &Options) -> Fit<Chart> {
    if !COMPARED.contains(&table.rows.len()) {
        return Err(format!(
            "a comparison takes two to four rows, and this has {}",
            table.rows.len()
        ));
    }
    let (row_key, names) = labelled(table)?;
    let mut shown = measures(table);
    if !options.values.is_empty() {
        shown.retain(|at| options.values.contains(&table.columns[*at].key));
    }
    if shown.len() < 2 {
        return Err("a comparison needs two or more figures for each row".into());
    }
    let metrics: Vec<Value> = shown
        .into_iter()
        .take(MAX_METRICS)
        .map(|at| {
            let column = &table.columns[at];
            json!({
                "key": column.key,
                "label": column.label,
                "format": figure_format(&column.key),
                "values": table.figures(at),
            })
        })
        .collect();
    Ok(Chart::of(
        json!({"labels": names, "metrics": metrics, "label_key": row_key}),
        None,
    ))
}

pub fn headline(table: &Table, options: &Options) -> Fit<Chart> {
    let [row] = &table.rows[..] else {
        return Err("a headline number is one figure, and this result has several rows".into());
    };
    let found = match &options.value {
        Some(asked) => figure_named(table, asked),
        None => match measures(table)[..] {
            [only] => Some(only),
            _ => None,
        },
    };
    let at = found.ok_or("there is more than one figure: name one with options.value")?;
    let column = &table.columns[at];
    let value = row
        .get(at)
        .and_then(number)
        .ok_or_else(|| format!("{} has no figure", column.label))?;
    Ok(Chart::of(
        json!({"value": value, "value_label": column.label}),
        Some(figure_format(&column.key)),
    ))
}
