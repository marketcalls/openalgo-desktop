//! A drawn view's table as lines a chat app shows (the web's
//! `data_text.as_text`): the figures as stored, grouped the Indian way, times
//! as dates, and rows of every result the view drew.

use super::table::cell_text;
use super::times::{label, seconds_of, step};
use crate::agent::indicators::json::Json;
use serde_json::{Map, Value};

/// Rows a message shows, shared among the results a view drew, and the fewest
/// each of them keeps.
const ROWS: usize = 15;
const ROWS_EACH: usize = 3;

type Spec = Map<String, Value>;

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
    let mut text = String::from(sign);
    for (at, digit) in whole.chars().enumerate() {
        let left = whole.len() - at;
        if at > 0 && (left == 3 || (left > 3 && left % 2 == 1)) {
            text.push(',');
        }
        text.push(digit);
    }
    text + fraction
}

/// A cell on one line, its figure as stored.
fn cell(value: &Json) -> String {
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

/// One table: its headers, at most `limit` of its rows, and how many more it
/// has.
fn table(spec: &Spec, limit: usize) -> Vec<String> {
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
    let left = (held - shown.len()) as u64 + dropped;

    let mut lines = Vec::new();
    if !columns.is_empty() {
        let headers: Vec<&str> = columns.iter().map(|c| header(c)).collect();
        lines.push(headers.join(" | "));
    }
    let cells = |at: usize| -> Vec<Json> {
        let cells = shown.iter().filter_map(|row| row.get(at));
        cells.map(Json::from_value).collect()
    };
    let texts: Vec<Vec<String>> = columns
        .iter()
        .enumerate()
        .map(|(at, spec)| column(spec, cells(at)))
        .collect();
    for at in 0..shown.len() {
        let row: Vec<&str> = texts
            .iter()
            .filter_map(|c| c.get(at))
            .map(String::as_str)
            .collect();
        lines.push(row.join(" | "));
    }
    for foot in list(spec, "foot").iter().filter_map(Value::as_array) {
        let row: Vec<String> = foot
            .iter()
            .map(|v| cell_text(&Json::from_value(v)))
            .collect();
        lines.push(row.join(" | "));
    }
    match left {
        0 => {}
        1 => lines.push("and 1 more row".into()),
        left => lines.push(format!("and {left} more rows")),
    }
    lines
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

/// The view `spec`, called `title`, as lines of text. Results with columns of
/// their own are a table each, under their names.
pub fn of_view(spec: &Spec, title: &str) -> String {
    let none = Spec::new();
    let whole = spec
        .get("table")
        .and_then(Value::as_object)
        .unwrap_or(&none);
    let parts: Vec<&Spec> = list(whole, "parts")
        .iter()
        .filter_map(Value::as_object)
        .collect();
    let reason = words(spec, "reason").unwrap_or_default();

    let mut lines: Vec<String> = Vec::new();
    lines.extend((!title.is_empty()).then(|| title.to_string()));
    let mut closing = Vec::new();
    for part in &parts {
        lines.extend(words(part, "name").map(String::from));
        lines.extend(table(part, ROWS_EACH.max(ROWS / parts.len())));
        let name = words(part, "name").unwrap_or("A result");
        let notes = left_out(part, "").into_iter();
        closing.extend(notes.map(|note| format!("{name}: {note}")));
    }
    if parts.is_empty() {
        lines.extend(table(whole, ROWS));
    }
    if closing.is_empty() {
        closing = left_out(whole, reason);
    }
    lines.extend(closing);
    if !reason.is_empty() {
        lines.push(format!("Shown as a table: {reason}."));
    }
    lines.join("\n")
}

#[cfg(test)]
mod tests;
