//! The table beside every chart, and the one every read falls back to.

use super::super::keys::{figure_format, Format};
use super::super::table::{kind_of, Column, Kind, Named, Table};
use super::MAX_TABLE_ROWS;
use crate::agent::indicators::json::Json;
use serde_json::{json, Map, Value};

/// The column that says which read a row of several came from.
const SOURCE_KEY: &str = "source";
/// Its key when a read has a `source` column of its own.
const OWN_SOURCE_KEY: &str = "result_source";
/// Headings of hidden columns the note names before counting the rest.
const HIDDEN_NAMED: usize = 12;

/// The currency every read's money is in, or none when one does not say or
/// they differ.
pub fn currency(sources: &[Named]) -> Option<String> {
    let first = sources.first()?.currency.as_ref()?;
    sources
        .iter()
        .all(|s| s.currency.as_ref() == Some(first))
        .then(|| first.clone())
}

fn source_column(sources: &[Named]) -> Column {
    let own = sources.iter().any(|s| s.table.index(SOURCE_KEY).is_some());
    Column {
        key: if own { OWN_SOURCE_KEY } else { SOURCE_KEY }.into(),
        label: "Source".into(),
        kind: Kind::Text,
    }
}

/// Columns that `columns` does not have yet, by key.
fn add_new<'a>(columns: &mut Vec<Column>, more: impl Iterator<Item = &'a Column>) {
    for column in more {
        if columns.iter().all(|known| known.key != column.key) {
            columns.push(column.clone());
        }
    }
}

/// One table of every read's rows, led by the read each row came from when
/// there are several.
pub fn joined(sources: &[Named]) -> Table {
    if let [only] = sources {
        return only.table.clone();
    }
    let mut columns = vec![source_column(sources)];
    let mut hidden = Vec::new();
    for source in sources {
        add_new(&mut columns, source.table.columns.iter());
        add_new(&mut hidden, source.table.hidden.iter());
    }
    let mut rows = Vec::new();
    for source in sources {
        let at: Vec<Option<usize>> = columns[1..]
            .iter()
            .map(|c| source.table.index(&c.key))
            .collect();
        for row in &source.table.rows {
            let cells = at
                .iter()
                .map(|at| at.and_then(|at| row.get(at)).cloned().unwrap_or(Json::Null));
            rows.push(
                std::iter::once(Json::str(source.name.clone()))
                    .chain(cells)
                    .collect::<Vec<_>>(),
            );
        }
    }
    for (at, column) in columns.iter_mut().enumerate().skip(1) {
        let cells: Vec<&Json> = rows.iter().filter_map(|row| row.get(at)).collect();
        column.kind = kind_of(&column.key, &cells);
    }
    let cuts: Vec<&str> = sources
        .iter()
        .filter_map(|s| s.table.cut.as_deref())
        .collect();
    Table {
        columns,
        rows,
        dropped: sources.iter().map(|s| s.table.dropped).sum(),
        cut: (!cuts.is_empty()).then(|| cuts.join("; ")),
        hidden,
    }
}

/// Every read's rows as the page's table draws them. Reads that share their
/// columns are one table led by a Source column; reads that do not are a
/// table each, named by their read.
pub fn table_spec(sources: &[Named]) -> Map<String, Value> {
    let spec = if same_columns(sources) {
        one_table(sources)
    } else {
        let parts: Vec<Value> = sources
            .iter()
            .map(|source| {
                let mut part = table_spec(std::slice::from_ref(source));
                part.insert("name".into(), json!(source.name));
                Value::Object(part)
            })
            .collect();
        json!({
            "columns": [{"key": SOURCE_KEY, "label": "Source", "kind": Kind::Text, "format": Format::Number}],
            "rows": sources.iter().map(|s| [&s.name]).collect::<Vec<_>>(),
            "dropped": 0,
            "cut": null,
            "hidden": null,
            "by_source": false,
            "parts": parts,
        })
    };
    match spec {
        Value::Object(spec) => spec,
        _ => Map::new(),
    }
}

/// The rows of [`joined`] a table shows: the first [`MAX_TABLE_ROWS`] of
/// each read.
pub fn shown_rows(sources: &[Named]) -> Vec<usize> {
    let mut shown = Vec::new();
    let mut start = 0;
    for source in sources {
        let held = source.table.rows.len();
        shown.extend(start..start + held.min(MAX_TABLE_ROWS));
        start += held;
    }
    shown
}

fn one_table(sources: &[Named]) -> Value {
    let table = joined(sources);
    let currency = currency(sources);
    let rows: Vec<&Vec<Json>> = shown_rows(sources)
        .into_iter()
        .filter_map(|at| table.rows.get(at))
        .collect();
    json!({
        "columns": table.columns.iter().map(|c| column_spec(c, currency.as_deref())).collect::<Vec<_>>(),
        "rows": rows,
        "dropped": table.dropped + table.rows.len() - rows.len(),
        "cut": table.cut,
        "hidden": hidden_note(&table.hidden),
        "by_source": sources.len() > 1,
    })
}

/// A column as the page reads it; a money column names its currency when
/// that is known.
fn column_spec(column: &Column, currency: Option<&str>) -> Value {
    let format = figure_format(&column.key);
    let mut spec = json!({
        "key": column.key, "label": column.label, "kind": column.kind, "format": format,
    });
    if let Some(code) = currency.filter(|_| column.kind == Kind::Number && format == Format::Money)
    {
        spec["currency"] = json!(code);
    }
    spec
}

/// The columns a table does not read, in words.
fn hidden_note(hidden: &[Column]) -> Option<String> {
    if hidden.is_empty() {
        return None;
    }
    let named: Vec<&str> = hidden
        .iter()
        .take(HIDDEN_NAMED)
        .map(|c| c.label.as_str())
        .collect();
    let others = hidden.len().saturating_sub(HIDDEN_NAMED);
    let rest = match others {
        0 => String::new(),
        others => format!(", and {others} more"),
    };
    Some(format!(
        "{} more columns are not shown: {}{rest}",
        hidden.len(),
        named.join(", ")
    ))
}

fn same_columns(sources: &[Named]) -> bool {
    sources.windows(2).all(|pair| {
        let keys = |of: usize| pair[of].table.columns.iter().map(|c| &c.key);
        keys(0).eq(keys(1))
    })
}
