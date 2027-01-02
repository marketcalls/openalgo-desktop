//! What reading one program may cost, paid from one budget.
//!
//! A program of a few lines can stand for millions of parts or letters, since
//! a name stands for its whole value wherever it is read. So every node and
//! every piece of text a check makes out of a program is paid for here
//! before it is made, by every step of the check alike, and a program that
//! spends it all is refused. The texts of the program itself are shared,
//! never copied.

use super::tree::{Node, Text};
use crate::agent::settings::pyrepr::py_float;
use crate::agent::tools::openui::MAX_MARKUP_CHARS;
use std::cell::Cell;
use std::rc::Rc;

/// Nodes one check may read or make. A view of the longest markup needs a
/// tenth of this; a list reused by hundreds of parts would multiply without
/// end.
const MAX_STEPS: usize = 600_000;

/// Bytes of text one check may read or make.
const MAX_TEXT: usize = 200 * MAX_MARKUP_CHARS;

/// How many calls of one another a check may be inside, so a program built
/// for it cannot use up the stack.
const MAX_LEVELS: usize = 150;

/// The program reuses its lists, names and texts more than one check may
/// follow.
#[derive(Debug, PartialEq, Eq)]
pub struct TooLarge;

/// What is left to one check.
pub struct Budget {
    steps: Cell<usize>,
    text: Cell<usize>,
    level: Cell<usize>,
}

impl Default for Budget {
    fn default() -> Budget {
        Budget {
            steps: Cell::new(MAX_STEPS),
            text: Cell::new(MAX_TEXT),
            level: Cell::new(0),
        }
    }
}

fn pay(left: &Cell<usize>, cost: usize) -> Result<(), TooLarge> {
    left.set(left.get().checked_sub(cost).ok_or(TooLarge)?);
    Ok(())
}

impl Budget {
    pub fn spend(&self, steps: usize) -> Result<(), TooLarge> {
        pay(&self.steps, steps)
    }

    pub fn text(&self, bytes: usize) -> Result<(), TooLarge> {
        pay(&self.text, bytes)
    }

    /// One node, and the text it holds itself.
    pub fn visit(&self, node: &Node) -> Result<(), TooLarge> {
        self.spend(1)?;
        self.text(match node {
            Node::Lit(value) => value.text().map_or(0, |text| text.len()),
            Node::Ref(text) | Node::State(text) => text.len(),
            Node::Member { field, .. } => field.len(),
            // One more for each, so reading many empty keys is paid for too.
            Node::Obj(entries) => entries.iter().map(|(key, _)| key.len() + 1).sum(),
            _ => 0,
        })
    }

    /// Go one call deeper, for one step. [`Budget::leave`] comes back.
    pub fn enter(&self) -> Result<(), TooLarge> {
        self.spend(1)?;
        if self.level.get() >= MAX_LEVELS {
            return Err(TooLarge);
        }
        self.level.set(self.level.get() + 1);
        Ok(())
    }

    pub fn leave(&self) {
        self.level.set(self.level.get().saturating_sub(1));
    }
}

/// One text put together from pieces of a program. Each piece is paid for
/// before it is added, and no text grows past the longest program.
pub struct Joined<'a> {
    budget: &'a Budget,
    text: String,
    chars: usize,
}

impl<'a> Joined<'a> {
    pub fn new(budget: &'a Budget) -> Joined<'a> {
        Joined {
            budget,
            text: String::new(),
            chars: 0,
        }
    }

    pub fn push(&mut self, piece: &str) -> Result<(), TooLarge> {
        self.budget.text(piece.len())?;
        self.chars += piece.chars().count();
        if self.chars > MAX_MARKUP_CHARS {
            return Err(TooLarge);
        }
        self.text.push_str(piece);
        Ok(())
    }

    pub fn into_string(self) -> String {
        self.text
    }

    pub fn finish(self) -> Text {
        Rc::from(self.text)
    }
}

/// A number as text, two dozen characters at most: written out in full, a
/// very large or small one would be hundreds of digits.
pub fn number_text(number: f64) -> String {
    let size = number.abs();
    if size == 0.0 || (1e-6..1e21).contains(&size) {
        return number.to_string();
    }
    py_float(number)
}
