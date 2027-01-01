//! One statement's expression, from its words.
//!
//! Every node knows how many levels it spans as it is made, so an expression
//! nested or chained deeper than [`MAX_DEPTH`] stops being read at once: no
//! tree this module returns is deeper, and walking or dropping one cannot use
//! up the stack.

use super::lex::Token;
use super::tree::{Call, Literal, Node, Text, N};
use std::rc::Rc;

/// How deep one expression may nest. A view several cards deep uses a few
/// dozen levels at most.
pub const MAX_DEPTH: usize = 64;

/// Why an expression was not read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Unread {
    /// The words are not an expression.
    Invalid,
    TooDeep,
}

/// A node, and the levels it spans.
type Read = Result<(N, usize), Unread>;

/// The operators of each precedence, loosest first.
const LEVELS: [&[&str]; 6] = [
    &["||"],
    &["&&"],
    &["==", "!="],
    &[">", "<", ">=", "<="],
    &["+", "-"],
    &["*", "/", "%"],
];

/// The expression `words` hold.
pub fn expression(words: &[Token]) -> Result<N, Unread> {
    let mut reader = Reader {
        words,
        at: 0,
        level: 0,
    };
    reader.expression().map(|(node, _)| node)
}

fn made(node: Node, deepest: usize) -> Read {
    if deepest >= MAX_DEPTH {
        return Err(Unread::TooDeep);
    }
    Ok((Rc::new(node), deepest + 1))
}

struct Reader<'t> {
    words: &'t [Token],
    at: usize,
    level: usize,
}

impl<'t> Reader<'t> {
    /// `read` one level deeper.
    fn nested(&mut self, read: impl FnOnce(&mut Self) -> Read) -> Read {
        if self.level >= MAX_DEPTH {
            return Err(Unread::TooDeep);
        }
        self.level += 1;
        let node = read(self);
        self.level -= 1;
        node
    }

    fn peek(&self) -> Option<&'t Token> {
        self.words.get(self.at)
    }

    fn take(&mut self) -> Option<&'t Token> {
        let word = self.peek()?;
        self.at += 1;
        Some(word)
    }

    /// Take `op` when it is next.
    fn took(&mut self, op: &str) -> bool {
        let is_next = self.peek().is_some_and(|word| word.is(op));
        self.at += usize::from(is_next);
        is_next
    }

    /// Take the `op` that closes a part, or the end of the words.
    fn close(&mut self, op: &str) -> Result<(), Unread> {
        if self.took(op) || self.peek().is_none() {
            return Ok(());
        }
        Err(Unread::Invalid)
    }

    fn expression(&mut self) -> Read {
        self.nested(Self::assigned)
    }

    fn assigned(&mut self) -> Read {
        if let [Token::State(name), equals, ..] = self.words.get(self.at..).unwrap_or_default() {
            if equals.is("=") {
                self.at += 2;
                let (value, depth) = self.expression()?;
                let name = name.as_str().into();
                return made(Node::Assign { name, value }, depth);
            }
        }
        self.choice()
    }

    fn choice(&mut self) -> Read {
        let (condition, first) = self.binary(0)?;
        if !self.took("?") {
            return Ok((condition, first));
        }
        let (then, second) = self.nested(Self::choice)?;
        self.close(":")?;
        let (otherwise, third) = match self.peek() {
            Some(_) => self.nested(Self::choice)?,
            None => (Node::null(), 1),
        };
        let choice = Node::Ternary {
            condition,
            then,
            otherwise,
        };
        made(choice, first.max(second).max(third))
    }

    fn operator(&self) -> Option<(usize, &'static str)> {
        let Some(Token::Op(op)) = self.peek() else {
            return None;
        };
        let level = LEVELS.iter().position(|ops| ops.contains(op))?;
        Some((level, *op))
    }

    /// Operators of precedence `lowest` or tighter, left to right.
    fn binary(&mut self, lowest: usize) -> Read {
        let (mut left, mut depth) = self.unary()?;
        while let Some((level, op)) = self.operator().filter(|(level, _)| *level >= lowest) {
            self.at += 1;
            let (right, under) = self.nested(|reader| reader.binary(level + 1))?;
            (left, depth) = made(Node::Binary { op, left, right }, depth.max(under))?;
        }
        Ok((left, depth))
    }

    fn unary(&mut self) -> Read {
        for op in ["!", "-"] {
            if self.took(op) {
                let (operand, depth) = self.nested(Self::unary)?;
                return made(Node::Unary { op, operand }, depth);
            }
        }
        self.postfix()
    }

    fn postfix(&mut self) -> Read {
        let (mut target, mut depth) = self.primary()?;
        loop {
            if self.took(".") {
                let Some(field) = self.key() else {
                    return Ok((target, depth));
                };
                (target, depth) = made(Node::Member { target, field }, depth)?;
            } else if self.took("[") {
                let (index, under) = self.expression()?;
                self.close("]")?;
                (target, depth) = made(Node::Index { target, index }, depth.max(under))?;
            } else {
                return Ok((target, depth));
            }
        }
    }

    /// The name of a field.
    fn key(&mut self) -> Option<Text> {
        Some(match self.take()? {
            Token::Name(name) | Token::State(name) => name.as_str().into(),
            Token::Value(Literal::Text(text), _) => text.clone(),
            Token::Value(_, written) => written.as_str().into(),
            Token::Op(_) | Token::Function(_) | Token::Newline => "?".into(),
        })
    }

    /// The arguments or items up to `closer`, and the levels of the deepest.
    fn listed(&mut self, closer: &str) -> Result<(Vec<N>, usize), Unread> {
        let (mut items, mut deepest) = (Vec::new(), 0);
        while let Some(word) = self.peek().filter(|word| !word.is(closer)) {
            if word.is(",") {
                self.at += 1;
                continue;
            }
            let (item, depth) = self.expression()?;
            items.push(item);
            deepest = deepest.max(depth);
        }
        self.close(closer)?;
        Ok((items, deepest))
    }

    fn call(&mut self, name: &str, at: bool) -> Read {
        let (args, deepest) = if self.took("(") {
            self.listed(")")?
        } else {
            (Vec::new(), 0)
        };
        let name = name.into();
        made(Node::Call(Call { name, args, at }), deepest)
    }

    fn primary(&mut self) -> Read {
        match self.take().ok_or(Unread::Invalid)? {
            Token::Value(value, _) => made(Node::Lit(value.clone()), 0),
            Token::State(name) => made(Node::State(format!("${name}").into()), 0),
            Token::Function(name) => self.call(name, true),
            Token::Name(name) => {
                let is_component = name.starts_with(|first: char| first.is_ascii_uppercase());
                if is_component && self.peek().is_some_and(|word| word.is("(")) {
                    return self.call(name, false);
                }
                made(Node::Ref(name.as_str().into()), 0)
            }
            Token::Op("(") => {
                let inner = self.expression()?;
                self.close(")")?;
                Ok(inner)
            }
            Token::Op("[") => {
                let (items, deepest) = self.listed("]")?;
                made(Node::Arr(items), deepest)
            }
            Token::Op("{") => self.object(),
            Token::Op(_) | Token::Newline => Err(Unread::Invalid),
        }
    }

    fn object(&mut self) -> Read {
        let (mut entries, mut deepest) = (Vec::new(), 0);
        while let Some(word) = self.peek().filter(|word| !word.is("}")) {
            if word.is(",") {
                self.at += 1;
                continue;
            }
            let Some(key) = self.key() else {
                break;
            };
            self.close(":")?;
            if self.peek().is_none_or(|word| word.is("}")) {
                entries.push((key, Node::null()));
                break;
            }
            let (value, depth) = self.expression()?;
            entries.push((key, value));
            deepest = deepest.max(depth);
        }
        self.close("}")?;
        made(Node::Obj(entries), deepest)
    }
}
