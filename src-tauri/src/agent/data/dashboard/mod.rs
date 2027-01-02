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
//!
//! SECURITY: nothing is read for it. A Query stays a Query, its answer and
//! what the program gives for it until it has one alike, so no figure of the
//! account is here that the bot may not see, and none of an earlier run.

mod components;
mod part;
mod rows;
mod table;

use super::text::Spec;
use crate::agent::openui::budget::{Budget, TooLarge};
use crate::agent::openui::library::{library, DASHBOARD};
use crate::agent::openui::parse::Program;
use components::{facts_of, kind, reader_of};
use indexmap::IndexSet;
use part::{Part, Read, Source, Unread};
use rows::Rows;
use serde_json::{json, Value};

/// What a dashboard shows as text, and the names of what could not be read.
#[derive(Debug, Default)]
pub struct DashboardText {
    pub tables: Vec<CardTable>,
    pub unread: Vec<String>,
}

impl DashboardText {
    /// The names of what stays in the view when `told` of its tables are told
    /// and `left_out` are not: a card that is told in part as such.
    pub fn only_in_view(&self, told: &[&CardTable], left_out: &[&CardTable]) -> Vec<String> {
        let is_told = |name: &str| told.iter().any(|card| card.heading == name);
        let left_out = left_out.iter().flat_map(|card| &card.called);
        let names = self.unread.iter().chain(left_out).map(|name| {
            if is_told(name) {
                return format!("part of {name}");
            }
            name.clone()
        });
        let names: IndexSet<String> = names.collect();
        names.into_iter().collect()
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
    let mut reader = Reader::default();
    for (part, is_sure) in source.calls(entry)? {
        reader.read(&part, is_sure)?;
    }
    Ok(DashboardText {
        tables: reader.tables,
        unread: reader.unread,
    })
}

#[derive(Default)]
struct Reader {
    tables: Vec<CardTable>,
    /// The title of the Card, or for headline numbers of the Section, that is
    /// read.
    title: String,
    section: String,
    /// Whether a table stands under that title already.
    is_titled: bool,
    unread: Vec<String>,
}

impl Reader {
    fn read(&mut self, part: &Part<'_>, is_sure: bool) -> Result<(), TooLarge> {
        match part.name() {
            "Section" => {
                self.section = part.readable_text("title")?;
                self.enter(self.section.clone());
            }
            "Card" => self.enter(part.readable_text("title")?),
            name => {
                let Some(read) = reader_of(name) else {
                    return Ok(());
                };
                if name == "Kpis" {
                    self.enter(self.section.clone());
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

    fn enter(&mut self, title: String) {
        self.title = title;
        self.is_titled = false;
    }

    /// Keep what was read of a part, or what it is called.
    fn take(&mut self, part: &Part<'_>, found: Read<Rows>) -> Result<(), TooLarge> {
        let names = self.names(part)?;
        let found = match found {
            Ok(found) => found,
            Err(Unread::TooLarge) => return Err(TooLarge),
            Err(Unread::NotWritten) => {
                self.unread.extend(names);
                return Ok(());
            }
        };
        let shows_nothing = found.rows.is_empty() && found.hidden > 0;
        self.add(&found, self.title.clone(), &names);
        let unread: Vec<String> = found.unread.iter().map(|name| self.within(name)).collect();
        self.unread.extend(unread);
        for (heading, rows) in &found.parts {
            let called = self.within(heading);
            self.add(rows, heading.clone(), &[called]);
        }
        if shows_nothing {
            self.unread.extend(names);
        }
        Ok(())
    }

    fn add(&mut self, found: &Rows, heading: String, names: &[String]) {
        if found.rows.is_empty() {
            return;
        }
        let is_title = heading == self.title;
        let goes_on = is_title && self.is_titled;
        self.is_titled |= is_title;
        let called = if is_title && !heading.is_empty() {
            vec![heading.clone()]
        } else {
            names.to_vec()
        };
        let columns = found.headers.iter();
        let columns: Vec<Value> = columns.map(|h| json!({"key": h, "label": h})).collect();
        let spec = [
            ("columns", json!(columns)),
            ("rows", json!(found.rows)),
            ("foot", json!(found.foot)),
            ("dropped", json!(found.hidden)),
        ];
        self.tables.push(CardTable {
            heading,
            goes_on,
            called,
            spec: spec
                .map(|(name, value)| (name.to_string(), value))
                .into_iter()
                .collect(),
        });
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
            labels.extend((!label.is_empty()).then(|| self.within(&label)));
        }
        if !labels.is_empty() {
            return Ok(labels);
        }
        if !self.title.is_empty() {
            return Ok(vec![self.title.clone()]);
        }
        let label = part.readable_text("label")?;
        Ok(vec![if label.is_empty() {
            kind(part.name())
        } else {
            label
        }])
    }

    fn within(&self, name: &str) -> String {
        if self.title.is_empty() {
            return name.into();
        }
        format!("{name} in {}", self.title)
    }
}

#[cfg(test)]
mod tests;
