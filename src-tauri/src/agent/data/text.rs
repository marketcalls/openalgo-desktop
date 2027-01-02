//! A drawn view's table as text (the web's `data_text.as_text` and
//! `as_markdown`): plain lines for a chat app, Markdown for a report. The
//! figures are as stored, grouped the Indian way, times as dates, and rows of
//! every result the view drew. One that is missing stays missing: `-`.

use super::table::cell_text;
use super::times::{label, seconds_of, step};
use crate::agent::indicators::json::Json;
use crate::agent::redact::redact_text;
use serde_json::{Map, Value};

/// Rows a message shows, shared among the results a view drew, and the fewest
/// each of them keeps.
const ROWS: usize = 15;
const ROWS_EACH: usize = 3;

/// A table as a view's `spec` holds it.
pub type Spec = Map<String, Value>;

/// One table as text.
#[derive(Debug, Default)]
pub struct TextTable {
    heading: String,
    headers: Vec<String>,
    rows: Vec<Vec<String>>,
    /// Rows it has beyond those.
    left: u64,
}

fn list<'a>(spec: &'a Spec, key: &str) -> &'a [Value] {
    spec.get(key)
        .and_then(Value::as_array)
        .map_or(&[], Vec::as_slice)
}

fn words<'a>(spec: &'a Spec, key: &str) -> Option<&'a str> {
    spec.get(key)
        .and_then(Value::as_str)
        .filter(|text| !text.is_empty())
}

/// A figure, its whole part grouped in thousands, then lakhs and crores.
fn grouped(figure: &str) -> String {
    let (sign, rest) = match figure.strip_prefix('-') {
        Some(rest) => ("-", rest),
        None => ("", figure),
    };
    let (whole, fraction) = match rest.find('.') {
        Some(point) => rest.split_at(point),
        None => (rest, ""),
    };
    if whole.is_empty() || !whole.bytes().all(|b| b.is_ascii_digit()) || fraction.contains('e') {
        return figure.into();
    }
    format!("{sign}{}{fraction}", in_groups(whole, LAKHS))
}

/// How many digits each group before the thousands has: lakhs and crores.
pub const LAKHS: usize = 2;

/// The digits of a whole number in groups: its last three, then `size` each.
pub fn in_groups(whole: &str, size: usize) -> String {
    let (head, thousands) = whole.split_at(whole.len().saturating_sub(3));
    let mut text = String::with_capacity(whole.len() * 2);
    for (at, digit) in head.char_indices() {
        if at > 0 && (head.len() - at) % size == 0 {
            text.push(',');
        }
        text.push(digit);
    }
    if !head.is_empty() {
        text.push(',');
    }
    text + thousands
}

/// How many rows each of `tables` shows.
pub fn rows_each(tables: usize) -> usize {
    ROWS_EACH.max(ROWS / tables.max(1))
}

/// A cell on one line, its figure as stored.
pub fn cell(value: &Json) -> String {
    match value {
        Json::Null => "-".into(),
        Json::Int(_) | Json::Num(_) => grouped(&cell_text(value)),
        other => {
            let text = cell_text(other);
            text.split_whitespace().collect::<Vec<_>>().join(" ")
        }
    }
}

/// A column's cells as text. Its times are written alike: as months, dates or
/// moments.
fn column(spec: &Spec, cells: Vec<Json>) -> Vec<String> {
    if words(spec, "kind") != Some("time") {
        return cells.iter().map(cell).collect();
    }
    let seconds: Vec<Option<f64>> = cells.iter().map(seconds_of).collect();
    let step = step(&seconds.iter().copied().flatten().collect::<Vec<_>>());
    let written = cells.iter().zip(seconds);
    written
        .map(|(value, at)| match at {
            Some(at) => label(at, step),
            None => cell(value),
        })
        .collect()
}

/// At most `limit` of `rows`, shared among the results the first column names.
fn shared(rows: Vec<&[Value]>, by_source: bool, limit: usize) -> Vec<&[Value]> {
    if !by_source {
        return rows.into_iter().take(limit).collect();
    }
    let mut groups: Vec<(&Value, Vec<&[Value]>)> = Vec::new();
    for row in rows {
        let Some(named) = row.first() else { continue };
        match groups.iter_mut().find(|(name, _)| *name == named) {
            Some((_, rows)) => rows.push(row),
            None => groups.push((named, vec![row])),
        }
    }
    let each = ROWS_EACH.max(limit / groups.len().max(1));
    let groups = groups.into_iter();
    groups
        .flat_map(|(_, rows)| rows.into_iter().take(each))
        .collect()
}

fn header(column: &Spec) -> &str {
    let named = words(column, "label").or_else(|| words(column, "key"));
    named.unwrap_or_default()
}

/// One table under `heading`, with at most `limit` of its rows.
pub fn table(spec: &Spec, limit: usize, heading: &str) -> TextTable {
    let columns: Vec<&Spec> = list(spec, "columns")
        .iter()
        .filter_map(Value::as_object)
        .collect();
    let rows: Vec<&[Value]> = list(spec, "rows")
        .iter()
        .filter_map(|row| row.as_array().map(Vec::as_slice))
        .filter(|row| row.len() == columns.len())
        .collect();
    let held = rows.len();
    let by_source = spec.get("by_source") == Some(&Value::Bool(true));
    let shown = shared(rows, by_source, limit);
    let dropped = spec.get("dropped").and_then(Value::as_u64).unwrap_or(0);

    let cells = |at: usize| -> Vec<Json> {
        let cells = shown.iter().filter_map(|row| row.get(at));
        cells.map(Json::from_value).collect()
    };
    let texts: Vec<Vec<String>> = columns
        .iter()
        .enumerate()
        .map(|(at, spec)| column(spec, cells(at)))
        .collect();
    let row = |at: usize| -> Vec<String> {
        let cells = texts.iter().filter_map(|c| c.get(at));
        cells.cloned().collect()
    };
    let foot = list(spec, "foot").iter().filter_map(Value::as_array);
    let foot = foot.map(|foot| {
        let cells = foot.iter().map(Json::from_value);
        cells.map(|cell| cell_text(&cell)).collect::<Vec<_>>()
    });
    TextTable {
        heading: heading.into(),
        headers: columns.iter().map(|c| header(c).to_string()).collect(),
        rows: (0..shown.len()).map(row).chain(foot).collect(),
        left: (held - shown.len()) as u64 + dropped,
    }
}

/// The tables of a view: one, or one of each result with columns of its own.
fn tables(spec: &Spec) -> Vec<TextTable> {
    let (whole, parts) = parts(spec);
    if parts.is_empty() {
        let whole = whole.into_iter();
        return whole.map(|whole| table(whole, ROWS, "")).collect();
    }
    let each = rows_each(parts.len());
    let parts = parts.into_iter();
    parts
        .map(|part| table(part, each, words(part, "name").unwrap_or_default()))
        .collect()
}

/// The table of a view, and its parts when it has some.
fn parts(spec: &Spec) -> (Option<&Spec>, Vec<&Spec>) {
    let whole = spec.get("table").and_then(Value::as_object);
    let parts = whole.map_or(&[][..], |whole| list(whole, "parts"));
    (whole, parts.iter().filter_map(Value::as_object).collect())
}

fn more_rows(left: u64) -> Option<String> {
    match left {
        0 => None,
        1 => Some("and 1 more row".into()),
        left => Some(format!("and {left} more rows")),
    }
}

/// What a table's read left out, unless `reason` says it already.
fn left_out(spec: &Spec, reason: &str) -> Vec<String> {
    let cut = words(spec, "cut").filter(|cut| !reason.contains(cut));
    let cut = cut.map(|cut| {
        let mut letters = cut.chars();
        let first = letters.next().map(char::to_uppercase);
        let first: String = first.into_iter().flatten().collect();
        format!("{first}{}.", letters.as_str())
    });
    let hidden = words(spec, "hidden").map(|hidden| format!("{hidden}."));
    cut.into_iter().chain(hidden).collect()
}

/// What follows a view's rows: what each read left out, then why it is a
/// table.
fn closing(spec: &Spec) -> Vec<String> {
    let (whole, parts) = parts(spec);
    let reason = words(spec, "reason").unwrap_or_default();
    let of_parts = parts.iter().flat_map(|part| {
        let name = words(part, "name").unwrap_or("A result");
        let notes = left_out(part, "").into_iter();
        notes.map(move |note| format!("{name}: {note}"))
    });
    let mut lines: Vec<String> = of_parts.collect();
    if lines.is_empty() {
        lines = whole.map_or_else(Vec::new, |whole| left_out(whole, reason));
    }
    if !reason.is_empty() {
        lines.push(format!("Shown as a table: {reason}."));
    }
    lines
}

/// The view `spec`, called `title`, as lines of text. Results with columns of
/// their own are a table each, under their names.
pub fn of_view(spec: &Spec, title: &str) -> String {
    let named = |text: &str| (!text.is_empty()).then(|| text.to_string());
    let mut lines: Vec<String> = named(title).into_iter().collect();
    for table in tables(spec) {
        lines.extend(named(&table.heading));
        lines.extend((!table.headers.is_empty()).then(|| table.headers.join(" | ")));
        lines.extend(table.rows.iter().map(|row| row.join(" | ")));
        lines.extend(more_rows(table.left));
    }
    lines.extend(closing(spec));
    lines.join("\n")
}

/// The view `spec`, called `title`, as Markdown tables, for a report that is
/// written into a chat and sent on as text.
pub fn markdown_of_view(spec: &Spec, title: &str) -> String {
    let mut tables = tables(spec);
    tables.retain(|table| !table.headers.is_empty());
    if tables.is_empty() {
        return of_view(spec, title);
    }
    markdown(title, &[], &tables, &closing(spec))
}

/// Tables as Markdown: what they are called, `lead` before them and `closing`
/// after them.
///
/// SECURITY: a name, a heading and a cell come from a broker, a page or the
/// model, and a report is read as Markdown: each stays the text it is
/// ([`plain`]), so none becomes a link, and a key shape is masked.
pub fn markdown(title: &str, lead: &[String], tables: &[TextTable], closing: &[String]) -> String {
    let strong = |text: &str| (!text.is_empty()).then(|| format!("**{}**", plain(text)));
    let mut blocks: Vec<String> = strong(title).into_iter().collect();
    blocks.extend(lead.iter().map(|line| plain(line)));
    let row = |cells: &[String]| {
        let cells: Vec<String> = cells.iter().map(|cell| plain(cell)).collect();
        format!("| {} |", cells.join(" | "))
    };
    for table in tables {
        blocks.extend(strong(&table.heading));
        let line = format!("|{}", "---|".repeat(table.headers.len()));
        let rows = [row(&table.headers), line].into_iter();
        let rows: Vec<String> = rows.chain(table.rows.iter().map(|r| row(r))).collect();
        blocks.push(rows.join("\n"));
        blocks.extend(more_rows(table.left));
    }
    blocks.extend(closing.iter().map(|line| plain(line)));
    blocks.join("\n\n")
}

/// `text` as one line of Markdown that stays text: no link, emphasis, code or
/// HTML, and no address a reader would make a link of.
fn plain(text: &str) -> String {
    const MARKS: &str = r"\`*_{}[]()<>#!|~";
    let mut out = String::with_capacity(text.len());
    for word in redact_text(text).split_whitespace() {
        if !out.is_empty() {
            out.push(' ');
        }
        for letter in word.chars() {
            if MARKS.contains(letter) {
                out.push('\\');
            }
            out.push(letter);
        }
    }
    out.replace("://", r":\/\/").replace("www.", r"www\.")
}

#[cfg(test)]
mod tests;
