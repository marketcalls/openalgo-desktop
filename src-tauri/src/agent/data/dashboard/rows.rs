//! One component as rows of text, and what several of them share: a list of
//! values, the parts of a whole, lists that go together, and a grid.

use super::super::shown::{Format, NOTHING};
use super::part::{Part, Read, Unread};
use super::pen::Pen;
use crate::agent::openui::constant::Constant;
use indexmap::{IndexMap, IndexSet};
use std::cmp::Ordering;
use std::collections::HashSet;

pub const LABEL: &str = "Label";
pub const VALUE: &str = "Value";

/// The most cells, blank ones included, a grid is written whole with.
const GRID_CELLS: usize = 5_000;
/// The most parts a chart of a whole draws, and how many it keeps beside
/// "Other".
pub const WHOLE_PARTS: (usize, usize) = (8, 7);
pub const SPLIT_PARTS: (usize, usize) = (3, 3);

/// One component as text.
#[derive(Debug, Default)]
pub struct Rows {
    pub headers: Vec<String>,
    pub rows: Vec<Vec<String>>,
    /// Rows that stay at the end.
    pub foot: Vec<Vec<String>>,
    /// Rows the view hides.
    pub hidden: usize,
    /// The names of the parts that could not be read.
    pub unread: Vec<String>,
    /// Tables of its parts, each with its heading.
    pub parts: Vec<(String, Rows)>,
}

pub fn headers<const N: usize>(names: [&str; N]) -> Vec<String> {
    names.map(String::from).to_vec()
}

/// A list of figures, one that is missing as null.
pub fn figures(values: &[Option<f64>]) -> Vec<Constant> {
    values.iter().copied().map(figure).collect()
}

pub fn figure(value: Option<f64>) -> Constant {
    value.map_or(Constant::Null, Constant::Number)
}

/// Lists that are drawn together have one length.
pub fn together<const N: usize>(lengths: [usize; N]) -> Read<()> {
    match lengths.windows(2).all(|pair| pair[0] == pair[1]) {
        true => Ok(()),
        false => Err(Unread::NotWritten),
    }
}

/// Named figures of two lists.
pub fn named(labels: Vec<String>, values: Vec<Option<f64>>) -> Read<Vec<(String, Option<f64>)>> {
    together([labels.len(), values.len()])?;
    Ok(labels.into_iter().zip(values).collect())
}

fn values_of(pen: Pen<'_>, rows: Vec<(String, f64)>, format: &Format, hidden: usize) -> Read<Rows> {
    let values: Vec<Constant> = rows.iter().map(|(_, v)| Constant::Number(*v)).collect();
    let texts = pen.shown_list(&values, format)?.into_iter();
    Ok(Rows {
        headers: headers([LABEL, VALUE]),
        rows: rows
            .into_iter()
            .zip(texts)
            .map(|((name, _), text)| vec![name, text])
            .collect(),
        hidden,
        ..Rows::default()
    })
}

/// The largest first; equal ones keep their order.
fn largest_first(a: f64, b: f64) -> Ordering {
    b.partial_cmp(&a).unwrap_or(Ordering::Equal)
}

/// The values of a ranking, highest first, cut at its limit.
pub fn ranked(part: &Part<'_>) -> Read<Rows> {
    let rows = named(part.labels("labels")?, part.numbers("values")?)?;
    let all = rows.len();
    let known = rows.into_iter().filter_map(|(name, v)| Some((name, v?)));
    let mut known: Vec<(String, f64)> = known.collect();
    known.sort_by(|a, b| largest_first(a.1, b.1));
    if let Some(limit) = part.number("limit")? {
        known.truncate(limit as usize);
    }
    let hidden = all - known.len();
    let format = part.format("format")?.unwrap_or_default();
    values_of(part.pen(), known, &format, hidden)
}

/// The parts of a whole that are drawn, the smallest as one past `most`, and
/// how many are not drawn.
fn folded(part: &Part<'_>, most: Option<(usize, usize)>) -> Read<(Vec<(String, f64)>, usize)> {
    let parts = named(part.labels("labels")?, part.numbers("values")?)?;
    let all = parts.len();
    let drawn = parts.into_iter().filter_map(|(name, v)| Some((name, v?)));
    let drawn: Vec<(String, f64)> = drawn.filter(|(_, value)| *value > 0.0).collect();
    let hidden = all - drawn.len();
    let Some((_, keeps)) = most.filter(|(most, _)| drawn.len() > *most) else {
        return Ok((drawn, hidden));
    };
    let mut order: Vec<usize> = (0..drawn.len()).collect();
    order.sort_by(|a, b| largest_first(drawn[*a].1, drawn[*b].1));
    let others: HashSet<usize> = order.split_off(keeps).into_iter().collect();
    let other: f64 = drawn
        .iter()
        .enumerate()
        .filter(|(at, _)| others.contains(at))
        .map(|(_, (_, value))| value)
        .sum();
    let kept = drawn.into_iter().enumerate();
    let kept = kept.filter(|(at, _)| !others.contains(at));
    let mut kept: Vec<(String, f64)> = kept.map(|(_, one)| one).collect();
    kept.push((format!("Other ({} parts)", others.len()), other));
    Ok((kept, hidden))
}

pub fn of_a_whole(part: &Part<'_>, most: Option<(usize, usize)>) -> Read<Rows> {
    let (drawn, hidden) = folded(part, most)?;
    let format = part.format("format")?.unwrap_or_default();
    values_of(part.pen(), drawn, &format, hidden)
}

/// What a headline number is made of, each part as its share.
pub fn shares(part: &Part<'_>) -> Read<Rows> {
    let (mut drawn, hidden) = folded(part, Some(SPLIT_PARTS))?;
    let whole: f64 = drawn.iter().map(|(_, value)| value).sum();
    for (_, value) in &mut drawn {
        *value = *value / whole * 100.0;
    }
    Ok(Rows {
        headers: headers(["Part", "Share"]),
        ..values_of(part.pen(), drawn, &Format::percent(), hidden)?
    })
}

/// Lists that go together, each a column with its own format. A row is drawn
/// only with a figure in each of the first `drawn` of them.
pub fn listed(
    pen: Pen<'_>,
    headers: Vec<String>,
    labels: Vec<String>,
    columns: Vec<(Vec<Option<f64>>, Format)>,
    drawn: usize,
) -> Read<Rows> {
    for (column, _) in &columns {
        together([labels.len(), column.len()])?;
    }
    let is_drawn = |row: &usize| columns[..drawn].iter().all(|(c, _)| c[*row].is_some());
    let shown_rows: Vec<usize> = (0..labels.len()).filter(is_drawn).collect();
    let texts = columns.iter().map(|(column, format)| {
        let values: Vec<Constant> = shown_rows.iter().map(|row| figure(column[*row])).collect();
        pen.shown_list(&values, format)
    });
    let texts = texts.collect::<Read<Vec<Vec<String>>>>()?;
    let rows = shown_rows.iter().enumerate().map(|(at, row)| {
        let cells = texts.iter().map(|column| column[at].clone());
        std::iter::once(labels[*row].clone()).chain(cells).collect()
    });
    Ok(Rows {
        headers,
        rows: rows.collect(),
        hidden: labels.len() - shown_rows.len(),
        ..Rows::default()
    })
}

/// A grid's cells by their row and column, in the order they are written; the
/// later of two for one place stands.
pub type Cells = IndexMap<(String, String), Constant>;

pub fn cells(rows: Vec<String>, columns: Vec<String>, values: Vec<Constant>) -> Read<Cells> {
    together([rows.len(), columns.len(), values.len()])?;
    Ok(rows.into_iter().zip(columns).zip(values).collect())
}

/// A grid in order of first appearance, or a row for each cell when it is
/// mostly blank. A cell nothing was written for is missing, and is paid for
/// as the others are: a list of places makes a grid of as many squared.
pub fn grid(
    pen: Pen<'_>,
    cells: &Cells,
    format: &Format,
    sizes: &IndexMap<String, String>,
) -> Read<Rows> {
    let rows: IndexSet<&String> = cells.keys().map(|(row, _)| row).collect();
    let columns: IndexSet<&String> = cells.keys().map(|(_, column)| column).collect();
    let values: Vec<Constant> = cells.values().cloned().collect();
    let texts = pen.shown_list(&values, format)?;
    if rows.len().saturating_mul(columns.len()) > GRID_CELLS {
        let each = cells.keys().zip(texts);
        return Ok(Rows {
            headers: headers(["Row", "Column", VALUE]),
            rows: each
                .map(|((row, column), text)| vec![row.clone(), column.clone(), text])
                .collect(),
            ..Rows::default()
        });
    }
    pen.cells(rows.len(), columns.len())?;
    let nothing = || NOTHING.to_string();
    let size = (!sizes.is_empty()).then_some("Size");
    let heads = [LABEL].into_iter().chain(size).map(String::from);
    let filled = rows.iter().map(|row| {
        let size = size.map(|_| sizes.get(*row).cloned().unwrap_or_else(nothing));
        let along = columns.iter().map(|column| {
            let at = cells.get_index_of(&((*row).clone(), (*column).clone()));
            at.map_or_else(nothing, |at| texts[at].clone())
        });
        let start = std::iter::once((*row).clone()).chain(size);
        start.chain(along).collect()
    });
    Ok(Rows {
        headers: heads.chain(columns.iter().map(|c| (*c).clone())).collect(),
        rows: filled.collect(),
        ..Rows::default()
    })
}
