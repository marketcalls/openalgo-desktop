//! A dashboard's Table: the page of it that is shown, after its search and
//! its groups, and its totals.

use super::super::shown::{Format, NOTHING, THOUSANDS};
use super::super::text::in_groups;
use super::components::good_of;
use super::part::{label, Part, Read, Unread};
use super::pen::Pen;
use super::rows::Rows;
use crate::agent::openui::constant::Constant;
use indexmap::IndexSet;
use regex::Regex;
use std::mem::take;
use std::sync::LazyLock;

/// The rows of a page that names no size.
const PAGE: usize = 10;
/// How often a search writes each text: three forms of it, and each again in
/// small letters.
const SEARCHED: usize = 6;
/// Cells that are small drawings, not text.
const DRAWN_KIND: &str = "sparkline";

/// What the library reads as a date, and draws as one.
static DATE: LazyLock<Option<Regex>> =
    LazyLock::new(|| Regex::new(r"^\s*(?:\d{4}-\d{2}|\d{1,2}/\d{1,2}/\d{4})").ok());

pub fn table(part: &Part<'_>) -> Read<Rows> {
    let (mut columns, mut unread) = (Vec::new(), Vec::new());
    for (at, (one, is_sure)) in part.parts("columns", "Column")?.into_iter().enumerate() {
        let place = format!("Column {}", at + 1);
        match Column::read(&one, &place) {
            Ok(column) if is_sure => columns.push(column),
            Err(Unread::TooLarge) => return Err(Unread::TooLarge),
            _ => {
                let named = one.readable_text("label")?;
                unread.push(if named.is_empty() { place } else { named });
            }
        }
    }
    if !unread.is_empty() && !columns.iter().any(Column::has_figures) {
        return Err(Unread::NotWritten);
    }
    let found = paged(part, columns, unread.is_empty())?;
    Ok(Rows { unread, ..found })
}

/// One Column: its values, and the text each is drawn as.
struct Column {
    label: String,
    kind: String,
    format: Option<Format>,
    total: String,
    values: Vec<Constant>,
    texts: Vec<String>,
}

impl Column {
    fn read(part: &Part<'_>, place: &str) -> Read<Column> {
        let (kind, values) = (part.text("kind")?, part.entries("values")?);
        let is_word = |value: &Constant| !matches!(value, Constant::List(_) | Constant::Object(_));
        let is_cell = |value: &Constant| match value {
            Constant::List(words) => words.iter().all(is_word),
            value => is_word(value),
        };
        if kind == DRAWN_KIND || !values.iter().all(is_cell) {
            return Err(Unread::NotWritten);
        }
        let named = part.text("label")?;
        Ok(Column {
            label: if named.is_empty() {
                place.into()
            } else {
                named
            },
            kind,
            format: part.format("format")?,
            total: part.text("total")?,
            values,
            texts: Vec::new(),
        })
    }

    fn has_figures(&self) -> bool {
        self.values.iter().any(|value| value.number().is_some())
    }

    /// Whether its cells are drawn as dates (`Apr 2`), which a search reads
    /// too.
    fn holds_dates(&self) -> bool {
        let mut written = self.values.iter().filter_map(Constant::text);
        let is_date = |text: &str| DATE.as_ref().is_some_and(|date| date.is_match(text));
        self.kind == "date" || written.any(is_date)
    }

    /// Fill it to `rows` rows, and write each as text.
    fn fill(&mut self, pen: Pen<'_>, rows: usize) -> Read<()> {
        self.values.resize(rows, Constant::Null);
        let plain = self.values.iter().map(|value| match value {
            Constant::List(words) => Ok(Constant::Text(self.in_one(pen, words)?.into())),
            value => Ok(value.clone()),
        });
        let plain = plain.collect::<Read<Vec<Constant>>>()?;
        self.texts = if self.kind == "delta" {
            pen.shown_changes(&plain, self.format.as_ref())?
        } else {
            let usual = (self.kind == "progress").then(Format::percent);
            let format = self.format.clone().or(usual).unwrap_or_default();
            pen.shown_list(&plain, &format)?
        };
        Ok(())
    }

    /// A cell of several words: tags, or how many states were good.
    fn in_one(&self, pen: Pen<'_>, words: &[Constant]) -> Read<String> {
        if self.kind == "states" {
            return Ok(good_of(words));
        }
        let tags = words.iter().filter_map(Constant::text);
        let tags: Vec<&str> = tags.filter(|tag| !tag.is_empty()).collect();
        pen.text(tags.iter().map(|tag| tag.len() + 2).sum())?;
        Ok(tags.join(", "))
    }

    /// Whether the table's search finds `row` here, by its value or by the
    /// text it is drawn as.
    fn matches(&self, row: usize, search: &str) -> bool {
        let value = &self.values[row];
        if *value == Constant::Null || self.kind == "states" {
            return false;
        }
        let drawn = &self.texts[row];
        let written = label(value).unwrap_or_default();
        let mut texts = [written, drawn.clone(), in_thousands(drawn)].into_iter();
        texts.any(|text| text.to_lowercase().contains(search))
    }

    /// Its total over `rows`. Over nothing but missing figures there is none.
    fn total(&self, pen: Pen<'_>, rows: &[usize]) -> Read<String> {
        let numbers = rows.iter().filter_map(|row| self.values[*row].number());
        let mut numbers: Vec<f64> = numbers.collect();
        let sum: f64 = numbers.iter().sum();
        let total = match self.total.as_str() {
            "sum" if numbers.is_empty() => return Ok(NOTHING.into()),
            "sum" => sum,
            "average" if !numbers.is_empty() => sum / numbers.len() as f64,
            _ => return Ok(String::new()),
        };
        numbers.push(total);
        let values: Vec<Constant> = numbers.into_iter().map(Constant::Number).collect();
        let format = self.format.clone().unwrap_or_default();
        let mut texts = pen.shown_list(&values, &format)?;
        Ok(texts.pop().unwrap_or_default())
    }
}

/// The first page of a Table after its search and its groups, then its
/// totals. A search needs every Column, so `is_complete` says whether each
/// was read. The decimals of a column are those of all its rows, so every row
/// is written, also the ones past the page.
fn paged(part: &Part<'_>, mut columns: Vec<Column>, is_complete: bool) -> Read<Rows> {
    let longest = columns.iter().map(|column| column.values.len()).max();
    let count = longest.unwrap_or(0);
    let pen = part.pen();
    pen.cells(count, columns.len())?;
    for column in &mut columns {
        column.fill(pen, count)?;
    }
    let mut order: Vec<usize> = (0..count).collect();
    let search = part.starting_value("search")?;
    let search = search.text().unwrap_or_default().trim().to_lowercase();
    if !search.is_empty() {
        if !is_complete || columns.iter().any(Column::holds_dates) {
            return Err(Unread::NotWritten);
        }
        let texts = columns.iter().flat_map(|column| &column.texts);
        let texts: usize = texts.map(String::len).sum();
        pen.text(texts.saturating_mul(SEARCHED))?;
        order.retain(|row| columns.iter().any(|column| column.matches(*row, &search)));
    }
    let group = label(&part.value("groupBy")?)?;
    if !group.is_empty() {
        order = grouped(order, &group, &columns)?;
    }
    let size = part.number("pageSize")?.map_or(PAGE, |size| size as usize);
    let page = &order[..size.min(order.len())];
    let has_totals = part.value("totals")? == Constant::Flag(true)
        && columns.iter().any(|column| !column.total.is_empty());
    let mut rows = Vec::with_capacity(page.len());
    for row in page {
        let cells = columns.iter_mut();
        rows.push(cells.map(|column| take(&mut column.texts[*row])).collect());
    }
    let foot = match has_totals && !page.is_empty() {
        true => vec![totals(pen, &columns, &order)?],
        false => Vec::new(),
    };
    Ok(Rows {
        rows,
        foot,
        hidden: count - page.len(),
        headers: columns.iter().map(|column| column.label.clone()).collect(),
        ..Rows::default()
    })
}

/// `order` with the rows of a group together, the groups in order of first
/// appearance.
fn grouped(mut order: Vec<usize>, group: &str, columns: &[Column]) -> Read<Vec<usize>> {
    let column = columns.iter().find(|column| column.label == group);
    let column = column.ok_or(Unread::NotWritten)?;
    let names = column.values.iter().map(label).collect::<Read<Vec<_>>>()?;
    let groups: IndexSet<&String> = order.iter().map(|row| &names[*row]).collect();
    order.sort_by_cached_key(|row| groups.get_index_of(&names[*row]));
    Ok(order)
}

fn totals(pen: Pen<'_>, columns: &[Column], order: &[usize]) -> Read<Vec<String>> {
    let named = columns.iter().position(|column| column.total.is_empty());
    let cells = columns.iter().enumerate().map(|(at, column)| {
        if Some(at) == named {
            return Ok("Total".into());
        }
        column.total(pen, order)
    });
    cells.collect()
}

/// `text` with the figures in it grouped as the screen groups them, in
/// thousands.
fn in_thousands(text: &str) -> String {
    let is_part = |letter: char| letter.is_ascii_digit() || letter == ',';
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(start) = rest.find(is_part) {
        let figure = &rest[start..];
        let figure = &figure[..figure
            .find(|letter: char| !is_part(letter))
            .unwrap_or(figure.len())];
        out.push_str(&rest[..start]);
        rest = &rest[start + figure.len()..];
        let is_bare = !figure.starts_with(',') && !figure.ends_with(',');
        if is_bare && figure.contains(',') {
            out.push_str(&in_groups(&figure.replace(',', ""), THOUSANDS));
        } else {
            out.push_str(figure);
        }
    }
    out + rest
}
