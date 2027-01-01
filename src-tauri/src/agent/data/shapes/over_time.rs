//! Lines and parts over time, and whether their last period still runs.
//!
//! A table holds at most [`MAX_ROWS`](super::super::table::MAX_ROWS) rows,
//! so every point of a line is drawn.

use super::super::keys::{any_of, figure_format, glued, words, Format};
use super::super::table::{Column, Named, Table};
use super::super::times::{self, ist, seconds_of, Step};
use super::pick::{entries, figure, figures_named, floats, is_share, measures, time_column};
use super::{Chart, Fit, Market, Options, MAX_LINES};
use crate::agent::tools::market::IST;
use crate::agent::tools::numbers::py_round;
use chrono::{DateTime, Datelike, Days, NaiveDate};
use chrono_tz::Tz;
use serde_json::json;
use std::collections::{BTreeSet, HashMap};

const MAX_PANELS: usize = 24;
/// Spacing of bars, in days, that reads as one bar a week.
const WEEKLY_SPACING: std::ops::RangeInclusive<f64> = 5.0..=10.0;
/// Bars it takes to tell weeks from days that happen to fall a week apart.
const MIN_WEEKS: usize = 3;
const DAY_SECONDS: f64 = 86_400.0;
const DEFAULT_EXCHANGE: &str = "NSE";
/// The figure a line is drawn from: the first of these words its keys hold.
const SERIES_WORDS: &[&str] = &["close", "closing", "value", "ltp", "price", "nav", "pnl"];
/// Words that name an earlier figure, never the one a line is drawn from.
const EARLIER: &[&str] = &["prev", "previous", "pre"];
/// Words that make a figure a volume, drawn as an area.
const VOLUME_WORDS: &[&str] = &["volume", "turnover"];
/// Words of a count that make it a level held, drawn as a line.
const LEVEL_WORDS: &[&str] = &[
    "oi",
    "openinterest",
    "shares",
    "held",
    "holding",
    "holdings",
];

/// One line: its name, its column's key, and its figure at each time.
struct Line {
    name: String,
    key: String,
    points: HashMap<u64, f64>,
}

/// The rows of one thing over time, in time order: each time and its row.
fn over_time(table: &Table) -> Fit<(usize, Vec<(f64, usize)>)> {
    let time = time_column(table).ok_or("it has no time column")?;
    if let Some(naming) = entries(table) {
        return Err(format!(
            "each row names its own {}, so the rows are entries, not points on a line",
            naming.label
        ));
    }
    let mut ordered: Vec<(f64, usize)> = table
        .cells(time)
        .enumerate()
        .filter_map(|(row, cell)| Some((seconds_of(cell)?, row)))
        .collect();
    ordered.sort_by(|a, b| a.0.total_cmp(&b.0));
    if ordered.len() != table.rows.len() || ordered.windows(2).any(|w| w[0].0 == w[1].0) {
        return Err(format!(
            "{} repeats a time or misses one, so its rows are entries, not points on a line",
            table.columns[time].label
        ));
    }
    if ordered.len() < 2 {
        return Err("a line over time needs at least two points".into());
    }
    Ok((time, ordered))
}

/// How figures under `keys` are drawn over time: an area for volumes, bars
/// for counts per period, a line for prices, rates and levels, and a line
/// when they differ.
fn mark<'a>(keys: impl Iterator<Item = &'a str>) -> &'static str {
    let marks: BTreeSet<&'static str> = keys.map(mark_of).collect();
    match (marks.len(), marks.first()) {
        (1, Some(only)) => *only,
        _ => "line",
    }
}

fn mark_of(key: &str) -> &'static str {
    let (words, glued) = (words(key), glued(key).replace('%', ""));
    if any_of(&words, VOLUME_WORDS) || glued.ends_with("volume") || glued.ends_with("turnover") {
        "area"
    } else if figure_format(key) == Format::Count
        && !any_of(&words, LEVEL_WORDS)
        && !glued.contains("openinterest")
    {
        "bar"
    } else {
        "line"
    }
}

pub fn parts_over_time(
    table: &Table,
    options: &Options,
    exchange: &str,
    market: &Market<'_>,
) -> Fit<Chart> {
    let (time, points) = over_time(table)?;
    let parts = if options.values.is_empty() {
        let total = |at: &usize| table.columns[*at].key.eq_ignore_ascii_case("total");
        measures(table)
            .into_iter()
            .filter(|at| !total(at))
            .collect()
    } else {
        figures_named(table, options)?
    };
    if !(2..=MAX_PANELS).contains(&parts.len()) {
        return Err(format!(
            "parts over time take two to {MAX_PANELS} figures for each time, and this has {}: name them with options.values",
            parts.len()
        ));
    }
    let below_zero = |at: &&usize| table.figures(**at).iter().flatten().any(|n| *n < 0.0);
    if let Some(at) = parts.iter().find(below_zero) {
        return Err(format!(
            "{} has a figure below zero, so it is not a part",
            table.columns[*at].label
        ));
    }
    let seconds: Vec<f64> = points.iter().map(|(at, _)| *at).collect();
    let keys = || parts.iter().map(|at| table.columns[*at].key.as_str());
    let drawn: Vec<_> = parts
        .iter()
        .map(|at| {
            let column = &table.columns[*at];
            let figures = table.figures(*at);
            let values: Vec<Option<f64>> = points.iter().map(|(_, row)| figures[*row]).collect();
            json!({"name": column.label, "key": column.key, "values": values})
        })
        .collect();
    let area = parts.len() > MAX_LINES || mark(keys()) == "area";
    let (forecast_from, notes) = in_progress(&seconds, exchange, market);
    let mut chart = Chart::of(
        json!({
            "labels": times::axis_labels(&seconds),
            "series": drawn,
            "time_key": table.columns[time].key,
            "type": if area { "area" } else { "bar" },
            "stacked": if keys().all(is_share) { json!("percent") } else { json!(true) },
            "forecast_from": forecast_from,
            "notes": notes,
        }),
        keys().next().map(figure_format),
    );
    chart.series = parts.len();
    Ok(chart)
}

/// The figures one read draws as lines: those named, else its one
/// price-like figure.
fn lines_of(source: &Named, several: bool, options: &Options) -> Fit<Vec<usize>> {
    let table = &source.table;
    if !several && !options.values.is_empty() {
        return figures_named(table, options);
    }
    let all = measures(table);
    if !several && options.value.is_none() && all.len() > MAX_LINES && one_format(table, &all) {
        return Ok(all);
    }
    figure(table, options, None)
        .or_else(|| series_column(table, &all).filter(|_| options.value.is_none()))
        .map(|at| vec![at])
        .ok_or_else(|| {
            format!(
                "{} has no single figure over time: name one with options.value",
                source.name
            )
        })
}

fn one_format(table: &Table, columns: &[usize]) -> bool {
    let format = |at: &usize| figure_format(&table.columns[*at].key);
    columns.windows(2).all(|w| format(&w[0]) == format(&w[1]))
}

/// A close, else a value, a price and on; never an earlier one.
fn series_column(table: &Table, measures: &[usize]) -> Option<usize> {
    SERIES_WORDS.iter().find_map(|word| {
        measures.iter().copied().find(|at| {
            let words = words(&table.columns[*at].key);
            any_of(&words, &[word]) && !any_of(&words, EARLIER)
        })
    })
}

fn line(source: &Named, ordered: &[(f64, usize)], at: usize, several: bool) -> Line {
    let column: &Column = &source.table.columns[at];
    let figures = floats(source.table.cells(at));
    Line {
        name: if several {
            source.name.clone()
        } else {
            column.label.clone()
        },
        key: column.key.clone(),
        points: ordered
            .iter()
            .filter_map(|(second, row)| Some((second.to_bits(), (*figures.get(*row)?)?)))
            .collect(),
    }
}

/// Lines over time: one instrument in its own units, several indexed to 100
/// at the first time they share.
pub fn series(sources: &[Named], options: &Options, market: &Market<'_>) -> Fit<Chart> {
    let several = sources.len() > 1;
    let mut lines: Vec<Line> = Vec::new();
    for source in sources {
        let (_, ordered) = over_time(&source.table)?;
        for at in lines_of(source, several, options)? {
            lines.push(line(source, &ordered, at, several));
        }
    }
    if !(1..=MAX_PANELS).contains(&lines.len()) {
        return Err(format!(
            "lines over time take one to {MAX_PANELS} series, and this has {}",
            lines.len()
        ));
    }
    let mut shared: Vec<f64> = lines[0]
        .points
        .keys()
        .filter(|second| lines.iter().all(|l| l.points.contains_key(second)))
        .map(|second| f64::from_bits(*second))
        .collect();
    shared.sort_by(f64::total_cmp);
    if shared.len() < 2 {
        return Err("the series share fewer than two times".into());
    }
    let values: Vec<Vec<f64>> = lines
        .iter()
        .map(|line| {
            shared
                .iter()
                .filter_map(|second| line.points.get(&second.to_bits()).copied())
                .collect()
        })
        .collect();
    let rebased = several && values.iter().all(|v| v[0] > 0.0);
    let formats: Vec<Format> = lines.iter().map(|l| figure_format(&l.key)).collect();
    if !rebased && formats.iter().any(|f| *f != formats[0]) {
        let names: Vec<&str> = lines.iter().map(|l| l.name.as_str()).collect();
        return Err(format!(
            "{} are in different units, so they are not drawn on one axis",
            names.join(" and ")
        ));
    }
    let drawn: Vec<_> = lines
        .iter()
        .zip(&values)
        .map(|(line, raw)| {
            let indexed = |v: &f64| py_round(v * 100.0 / raw[0], 6);
            let shown: Vec<f64> = match rebased {
                true => raw.iter().map(indexed).collect(),
                false => raw.clone(),
            };
            json!({"name": line.name, "key": line.key, "values": shown, "raw": raw})
        })
        .collect();
    let marked = match mark(lines.iter().map(|l| l.key.as_str())) {
        _ if rebased => "line",
        "bar" if lines.len() > MAX_LINES => "area",
        other => other,
    };
    let (forecast_from, notes) = in_progress(&shared, &exchange(sources), market);
    let indexed_at = times::label(shared[0], times::step(&shared[..1]));
    let mut chart = Chart::of(
        json!({
            "labels": times::axis_labels(&shared),
            "series": drawn,
            "rebased": rebased,
            "indexed_at": rebased.then_some(indexed_at),
            "type": marked,
            "forecast_from": forecast_from,
            "notes": notes,
        }),
        Some(if rebased { Format::Number } else { formats[0] }),
    );
    chart.series = lines.len();
    Ok(chart)
}

/// The market calendar's name for the one exchange every read is on, else
/// NSE. An index is quoted under a code of its own.
pub fn exchange(sources: &[Named]) -> String {
    let first = sources.first().and_then(|s| s.exchange.as_deref());
    let only = first.filter(|e| sources.iter().all(|s| s.exchange.as_deref() == Some(*e)));
    match only.unwrap_or(DEFAULT_EXCHANGE) {
        "NSE_INDEX" => "NSE",
        "BSE_INDEX" => "BSE",
        "MCX_INDEX" => "MCX",
        other => other,
    }
    .to_string()
}

fn weekly(seconds: &[f64]) -> bool {
    seconds.len() >= MIN_WEEKS
        && seconds
            .windows(2)
            .all(|w| WEEKLY_SPACING.contains(&((w[1] - w[0]) / DAY_SECONDS)))
}

/// The days of the month or the week `now` is in.
fn days_from(first: NaiveDate, count: u64) -> Vec<NaiveDate> {
    (0..count)
        .filter_map(|n| first.checked_add_days(Days::new(n)))
        .collect()
}

/// The axis label of a last period that still runs, which is drawn dashed,
/// and the note that says so. A bar, a day, a week or a month runs from the
/// first open of its exchange's sessions in it until the last close.
fn in_progress(
    seconds: &[f64],
    exchange: &str,
    market: &Market<'_>,
) -> (Option<String>, Vec<String>) {
    let now = market.now.with_timezone(&IST);
    let Some(last_second) = seconds.last().copied() else {
        return (None, Vec::new());
    };
    let (last, today) = (ist(last_second), now.date_naive());
    let (current, days, note) = match times::step(seconds) {
        Step::Month => {
            let first = today.with_day(1).unwrap_or(today);
            let days = days_from(first, 31)
                .into_iter()
                .filter(|d| d.month() == today.month())
                .collect();
            (
                (last.year(), last.month()) == (now.year(), now.month()),
                days,
                format!("{} to date, so it is drawn dashed.", last.format("%b %Y")),
            )
        }
        Step::Day if weekly(seconds) => {
            let back = Days::new(u64::from(today.weekday().num_days_from_monday()));
            (
                last.iso_week() == now.iso_week(),
                days_from(today.checked_sub_days(back).unwrap_or(today), 7),
                "This week is still in progress, so it is drawn dashed.".into(),
            )
        }
        Step::Day => (
            last.date_naive() == today,
            vec![today],
            "Today's session is still in progress, so it is drawn dashed.".into(),
        ),
        Step::Moment => {
            let bar = match seconds {
                [.., before, last] => last - before,
                _ => 0.0,
            };
            let now = now.timestamp_micros() as f64 / 1e6;
            (
                (last_second..last_second + bar).contains(&now),
                vec![today],
                "The last bar is still forming, so it is drawn dashed.".into(),
            )
        }
    };
    if !current || !trading_between(&days, exchange, now, market) {
        return (None, Vec::new());
    }
    (times::axis_labels(seconds).pop(), vec![note])
}

/// Whether `now` is between the first open and the last close of `exchange`
/// over `days`.
fn trading_between(
    days: &[NaiveDate],
    exchange: &str,
    now: DateTime<Tz>,
    market: &Market<'_>,
) -> bool {
    let session = |day: &NaiveDate| (market.session)(*day, exchange);
    let opens = days.iter().find_map(session);
    let closes = days.iter().rev().find_map(session);
    opens
        .zip(closes)
        .is_some_and(|(opens, closes)| opens.0 <= now && now < closes.1)
}
