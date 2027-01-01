//! A whole program, and what the language's program model says about it: its
//! entry, the names nothing defines, and the parts the entry cannot reach.

use super::budget::{Budget, TooLarge};
use super::lex::{prepare, tokens, Token};
use super::library::Library;
use super::reader::{expression, Unread, MAX_DEPTH};
use super::tree::{free_names, walk, Call, Node, Text, N};
use indexmap::{IndexMap, IndexSet};
use std::collections::HashSet;
use std::rc::Rc;

/// Statements the walk over a program's names may visit, as the web counts
/// them. A name is visited once for each path that reaches it, so names
/// shared by many multiply; what each visit reads is paid for besides.
const MAX_FOLLOWS: usize = 10_000;

/// The language's own functions.
pub const BUILTIN_FUNCTIONS: [&str; 14] = [
    "Count", "First", "Last", "Sum", "Avg", "Min", "Max", "Filter", "Sort", "Round", "Abs",
    "Floor", "Ceil", "Each",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Query,
    Mutation,
    /// `$name`, what the trader picks.
    State,
    Value,
}

#[derive(Debug, Clone)]
pub struct Statement {
    pub value: N,
    pub kind: Kind,
}

/// By name, in order, the later of two definitions winning.
pub type Statements = IndexMap<Text, Statement>;

/// What is wrong with a program as a whole.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Fault {
    ParseFailed,
    /// Nested, or names chained, past the limits. It is read no further.
    TooDeep,
    /// It reuses its names in more places than are followed.
    TooLarge,
    NoRoot,
}

#[derive(Debug, Default)]
pub struct Program {
    pub statements: Statements,
    pub entry: Option<Text>,
    /// Names read but never defined, and names that close a circle.
    pub unresolved: IndexSet<Text>,
    /// Values the entry cannot reach.
    pub orphans: Vec<Text>,
    pub faults: Vec<Fault>,
}

impl Program {
    /// Every call, with the statement it is in.
    pub fn calls(&self) -> impl Iterator<Item = (&str, &N, &Call)> {
        self.statements.iter().flat_map(|(name, statement)| {
            let calls = walk(&statement.value).filter_map(|node| Some((node, node.call()?)));
            calls.map(move |(node, call)| (&**name, node, call))
        })
    }

    pub fn has(&self, fault: Fault) -> bool {
        self.faults.contains(&fault)
    }

    /// The expression the entry stands for.
    pub fn entry_value(&self) -> Option<&N> {
        let entry = self.statements.get(self.entry.as_ref()?)?;
        Some(&entry.value)
    }
}

/// Read a whole program, for the library a view of it is drawn with.
pub fn parse(text: &str, library: &Library, budget: &Budget) -> Program {
    let mut program = Program::default();
    let source = prepare(text);
    for words in split_statements(tokens(&source)) {
        match statement(&words) {
            Ok(Some((name, statement))) => {
                program.statements.shift_remove(&name);
                program.statements.insert(name, statement);
            }
            Ok(None) => {}
            Err(Stopped(fault)) => {
                program.faults.push(fault);
                return program;
            }
        }
    }
    if program.statements.is_empty() {
        program.faults.push(Fault::ParseFailed);
        return program;
    }
    let named_root = program.statements.contains_key("root");
    program.entry = if named_root {
        Some("root".into())
    } else {
        first_call_of(&program, &library.root)
    };
    if let Err(Stopped(fault)) = model(&mut program, named_root, budget) {
        program.faults.push(fault);
    }
    program
}

/// The words of each statement. One ends at a new line outside brackets and
/// choices.
fn split_statements(words: Vec<Token>) -> Vec<Vec<Token>> {
    let question_follows = question_follows(&words);
    let mut groups = Vec::new();
    let mut current: Vec<Token> = Vec::new();
    let (mut depth, mut open_choices) = (0_usize, 0_usize);
    for (word, question_follows) in words.into_iter().zip(question_follows) {
        match &word {
            Token::Newline => {
                let ends_choice = |last: &Token| last.is("?") || last.is(":");
                let goes_on = depth > 0
                    || open_choices > 0
                    || question_follows
                    || current.last().is_some_and(ends_choice);
                if !goes_on && !current.is_empty() {
                    groups.push(std::mem::take(&mut current));
                }
                continue;
            }
            Token::Op("(" | "[" | "{") => depth += 1,
            Token::Op(")" | "]" | "}") => depth = depth.saturating_sub(1),
            Token::Op("?") if depth == 0 => open_choices += 1,
            Token::Op(":") if depth == 0 => open_choices = open_choices.saturating_sub(1),
            _ => {}
        }
        current.push(word);
    }
    if !current.is_empty() {
        groups.push(current);
    }
    groups
}

/// For each word, whether the next one that is not a new line is a `?`.
fn question_follows(words: &[Token]) -> Vec<bool> {
    let mut follows = Vec::with_capacity(words.len());
    let mut next = false;
    for word in words.iter().rev() {
        follows.push(next);
        if *word != Token::Newline {
            next = word.is("?");
        }
    }
    follows.reverse();
    follows
}

/// Why the rest of a program is not read.
struct Stopped(Fault);

impl From<TooLarge> for Stopped {
    fn from(_: TooLarge) -> Stopped {
        Stopped(Fault::TooLarge)
    }
}

/// One statement, or `None` when the words are not one.
fn statement(words: &[Token]) -> Result<Option<(Text, Statement)>, Stopped> {
    let (name, rest): (Text, _) = match words {
        [Token::Name(name), equals, rest @ ..] if equals.is("=") => (name.as_str().into(), rest),
        [Token::State(name), equals, rest @ ..] if equals.is("=") => {
            (format!("${name}").into(), rest)
        }
        _ => return Ok(None),
    };
    if rest.is_empty() {
        return Ok(None);
    }
    match expression(rest) {
        Ok(value) => {
            let kind = kind_of(&name, &value);
            Ok(Some((name, Statement { value, kind })))
        }
        Err(Unread::Invalid) => Ok(None),
        Err(Unread::TooDeep) => Err(Stopped(Fault::TooDeep)),
    }
}

fn kind_of(name: &str, value: &Node) -> Kind {
    match value.call().filter(|call| !call.at).map(|c| &*c.name) {
        Some("Query") => Kind::Query,
        Some("Mutation") => Kind::Mutation,
        _ if name.starts_with('$') => Kind::State,
        _ => Kind::Value,
    }
}

/// The first value that is a call of the library's root component.
fn first_call_of(program: &Program, root: &str) -> Option<Text> {
    let is_root = |statement: &Statement| {
        let call = statement.value.call();
        statement.kind == Kind::Value && call.is_some_and(|call| !call.at && &*call.name == root)
    };
    let mut found = program.statements.iter();
    let (name, _) = found.find(|(_, statement)| is_root(statement))?;
    Some(Rc::clone(name))
}

/// What following the names found.
#[derive(Default)]
struct Walked {
    unresolved: IndexSet<Text>,
    reached: HashSet<Text>,
    follows: usize,
}

/// Fill in the entry's fault, the names nothing defines and the orphans.
fn model(program: &mut Program, named_root: bool, budget: &Budget) -> Result<(), Stopped> {
    let mut walked = Walked::default();
    let statements = &program.statements;
    let mut has_root = false;
    if let (Some(name), Some(value)) = (&program.entry, program.entry_value()) {
        let mut path = vec![Rc::clone(name)];
        follow(statements, value, &mut path, &mut walked, budget)?;
        has_root = named_root && draws_something(statements, value);
    }
    for (name, statement) in statements {
        if statement.kind != Kind::Value {
            let mut path = vec![Rc::clone(name)];
            follow(statements, &statement.value, &mut path, &mut walked, budget)?;
        }
    }
    let unreached = statements.iter().filter(|(name, statement)| {
        let is_entry = program.entry.as_ref() == Some(*name);
        statement.kind == Kind::Value && !is_entry && !walked.reached.contains(*name)
    });
    program.orphans = match program.entry {
        Some(_) => unreached.map(|(name, _)| Rc::clone(name)).collect(),
        None => Vec::new(),
    };
    program.unresolved = walked.unresolved;
    if !has_root {
        program.faults.push(Fault::NoRoot);
    }
    Ok(())
}

/// Follow every name `start` reads, through the statements it names. `path`
/// is how it was reached, so it is never longer than [`MAX_DEPTH`].
///
/// Every path to a statement pays for the whole of it, as the browser draws
/// it once for each.
fn follow(
    statements: &Statements,
    start: &N,
    path: &mut Vec<Text>,
    walked: &mut Walked,
    budget: &Budget,
) -> Result<(), Stopped> {
    if path.len() > MAX_DEPTH {
        return Err(Stopped(Fault::TooDeep));
    }
    for part in walk(start) {
        budget.visit(part)?;
    }
    for name in free_names(start) {
        let Some(statement) = statements.get(&name).filter(|_| !path.contains(&name)) else {
            walked.unresolved.insert(name);
            continue;
        };
        walked.follows += 1;
        if walked.follows > MAX_FOLLOWS {
            return Err(Stopped(Fault::TooDeep));
        }
        walked.reached.insert(Rc::clone(&name));
        path.push(name);
        follow(statements, &statement.value, path, walked, budget)?;
        path.pop();
    }
    Ok(())
}

/// Whether `node` reaches a component, through the names it reads.
fn draws_something(statements: &Statements, node: &N) -> bool {
    let mut seen: HashSet<&str> = HashSet::new();
    let mut pending = vec![node];
    while let Some(node) = pending.pop() {
        for part in walk(node) {
            match &**part {
                Node::Call(call) if call.is_component() => return true,
                Node::Ref(name) => {
                    if let Some(statement) = statements.get(name) {
                        if seen.insert(name) {
                            pending.push(&statement.value);
                        }
                    }
                }
                _ => {}
            }
        }
    }
    false
}

/// Whether a Query or a Mutation is written inside another expression.
pub fn holds_inline_query(program: &Program) -> bool {
    let is_reserved = |node: &N| {
        let call = node.call();
        call.is_some_and(|c| !c.at && matches!(&*c.name, "Query" | "Mutation"))
    };
    let mut statements = program.statements.values();
    statements.any(|statement| {
        walk(&statement.value).any(|node| match &**node {
            Node::Call(call) if call.is_component() => call.args.iter().any(is_reserved),
            Node::Arr(items) => items.iter().any(is_reserved),
            _ => false,
        })
    })
}
