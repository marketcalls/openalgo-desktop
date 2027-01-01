//! The tree of a program's expressions.
//!
//! Nodes are shared, so a part may be reached by several names and is still
//! one part: where two equal literals have to be told apart, their address
//! does it.

use std::rc::Rc;

pub type N = Rc<Node>;

/// A name, a key or a written text. Shared, so a copy of a node copies none of
/// it.
pub type Text = Rc<str>;

/// A written value.
#[derive(Debug, Clone, PartialEq)]
pub enum Literal {
    Null,
    Flag(bool),
    Number(f64),
    Text(Text),
}

impl Literal {
    pub fn text(&self) -> Option<&Text> {
        match self {
            Literal::Text(text) => Some(text),
            _ => None,
        }
    }
}

/// A component call, or with `at` an `@` function or action call.
#[derive(Debug, Clone, PartialEq)]
pub struct Call {
    pub name: Text,
    pub args: Vec<N>,
    pub at: bool,
}

impl Call {
    /// Whether it draws a part, rather than reading, writing or calculating.
    pub fn is_component(&self) -> bool {
        !self.at && !RESERVED_CALLS.contains(&&*self.name)
    }

    /// The list, the item's name and what is drawn for each item, of an
    /// `@Each`.
    pub fn loop_parts(&self) -> Option<(&N, &Text, &N)> {
        let [list, name, drawn, ..] = self.args.as_slice() else {
            return None;
        };
        if !self.at || &*self.name != "Each" {
            return None;
        }
        let name = match &**name {
            Node::Ref(name) | Node::Lit(Literal::Text(name)) => name,
            _ => return None,
        };
        Some((list, name, drawn))
    }
}

/// Calls of the language itself.
pub const RESERVED_CALLS: [&str; 3] = ["Query", "Mutation", "Action"];

#[derive(Debug, Clone, PartialEq)]
pub enum Node {
    Lit(Literal),
    Arr(Vec<N>),
    Obj(Vec<(Text, N)>),
    Ref(Text),
    /// The name as written, with its `$`.
    State(Text),
    Call(Call),
    Member {
        target: N,
        field: Text,
    },
    Index {
        target: N,
        index: N,
    },
    Unary {
        op: &'static str,
        operand: N,
    },
    Binary {
        op: &'static str,
        left: N,
        right: N,
    },
    Ternary {
        condition: N,
        then: N,
        otherwise: N,
    },
    Assign {
        name: Text,
        value: N,
    },
}

impl Node {
    pub fn null() -> N {
        Rc::new(Node::Lit(Literal::Null))
    }

    pub fn call(&self) -> Option<&Call> {
        match self {
            Node::Call(call) => Some(call),
            _ => None,
        }
    }

    /// The text of a written text, when this is one.
    pub fn text(&self) -> Option<&str> {
        match self {
            Node::Lit(value) => value.text().map(|text| &**text),
            _ => None,
        }
    }

    /// How many nodes are directly under it.
    pub fn width(&self) -> usize {
        match self {
            Node::Lit(_) | Node::Ref(_) | Node::State(_) => 0,
            Node::Arr(items) => items.len(),
            Node::Obj(entries) => entries.len(),
            Node::Call(call) => call.args.len(),
            Node::Member { .. } | Node::Unary { .. } | Node::Assign { .. } => 1,
            Node::Index { .. } | Node::Binary { .. } => 2,
            Node::Ternary { .. } => 3,
        }
    }

    /// The last value written for `key`, when this is an object.
    pub fn entry(&self, key: &str) -> Option<&N> {
        match self {
            Node::Obj(entries) => {
                let found = entries.iter().rev().find(|(name, _)| &**name == key);
                found.map(|(_, value)| value)
            }
            _ => None,
        }
    }
}

/// The address that tells one node from an equal one.
pub fn identity(node: &N) -> usize {
    Rc::as_ptr(node) as usize
}

/// The nodes directly under `node`.
pub fn children(node: &Node) -> Vec<&N> {
    match node {
        Node::Lit(_) | Node::Ref(_) | Node::State(_) => Vec::new(),
        Node::Arr(items) => items.iter().collect(),
        Node::Obj(entries) => entries.iter().map(|(_, value)| value).collect(),
        Node::Call(call) => call.args.iter().collect(),
        Node::Member { target, .. } => vec![target],
        Node::Index { target, index } => vec![target, index],
        Node::Unary { operand, .. } => vec![operand],
        Node::Binary { left, right, .. } => vec![left, right],
        Node::Ternary {
            condition,
            then,
            otherwise,
        } => vec![condition, then, otherwise],
        Node::Assign { value, .. } => vec![value],
    }
}

/// `node` with `change` applied to each node directly under it, or `node`
/// itself when none of them changed.
pub fn rebuilt<E>(node: &N, mut change: impl FnMut(&N) -> Result<N, E>) -> Result<N, E> {
    let before = children(node);
    let mut after = Vec::with_capacity(before.len());
    let mut changed = false;
    for child in before {
        let new = change(child)?;
        changed |= !Rc::ptr_eq(&new, child);
        after.push(new);
    }
    if !changed {
        return Ok(Rc::clone(node));
    }
    Ok(Rc::new(with_children(node, after)))
}

/// A node like `node` over `after`, which holds as many nodes as it had.
fn with_children(node: &Node, after: Vec<N>) -> Node {
    let mut after = after.into_iter();
    let mut next = || after.next().unwrap_or_else(Node::null);
    match node {
        Node::Lit(_) | Node::Ref(_) | Node::State(_) => node.clone(),
        Node::Arr(items) => Node::Arr(items.iter().map(|_| next()).collect()),
        Node::Obj(entries) => {
            let named = entries.iter().map(|(name, _)| (name.clone(), next()));
            Node::Obj(named.collect())
        }
        Node::Call(call) => Node::Call(Call {
            name: call.name.clone(),
            args: call.args.iter().map(|_| next()).collect(),
            at: call.at,
        }),
        Node::Member { field, .. } => Node::Member {
            target: next(),
            field: field.clone(),
        },
        Node::Index { .. } => Node::Index {
            target: next(),
            index: next(),
        },
        Node::Unary { op, .. } => Node::Unary {
            op,
            operand: next(),
        },
        Node::Binary { op, .. } => Node::Binary {
            op,
            left: next(),
            right: next(),
        },
        Node::Ternary { .. } => Node::Ternary {
            condition: next(),
            then: next(),
            otherwise: next(),
        },
        Node::Assign { name, .. } => Node::Assign {
            name: name.clone(),
            value: next(),
        },
    }
}

/// `node` and every node under it, depth first.
pub fn walk(node: &N) -> Walk<'_> {
    Walk { stack: vec![node] }
}

pub struct Walk<'a> {
    stack: Vec<&'a N>,
}

impl<'a> Iterator for Walk<'a> {
    type Item = &'a N;

    fn next(&mut self) -> Option<&'a N> {
        let node = self.stack.pop()?;
        self.stack.extend(children(node).into_iter().rev());
        Some(node)
    }
}

/// Every name `node` reads that no `@Each` around it gives to its items.
pub fn free_names(node: &N) -> Vec<Text> {
    free_names_in(node, &[])
}

/// [`free_names`] of a part inside loops over `bound`.
pub fn free_names_in(node: &N, bound: &[Text]) -> Vec<Text> {
    let mut found = Vec::new();
    collect_free(node, &mut bound.to_vec(), &mut found);
    found
}

fn collect_free(node: &N, bound: &mut Vec<Text>, found: &mut Vec<Text>) {
    match &**node {
        Node::Ref(name) => {
            if !bound.contains(name) {
                found.push(Rc::clone(name));
            }
        }
        Node::Call(call) => match call.loop_parts() {
            Some((list, item, _)) => {
                collect_free(list, bound, found);
                bound.push(Rc::clone(item));
                for arg in call.args.iter().skip(2) {
                    collect_free(arg, bound, found);
                }
                bound.pop();
            }
            None => {
                for arg in &call.args {
                    collect_free(arg, bound, found);
                }
            }
        },
        other => {
            for child in children(other) {
                collect_free(child, bound, found);
            }
        }
    }
}
