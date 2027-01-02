//! The figures of a dashboard as text, each paid for before it is made.
//!
//! A list, a title or the unit of a format stands for its whole text wherever
//! a program names it, and a short column is filled up to the longest beside
//! it, so a program of a few lines can ask for gigabytes. Nothing else in
//! this folder writes a figure or makes a cell that was not read.

use super::super::shown::{self, Format};
use super::part::Read;
use crate::agent::openui::budget::Budget;
use crate::agent::openui::constant::Constant;

/// The longest a figure is written, without the words of its format.
const FIGURE_BYTES: usize = 64;

#[derive(Clone, Copy)]
pub struct Pen<'a>(&'a Budget);

impl<'a> Pen<'a> {
    pub fn new(budget: &'a Budget) -> Pen<'a> {
        Pen(budget)
    }

    /// Take `count` steps.
    pub fn steps(self, count: usize) -> Read<()> {
        Ok(self.0.spend(count)?)
    }

    /// Make every cell of a table, also those nothing was written for.
    pub fn cells(self, rows: usize, columns: usize) -> Read<()> {
        self.steps(rows.saturating_mul(columns))
    }

    /// Write `bytes` of text that was read before.
    pub fn text(self, bytes: usize) -> Read<()> {
        Ok(self.0.text(bytes)?)
    }

    fn pay(self, values: &[Constant], words: usize) -> Read<()> {
        let bytes = values.iter().map(|value| match value {
            Constant::Null => 0,
            Constant::Text(text) => text.len(),
            _ => words + FIGURE_BYTES,
        });
        self.text(bytes.sum())
    }

    pub fn shown(self, value: &Constant, format: &Format) -> Read<String> {
        self.pay(std::slice::from_ref(value), format.words())?;
        Ok(shown::shown(value, format))
    }

    pub fn shown_list(self, values: &[Constant], format: &Format) -> Read<Vec<String>> {
        self.pay(values, format.words())?;
        Ok(shown::shown_list(values, format))
    }

    pub fn shown_changes(self, values: &[Constant], format: Option<&Format>) -> Read<Vec<String>> {
        self.pay(values, format.map_or(0, Format::words))?;
        Ok(shown::shown_changes(values, format))
    }
}
