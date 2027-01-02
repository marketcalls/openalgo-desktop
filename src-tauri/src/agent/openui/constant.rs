//! The value of an expression made of written values and operators only.

use super::budget::{number_text, Budget, Joined, TooLarge};
use super::parse::{Kind, Statements};
use super::tree::{Literal, Node, Text, N};
use serde_json::{Map, Number, Value};
use std::cmp::Ordering;
use std::rc::Rc;

/// How long a chain of names, each holding the next, is followed.
pub const LITERAL_CHAIN: usize = 8;

/// A worked out value.
#[derive(Debug, Clone, PartialEq)]
pub enum Constant {
    Null,
    Flag(bool),
    Number(f64),
    Text(Text),
    List(Vec<Constant>),
    Object(Vec<(Text, Constant)>),
}

impl Constant {
    /// Whether it holds no data: null, or lists and objects of nothing but
    /// those.
    pub fn is_empty_shape(&self) -> bool {
        match self {
            Constant::Null => true,
            Constant::List(items) => items.iter().all(Constant::is_empty_shape),
            Constant::Object(entries) => entries.iter().all(|(_, value)| value.is_empty_shape()),
            Constant::Flag(_) | Constant::Number(_) | Constant::Text(_) => false,
        }
    }

    /// The value as the page sends it, a whole number without its point;
    /// `None` for a number that JSON has no form for.
    pub fn to_json(&self) -> Option<Value> {
        // Every whole number up to here is one of its own.
        const WHOLE: f64 = 9_007_199_254_740_991.0;
        Some(match self {
            Constant::Null => Value::Null,
            Constant::Flag(flag) => Value::Bool(*flag),
            Constant::Number(number) if number.fract() == 0.0 && number.abs() <= WHOLE => {
                Value::from(*number as i64)
            }
            Constant::Number(number) => Value::Number(Number::from_f64(*number)?),
            Constant::Text(text) => Value::from(&**text),
            Constant::List(items) => {
                let items: Option<Vec<Value>> = items.iter().map(Constant::to_json).collect();
                Value::Array(items?)
            }
            Constant::Object(entries) => {
                let entries = entries.iter();
                let entries =
                    entries.map(|(name, value)| Some((name.to_string(), value.to_json()?)));
                Value::Object(entries.collect::<Option<Map<String, Value>>>()?)
            }
        })
    }

    pub fn number(&self) -> Option<f64> {
        match self {
            Constant::Number(number) => Some(*number),
            _ => None,
        }
    }

    pub fn text(&self) -> Option<&str> {
        match self {
            Constant::Text(text) => Some(text),
            _ => None,
        }
    }

    /// Whether the language counts it as true where it tests one.
    pub fn is_true(&self) -> bool {
        match self {
            Constant::Null => false,
            Constant::Flag(flag) => *flag,
            Constant::Number(number) => *number != 0.0 && !number.is_nan(),
            Constant::Text(text) => !text.is_empty(),
            Constant::List(_) | Constant::Object(_) => true,
        }
    }

    /// What the field `name` of it reads as: of a list, that field of every
    /// item, null where an item has none.
    fn field(&self, name: &str) -> Option<Constant> {
        match self {
            Constant::Object(entries) => {
                let found = entries.iter().rev().find(|(key, _)| &**key == name);
                found.map(|(_, value)| value.clone())
            }
            Constant::List(items) if name == "length" => Some(Constant::Number(items.len() as f64)),
            Constant::List(items) => {
                let fields = items.iter().map(|item| match item {
                    Constant::Object(_) => Some(item.field(name).unwrap_or(Constant::Null)),
                    _ => None,
                });
                fields.collect::<Option<Vec<_>>>().map(Constant::List)
            }
            _ => None,
        }
    }

    /// The entry `key` names of it.
    fn at(&self, key: &Constant) -> Option<Constant> {
        match (self, key) {
            (Constant::Object(_), Constant::Text(name)) => self.field(name),
            (Constant::Object(_), Constant::Number(number)) => self.field(&number_text(*number)),
            (Constant::List(items), _) => {
                let at = key.as_number();
                let is_place = at >= 0.0 && at.fract() == 0.0;
                is_place.then(|| items.get(at as usize).cloned()).flatten()
            }
            _ => None,
        }
    }

    /// The number it counts as in a sum.
    fn as_number(&self) -> f64 {
        match self {
            Constant::Flag(flag) => f64::from(u8::from(*flag)),
            Constant::Number(number) => *number,
            Constant::Text(text) => match text.trim().parse::<f64>() {
                Ok(number) if number.is_finite() => number,
                _ => 0.0,
            },
            Constant::Null | Constant::List(_) | Constant::Object(_) => 0.0,
        }
    }

    /// Add the text it is beside another text.
    fn join(&self, text: &mut Joined<'_>) -> Result<(), TooLarge> {
        match self {
            Constant::Null => Ok(()),
            Constant::Flag(flag) => text.push(if *flag { "true" } else { "false" }),
            Constant::Number(number) => text.push(&number_text(*number)),
            Constant::Text(own) => text.push(own),
            Constant::List(items) => {
                for (at, item) in items.iter().enumerate() {
                    if at > 0 {
                        text.push(",")?;
                    }
                    item.join(text)?;
                }
                Ok(())
            }
            Constant::Object(_) => text.push("[object Object]"),
        }
    }
}

impl From<&Literal> for Constant {
    fn from(value: &Literal) -> Constant {
        match value {
            Literal::Null => Constant::Null,
            Literal::Flag(flag) => Constant::Flag(*flag),
            Literal::Number(number) => Constant::Number(*number),
            Literal::Text(text) => Constant::Text(Rc::clone(text)),
        }
    }
}

type Answer = Result<Option<Constant>, TooLarge>;

/// The value of `node`, or `None` when it reads anything that only the drawn
/// view knows: what the trader picked, a Query, a call, or a name that is
/// missing, part of a circle or past the limits.
///
/// With `statements`, a name reads as the value it is given there.
pub fn constant(node: &N, statements: Option<&Statements>, budget: &Budget) -> Answer {
    Reader::new(statements, budget).value(node, Want::Whole)
}

/// [`constant`], which also reads a field or an entry of a written value, as
/// the language does: a field of a list is that field of every item.
pub fn with_fields(node: &N, statements: &Statements, budget: &Budget) -> Answer {
    let mut reader = Reader::new(Some(statements), budget);
    reader.fields = true;
    reader.value(node, Want::Whole)
}

/// [`constant`] where only a word, a number or a yes or no is taken: a list
/// or an object is told from those and comes back without what it holds.
pub fn scalar(node: &N, statements: Option<&Statements>, budget: &Budget) -> Answer {
    Reader::new(statements, budget).value(node, Want::Scalar)
}

/// What a value is read for.
#[derive(Clone, Copy, PartialEq)]
enum Want {
    Whole,
    Scalar,
}

struct Reader<'a> {
    statements: Option<&'a Statements>,
    budget: &'a Budget,
    /// Whether a field or an entry of a written value is read too.
    fields: bool,
    path: Vec<Text>,
}

impl<'a> Reader<'a> {
    fn new(statements: Option<&'a Statements>, budget: &'a Budget) -> Reader<'a> {
        Reader {
            statements,
            budget,
            fields: false,
            path: Vec::new(),
        }
    }

    fn value(&mut self, node: &N, want: Want) -> Answer {
        self.budget.visit(node)?;
        Ok(match &**node {
            Node::Lit(value) => Some(value.into()),
            Node::Ref(name) => self.named(name, want)?,
            Node::Arr(_) if want == Want::Scalar => Some(Constant::List(Vec::new())),
            Node::Obj(_) if want == Want::Scalar => Some(Constant::Object(Vec::new())),
            Node::Arr(items) => self.list(items)?,
            Node::Obj(entries) => self.object(entries)?,
            Node::Unary { op, operand } => {
                let operand = self.value(operand, Want::Scalar)?;
                operand.map(|operand| match *op {
                    "!" => Constant::Flag(!operand.is_true()),
                    _ => Constant::Number(-operand.as_number()),
                })
            }
            Node::Binary { op, left, right } => {
                // Only these show or compare what a list holds.
                let want = match *op {
                    "+" | "==" | "!=" => Want::Whole,
                    "&&" | "||" => want,
                    _ => Want::Scalar,
                };
                match (self.value(left, want)?, self.value(right, want)?) {
                    (Some(left), Some(right)) => self.binary(op, left, right)?,
                    _ => None,
                }
            }
            Node::Ternary {
                condition,
                then,
                otherwise,
            } => match self.value(condition, Want::Scalar)? {
                Some(condition) if condition.is_true() => self.value(then, want)?,
                Some(_) => self.value(otherwise, want)?,
                None => None,
            },
            Node::Member { target, field } if self.fields => {
                let holder = self.value(target, Want::Whole)?;
                holder.and_then(|holder| holder.field(field))
            }
            Node::Index { target, index } if self.fields => {
                let holder = self.value(target, Want::Whole)?;
                let key = self.value(index, Want::Scalar)?;
                holder.zip(key).and_then(|(holder, key)| holder.at(&key))
            }
            Node::State(_)
            | Node::Call(_)
            | Node::Member { .. }
            | Node::Index { .. }
            | Node::Assign { .. } => None,
        })
    }

    fn list(&mut self, items: &[N]) -> Answer {
        self.budget.spend(items.len())?;
        let mut values = Vec::with_capacity(items.len());
        for item in items {
            let Some(value) = self.value(item, Want::Whole)? else {
                return Ok(None);
            };
            values.push(value);
        }
        Ok(Some(Constant::List(values)))
    }

    fn object(&mut self, entries: &[(Text, N)]) -> Answer {
        self.budget.spend(entries.len())?;
        let mut values = Vec::with_capacity(entries.len());
        for (key, entry) in entries {
            let Some(value) = self.value(entry, Want::Whole)? else {
                return Ok(None);
            };
            values.push((Rc::clone(key), value));
        }
        Ok(Some(Constant::Object(values)))
    }

    fn named(&mut self, name: &Text, want: Want) -> Answer {
        let Some(statement) = self.statements.and_then(|all| all.get(name)) else {
            return Ok(None);
        };
        let is_open = statement.kind == Kind::Value
            && self.path.len() < LITERAL_CHAIN
            && !self.path.contains(name);
        if !is_open {
            return Ok(None);
        }
        self.path.push(Rc::clone(name));
        let value = self.value(&statement.value, want)?;
        self.path.pop();
        Ok(value)
    }

    fn binary(&self, op: &str, left: Constant, right: Constant) -> Answer {
        let (a, b) = (left.as_number(), right.as_number());
        let order = a.partial_cmp(&b);
        let number = match op {
            "&&" => return Ok(Some(if left.is_true() { right } else { left })),
            "||" => return Ok(Some(if left.is_true() { left } else { right })),
            "==" => return Ok(Some(Constant::Flag(equal(&left, &right)))),
            "!=" => return Ok(Some(Constant::Flag(!equal(&left, &right)))),
            ">" => return Ok(Some(Constant::Flag(order == Some(Ordering::Greater)))),
            "<" => return Ok(Some(Constant::Flag(order == Some(Ordering::Less)))),
            ">=" => return Ok(Some(Constant::Flag(order.is_some_and(Ordering::is_ge)))),
            "<=" => return Ok(Some(Constant::Flag(order.is_some_and(Ordering::is_le)))),
            "+" if left.text().is_some() || right.text().is_some() => {
                let mut text = Joined::new(self.budget);
                left.join(&mut text)?;
                right.join(&mut text)?;
                return Ok(Some(Constant::Text(text.finish())));
            }
            "+" => a + b,
            "-" => a - b,
            "*" => a * b,
            "/" if b != 0.0 => a / b,
            "%" if b != 0.0 => a % b,
            "/" | "%" => 0.0,
            _ => return Ok(None),
        };
        // Too large to work out.
        Ok(number.is_finite().then_some(Constant::Number(number)))
    }
}

fn equal(left: &Constant, right: &Constant) -> bool {
    match (left, right) {
        (Constant::Flag(_), Constant::Number(_)) | (Constant::Number(_), Constant::Flag(_)) => {
            left.as_number() == right.as_number()
        }
        _ => left == right,
    }
}
