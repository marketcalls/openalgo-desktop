//! What a dashboard may not draw, beyond what any view may not.
//!
//! A part whose label names a market figure and that holds written numbers,
//! or a figure held in a `$variable` ([`super::figures`]); a `TimeSeries` of
//! more series than can be told apart; parts of a whole drawn as a line;
//! a `WebSources` anywhere but among the dashboard's own parts, where it is
//! drawn; a `PointMap` of a value below zero, which has no size to draw; and
//! a column of links.

use super::budget::{Budget, TooLarge};
use super::check::{listed_calls, refuse, WEB_SOURCES};
use super::constant::{constant, scalar, Constant};
use super::figures::{argument, Figures, Refusal};
use super::library::{Library, Parameter};
use super::names::{resolved, without_loops};
use super::parse::{Program, Statements};
use super::tree::{identity, Literal, Node, N};
use regex::Regex;
use std::collections::HashSet;
use std::sync::LazyLock;

/// The most series one TimeSeries draws before its lines cannot be told
/// apart.
const MAX_TIME_SERIES: usize = 8;

/// A label that names a time.
static PERIOD: LazyLock<Option<Regex>> = LazyLock::new(|| {
    Regex::new(
        r"(?i)\d|\b(?:jan|feb|mar|apr|may|jun|jul|aug|sep|sept|oct|nov|dec|mon|tue|wed|thu|fri|sat|sun|q[1-4]|h[12]|fy|ytd|mtd|today|yesterday|week|month|quarter|year)\b",
    )
    .ok()
});

type Check = Result<(), Refusal>;
type Args<'a> = [(&'a Parameter, &'a N)];

pub(super) fn check(program: &Program, library: &Library, budget: &Budget) -> Check {
    check_sources(program)?;
    let program = Program {
        statements: without_loops(program, budget)?,
        ..Program::default()
    };
    let mut figures = Figures::new(&program.statements, library, budget);
    if let Some(refused) = figures.refusal()? {
        return Err(refused);
    }
    for (_, _, call) in program.calls() {
        let args = figures.arguments(call);
        match &*call.name {
            "Column" => check_column(&figures, &args)?,
            "TimeSeries" => check_time_series(&program.statements, &args, budget)?,
            "PointMap" => check_point_map(&figures, &args)?,
            _ => {}
        }
    }
    Ok(())
}

fn check_column(figures: &Figures<'_>, args: &Args<'_>) -> Check {
    let kinds = figures.texts(argument(args, "kind"))?;
    if kinds.iter().any(|kind| &**kind == "link") {
        return refuse(
            "its Column draws links, and a view opens no page",
            "Use kind \"text\" and name the page in words, or cite it in WebSources.",
        );
    }
    Ok(())
}

/// A dashboard draws a `WebSources` only among its own parts.
fn check_sources(program: &Program) -> Check {
    let root = program
        .entry_value()
        .map(|entry| resolved(&program.statements, entry));
    let parts = root.as_ref().and_then(|root| root.call()?.args.first());
    let drawn = parts.map(|parts| listed_calls(program, parts));
    let drawn: HashSet<usize> = drawn.unwrap_or_default().iter().map(identity).collect();
    for (_, node, call) in program.calls() {
        if !call.at && &*call.name == WEB_SOURCES && !drawn.contains(&identity(node)) {
            return refuse(
                "its WebSources sits inside another part, and a dashboard draws it only among its own parts",
                "List it last among the dashboard's parts: root = Dashboard([lead, src]) with src = WebSources([...]).",
            );
        }
    }
    Ok(())
}

fn check_point_map(figures: &Figures<'_>, args: &Args<'_>) -> Check {
    let held = figures.held(argument(args, "values"))?;
    let is_below_zero = |value: &Literal| matches!(value, Literal::Number(n) if *n < 0.0);
    if held.iter().any(|part| is_below_zero(&part.value)) {
        return refuse(
            "its PointMap holds a value below zero, and a point's size cannot show one",
            "Draw values that can be negative with GeoMap, or with Leaderboard(labels, values).",
        );
    }
    Ok(())
}

fn check_time_series(statements: &Statements, args: &Args<'_>, budget: &Budget) -> Check {
    let written = |name: &str| match argument(args, name) {
        Some(node) => scalar(node, Some(statements), budget),
        None => Ok(None),
    };
    let listed = argument(args, "series").map(|series| resolved(statements, series));
    let series = match listed.as_deref() {
        Some(Node::Arr(series)) => series.as_slice(),
        _ => &[],
    };
    if series.len() > MAX_TIME_SERIES {
        return refuse(
            format!(
                "its TimeSeries draws {} series, more than the {MAX_TIME_SERIES} one chart can tell apart",
                series.len()
            ),
            format!("Many series of one measure -> SmallMultiples(labels, series), one small chart each; or keep the {MAX_TIME_SERIES} that matter."),
        );
    }
    let is_bar = written("type")?.is_some_and(|kind| kind.text() == Some("bar"));
    if is_bar || written("stacked")?.is_some_and(|stacked| stacked.is_true()) {
        return Ok(());
    }
    let is_percent = written("format")?.is_some_and(|format| format.text() == Some("percent"));
    if !is_percent {
        return Ok(());
    }
    let shares = series.iter().map(|one| shares(statements, one, budget));
    let Some(shares) = shares.collect::<Result<Option<Vec<_>>, _>>()? else {
        return Ok(());
    };
    match shares.as_slice() {
        [] => Ok(()),
        [only] => {
            let is_whole = only.len() > 1 && is_whole(only.iter().sum());
            if !is_whole || names_periods(statements, argument(args, "labels"), budget)? {
                return Ok(());
            }
            refuse(
                "its TimeSeries draws the parts of a whole, adding up to 100 percent, as a line",
                "Part of a whole -> Donut when the total is the headline, SegmentedBar for a compact strip: Donut(labels, values, \"percent\").",
            )
        }
        [first, ..] => {
            let is_even = shares.iter().all(|share| share.len() == first.len());
            let total = |at: usize| shares.iter().filter_map(|share| share.get(at)).sum();
            if !is_even || !(0..first.len()).all(|at| is_whole(total(at))) {
                return Ok(());
            }
            refuse(
                "its TimeSeries draws shares that add up to 100 percent at every point as separate lines",
                "Share over time -> a TimeSeries stacked \"percent\": TimeSeries(labels, series, \"area\", \"percent\", \"percent\").",
            )
        }
    }
}

/// The values of one written series, when each could be a percentage.
fn shares(
    statements: &Statements,
    series: &N,
    budget: &Budget,
) -> Result<Option<Vec<f64>>, TooLarge> {
    let series = resolved(statements, series);
    let call = series.call().filter(|call| &*call.name == "Series");
    let Some(values) = call.and_then(|call| call.args.get(1)) else {
        return Ok(None);
    };
    let Some(Constant::List(values)) = constant(values, Some(statements), budget)? else {
        return Ok(None);
    };
    let share = |value: &Constant| value.number().filter(|n| (0.0..=100.0).contains(n));
    let shares: Option<Vec<f64>> = values.iter().map(share).collect();
    Ok(shares.filter(|shares| !shares.is_empty()))
}

fn is_whole(total: f64) -> bool {
    (total - 100.0).abs() <= 1.0
}

/// Whether the labels are times, so a line over them is one measure as it
/// moves. Labels that cannot be read count as times.
fn names_periods(
    statements: &Statements,
    labels: Option<&N>,
    budget: &Budget,
) -> Result<bool, TooLarge> {
    let labels = match labels {
        Some(labels) => constant(labels, Some(statements), budget)?,
        None => None,
    };
    let (Some(Constant::List(labels)), Some(period)) = (labels, PERIOD.as_ref()) else {
        return Ok(true);
    };
    let mut labels = labels.iter().filter_map(Constant::text);
    Ok(labels.any(|label| period.is_match(label)))
}
