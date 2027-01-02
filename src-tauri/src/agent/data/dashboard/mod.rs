//! A dashboard's written figures as text: the rows and the numbers its cards
//! show (the web's `dashboard_text.py`).
//!
//! Each component is read by the rules the dashboard library draws it by: a
//! waterfall's running total is worked out, a ranking is sorted and cut, a
//! search and a page size hide rows, and each figure keeps its own format
//! and unit. What cannot be written as text, a figure that is read or one that
//! depends on a choice, is named instead, so a report says what is only in the
//! view.
//!
//! - [`part`]: the components that are drawn, and their arguments by name.
//! - [`components`] and [`table`]: what each shows, as [`rows`].
//! - [`pen`]: every figure as text. What is made or copied here is paid for
//!   before it is, from the budget its program is read with, and a dashboard
//!   that spends it all is not told.
//!
//! SECURITY: nothing is read for it. A Query stays a Query, its answer and
//! what the program gives for it until it has one alike, so no figure of the
//! account is here that the bot may not see, and none of an earlier run.

mod components;
mod part;
mod pen;
mod rows;
mod table;

use super::text::Spec;
use crate::agent::openui::budget::{Budget, TooLarge};
use crate::agent::openui::library::{library, DASHBOARD};
use crate::agent::openui::parse::Program;
use crate::agent::openui::tree::Text;
use components::{facts_of, kind, reader_of};
use indexmap::IndexMap;
use part::{Part, Read, Source, Unread};
use rows::Rows;
use serde_json::{json, Value};
use std::collections::HashSet;
use std::mem::take;

/// What a dashboard shows as text, and the names of what could not be read.
#[derive(Debug, Default)]
pub struct DashboardText {
    pub tables: Vec<CardTable>,
    pub unread: Vec<String>,
}

impl DashboardText {
    /// The names of what stays in the view when `told` of its tables are told
    /// and `left_out` are not: each once, and whether that card is told in
    /// part.
    pub fn only_in_view<'a>(
        &'a self,
        told: &[&CardTable],
        left_out: &[&'a CardTable],
    ) -> IndexMap<&'a str, bool> {
        let told: HashSet<&str> = told.iter().map(|card| &*card.heading).collect();
        let left_out = left_out.iter().flat_map(|card| &card.called);
        let names = self.unread.iter().chain(left_out);
        names
            .map(|name| (&**name, told.contains(&**name)))
            .collect()
    }
}

/// One table of a card.
#[derive(Debug, PartialEq)]
pub struct CardTable {
    /// The title of the card, or the label of the figure it splits.
    pub heading: String,
    /// Whether the table before it has that heading already.
    pub goes_on: bool,
    /// What a report calls it that has no room for it.
    pub called: Vec<String>,
    /// Its `columns`, `rows`, `foot` and the number of rows `dropped`.
    pub spec: Spec,
}

/// What the dashboard `program` shows as text, in the order it is drawn. Its
/// loops are written out.
pub fn read_dashboard(program: &Program, budget: &Budget) -> Result<DashboardText, TooLarge> {
    let (Some(library), Some(entry)) = (library(DASHBOARD), program.entry_value()) else {
        return Ok(DashboardText::default());
    };
    let source = Source {
        program,
        library,
        budget,
    };
    let mut reader = Reader {
        budget,
        tables: Vec::new(),
        title: Text::default(),
        section: Text::default(),
        is_titled: false,
        unread: Vec::new(),
    };
    for (part, is_sure) in source.calls(entry)? {
        reader.read(&part, is_sure)?;
    }
    Ok(DashboardText {
        tables: reader.tables,
        unread: reader.unread,
    })
}

/// What one table costs beside its cells and its texts.
const TABLE_STEPS: usize = 40;

struct Reader<'a> {
    budget: &'a Budget,
    tables: Vec<CardTable>,
    /// The title of the Card, or for headline numbers of the Section, that is
    /// read.
    title: Text,
    section: Text,
    /// Whether a table stands under that title already.
    is_titled: bool,
    unread: Vec<String>,
}

impl Reader<'_> {
    fn read(&mut self, part: &Part<'_>, is_sure: bool) -> Result<(), TooLarge> {
        match part.name() {
            "Section" => {
                self.section = part.readable_text("title")?.into();
                self.enter(Text::clone(&self.section));
            }
            "Card" => self.enter(part.readable_text("title")?.into()),
            name => {
                let Some(read) = reader_of(name) else {
                    return Ok(());
                };
                if name == "Kpis" {
                    self.enter(Text::clone(&self.section));
                }
                let found = match is_sure {
                    true => read(part),
                    false => Err(Unread::NotWritten),
                };
                self.take(part, found)?;
            }
        }
        Ok(())
    }

    fn enter(&mut self, title: Text) {
        self.title = title;
        self.is_titled = false;
    }

    /// Keep what was read of a part, or what it is called.
    fn take(&mut self, part: &Part<'_>, found: Read<Rows>) -> Result<(), TooLarge> {
        let mut found = match found {
            Ok(found) => found,
            Err(Unread::TooLarge) => return Err(TooLarge),
            Err(Unread::NotWritten) => {
                let names = self.names(part)?;
                self.unread.extend(names);
                return Ok(());
            }
        };
        let (unread, parts) = (take(&mut found.unread), take(&mut found.parts));
        if !found.rows.is_empty() {
            let title = Text::clone(&self.title);
            let called = match title.is_empty() {
                true => self.names(part)?,
                false => vec![self.titled()?],
            };
            self.add(found, &title, called)?;
        } else if found.hidden > 0 {
            let names = self.names(part)?;
            self.unread.extend(names);
        }
        for name in &unread {
            let name = self.within(name)?;
            self.unread.push(name);
        }
        for (heading, rows) in parts {
            if !rows.rows.is_empty() {
                let called = vec![self.within(&heading)?];
                self.add(rows, &heading, called)?;
            }
        }
        Ok(())
    }

    fn add(&mut self, found: Rows, heading: &str, called: Vec<String>) -> Result<(), TooLarge> {
        self.budget.spend(TABLE_STEPS)?;
        self.budget.text(heading.len())?;
        let is_title = heading == &*self.title;
        let goes_on = is_title && self.is_titled;
        self.is_titled |= is_title;
        let columns = found.headers.iter();
        let columns: Vec<Value> = columns.map(|h| json!({"key": h, "label": h})).collect();
        let spec = [
            ("columns", json!(columns)),
            ("rows", found.rows.into()),
            ("foot", found.foot.into()),
            ("dropped", json!(found.hidden)),
        ];
        let spec = spec.map(|(name, value)| (name.to_string(), value));
        self.tables.push(CardTable {
            heading: heading.into(),
            goes_on,
            called,
            spec: spec.into_iter().collect(),
        });
        Ok(())
    }

    /// What a part is called that nothing was read of: its own labels, its
    /// card, or its kind.
    fn names(&self, part: &Part<'_>) -> Result<Vec<String>, TooLarge> {
        let listed = match facts_of(part.name()) {
            Some((list, name)) => part.listed_parts(list, name)?,
            None => Vec::new(),
        };
        let mut labels = Vec::new();
        for (fact, _) in &listed {
            let label = fact.readable_text("label")?;
            if !label.is_empty() {
                labels.push(self.within(&label)?);
            }
        }
        if !labels.is_empty() {
            return Ok(labels);
        }
        if !self.title.is_empty() {
            return Ok(vec![self.titled()?]);
        }
        let label = part.readable_text("label")?;
        Ok(vec![if label.is_empty() {
            kind(part.name())
        } else {
            label
        }])
    }

    /// The title once more. It is paid for each time, as in [`Reader::within`]:
    /// one long title can stand over thousands of parts.
    fn titled(&self) -> Result<String, TooLarge> {
        self.budget.text(self.title.len())?;
        Ok(self.title.to_string())
    }

    /// What a part named `name` is called.
    fn within(&self, name: &str) -> Result<String, TooLarge> {
        self.budget.text(name.len() + self.title.len())?;
        Ok(match self.title.is_empty() {
            true => name.into(),
            false => format!("{name} in {}", self.title),
        })
    }
}

#[cfg(test)]
mod tests;
