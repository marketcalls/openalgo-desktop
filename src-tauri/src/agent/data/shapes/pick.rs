//! Which columns of a table name its rows, hold a time or hold a figure a
//! view may draw.

use super::super::keys::{figure_format, is_change, last_word_is, Format};
use super::super::table::{cell_text, number, present, Column, Kind, Table};
use super::{Fit, Options};
use crate::agent::indicators::json::Json;
use std::collections::HashSet;

/// Columns a row's name is read from first, in this order.
const LABEL_KEYS: &[&str] = &[
    "symbol",
    "tradingsymbol",
    "name",
    "label",
    "strategy",
    "category",
    "holder",
    "sector",
    "exchange",
];
/// Columns that name the thing a row is about. Rows that name different
/// things are entries (orders, positions), never one thing over time.
const NAMING_KEYS: &[&str] = &[
    "symbol",
    "tradingsymbol",
    "name",
    "company",
    "instrument",
    "scrip",
    "underlying",
    "stock",
    "isin",
    "orderid",
    "order_id",
    "tradeid",
    "trade_id",
];
/// Figures that name or size a contract; no view draws them.
const NOT_MEASURES: &[&str] = &[
    "id",
    "token",
    "lotsize",
    "lot_size",
    "tick_size",
    "ticksize",
    "strike",
];

pub fn floats<'a>(cells: impl Iterator<Item = &'a Json>) -> Vec<Option<f64>> {
    cells.map(number).collect()
}

/// Whether every row has its own value in column `at`.
fn distinct(table: &Table, at: usize) -> bool {
    let mut seen = HashSet::new();
    !table.rows.is_empty()
        && table
            .cells(at)
            .all(|cell| present(cell) && seen.insert(cell_text(cell)))
}

/// The column that names each row: a symbol or a name, an option chain's
/// strike, else any text that differs in every row.
pub fn label_column(table: &Table) -> Option<usize> {
    let first = |wanted: &dyn Fn(&Column) -> bool| {
        (0..table.columns.len()).find(|at| wanted(&table.columns[*at]) && distinct(table, *at))
    };
    let text = |column: &Column| column.kind == Kind::Text;
    LABEL_KEYS
        .iter()
        .find_map(|key| first(&|c| text(c) && c.key.eq_ignore_ascii_case(key)))
        .or_else(|| first(&|c| c.key.eq_ignore_ascii_case("strike")))
        .or_else(|| first(&text))
}

/// Each row's name, and the key of the column it is from.
pub fn labelled(table: &Table) -> Fit<(String, Vec<String>)> {
    let at = label_column(table).ok_or("it has no column that names each row")?;
    let names = table.cells(at).map(cell_text).collect();
    Ok((table.columns[at].key.clone(), names))
}

/// The column whose rows name different things, which makes them entries.
pub fn entries(table: &Table) -> Option<&Column> {
    let different = |at: usize| {
        let names: HashSet<String> = table
            .cells(at)
            .filter(|c| present(c))
            .map(cell_text)
            .collect();
        names.len() > 1
    };
    table
        .columns
        .iter()
        .enumerate()
        .find(|(at, c)| {
            c.kind == Kind::Text
                && NAMING_KEYS.contains(&c.key.to_lowercase().as_str())
                && different(*at)
        })
        .map(|(_, c)| c)
}

pub fn time_column(table: &Table) -> Option<usize> {
    table.columns.iter().position(|c| c.kind == Kind::Time)
}

pub fn is_measure(column: &Column) -> bool {
    column.kind == Kind::Number && !last_word_is(&column.key.to_lowercase(), NOT_MEASURES)
}

/// The columns a view may draw: every figure but ids, tokens, sizes and
/// strikes.
pub fn measures(table: &Table) -> Vec<usize> {
    (0..table.columns.len())
        .filter(|at| is_measure(&table.columns[*at]))
        .collect()
}

/// The figure column under `key`.
pub fn figure_named(table: &Table, key: &str) -> Option<usize> {
    table
        .index(key)
        .filter(|at| table.columns[*at].kind == Kind::Number)
}

/// The figure columns `options.values` names, in the table's order.
pub fn figures_named(table: &Table, options: &Options) -> Fit<Vec<usize>> {
    let found: Vec<usize> = (0..table.columns.len())
        .filter(|at| {
            let column = &table.columns[*at];
            column.kind == Kind::Number && options.values.contains(&column.key)
        })
        .collect();
    if found.len() == options.values.len() {
        Ok(found)
    } else {
        Err("a column named in options.values is not a figure in this result".into())
    }
}

/// The figure to draw: the one named, else the first `prefer` takes, else
/// the only one there is.
pub fn figure(table: &Table, options: &Options, prefer: Option<fn(&str) -> bool>) -> Option<usize> {
    if let Some(asked) = &options.value {
        return figure_named(table, asked);
    }
    let measures = measures(table);
    prefer
        .and_then(|prefer| {
            measures
                .iter()
                .copied()
                .find(|at| prefer(&table.columns[*at].key))
        })
        .or(match measures[..] {
            [only] => Some(only),
            _ => None,
        })
}

/// The first of `pairs` whose two columns the table has as figures.
pub fn pair(table: &Table, pairs: &[(&str, &str)]) -> Option<(usize, usize)> {
    let named = |key: &str| {
        table
            .columns
            .iter()
            .rposition(|c| c.kind == Kind::Number && c.key.eq_ignore_ascii_case(key))
    };
    pairs
        .iter()
        .find_map(|(first, second)| Some((named(first)?, named(second)?)))
}

/// A percentage that is a part, not a move.
pub fn is_share(key: &str) -> bool {
    figure_format(key) == Format::Percent && !is_change(key)
}

/// The sum of `numbers` without the rounding a running total gathers
/// (Python's `math.fsum`): the partial sums never overlap, so nothing is
/// lost until the last addition.
pub fn exact_sum(numbers: &[f64]) -> f64 {
    let mut partials: Vec<f64> = Vec::new();
    for number in numbers {
        let mut x = *number;
        let mut kept = Vec::with_capacity(partials.len() + 1);
        for y in partials {
            let (big, small) = if x.abs() < y.abs() { (y, x) } else { (x, y) };
            let high = big + small;
            let low = small - (high - big);
            if low != 0.0 {
                kept.push(low);
            }
            x = high;
        }
        kept.push(x);
        partials = kept;
    }
    partials.iter().rev().sum()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_sum_of_shares_gathers_no_rounding() {
        assert_eq!(exact_sum(&[0.1; 10]), 1.0);
        assert_eq!(exact_sum(&[1e16, 1.0, -1e16]), 1.0);
        assert_eq!(exact_sum(&[]), 0.0);
    }
}
