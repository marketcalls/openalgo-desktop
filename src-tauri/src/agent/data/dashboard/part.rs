//! The component calls a dashboard draws, and the arguments of one of them
//! read by name.

use super::super::shown::Format;
use super::pen::Pen;
use crate::agent::openui::budget::{number_text, Budget, TooLarge};
use crate::agent::openui::constant::{with_fields, Constant};
use crate::agent::openui::library::{argument, Library};
use crate::agent::openui::names::resolved;
use crate::agent::openui::parse::{Kind, Program};
use crate::agent::openui::tree::{children, identity, Call, Node, Text, N};
use std::collections::HashSet;
use std::rc::Rc;

/// Why a part is not written as text.
#[derive(Debug)]
pub enum Unread {
    /// The program does not write it out: it is read, or depends on a choice,
    /// or its lists do not go together.
    NotWritten,
    TooLarge,
}

impl From<TooLarge> for Unread {
    fn from(_: TooLarge) -> Unread {
        Unread::TooLarge
    }
}

pub type Read<T> = Result<T, Unread>;

/// The program a dashboard is drawn from, its loops written out.
#[derive(Clone, Copy)]
pub struct Source<'a> {
    pub program: &'a Program,
    pub library: &'a Library,
    pub budget: &'a Budget,
}

impl<'a> Source<'a> {
    fn constant(self, node: &N) -> Read<Constant> {
        let value = with_fields(node, &self.program.statements, self.budget)?;
        value.ok_or(Unread::NotWritten)
    }

    /// The component calls `start` draws, in order. One comes with false when
    /// the program does not say whether it is drawn: its test or its list is
    /// read, or depends on a choice.
    pub fn calls(self, start: &N) -> Result<Vec<(Part<'a>, bool)>, TooLarge> {
        self.calls_but(start, &HashSet::new())
    }

    /// Those of a list of facts, series or columns, of which the library draws
    /// no list inside the list.
    fn listed(self, start: &N) -> Result<Vec<(Part<'a>, bool)>, TooLarge> {
        let statements = &self.program.statements;
        let whole = resolved(statements, start);
        let items = match &*whole {
            Node::Arr(items) => items.as_slice(),
            _ => &[],
        };
        self.budget.spend(items.len())?;
        let items = items.iter().map(|item| resolved(statements, item));
        let inner = items.filter(|item| matches!(**item, Node::Arr(_)));
        self.calls_but(start, &inner.map(|item| identity(&item)).collect())
    }

    fn calls_but(
        self,
        start: &N,
        inner: &HashSet<usize>,
    ) -> Result<Vec<(Part<'a>, bool)>, TooLarge> {
        let mut found = Vec::new();
        let mut seen: HashSet<(Text, bool)> = HashSet::new();
        let mut pending = vec![(Rc::clone(start), true)];
        while let Some((node, is_sure)) = pending.pop() {
            self.budget.visit(&node)?;
            if inner.contains(&identity(&node)) {
                continue;
            }
            if let Node::Ref(name) = &*node {
                let statement = self.program.statements.get(name);
                let drawn = statement.filter(|s| s.kind == Kind::Value);
                if let Some(statement) = drawn.filter(|_| seen.insert((Rc::clone(name), is_sure))) {
                    pending.push((Rc::clone(&statement.value), is_sure));
                }
                continue;
            }
            let parts = self.drawn(&node)?.into_iter().rev();
            pending.extend(parts.map(|(part, is_drawn)| (part, is_sure && is_drawn)));
            if let Some(call) = node.call().filter(|call| call.is_component()) {
                let part = Part {
                    source: self,
                    call: call.clone(),
                };
                found.push((part, is_sure));
            }
        }
        Ok(found)
    }

    /// What is directly under `node`, each with whether it is surely drawn: of
    /// a choice the program makes itself only what it picks.
    fn drawn(self, node: &N) -> Result<Vec<(N, bool)>, TooLarge> {
        let picked = match &**node {
            Node::Ternary {
                condition,
                then,
                otherwise,
            } => self
                .holds(condition)?
                .map(|holds| if holds { then } else { otherwise }),
            Node::Binary { op, left, right } if matches!(*op, "&&" | "||") => self
                .holds(left)?
                .map(|holds| if holds == (*op == "&&") { right } else { left }),
            _ => None,
        };
        if let Some(picked) = picked {
            return Ok(vec![(Rc::clone(picked), true)]);
        }
        let is_list = matches!(**node, Node::Arr(_));
        let is_drawn = is_list || node.call().is_some_and(Call::is_component);
        let parts = children(node).into_iter();
        Ok(parts.map(|part| (Rc::clone(part), is_drawn)).collect())
    }

    /// Whether a written test holds; `None` when it is not written out.
    fn holds(self, condition: &N) -> Result<Option<bool>, TooLarge> {
        let value = with_fields(condition, &self.program.statements, self.budget)?;
        Ok(value.map(|value| value.is_true()))
    }
}

/// One component call. Each argument it does not write out is
/// [`Unread::NotWritten`].
pub struct Part<'a> {
    source: Source<'a>,
    call: Call,
}

impl<'a> Part<'a> {
    pub fn name(&self) -> &str {
        &self.call.name
    }

    /// What writes its figures.
    pub fn pen(&self) -> Pen<'a> {
        Pen::new(self.source.budget)
    }

    fn argument(&self, name: &str) -> Option<&N> {
        argument(&self.source.library.arguments(&self.call), name)
    }

    pub fn value(&self, name: &str) -> Read<Constant> {
        match self.argument(name) {
            Some(node) => self.source.constant(node),
            None => Ok(Constant::Null),
        }
    }

    /// [`Part::value`], a `$variable` read as what it starts as.
    pub fn starting_value(&self, name: &str) -> Read<Constant> {
        let Some(Node::State(variable)) = self.argument(name).map(|node| &**node) else {
            return self.value(name);
        };
        match self.source.program.statements.get(variable) {
            Some(statement) => self.source.constant(&statement.value),
            None => Ok(Constant::Null),
        }
    }

    pub fn text(&self, name: &str) -> Read<String> {
        let value = self.value(name)?;
        Ok(value.text().unwrap_or_default().into())
    }

    /// [`Part::text`], empty when it is not written out.
    pub fn readable_text(&self, name: &str) -> Result<String, TooLarge> {
        match self.text(name) {
            Ok(text) => Ok(text),
            Err(Unread::NotWritten) => Ok(String::new()),
            Err(Unread::TooLarge) => Err(TooLarge),
        }
    }

    pub fn entries(&self, name: &str) -> Read<Vec<Constant>> {
        match self.value(name)? {
            Constant::List(values) => Ok(values),
            _ => Err(Unread::NotWritten),
        }
    }

    pub fn labels(&self, name: &str) -> Read<Vec<String>> {
        self.entries(name)?.iter().map(label).collect()
    }

    /// Figures, each `None` where it is missing.
    pub fn numbers(&self, name: &str) -> Read<Vec<Option<f64>>> {
        let values = self.entries(name)?.into_iter();
        let values = values.map(|value| match value {
            Constant::Null => Ok(None),
            Constant::Number(number) => Ok(Some(number)),
            _ => Err(Unread::NotWritten),
        });
        values.collect()
    }

    pub fn number(&self, name: &str) -> Read<Option<f64>> {
        Ok(self.value(name)?.number())
    }

    /// How its figures are written, when it says so.
    pub fn format(&self, name: &str) -> Read<Option<Format>> {
        Ok(Format::of(&self.value(name)?))
    }

    /// The `name` components an argument lists, and whether each is surely
    /// drawn. A list of anything else is not read.
    pub fn parts(&self, list: &str, name: &str) -> Read<Vec<(Part<'a>, bool)>> {
        let found = self.listed_parts(list, name)?;
        if !found.is_empty() {
            return Ok(found);
        }
        match self.value(list)? {
            Constant::Null => Ok(found),
            Constant::List(items) if items.is_empty() => Ok(found),
            _ => Err(Unread::NotWritten),
        }
    }

    pub fn listed_parts(&self, list: &str, name: &str) -> Result<Vec<(Part<'a>, bool)>, TooLarge> {
        let Some(listed) = self.argument(list) else {
            return Ok(Vec::new());
        };
        let mut found = self.source.listed(listed)?;
        found.retain(|(part, _)| part.name() == name);
        Ok(found)
    }

    /// The components drawn in an argument.
    pub fn calls(&self, name: &str) -> Result<Vec<(Part<'a>, bool)>, TooLarge> {
        match self.argument(name) {
            Some(node) => self.source.calls(node),
            None => Ok(Vec::new()),
        }
    }
}

/// A value as the label it is drawn as.
pub fn label(value: &Constant) -> Read<String> {
    match value {
        Constant::Null => Ok(String::new()),
        Constant::Flag(flag) => Ok(flag.to_string()),
        Constant::Number(number) => Ok(number_text(*number)),
        Constant::Text(text) => Ok(text.to_string()),
        Constant::List(_) | Constant::Object(_) => Err(Unread::NotWritten),
    }
}
