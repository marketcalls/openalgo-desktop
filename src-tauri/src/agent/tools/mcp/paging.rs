//! A long external data answer split into pages (the web's `_pages`,
//! `_json_pages` and `_paginate` in `tools/mcp.py`).
//!
//! A JSON answer is paged by the rows of its largest list, so every page is
//! still a whole, parsed document carrying a slice of that list (three
//! months of daily candles read as pages of rows, not as one escaped string
//! cut mid-row). A list of records that share their keys goes as a table, the
//! keys once and then each row's values ([`Records`], openalgo#2579), which
//! also is what a query reads ([`super::query`]). Anything else is cut into pages of [`PAGE_CHARS`]
//! characters, on line breaks where possible. At most [`MAX_PAGES`]; past
//! that the tail is dropped and the answer says so.

use super::query::{self, quoted, TABLE};
use serde_json::{json, Value};
use std::collections::HashSet;
use std::sync::Arc;

/// Characters of a text page.
pub const PAGE_CHARS: usize = 7000;
/// Characters of a parsed JSON page, measured compact.
pub const JSON_PAGE_CHARS: usize = 9000;
/// How deep inside the answer's objects the list to page by is looked for.
const MAX_LIST_DEPTH: usize = 3;
/// Most keys a list of records may use and still go as a table: past this a
/// record is a document.
const MAX_TABLE_COLUMNS: usize = 64;
/// Most pages an answer is split into.
pub const MAX_PAGES: usize = 20;

/// A list of records inside an answer, as columns and rows.
#[derive(Debug, Clone, PartialEq)]
pub struct Records {
    /// The names that lead to the list.
    pub path: Vec<String>,
    pub columns: Vec<String>,
    /// One value for each column, null where a record lacks it.
    pub rows: Vec<Vec<Value>>,
}

impl Records {
    /// The list's place in the answer.
    pub fn place(&self) -> String {
        place(&self.path)
    }

    /// The list as a table, when every item is a record, they use few enough
    /// keys and at least four fifths of its cells hold something: records
    /// with mostly different keys would fill it with nulls and save nothing.
    fn read(path: &[String], items: &[Value]) -> Option<Records> {
        let records: Vec<_> = items.iter().map(Value::as_object).collect::<Option<_>>()?;
        let mut columns: Vec<&String> = Vec::new();
        let mut known = HashSet::new();
        for key in records.iter().flat_map(|record| record.keys()) {
            if known.insert(key) {
                columns.push(key);
            }
        }
        let filled: usize = records.iter().map(|record| record.len()).sum();
        let few = !columns.is_empty() && columns.len() <= MAX_TABLE_COLUMNS;
        if !few || filled * 5 < columns.len() * records.len() * 4 {
            return None;
        }
        let row = |record: &&serde_json::Map<String, Value>| {
            let cell = |key: &&String| record.get(*key).cloned().unwrap_or_default();
            columns.iter().map(cell).collect()
        };
        Some(Records {
            path: path.to_vec(),
            rows: records.iter().map(row).collect(),
            columns: columns.into_iter().cloned().collect(),
        })
    }
}

fn place(path: &[String]) -> String {
    match path {
        [] => "the answer".to_string(),
        path => path.join("."),
    }
}

/// The list an answer is paged by, and the one a query reads.
fn list_of(parsed: &Value) -> Option<(Vec<String>, &Vec<Value>)> {
    let (path, _) = largest_list(parsed, &mut Vec::new())?;
    let mut list = parsed;
    for key in &path {
        list = list.get(key)?;
    }
    Some((path, list.as_array()?))
}

/// The answer's list of records, when it is JSON that holds one.
pub fn records(text: &str) -> Option<Records> {
    let text = text.trim();
    let parsed: Value = serde_json::from_str(text).ok()?;
    let (path, items) = list_of(&parsed)?;
    Records::read(&path, items)
}

/// One page: parsed JSON or text, and for a JSON answer paged by rows,
/// which rows it holds.
#[derive(Debug, Clone, PartialEq)]
pub struct Page {
    pub content: Value,
    pub rows: Option<String>,
    /// The records this page is a part of, when they go as a table.
    pub table: Option<Arc<Records>>,
}

fn compact_len(v: &Value) -> usize {
    serde_json::to_string(v).map_or(0, |s| s.chars().count())
}

/// Text pages of at most [`PAGE_CHARS`], each ending after a line break in
/// its last quarter when there is one.
fn paginate(text: &str) -> Vec<String> {
    let chars: Vec<char> = text.chars().collect();
    if chars.len() <= PAGE_CHARS {
        return vec![text.to_string()];
    }
    let mut pages = Vec::new();
    let mut start = 0;
    while start < chars.len() && pages.len() < MAX_PAGES {
        let mut end = (start + PAGE_CHARS).min(chars.len());
        if end < chars.len() {
            let from = start + PAGE_CHARS * 3 / 4;
            if let Some(cut) = (from..end).rev().find(|&i| chars[i] == '\n') {
                if cut > start {
                    end = cut + 1;
                }
            }
        }
        pages.push(chars[start..end].iter().collect());
        start = end;
    }
    pages
}

/// The path to, and the size of, the largest list with at least two items,
/// looked for through objects only, to [`MAX_LIST_DEPTH`] levels.
fn largest_list(value: &Value, path: &mut Vec<String>) -> Option<(Vec<String>, usize)> {
    match value {
        Value::Array(items) if items.len() > 1 => Some((path.clone(), compact_len(value))),
        Value::Object(map) if path.len() < MAX_LIST_DEPTH => {
            let mut best: Option<(Vec<String>, usize)> = None;
            for (key, item) in map {
                path.push(key.clone());
                let found = largest_list(item, path);
                path.pop();
                if let Some(f) = found {
                    if best.as_ref().is_none_or(|b| f.1 > b.1) {
                        best = Some(f);
                    }
                }
            }
            best
        }
        _ => None,
    }
}

/// A copy of `value` with the list at `path` replaced.
fn with_list(value: &Value, path: &[String], items: Value) -> Value {
    match (path.split_first(), value) {
        (None, _) => items,
        (Some((head, rest)), Value::Object(map)) => {
            let mut copy = map.clone();
            let inner = map
                .get(head)
                .map_or(Value::Null, |v| with_list(v, rest, items));
            copy.insert(head.clone(), inner);
            Value::Object(copy)
        }
        _ => value.clone(),
    }
}

/// How to query the answer instead of reading every page, with an example
/// that runs on it.
pub fn query_hint(records: &Records) -> String {
    let sample = &records.rows[..records.rows.len().min(50)];
    let values = |index: usize| sample.iter().filter_map(move |row| row.get(index));
    let many = |index: usize| {
        let distinct: HashSet<String> = values(index).map(Value::to_string).collect();
        distinct.len()
    };
    let all = |index: usize, is: fn(&Value) -> bool| values(index).all(is);
    let columns = 0..records.columns.len();
    // The text column whose values differ most names a row; of equal ones
    // the first.
    let texts = columns.clone().filter(|&i| all(i, Value::is_string));
    let label = texts.rev().max_by_key(|&i| many(i)).unwrap_or(0);
    let number = columns
        .into_iter()
        .find(|&i| all(i, Value::is_number) && many(i) > 1);
    let named = query::columns(records);
    let name = |index: usize| {
        named
            .get(index)
            .map_or(String::new(), |(name, _)| quoted(name))
    };
    let (picked, order) = match number {
        Some(number) => (
            format!("{}, {}", name(label), name(number)),
            format!(" ORDER BY {} DESC", name(number)),
        ),
        None => (name(label), String::new()),
    };
    format!(
        "To filter, sort, rank or count all {} rows at once, call call_mcp_tool again with the same server, tool and arguments and sql set to one SELECT over the table {}, for example SELECT {} FROM {}{} LIMIT 10. Prefer that to reading every page.",
        records.rows.len(),
        TABLE,
        picked,
        TABLE,
        order
    )
}

/// A JSON answer paged by the rows of its largest list, and whether the
/// page cap cut the tail; `None` when it has no list worth paging by, what
/// surrounds the list is itself too large, or one row alone is.
fn json_pages(parsed: &Value) -> Option<(Vec<Page>, bool)> {
    let (path, items) = list_of(parsed)?;
    let table = Records::read(&path, items).map(Arc::new);
    let rows: Vec<Value> = match &table {
        Some(table) => table.rows.iter().cloned().map(Value::Array).collect(),
        None => items.clone(),
    };
    let shaped = |part: &[Value]| match &table {
        Some(table) => json!({"columns": table.columns, "rows": part}),
        None => Value::Array(part.to_vec()),
    };
    let frame = compact_len(&with_list(parsed, &path, shaped(&[])));
    if frame > JSON_PAGE_CHARS / 2 {
        return None;
    }
    let mut chunks: Vec<(usize, usize)> = Vec::new();
    let (mut start, mut used) = (0, frame);
    for (index, row) in rows.iter().enumerate() {
        let cost = compact_len(row) + 1;
        if cost + frame > JSON_PAGE_CHARS {
            return None;
        }
        if index > start && used + cost > JSON_PAGE_CHARS {
            chunks.push((start, index));
            start = index;
            used = frame;
        }
        used += cost;
    }
    chunks.push((start, rows.len()));
    let place = place(&path);
    let pages = chunks
        .iter()
        .take(MAX_PAGES)
        .map(|&(a, b)| Page {
            content: with_list(parsed, &path, shaped(&rows[a..b])),
            table: table.clone(),
            rows: Some(format!(
                "rows {}-{} of {} in {}",
                a + 1,
                b,
                rows.len(),
                place
            )),
        })
        .collect();
    Some((pages, chunks.len() > MAX_PAGES))
}

/// An answer split into pages, by rows when it is JSON and by characters
/// otherwise, and whether [`MAX_PAGES`] cut the tail. A JSON answer that
/// fits one page comes back parsed.
pub fn pages(text: &str) -> (Vec<Page>, bool) {
    let stripped = text.trim();
    if stripped.starts_with(['{', '[']) {
        if let Ok(parsed) = serde_json::from_str::<Value>(stripped) {
            if compact_len(&parsed) <= JSON_PAGE_CHARS {
                return (
                    vec![Page {
                        content: parsed,
                        rows: None,
                        table: None,
                    }],
                    false,
                );
            }
            if let Some(paged) = json_pages(&parsed) {
                return paged;
            }
        }
    }
    let chunks = paginate(text);
    let kept: usize = chunks.iter().map(|c| c.chars().count()).sum();
    let truncated = kept < text.chars().count();
    (
        chunks
            .into_iter()
            .map(|c| Page {
                content: Value::String(c),
                rows: None,
                table: None,
            })
            .collect(),
        truncated,
    )
}
