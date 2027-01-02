//! What a read can be drawn as, and the view that draws it (the web's
//! `data_shapes.py`).
//!
//! The model names a read and the shape it wants; code says whether the
//! read fits and picks the view. A read that does not fit, or lacks rows
//! the shape needs, is a table with one line saying why.
//!
//! Every number in a view is the read's own. Only three are worked out
//! here, each from the read's own values: several instruments' lines
//! indexed to 100, a move in percent from a previous price to a current
//! one, and the total of a whole's parts.
//!
//! | Module | Shapes |
//! | --- | --- |
//! | [`bars`] | ranking, values, change, range |
//! | [`whole`] | composition, meter, compare, headline |
//! | [`over_time`] | series, composition over time |
//! | [`pick`] | which columns name a row, hold a time or a figure |
//! | [`rows`] | the table beside every chart |

mod bars;
mod over_time;
mod pick;
pub(super) mod rows;
#[cfg(test)]
mod tests;
mod whole;

use super::keys::Format;
use super::table::{Named, Table};
use chrono::{DateTime, NaiveDate, Utc};
use over_time::{parts_over_time, series};
use pick::{floats, is_share, label_column, measures};
use rows::{joined, table_spec};
use serde_json::{json, Map, Value};

/// Rows of each read a table view carries to the page.
const MAX_TABLE_ROWS: usize = 200;
const MAX_BARS: usize = 25;
/// Reads one view draws together.
pub const MAX_SOURCES: usize = 5;
/// Lines one time chart tells apart; past them each is a small chart.
const MAX_LINES: usize = 8;
/// How far percentages may sum from 100 and still be parts of one whole.
const PERCENT_SLACK: f64 = 1.5;
/// A move worked out from a previous and a current price.
const MOVE_KEY: &str = "change_pct";
const MOVE_LABEL: &str = "Change %";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Shape {
    Ranking,
    Values,
    Change,
    Composition,
    CompositionOverTime,
    Range,
    Meter,
    Series,
    Compare,
    Headline,
    Table,
}

impl Shape {
    pub const ALL: [Shape; 11] = [
        Shape::Ranking,
        Shape::Values,
        Shape::Change,
        Shape::Composition,
        Shape::CompositionOverTime,
        Shape::Range,
        Shape::Meter,
        Shape::Series,
        Shape::Compare,
        Shape::Headline,
        Shape::Table,
    ];

    /// The name the model asks for it by.
    pub fn name(self) -> &'static str {
        match self {
            Shape::Ranking => "ranking",
            Shape::Values => "values",
            Shape::Change => "change",
            Shape::Composition => "composition",
            Shape::CompositionOverTime => "composition_over_time",
            Shape::Range => "range",
            Shape::Meter => "meter",
            Shape::Series => "series",
            Shape::Compare => "compare",
            Shape::Headline => "headline",
            Shape::Table => "table",
        }
    }

    pub fn named(name: &str) -> Option<Shape> {
        Shape::ALL.into_iter().find(|s| s.name() == name)
    }

    /// The view it is drawn with.
    fn view(self) -> &'static str {
        match self {
            Shape::Ranking => "rank_bars",
            Shape::Values => "bars",
            Shape::Change => "diverging_bars",
            Shape::Composition => "donut",
            Shape::CompositionOverTime => "stacked_bars",
            Shape::Range => "dumbbell",
            Shape::Meter => "meter",
            Shape::Series => "lines",
            Shape::Compare => "compare",
            Shape::Headline => "hero",
            Shape::Table => "table",
        }
    }

    /// The shape in a sentence a trader reads.
    fn spoken(self) -> &'static str {
        match self {
            Shape::Ranking => "a ranking",
            Shape::Values => "values across categories",
            Shape::Change => "a change up or down",
            Shape::Composition => "parts of a whole",
            Shape::CompositionOverTime => "parts of a whole over time",
            Shape::Range => "a before and after",
            Shape::Meter => "a value within its range",
            Shape::Series => "lines over time",
            Shape::Compare => "a side by side comparison",
            Shape::Headline => "one headline number",
            Shape::Table => "table",
        }
    }

    /// Shapes that sort, total or trace every row: a read missing rows would
    /// mislead in them.
    fn needs_every_row(self) -> bool {
        !matches!(
            self,
            Shape::Values | Shape::Range | Shape::Compare | Shape::Table
        )
    }
}

/// What a shape reads: column names, a limit and a sort. Never a figure.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Options {
    pub value: Option<String>,
    pub values: Vec<String>,
    pub limit: Option<usize>,
    /// Lowest first.
    pub ascending: bool,
}

/// An exchange's session on a day, by the market calendar.
pub type Session = (DateTime<Utc>, DateTime<Utc>);

/// The time, and the market calendar's sessions, which say whether the last
/// period of a chart still runs.
pub struct Market<'a> {
    pub now: DateTime<Utc>,
    pub session: &'a dyn Fn(NaiveDate, &str) -> Option<Session>,
}

/// The view chosen for a read.
#[derive(Debug, Clone, PartialEq)]
pub struct Drawn {
    pub shape: Shape,
    pub view: &'static str,
    /// What the page draws; null for a table.
    pub chart: Value,
    pub table: Value,
    /// Why the read is a table, when it was asked for something else.
    pub reason: Option<String>,
}

/// Why a read does not fit a shape, in words a trader reads.
type Fit<T> = Result<T, String>;

/// A chart's figures as the page reads them, and what the choice of its
/// view needs to know of them.
#[derive(Debug, Default)]
struct Chart {
    spec: Map<String, Value>,
    /// How its figures read, when they all read alike.
    format: Option<Format>,
    /// How many lines or parts it has over time.
    series: usize,
    /// A figure is below zero.
    below_zero: bool,
    /// Its figures are moves worked out here ([`MOVE_KEY`]).
    moved: bool,
}

impl Chart {
    /// `spec` is an object.
    fn of(spec: Value, format: Option<Format>) -> Chart {
        let spec = match spec {
            Value::Object(spec) => spec,
            _ => Map::new(),
        };
        Chart {
            spec,
            format,
            ..Chart::default()
        }
    }
}

/// The view for `sources` drawn as `asked` (the shape [`detect`] finds when
/// none is named), or a table with the reason it is one.
pub fn choose(
    asked: Option<Shape>,
    sources: &[Named],
    options: &Options,
    market: &Market<'_>,
) -> Drawn {
    let (shape, mut reason) = match asked {
        Some(shape) => (shape, None),
        None => detect(sources, market),
    };
    if shape != Shape::Table {
        let missing = sources.iter().find_map(|s| s.table.left_out());
        match missing.filter(|_| shape.needs_every_row()) {
            Some(missing) => {
                reason = Some(format!(
                    "{missing}, so it is not drawn as {}: read fewer rows and draw that",
                    shape.spoken()
                ));
            }
            None => match chart_of(shape, sources, options, market) {
                Ok(chart) => return drawn(shape, chart, sources),
                Err(why) => {
                    reason = Some(format!("it does not fit {}: {why}", shape.spoken()));
                }
            },
        }
    }
    Drawn {
        shape: Shape::Table,
        view: Shape::Table.view(),
        chart: Value::Null,
        table: Value::Object(table_spec(sources)),
        reason,
    }
}

fn chart_of(shape: Shape, sources: &[Named], options: &Options, market: &Market<'_>) -> Fit<Chart> {
    match shape {
        Shape::Series => return series(sources, options, market),
        Shape::Compare => return whole::compare(&joined(sources), options),
        _ => {}
    }
    let table = joined(sources);
    match shape {
        Shape::Ranking => bars::ranking(&table, options),
        Shape::Values => bars::values(&table, options),
        Shape::Change => bars::change(&table, options),
        Shape::Range => bars::range(&table, options),
        Shape::Composition => whole::composition(&table, options),
        Shape::Meter => whole::meter(&table, options),
        Shape::Headline => whole::headline(&table, options),
        Shape::CompositionOverTime => {
            let exchange = over_time::exchange(sources);
            parts_over_time(&table, options, &exchange, market)
        }
        Shape::Series | Shape::Compare | Shape::Table => Err("it is a table".into()),
    }
}

/// The view with its table, which carries a move worked out for the chart
/// beside the prices it came from. A ranking with a figure below zero is
/// drawn either side of zero, as a change is; more lines than one chart
/// tells apart are small charts. Money names its currency where the reads
/// state one.
fn drawn(shape: Shape, mut chart: Chart, sources: &[Named]) -> Drawn {
    let currency = rows::currency(sources);
    if let Some(format) = chart.format {
        let named = currency.as_ref().filter(|_| format == Format::Money);
        chart.spec.insert("format".into(), json!(format));
        chart.spec.insert("currency".into(), json!(named));
    }
    if let Some(metrics) = chart.spec.get_mut("metrics").and_then(Value::as_array_mut) {
        for metric in metrics.iter_mut().filter_map(Value::as_object_mut) {
            let money = metric.get("format").and_then(Value::as_str) == Some("money");
            metric.insert(
                "currency".into(),
                json!(currency.as_ref().filter(|_| money)),
            );
        }
    }
    chart.spec.entry("notes").or_insert_with(|| json!([]));
    let mut table = table_spec(sources);
    if chart.moved && !table.contains_key("parts") {
        add_moves(&mut table, sources);
    }
    let mut view = shape.view();
    if shape == Shape::Ranking && chart.below_zero {
        view = Shape::Change.view();
    }
    if chart.series > MAX_LINES {
        view = "small_multiples";
        // The web's small charts mark no period in progress.
        chart.spec.insert("forecast_from".into(), Value::Null);
        chart.spec.insert("notes".into(), json!([]));
    }
    Drawn {
        shape,
        view,
        chart: Value::Object(chart.spec),
        table: Value::Object(table),
        reason: None,
    }
}

/// The moves worked out for the chart as a last column, each beside its own
/// row's prices.
fn add_moves(spec: &mut Map<String, Value>, sources: &[Named]) {
    let moved = bars::moved(&joined(sources)).unwrap_or_default();
    let shown = rows::shown_rows(sources);
    if let Some(Value::Array(columns)) = spec.get_mut("columns") {
        columns.push(json!({
            "key": MOVE_KEY, "label": MOVE_LABEL, "kind": "number", "format": Format::Percent,
        }));
    }
    if let Some(Value::Array(rows)) = spec.get_mut("rows") {
        for (row, at) in rows.iter_mut().filter_map(Value::as_array_mut).zip(shown) {
            row.push(json!(moved.get(at).copied().flatten()));
        }
    }
}

/// The one shape a read plainly fits, or the table and why none or several
/// do. In this order: one figure is a headline; one row with a value inside
/// its low and high is a meter; a time column makes rows that name
/// different things (orders, positions) entries, a table, and otherwise
/// parts over time when its figures are shares of 100 at each time, or
/// lines; two to four rows of two or more figures is a comparison; one name
/// and one figure is a change when it has both signs, parts of a whole when
/// it is a share that adds up to 100, and a ranking otherwise.
fn detect(sources: &[Named], market: &Market<'_>) -> (Shape, Option<String>) {
    let table = joined(sources);
    let measures = measures(&table);
    let figures = measures.len() + table.hidden.iter().filter(|c| pick::is_measure(c)).count();
    let because = |why: &str| (Shape::Table, Some(why.to_string()));
    if table.rows.len() == 1 {
        if figures == 1 {
            return (Shape::Headline, None);
        }
        return match whole::meter(&table, &Options::default()) {
            Ok(_) => (Shape::Meter, None),
            Err(_) => because("it is one row of several figures; name the one to show"),
        };
    }
    if pick::time_column(&table).is_some() {
        return over_time_shape(sources, &table, &measures, market);
    }
    if whole::COMPARED.contains(&table.rows.len()) && measures.len() >= 2 {
        return (Shape::Compare, None);
    }
    if label_column(&table).is_none() {
        return because("no column names each row");
    }
    let (1, Some(only)) = (figures, measures.first()) else {
        return because("it has several figures and none was named to show");
    };
    let numbers: Vec<f64> = table.figures(*only).into_iter().flatten().collect();
    if numbers.iter().any(|n| *n < 0.0) && numbers.iter().any(|n| *n > 0.0) {
        return (Shape::Change, None);
    }
    if is_share(&table.columns[*only].key) && adds_to_100(&numbers) {
        return (Shape::Composition, None);
    }
    (Shape::Ranking, None)
}

fn adds_to_100(shares: &[f64]) -> bool {
    (pick::exact_sum(shares) - 100.0).abs() <= PERCENT_SLACK
}

/// Parts over time when every time's figures are shares of 100, else lines,
/// else a table.
fn over_time_shape(
    sources: &[Named],
    table: &Table,
    measures: &[usize],
    market: &Market<'_>,
) -> (Shape, Option<String>) {
    for source in sources {
        if let Some(naming) = pick::entries(&source.table) {
            let why = format!(
                "each row names its own {}, so the rows are entries",
                naming.label
            );
            return (Shape::Table, Some(why));
        }
    }
    let options = Options::default();
    let exchange = over_time::exchange(sources);
    if shares_each_time(table, measures)
        && parts_over_time(table, &options, &exchange, market).is_ok()
    {
        return (Shape::CompositionOverTime, None);
    }
    match series(sources, &options, market) {
        Ok(_) => (Shape::Series, None),
        Err(why) => (Shape::Table, Some(why)),
    }
}

/// Whether every row's figures are two or more shares that add up to 100.
fn shares_each_time(table: &Table, measures: &[usize]) -> bool {
    measures.len() >= 2
        && table.rows.iter().all(|row| {
            let shares = floats(measures.iter().filter_map(|at| row.get(*at)));
            let held: Vec<f64> = shares.iter().copied().flatten().collect();
            held.len() == shares.len() && adds_to_100(&held)
        })
}
