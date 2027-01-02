//! What each component of a dashboard shows as rows, by the rules the
//! dashboard library draws it by: a running total is worked out, a ranking
//! is sorted and cut, parts of a whole are folded.

use super::super::shown::Format;
use super::part::{label, Part, Read, Unread};
use super::pen::Pen;
use super::rows::{
    cells, figure, figures, grid, headers, listed, named, of_a_whole, ranked, shares, together,
    Rows, LABEL, VALUE, WHOLE_PARTS,
};
use super::table::table;
use crate::agent::openui::constant::Constant;
use indexmap::{IndexMap, IndexSet};
use std::collections::{HashMap, HashSet};

/// The parts a funnel's stages are split into.
const FUNNEL_SEGMENTS: usize = 8;

/// How a component is read as rows.
pub type ReadPart = fn(&Part<'_>) -> Read<Rows>;

/// How the component `name` is read; `None` for one that holds no figures of
/// its own. The library's two maps are not here: no view of the desktop
/// draws one.
pub fn reader_of(name: &str) -> Option<ReadPart> {
    Some(match name {
        "Bars" | "SmallMultiples" | "TimeSeries" => series,
        "Cohorts" => cohorts,
        "Distribution" => distribution,
        "Donut" | "SegmentedBar" => whole,
        "Dumbbell" => dumbbell,
        "Flow" => flow,
        "Funnel" => funnel,
        "Goal" => goal,
        "Heatmap" => heatmap,
        "Intervals" => intervals,
        "KeyValues" | "Kpis" => facts,
        "Leaderboard" => ranked,
        "Scatter" => scatter,
        "Stat" => stat,
        "StatusTimeline" => statuses,
        "Table" => table,
        "Treemap" => treemap,
        "Waterfall" => waterfall,
        _ => return None,
    })
}

/// The components that list labelled values: the argument with the list, and
/// what it lists.
pub fn facts_of(name: &str) -> Option<(&'static str, &'static str)> {
    match name {
        "Kpis" => Some(("items", "Kpi")),
        "KeyValues" => Some(("rows", "KeyValue")),
        _ => None,
    }
}

/// What a component without a title is called: `TimeSeries` is "time series".
pub fn kind(name: &str) -> String {
    match name {
        "Kpi" => return "headline number".into(),
        "Kpis" => return "headline numbers".into(),
        _ => {}
    }
    let mut words = String::with_capacity(name.len() + 2);
    for letter in name.chars() {
        if letter.is_uppercase() && !words.is_empty() {
            words.push(' ');
        }
        words.extend(letter.to_lowercase());
    }
    words
}

fn format_of(part: &Part<'_>) -> Read<Format> {
    Ok(part.format("format")?.unwrap_or_default())
}

/// The header an argument names, or the library's own word.
fn header(part: &Part<'_>, name: &str, usual: &str) -> Read<String> {
    let given = part.text(name)?;
    Ok(if given.is_empty() {
        usual.into()
    } else {
        given
    })
}

fn whole(part: &Part<'_>) -> Read<Rows> {
    of_a_whole(part, Some(WHOLE_PARTS))
}

fn treemap(part: &Part<'_>) -> Read<Rows> {
    of_a_whole(part, None)
}

/// A bridge from its first value to its last total. A step that is missing
/// stays missing, where the library draws a zero, and so does a total before
/// any step is known.
fn waterfall(part: &Part<'_>) -> Read<Rows> {
    let steps = named(part.labels("labels")?, part.numbers("values")?)?;
    let format = format_of(part)?;
    let subtotals = match part.value("subtotals")? {
        Constant::Null => HashSet::new(),
        _ => part.labels("subtotals")?.into_iter().collect(),
    };
    let written = |value: Option<f64>| part.pen().shown(&figure(value), &format);
    let mut running: Option<f64> = None;
    let mut rows = Vec::with_capacity(steps.len());
    for (at, (label, value)) in steps.into_iter().enumerate() {
        if at > 0 && subtotals.contains(&label) {
            rows.push(vec![label, written(running)?]);
            continue;
        }
        running = match value {
            Some(change) => Some(running.unwrap_or(0.0) + change),
            None => running,
        };
        let sign = match value {
            Some(change) if at > 0 && change >= 0.0 => "+",
            _ => "",
        };
        rows.push(vec![label, sign.to_string() + &written(value)?]);
    }
    let end = vec![header(part, "endLabel", "End")?, written(running)?];
    Ok(Rows {
        headers: headers([LABEL, VALUE]),
        foot: (!rows.is_empty()).then_some(end).into_iter().collect(),
        rows,
        ..Rows::default()
    })
}

/// The Series an argument lists: those that can be read, each with its name,
/// and the names of the others.
struct Lines {
    read: Vec<(String, Vec<Option<f64>>)>,
    unread: Vec<String>,
}

fn lines(part: &Part<'_>, list: &str) -> Read<Lines> {
    let mut found = Lines {
        read: Vec::new(),
        unread: Vec::new(),
    };
    for (at, (one, is_sure)) in part.parts(list, "Series")?.into_iter().enumerate() {
        let name = match one.readable_text("name")? {
            name if name.is_empty() => format!("Series {}", at + 1),
            name => name,
        };
        match one.numbers("values") {
            Ok(values) if is_sure => found.read.push((name, values)),
            Err(Unread::TooLarge) => return Err(Unread::TooLarge),
            _ => found.unread.push(name),
        }
    }
    Ok(found)
}

fn funnel(part: &Part<'_>) -> Read<Rows> {
    let format = format_of(part)?;
    let segments = lines(part, "segments")?;
    let mut heads = headers([LABEL, VALUE]);
    let mut columns = vec![(part.numbers("values")?, format.clone())];
    for (name, values) in segments.read.into_iter().take(FUNNEL_SEGMENTS) {
        heads.push(name);
        columns.push((values, format.clone()));
    }
    Ok(Rows {
        unread: segments.unread,
        ..listed(part.pen(), heads, part.labels("labels")?, columns, 0)?
    })
}

fn series(part: &Part<'_>) -> Read<Rows> {
    let found = lines(part, "series")?;
    if found.read.is_empty() {
        return Err(Unread::NotWritten);
    }
    let mut labels = part.labels("labels")?;
    if let Constant::Text(forecast) = part.value("forecastFrom")? {
        let start = labels.iter().position(|label| **label == *forecast);
        // The library marks none when the forecast starts at the first point.
        for label in labels
            .iter_mut()
            .skip(start.filter(|at| *at > 0).unwrap_or(usize::MAX))
        {
            label.push_str(" (forecast)");
        }
    }
    let format = format_of(part)?;
    let mut heads = headers([LABEL]);
    let mut columns = Vec::with_capacity(found.read.len());
    for (name, values) in found.read {
        heads.push(name);
        columns.push((values, format.clone()));
    }
    Ok(Rows {
        unread: found.unread,
        ..listed(part.pen(), heads, labels, columns, 0)?
    })
}

fn scatter(part: &Part<'_>) -> Read<Rows> {
    let along = |name: &str| -> Read<Format> { Ok(part.format(name)?.unwrap_or_default()) };
    let mut heads = vec![
        LABEL.to_string(),
        header(part, "xLabel", "X")?,
        header(part, "yLabel", "Y")?,
    ];
    let mut columns = vec![
        (part.numbers("xs")?, along("xFormat")?),
        (part.numbers("ys")?, along("yFormat")?),
    ];
    if part.value("sizes")? != Constant::Null {
        heads.push(header(part, "sizeLabel", "Size")?);
        columns.push((part.numbers("sizes")?, Format::default()));
    }
    listed(part.pen(), heads, part.labels("labels")?, columns, 2)
}

fn dumbbell(part: &Part<'_>) -> Read<Rows> {
    let heads = vec![
        LABEL.to_string(),
        header(part, "beforeLabel", "Before")?,
        header(part, "afterLabel", "After")?,
    ];
    columns_of(part, heads, ["before", "after"], 2)
}

fn intervals(part: &Part<'_>) -> Read<Rows> {
    let heads = headers([LABEL, "Estimate", "Low", "High"]);
    columns_of(part, heads, ["estimates", "lows", "highs"], 3)
}

fn distribution(part: &Part<'_>) -> Read<Rows> {
    let heads = headers([
        LABEL,
        "Min",
        "Lower quartile",
        "Median",
        "Upper quartile",
        "Max",
    ]);
    columns_of(part, heads, ["mins", "q1s", "medians", "q3s", "maxes"], 0)
}

/// The labels with the lists `names`, all in the part's own format.
fn columns_of<const N: usize>(
    part: &Part<'_>,
    heads: Vec<String>,
    names: [&str; N],
    drawn: usize,
) -> Read<Rows> {
    let format = format_of(part)?;
    let columns = names
        .iter()
        .map(|name| Ok((part.numbers(name)?, format.clone())));
    let columns = columns.collect::<Read<Vec<_>>>()?;
    listed(part.pen(), heads, part.labels("labels")?, columns, drawn)
}

/// The links a Flow draws: those with both ends and a value above zero that
/// close no circle.
fn flow(part: &Part<'_>) -> Read<Rows> {
    let (from, to) = (part.labels("from")?, part.labels("to")?);
    let values = part.numbers("values")?;
    together([from.len(), to.len(), values.len()])?;
    let all = from.len();
    let (places, ends) = numbered(&from, &to);
    let mut links = Links(vec![Vec::new(); ends]);
    let mut drawn = Vec::new();
    let mut sizes = Vec::new();
    let pen = part.pen();
    let ends = from.into_iter().zip(to).zip(places);
    for (((start, end), (at, next)), value) in ends.zip(values) {
        let value = value.filter(|value| *value > 0.0);
        let has_ends = !start.is_empty() && !end.is_empty();
        if value.is_none() || !has_ends || links.reaches(pen, next, at)? {
            continue;
        }
        links.0[at].push(next);
        drawn.push((start, end));
        sizes.push(value);
    }
    let hidden = all - drawn.len();
    let texts = pen.shown_list(&figures(&sizes), &format_of(part)?)?;
    let rows = drawn.into_iter().zip(texts);
    Ok(Rows {
        headers: headers(["From", "To", VALUE]),
        rows: rows
            .map(|((from, to), text)| vec![from, to, text])
            .collect(),
        hidden,
        ..Rows::default()
    })
}

/// The two ends of each link by number, and how many there are.
fn numbered(from: &[String], to: &[String]) -> (Vec<(usize, usize)>, usize) {
    let mut ends: IndexSet<&str> = IndexSet::new();
    let links = from.iter().zip(to);
    let links = links.map(|(from, to)| (ends.insert_full(from).0, ends.insert_full(to).0));
    let links = links.collect();
    (links, ends.len())
}

/// The ends that follow each one, by the links drawn so far.
struct Links(Vec<Vec<usize>>);

impl Links {
    /// Whether the links lead from `start` to `end`. Every step is paid for:
    /// it is asked for each link, over all those before it.
    fn reaches(&self, pen: Pen<'_>, start: usize, end: usize) -> Read<bool> {
        let mut seen = HashSet::from([start]);
        let mut pending = vec![start];
        while let Some(at) = pending.pop() {
            if at == end {
                return Ok(true);
            }
            let next = &self.0[at];
            pen.steps(next.len() + 1)?;
            pending.extend(next.iter().filter(|next| seen.insert(**next)));
        }
        Ok(false)
    }
}

/// A grid of figures, or of each one's share of its row or of them all.
fn heatmap(part: &Part<'_>) -> Read<Rows> {
    let values = figures(&part.numbers("values")?);
    let mut cells = cells(part.labels("rows")?, part.labels("columns")?, values)?;
    let view = part.text("view")?;
    let is_negative = |value: &Constant| value.number().is_some_and(|number| number < 0.0);
    let shares = part.value("midpoint")? == Constant::Null && !cells.values().any(is_negative);
    if !shares || !matches!(view.as_str(), "total" | "row") {
        return grid(part.pen(), &cells, &format_of(part)?, &IndexMap::new());
    }
    let of = |row: &str| match view.as_str() {
        "row" => row.to_string(),
        _ => String::new(),
    };
    let mut whole: HashMap<String, f64> = HashMap::new();
    for ((row, _), value) in &cells {
        *whole.entry(of(row)).or_default() += value.number().unwrap_or(0.0);
    }
    for ((row, _), value) in &mut cells {
        let whole = whole.get(&of(row)).copied().filter(|whole| *whole != 0.0);
        *value = figure(value.number().map(|v| v / whole.unwrap_or(1.0) * 100.0));
    }
    grid(part.pen(), &cells, &Format::percent(), &IndexMap::new())
}

/// A grid of each cohort's periods, with its size when the values are shares
/// of it.
fn cohorts(part: &Part<'_>) -> Read<Rows> {
    let format = part.format("format")?.unwrap_or_else(Format::percent);
    let names = part.labels("cohorts")?;
    let periods = part.labels("periods")?;
    let values = figures(&part.numbers("values")?);
    let mut sizes: IndexMap<String, Option<f64>> = IndexMap::new();
    if part.value("sizes")? != Constant::Null && format == Format::percent() {
        for (name, size) in named(names.clone(), part.numbers("sizes")?)? {
            sizes.entry(name).or_insert(size);
        }
    }
    let mut cells = cells(names, periods, values)?;
    let texts = sizes.iter().map(|(name, size)| {
        let size = part.pen().shown(&figure(*size), &Format::default())?;
        Ok((name.clone(), size))
    });
    let texts = texts.collect::<Read<IndexMap<String, String>>>()?;
    let in_people = part.value("showValues")? == Constant::Flag(true);
    if sizes.is_empty() || !in_people || part.text("view")? != "people" {
        return grid(part.pen(), &cells, &format, &texts);
    }
    for ((name, _), value) in &mut cells {
        let size = sizes.get(name).copied().flatten();
        let people = size.zip(value.number());
        *value = figure(people.map(|(size, share)| (size * share / 100.0 + 0.5).trunc()));
    }
    grid(part.pen(), &cells, &Format::default(), &texts)
}

fn statuses(part: &Part<'_>) -> Read<Rows> {
    let states = part.labels("states")?.into_iter();
    let states = states.map(|state| Constant::Text(state.into())).collect();
    let cells = cells(part.labels("labels")?, part.labels("periods")?, states)?;
    grid(part.pen(), &cells, &Format::default(), &IndexMap::new())
}

fn goal(part: &Part<'_>) -> Read<Rows> {
    let format = format_of(part)?;
    let row = vec![
        label(&part.value("label")?)?,
        part.pen().shown(&part.value("value")?, &format)?,
        part.pen().shown(&part.value("target")?, &format)?,
    ];
    Ok(Rows {
        headers: headers([LABEL, VALUE, "Target"]),
        rows: vec![row],
        ..Rows::default()
    })
}

/// A headline number, and what stands beside it when it has one.
struct Fact {
    label: String,
    value: String,
    /// In the order of [`BESIDE`].
    beside: [Option<String>; 3],
}

const BESIDE: [&str; 3] = ["Previous", "Target", "Status"];

fn fact(part: &Part<'_>, label: String) -> Read<Fact> {
    let (value, format) = (part.value("value")?, format_of(part)?);
    if matches!(value, Constant::List(_) | Constant::Object(_)) {
        return Err(Unread::NotWritten);
    }
    let previous = part.number("previous")?;
    let previous = previous.filter(|_| value.number().is_some());
    let written = |number| part.pen().shown(&Constant::Number(number), &format);
    Ok(Fact {
        label,
        value: part.pen().shown(&value, &format)?,
        beside: [previous.map(written).transpose()?, None, None],
    })
}

fn fact_rows(facts: Vec<Fact>) -> Rows {
    let has = |at: &usize| facts.iter().any(|fact| fact.beside[*at].is_some());
    let beside: Vec<usize> = (0..BESIDE.len()).filter(has).collect();
    let mut heads = headers([LABEL, VALUE]);
    heads.extend(beside.iter().map(|at| BESIDE[*at].to_string()));
    let rows = facts.into_iter().map(|fact| {
        let extra = beside.iter().map(|at| fact.beside[*at].clone());
        let extra: Vec<String> = extra.map(Option::unwrap_or_default).collect();
        [vec![fact.label, fact.value], extra].concat()
    });
    Rows {
        rows: rows.collect(),
        headers: heads,
        ..Rows::default()
    }
}

fn stat(part: &Part<'_>) -> Read<Rows> {
    Ok(fact_rows(vec![fact(part, header(part, "label", VALUE)?)?]))
}

/// Headline numbers or key values: those that can be read, and the names of
/// the others.
fn facts(part: &Part<'_>) -> Read<Rows> {
    let (list, name) = facts_of(part.name()).ok_or(Unread::NotWritten)?;
    let (mut rows, mut unread, mut splits) = (Vec::new(), Vec::new(), Vec::new());
    for (one, is_sure) in part.parts(list, name)? {
        let named = one.readable_text("label")?;
        match one_fact(&one) {
            Ok((fact, split)) if is_sure => {
                splits.extend(split.map(|split| (named, split)));
                rows.push(fact);
            }
            Err(Unread::TooLarge) => return Err(Unread::TooLarge),
            _ if named.is_empty() => unread.push(kind(name)),
            _ => unread.push(named),
        }
    }
    Ok(Rows {
        unread,
        parts: splits,
        ..fact_rows(rows)
    })
}

/// A headline number with the numbers of its small chart: its target, its
/// count of good periods, or its parts as a table of their own.
fn one_fact(part: &Part<'_>) -> Read<(Fact, Option<Rows>)> {
    let mut fact = fact(part, label(&part.value("label")?)?)?;
    if part.number("value")?.is_none() {
        return Ok((fact, None));
    }
    let [_, target, status] = &mut fact.beside;
    for (chart, is_sure) in part.calls("chart")? {
        if !is_sure {
            return Err(Unread::NotWritten);
        }
        match chart.name() {
            "Split" => return Ok((fact, Some(shares(&chart)?))),
            "Progress" => {
                let given = chart.number("target")?;
                let format = format_of(part)?;
                let written = |number| part.pen().shown(&Constant::Number(number), &format);
                *target = given.map(written).transpose()?;
                break;
            }
            "States" => {
                *status = Some(good_of(&chart.entries("states")?));
                break;
            }
            _ => {}
        }
    }
    Ok((fact, None))
}

/// How many periods were good.
pub fn good_of(states: &[Constant]) -> String {
    let good = states.iter().filter(|state| state.text() == Some("good"));
    format!("{} of {} good", good.count(), states.len())
}
