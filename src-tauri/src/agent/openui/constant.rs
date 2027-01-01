//! The value of an expression made of written values and operators only.

use super::parse::{Kind, Statements};
use super::tree::{Literal, Node, N};
use std::cmp::Ordering;

/// How long a chain of names, each holding the next, is followed.
pub const LITERAL_CHAIN: usize = 8;

/// Names one expression may read.
const MAX_FOLLOWS: usize = 10_000;

/// A worked out value.
#[derive(Debug, Clone, PartialEq)]
pub enum Constant {
    Null,
    Flag(bool),
    Number(f64),
    Text(String),
    List(Vec<Constant>),
    Object(Vec<(String, Constant)>),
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

    /// The text it is beside another text.
    fn as_text(&self) -> String {
        match self {
            Constant::Null => String::new(),
            Constant::Flag(flag) => flag.to_string(),
            Constant::Number(number) => number.to_string(),
            Constant::Text(text) => text.clone(),
            Constant::List(items) => {
                let items: Vec<String> = items.iter().map(Constant::as_text).collect();
                items.join(",")
            }
            Constant::Object(_) => "[object Object]".to_string(),
        }
    }
}

impl From<&Literal> for Constant {
    fn from(value: &Literal) -> Constant {
        match value {
            Literal::Null => Constant::Null,
            Literal::Flag(flag) => Constant::Flag(*flag),
            Literal::Number(number) => Constant::Number(*number),
            Literal::Text(text) => Constant::Text(text.clone()),
        }
    }
}

/// The value of `node`, or `None` when it reads anything that only the drawn
/// view knows: what the trader picked, a Query, a call, or a name that is
/// missing, part of a circle or past the limits.
///
/// With `statements`, a name reads as the value it is given there.
pub fn constant(node: &N, statements: Option<&Statements>) -> Option<Constant> {
    let mut reader = Reader {
        statements,
        follows: 0,
        path: Vec::new(),
    };
    reader.value(node)
}

struct Reader<'a> {
    statements: Option<&'a Statements>,
    follows: usize,
    path: Vec<String>,
}

impl Reader<'_> {
    fn value(&mut self, node: &N) -> Option<Constant> {
        match &**node {
            Node::Lit(value) => Some(value.into()),
            Node::Ref(name) => self.named(name),
            Node::Arr(items) => {
                let items = items.iter().map(|item| self.value(item));
                Some(Constant::List(items.collect::<Option<_>>()?))
            }
            Node::Obj(entries) => {
                let entries = entries
                    .iter()
                    .map(|(key, value)| Some((key.clone(), self.value(value)?)));
                Some(Constant::Object(entries.collect::<Option<_>>()?))
            }
            Node::Unary { op: "!", operand } => {
                Some(Constant::Flag(!self.value(operand)?.is_true()))
            }
            Node::Unary { operand, .. } => {
                Some(Constant::Number(-self.value(operand)?.as_number()))
            }
            Node::Binary { op, left, right } => {
                let (left, right) = (self.value(left)?, self.value(right)?);
                binary(op, left, right)
            }
            Node::Ternary {
                condition,
                then,
                otherwise,
            } => {
                let chosen = if self.value(condition)?.is_true() {
                    then
                } else {
                    otherwise
                };
                self.value(chosen)
            }
            Node::State(_)
            | Node::Call(_)
            | Node::Member { .. }
            | Node::Index { .. }
            | Node::Assign { .. } => None,
        }
    }

    fn named(&mut self, name: &str) -> Option<Constant> {
        let statement = self.statements?.get(name)?;
        self.follows += 1;
        let is_open = statement.kind == Kind::Value
            && self.path.len() < LITERAL_CHAIN
            && self.follows <= MAX_FOLLOWS
            && !self.path.iter().any(|above| above == name);
        if !is_open {
            return None;
        }
        self.path.push(name.to_string());
        let value = self.value(&statement.value);
        self.path.pop();
        value
    }
}

fn binary(op: &str, left: Constant, right: Constant) -> Option<Constant> {
    let (a, b) = (left.as_number(), right.as_number());
    let order = a.partial_cmp(&b);
    let number = match op {
        "&&" => return Some(if left.is_true() { right } else { left }),
        "||" => return Some(if left.is_true() { left } else { right }),
        "==" => return Some(Constant::Flag(equal(&left, &right))),
        "!=" => return Some(Constant::Flag(!equal(&left, &right))),
        ">" => return Some(Constant::Flag(order == Some(Ordering::Greater))),
        "<" => return Some(Constant::Flag(order == Some(Ordering::Less))),
        ">=" => return Some(Constant::Flag(order.is_some_and(Ordering::is_ge))),
        "<=" => return Some(Constant::Flag(order.is_some_and(Ordering::is_le))),
        "+" if left.text().is_some() || right.text().is_some() => {
            return Some(Constant::Text(left.as_text() + &right.as_text()));
        }
        "+" => a + b,
        "-" => a - b,
        "*" => a * b,
        "/" if b != 0.0 => a / b,
        "%" if b != 0.0 => a % b,
        "/" | "%" => 0.0,
        _ => return None,
    };
    // Too large to work out.
    number.is_finite().then_some(Constant::Number(number))
}

fn equal(left: &Constant, right: &Constant) -> bool {
    match (left, right) {
        (Constant::Flag(_), Constant::Number(_)) | (Constant::Number(_), Constant::Flag(_)) => {
            left.as_number() == right.as_number()
        }
        _ => left == right,
    }
}
