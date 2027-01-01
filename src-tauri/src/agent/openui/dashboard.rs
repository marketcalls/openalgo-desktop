//! What a dashboard may not draw, beyond what any view may not.
//!
//! A part whose label names a market figure and that holds written numbers,
//! or a figure held in a `$variable` ([`super::figures`]); a `TimeSeries` of
//! more series than can be told apart; parts of a whole drawn as a line;
//! a `WebSources` anywhere but among the dashboard's own parts, where it is
//! drawn; a `PointMap` of a value below zero, which has no size to draw; and
//! a column of links.

use super::check::{listed_calls, refuse, WEB_SOURCES};
use super::constant::{constant, Constant};
use super::figures::{argument, Figures, Refusal};
use super::library::{Library, Parameter};
use super::names::{resolved, without_loops, Budget, TooLarge};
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

pub(super) fn check(program: &Program, library: &Library) -> Result<Check, TooLarge> {
    if let Err(refused) = check_sources(program) {
        return Ok(Err(refused));
    }
    let budget = Budget::default();
    let program = Program {
        statements: without_loops(program, &budget)?,
        ..program.clone()
    };
    let mut figures = Figures::new(&program.statements, library, &budget);
    if let Some(refused) = figures.refusal()? {
        return Ok(Err(refused));
    }
    for (_, _, call) in program.calls() {
        let args = figures.arguments(call);
        let checked = match call.name.as_str() {
            "Column"
                if figures
                    .texts(argument(&args, "kind"))?
                    .contains(&"link".to_string()) =>
            {
                refuse(
                    "its Column draws links, and a view opens no page",
                    "Use kind \"text\" and name the page in words, or cite it in WebSources.",
                )
            }
            "TimeSeries" => check_time_series(&program, &args),
            "PointMap" => check_point_map(&figures, &args)?,
            _ => Ok(()),
        };
        if checked.is_err() {
            return Ok(checked);
        }
    }
    Ok(Ok(()))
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
        if !call.at && call.name == WEB_SOURCES && !drawn.contains(&identity(node)) {
            return refuse(
                "its WebSources sits inside another part, and a dashboard draws it only among its own parts",
                "List it last among the dashboard's parts: root = Dashboard([lead, src]) with src = WebSources([...]).",
            );
        }
    }
    Ok(())
}

fn check_point_map(figures: &Figures<'_>, args: &Args<'_>) -> Result<Check, TooLarge> {
    let held = figures.held(argument(args, "values"))?;
    let is_below_zero = |value: &Literal| matches!(value, Literal::Number(n) if *n < 0.0);
    if held.iter().any(|part| is_below_zero(&part.value)) {
        return Ok(refuse(
            "its PointMap holds a value below zero, and a point's size cannot show one",
            "Draw values that can be negative with GeoMap, or with Leaderboard(labels, values).",
        ));
    }
    Ok(Ok(()))
}

fn check_time_series(program: &Program, args: &Args<'_>) -> Check {
    let statements = &program.statements;
    let written = |name: &str| constant(argument(args, name)?, Some(statements));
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
    let is_bar = written("type").is_some_and(|kind| kind.text() == Some("bar"));
    if is_bar || written("stacked").is_some_and(|stacked| stacked.is_true()) {
        return Ok(());
    }
    let shares = series.iter().map(|one| shares(statements, one));
    let Some(shares) = shares.collect::<Option<Vec<_>>>() else {
        return Ok(());
    };
    let is_percent = written("format").is_some_and(|format| format.text() == Some("percent"));
    if !is_percent {
        return Ok(());
    }
    match shares.as_slice() {
        [] => Ok(()),
        [only] => {
            let is_whole = only.len() > 1 && is_whole(only.iter().sum());
            if !is_whole || names_periods(written("labels")) {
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
fn shares(statements: &Statements, series: &N) -> Option<Vec<f64>> {
    let series = resolved(statements, series);
    let call = series.call().filter(|call| call.name == "Series")?;
    let Constant::List(values) = constant(call.args.get(1)?, Some(statements))? else {
        return None;
    };
    let share = |value: &Constant| value.number().filter(|n| (0.0..=100.0).contains(n));
    let shares: Vec<f64> = values.iter().map(share).collect::<Option<_>>()?;
    (!shares.is_empty()).then_some(shares)
}

fn is_whole(total: f64) -> bool {
    (total - 100.0).abs() <= 1.0
}

/// Whether the labels are times, so a line over them is one measure as it
/// moves. Labels that cannot be read count as times.
fn names_periods(labels: Option<Constant>) -> bool {
    let (Some(Constant::List(labels)), Some(period)) = (labels, PERIOD.as_ref()) else {
        return true;
    };
    let mut labels = labels.iter().filter_map(Constant::text);
    labels.any(|label| period.is_match(label))
}
