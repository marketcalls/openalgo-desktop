//! The figures a view writes out itself, for where it is not drawn: an
//! automation's report and an answer also sent to a chat app are text (the
//! web's `data_text._Typed`).
//!
//! They are the rows of its `Table`s and `Chart`s that the model wrote into
//! the program, read the way the browser draws them. What the view shows but
//! does not write out, a Query's rows or what depends on a choice, is not
//! here: no figure is made up for it, and none is given that the view may not
//! show.

use super::budget::{Budget, TooLarge};
use super::constant::{constant, Constant};
use super::library::{library, COL, DASHBOARD};
use super::names::{resolved, settled, without_loops};
use super::parse::{parse, Fault, Kind, Program};
use super::tree::{children, Call, Node, Text, N};
use crate::agent::data::table::{number, read_table};
use crate::agent::indicators::json::Json;
use serde_json::{json, Map, Value};
use std::collections::HashSet;

/// What a view's program writes out.
#[derive(Debug, Default, PartialEq)]
pub struct Written {
    pub title: String,
    /// Each with its `columns` and `rows`, as the table of a drawn view has
    /// them.
    pub tables: Vec<Map<String, Value>>,
    /// The titles of a dashboard's cards: what they show is in the view alone.
    pub only_in_view: Vec<String>,
}

/// What the program `text` writes out; nothing for one that cannot be read.
pub fn written(text: &str) -> Written {
    let Some(known) = library(COL) else {
        return Written::default();
    };
    let budget = Budget::default();
    let program = parse(text, known, &budget);
    if program.has(Fault::TooDeep) || program.has(Fault::TooLarge) {
        return Written::default();
    }
    Reader::of(&program, &budget)
        .and_then(Reader::read)
        .unwrap_or_else(|TooLarge| {
            tracing::info!("A view is too large to be written out as text");
            Written::default()
        })
}

struct Reader<'a> {
    /// The program with its loops over written lists written out.
    program: Program,
    budget: &'a Budget,
    out: Written,
}

type Read<T> = Result<T, TooLarge>;

impl<'a> Reader<'a> {
    fn of(program: &Program, budget: &'a Budget) -> Read<Reader<'a>> {
        Ok(Reader {
            program: Program {
                statements: without_loops(program, budget)?,
                entry: program.entry.clone(),
                ..Program::default()
            },
            budget,
            out: Written::default(),
        })
    }

    fn read(mut self) -> Read<Written> {
        let shown = self.shown()?;
        let statements = &self.program.statements;
        let root = self.program.entry_value().map(|n| resolved(statements, n));
        let is_dashboard = |root: &N| root.call().is_some_and(|call| &*call.name == DASHBOARD);
        if root.as_ref().is_some_and(is_dashboard) {
            self.name_cards(&shown)?;
            return Ok(self.out);
        }
        for call in shown.iter().filter_map(|node| node.call()) {
            match &*call.name {
                "Title" if self.out.title.is_empty() => self.out.title = self.title(call)?,
                "Table" => self.add_table(call)?,
                "Chart" => self.add_chart(call)?,
                _ => {}
            }
        }
        Ok(self.out)
    }

    fn name_cards(&mut self, shown: &[N]) -> Read<()> {
        let calls = shown.iter().filter_map(|node| node.call());
        for card in calls.filter(|call| &*call.name == "Card") {
            let title = self.title(card)?;
            if !title.is_empty() && !self.out.only_in_view.contains(&title) {
                self.out.only_in_view.push(title);
            }
        }
        Ok(())
    }

    fn value(&self, node: &N) -> Read<Option<Constant>> {
        constant(node, Some(&self.program.statements), self.budget)
    }

    /// What a name, or a field of a written value, stands for.
    fn settled(&self, node: &N) -> Read<N> {
        settled(&self.program.statements, self.budget, node)
    }

    /// The parts the entry draws, in order. Of a condition only the branch a
    /// written test picks, and none where the trader or a read decides.
    fn shown(&self) -> Read<Vec<N>> {
        let mut seen: HashSet<Text> = HashSet::new();
        let mut shown = Vec::new();
        let mut pending: Vec<N> = self.program.entry_value().cloned().into_iter().collect();
        while let Some(node) = pending.pop() {
            self.budget.visit(&node)?;
            match &*node {
                Node::Ref(name) => {
                    let named = self.program.statements.get(name);
                    let drawn = named.filter(|s| s.kind == Kind::Value);
                    if let Some(statement) = drawn.filter(|_| seen.insert(name.clone())) {
                        pending.push(statement.value.clone());
                    }
                }
                Node::Ternary {
                    condition,
                    then,
                    otherwise,
                } => {
                    let picked = self.value(condition)?;
                    let picked = picked.map(|test| if test.is_true() { then } else { otherwise });
                    pending.extend(picked.cloned());
                }
                Node::Binary { op, left, right } if matches!(*op, "&&" | "||") => {
                    let first = self.value(left)?;
                    let picked = first.map(|test| {
                        if test.is_true() == (*op == "&&") {
                            right
                        } else {
                            left
                        }
                    });
                    pending.extend(picked.cloned());
                }
                Node::Member { .. } | Node::Index { .. } => {
                    let found = self.settled(&node)?;
                    let known = !matches!(&*found, Node::Member { .. } | Node::Index { .. });
                    pending.extend(known.then_some(found));
                }
                // A loop that is left here draws an unknown number of times.
                Node::Call(call) if !call.is_component() => {}
                part => {
                    pending.extend(children(part).into_iter().rev().cloned());
                    if part.call().is_some() {
                        shown.push(node.clone());
                    }
                }
            }
        }
        Ok(shown)
    }

    /// The text a part is given first, when it is written out.
    fn title(&self, call: &Call) -> Read<String> {
        let Some(text) = call.args.first() else {
            return Ok(String::new());
        };
        let text = self.value(&self.settled(text)?)?;
        Ok(text.as_ref().and_then(Constant::text).unwrap_or("").into())
    }

    fn add_table(&mut self, call: &Call) -> Read<()> {
        let [columns, rows, ..] = call.args.as_slice() else {
            return Ok(());
        };
        let Some(Constant::List(columns)) = self.value(columns)? else {
            return Ok(());
        };
        let columns: Option<Vec<&str>> = columns.iter().map(Constant::text).collect();
        let (Some(columns), Some(mut rows)) = (columns, self.rows(rows)?) else {
            return Ok(());
        };
        if rows.is_empty() {
            return Ok(());
        }
        rows.retain(|row| row.len() == columns.len());
        let columns = columns.iter().map(|c| json!({"key": c, "label": c}));
        self.push(columns.collect(), rows, 0);
        Ok(())
    }

    fn push(&mut self, columns: Vec<Value>, rows: Vec<Vec<Value>>, dropped: usize) {
        let mut table = Map::new();
        table.insert("columns".into(), json!(columns));
        table.insert("rows".into(), json!(rows));
        table.insert("dropped".into(), json!(dropped));
        self.out.tables.push(table);
    }

    /// The rows of a `Table`, or `None` when a cell of them is not written
    /// out.
    fn rows(&self, rows: &N) -> Read<Option<Vec<Vec<Value>>>> {
        let rows = self.settled(rows)?;
        let Node::Arr(rows) = &*rows else {
            return Ok(None);
        };
        let mut read = Vec::with_capacity(rows.len());
        for row in rows {
            let row = self.settled(row)?;
            let Node::Arr(cells) = &*row else {
                return Ok(None);
            };
            let mut values = Vec::with_capacity(cells.len());
            for cell in cells {
                let Some(value) = self.cell(cell)? else {
                    return Ok(None);
                };
                values.push(value);
            }
            read.push(values);
        }
        Ok(Some(read))
    }

    /// What a cell shows: a written word or figure, or the one a part such as
    /// a `Badge` is given first.
    fn cell(&self, cell: &N) -> Read<Option<Value>> {
        let mut shown = self.settled(cell)?;
        let drawn = shown.call().filter(|call| call.is_component());
        if let Some(given) = drawn.and_then(|call| call.args.first()) {
            shown = self.settled(given)?;
        }
        Ok(match self.value(&shown)? {
            None | Some(Constant::List(_) | Constant::Object(_)) => None,
            Some(value) => value.to_json(),
        })
    }

    fn add_chart(&mut self, call: &Call) -> Read<()> {
        let argument = |at: usize| match call.args.get(at) {
            Some(node) => self.value(&self.settled(node)?),
            None => Ok(Some(Constant::Null)),
        };
        let all = (argument(1)?, argument(2)?, argument(3)?, argument(7)?);
        let (Some(Constant::List(data)), Some(x), Some(series), Some(labels)) = all else {
            return Ok(());
        };
        let data: Option<Vec<Json>> = data.iter().map(row_of).collect();
        let Some((first, data)) = data.and_then(|data| Some((data.first()?.clone(), data))) else {
            return Ok(());
        };
        let Some(table) = read_table(&Json::Arr(data), &[]) else {
            return Ok(());
        };
        let category = category_of(&first, &x);
        let series = series_of(&first, &category, &series);
        let series: Vec<usize> = series.iter().filter_map(|key| table.index(key)).collect();
        if series.is_empty() {
            return Ok(());
        }
        let labels: Vec<&str> = match &labels {
            Constant::List(labels) => labels.iter().filter_map(Constant::text).collect(),
            _ => Vec::new(),
        };
        let along = table.index(&category);
        let heads = along.map(|at| &table.columns[at]);
        let heads = heads.map(|c| json!({"key": c.key, "label": c.label, "kind": c.kind}));
        let drawn = series.iter().enumerate().map(|(nth, at)| {
            let column = &table.columns[*at];
            let label = labels.get(nth).copied().unwrap_or(&column.label);
            json!({"key": column.key, "label": label})
        });
        let columns = heads.into_iter().chain(drawn).collect();
        let picked: Vec<usize> = along.into_iter().chain(series.iter().copied()).collect();
        let rows = table.rows.iter().map(|row| {
            let cells = picked.iter().filter_map(|at| row.get(*at));
            cells.map(|cell| json!(cell)).collect()
        });
        self.push(columns, rows.collect(), table.dropped);
        Ok(())
    }
}

/// A row of a chart's data, its fields in the order they were written.
fn row_of(row: &Constant) -> Option<Json> {
    let Constant::Object(fields) = row else {
        return None;
    };
    let mut read = Json::Obj(Vec::with_capacity(fields.len()));
    for (name, value) in fields {
        read.set(name, Json::from_value(&value.to_json()?));
    }
    Some(read)
}

fn fields(row: &Json) -> &[(String, Json)] {
    match row {
        Json::Obj(fields) => fields,
        _ => &[],
    }
}

/// The field a chart draws along, as the browser picks it when none is named:
/// the first that is a text.
fn category_of(first: &Json, x: &Constant) -> String {
    if let Some(named) = x.text().filter(|named| !named.is_empty()) {
        return named.into();
    }
    let fields = fields(first);
    let text = fields.iter().find(|(_, v)| matches!(v, Json::Str(_)));
    let picked = text.or(fields.first());
    picked.map(|(name, _)| name.clone()).unwrap_or_default()
}

/// The fields a chart draws, as the browser picks them when none is named:
/// every figure beside the category.
fn series_of(first: &Json, category: &str, series: &Constant) -> Vec<String> {
    if let Constant::List(named) = series {
        if !named.is_empty() {
            let named = named.iter().filter_map(Constant::text);
            return named.filter(|n| !n.is_empty()).map(Into::into).collect();
        }
    }
    let figures = fields(first).iter();
    let figures = figures.filter(|(name, v)| name != category && number(v).is_some());
    figures.map(|(name, _)| name.clone()).collect()
}

#[cfg(test)]
mod tests;
