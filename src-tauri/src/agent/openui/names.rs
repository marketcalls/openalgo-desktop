//! What the names of a program stand for, followed without drawing it.
//!
//! A name stands for its statement, a field or an index for an entry of a
//! written value, and the variable of an `@Each` for one item of its list:
//! [`without_loops`] replaces a loop over a written list by what it draws for
//! each item, so a check sees the same parts with and without a loop.

use super::budget::{number_text, Budget, TooLarge};
use super::constant::LITERAL_CHAIN;
use super::parse::{Kind, Program, Statement, Statements};
use super::tree::{free_names_in, rebuilt, walk, Call, Literal, Node, Text, N};
use indexmap::IndexSet;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::rc::Rc;

/// How many fields and indexes into one value are followed.
pub const MAX_PATH: usize = 32;

/// The most nodes the loops of one program are written out to.
const MAX_WRITTEN_OUT: usize = 30_000;

/// The entry a written index names, or `None` when only the drawn view knows
/// it.
pub fn index_key(index: &Node) -> Option<Text> {
    match index {
        Node::Lit(Literal::Text(text)) => Some(Rc::clone(text)),
        Node::Lit(Literal::Number(number)) => Some(number_text(*number).into()),
        _ => None,
    }
}

/// The expression a name stands for, or `node` itself.
pub fn resolved(statements: &Statements, node: &N) -> N {
    let mut node = node;
    for _ in 0..LITERAL_CHAIN {
        let Node::Ref(name) = &**node else {
            break;
        };
        let Some(statement) = statements.get(name) else {
            break;
        };
        node = &statement.value;
    }
    Rc::clone(node)
}

/// The expression a name, or a field or an index of a written value, stands
/// for: `node` itself when only the drawn view knows it.
pub fn settled(statements: &Statements, budget: &Budget, node: &N) -> Result<N, TooLarge> {
    settled_at(statements, budget, node, 0)
}

fn settled_at(
    statements: &Statements,
    budget: &Budget,
    node: &N,
    depth: usize,
) -> Result<N, TooLarge> {
    let node = resolved(statements, node);
    budget.visit(&node)?;
    let (target, key, is_field) = match &*node {
        _ if depth > MAX_PATH => return Ok(node),
        Node::Member { target, field } => (target, Some(Rc::clone(field)), true),
        Node::Index { target, index } => (target, index_key(index), false),
        _ => return Ok(node),
    };
    let holder = settled_at(statements, budget, target, depth + 1)?;
    let found = match (&*holder, key) {
        (Node::Obj(entries), Some(key)) => {
            budget.spend(entries.len())?;
            holder.entry(&key).cloned()
        }
        (Node::Arr(items), Some(field)) if is_field => {
            budget.spend(items.len())?;
            let fields = items.iter().map(|item| {
                let (target, field) = (Rc::clone(item), Rc::clone(&field));
                Rc::new(Node::Member { target, field })
            });
            return Ok(Rc::new(Node::Arr(fields.collect())));
        }
        (Node::Arr(items), Some(key)) => {
            let at = key.parse::<usize>().ok();
            at.and_then(|at| items.get(at)).cloned()
        }
        _ => None,
    };
    match found {
        Some(found) => settled_at(statements, budget, &found, depth + 1),
        None => Ok(node),
    }
}

type Names = Rc<BTreeSet<Text>>;

/// The variables of the `@Each` calls an expression draws, through the names
/// it reads.
struct LoopVariables<'a> {
    statements: &'a Statements,
    budget: &'a Budget,
    named: HashMap<Text, Names>,
}

impl<'a> LoopVariables<'a> {
    fn new(statements: &'a Statements, budget: &'a Budget) -> LoopVariables<'a> {
        LoopVariables {
            statements,
            budget,
            named: HashMap::new(),
        }
    }

    /// Those of `node`, in which `bound` are the variables of the loops
    /// around it.
    fn inside(&mut self, node: &N, bound: &[Text]) -> Result<BTreeSet<Text>, TooLarge> {
        let mut found = BTreeSet::new();
        for part in walk(node) {
            self.budget.visit(part)?;
            if let Some((_, item, _)) = part.call().and_then(Call::loop_parts) {
                found.insert(Rc::clone(item));
            }
        }
        let names: BTreeSet<Text> = free_names_in(node, bound).into_iter().collect();
        for name in names {
            let inside = self.named(&name)?;
            self.budget.spend(inside.len())?;
            found.extend(inside.iter().cloned());
        }
        Ok(found)
    }

    fn named(&mut self, name: &Text) -> Result<Names, TooLarge> {
        if let Some(known) = self.named.get(name) {
            return Ok(Rc::clone(known));
        }
        // A name that reads itself draws nothing, so an empty answer only
        // ends the walk.
        self.named.insert(Rc::clone(name), Names::default());
        let statements = self.statements;
        let drawn = statements.get(name).filter(|s| s.kind == Kind::Value);
        let Some(statement) = drawn else {
            return Ok(Names::default());
        };
        self.budget.enter()?;
        let found: Names = Rc::new(self.inside(&statement.value, &[])?);
        self.budget.leave();
        self.named.insert(Rc::clone(name), Rc::clone(&found));
        Ok(found)
    }
}

/// A variable that an `@Each` shares with one inside it, where only the outer
/// item is seen.
pub fn reused_loop_variable(program: &Program, budget: &Budget) -> Result<Option<Text>, TooLarge> {
    let mut variables = LoopVariables::new(&program.statements, budget);
    for (_, _, call) in program.calls() {
        let Some((_, item, drawn)) = call.loop_parts() else {
            continue;
        };
        let bound = [Rc::clone(item)];
        if variables.inside(drawn, &bound)?.contains(item) {
            return Ok(Some(Rc::clone(item)));
        }
    }
    Ok(None)
}

/// The loops around a node: what each variable stands for, and those its own
/// statement names.
///
/// The browser puts an item into the whole of its loop's template first, so
/// in loops that share a variable the item of the outermost one is drawn. A
/// name is a variable only inside a loop of its own statement.
#[derive(Clone, Default)]
struct Around {
    items: BTreeMap<Text, N>,
    variables: BTreeSet<Text>,
    /// The names written out to reach the node.
    names: BTreeSet<Text>,
}

impl Around {
    fn copied(&self, budget: &Budget) -> Result<Around, TooLarge> {
        budget.spend(self.items.len() + self.variables.len() + self.names.len())?;
        Ok(self.clone())
    }

    /// Around what a loop over `variable` draws of `item`.
    fn inside(&self, variable: &Text, item: &N, budget: &Budget) -> Result<Around, TooLarge> {
        let mut inside = self.copied(budget)?;
        let items = inside.items.entry(Rc::clone(variable));
        items.or_insert_with(|| Rc::clone(item));
        inside.variables.insert(Rc::clone(variable));
        Ok(inside)
    }
}

/// The statements of `program` without its `@Each` calls over written lists.
///
/// Such a call becomes the list of what it draws for each item. The variable
/// of any other loop becomes a name of its own that stands for one item of
/// its list.
pub fn without_loops(program: &Program, budget: &Budget) -> Result<Statements, TooLarge> {
    let mut loops = Loops {
        source: &program.statements,
        budget,
        out: program.statements.clone(),
        variables: LoopVariables::new(&program.statements, budget),
        left: MAX_WRITTEN_OUT,
        visited: HashSet::new(),
        complete: HashSet::new(),
    };
    for name in program.statements.keys() {
        loops.statement(name)?;
    }
    Ok(loops.out)
}

struct Loops<'a> {
    source: &'a Statements,
    budget: &'a Budget,
    out: Statements,
    variables: LoopVariables<'a>,
    left: usize,
    visited: HashSet<Text>,
    complete: HashSet<Text>,
}

impl Loops<'_> {
    fn statement(&mut self, name: &Text) -> Result<(), TooLarge> {
        let source = self.source;
        let Some(statement) = source.get(name) else {
            return Ok(());
        };
        if !self.visited.insert(Rc::clone(name)) {
            return Ok(());
        }
        let value = self.node(&statement.value, &Around::default())?;
        if let Some(own) = self.out.get_mut(name) {
            own.value = value;
        }
        Ok(())
    }

    /// `node` with the loop variables around it replaced by what they stand
    /// for.
    fn node(&mut self, node: &N, around: &Around) -> Result<N, TooLarge> {
        self.budget.enter()?;
        // What is under it is made anew when a loop's item stands in it.
        self.budget.spend(node.width())?;
        let call = node.call();
        let written = match &**node {
            Node::Ref(name) => self.name(node, name, around)?,
            _ => match call.and_then(|call| Some((call, call.loop_parts()?))) {
                Some((call, (list, item, drawn))) => self.each(call, list, item, drawn, around)?,
                None => rebuilt(node, |part| self.node(part, around))?,
            },
        };
        self.budget.leave();
        Ok(written)
    }

    fn name(&mut self, node: &N, name: &Text, around: &Around) -> Result<N, TooLarge> {
        let source = self.source;
        let statement = source.get(name);
        if around.variables.contains(name) {
            // A list that reads its own loop's variable finds an answer of
            // that name, or nothing.
            let is_read = statement.is_some_and(|s| s.kind == Kind::Query);
            return Ok(match around.items.get(name) {
                Some(item) => Rc::clone(item),
                None if is_read => Rc::clone(node),
                None => Node::null(),
            });
        }
        let Some(statement) = statement else {
            return Ok(Rc::clone(node));
        };
        if around.items.is_empty() || around.names.contains(name) {
            return Ok(Rc::clone(node));
        }
        let drawn = self.variables.named(name)?;
        if !around.items.keys().any(|variable| drawn.contains(variable)) {
            return Ok(Rc::clone(node));
        }
        let mut within = around.copied(self.budget)?;
        within.variables.clear();
        within.names.insert(Rc::clone(name));
        self.node(&statement.value, &within)
    }

    fn each(
        &mut self,
        call: &Call,
        list: &N,
        item: &Text,
        drawn: &N,
        around: &Around,
    ) -> Result<N, TooLarge> {
        let mut inside = around.copied(self.budget)?;
        inside.variables.insert(Rc::clone(item));
        let listed = self.node(list, &inside)?;
        let found = self.items(&listed)?;
        if let Some(Node::Arr(items)) = found.as_deref() {
            let mut size = 0_usize;
            for part in walk(drawn) {
                self.budget.visit(part)?;
                size += 1;
            }
            let nodes = items.len().saturating_mul(size);
            if nodes <= self.left {
                self.left -= nodes;
                self.budget.spend(items.len())?;
                let mut each = Vec::with_capacity(items.len());
                for one in items {
                    let inside = around.inside(item, one, self.budget)?;
                    each.push(self.node(drawn, &inside)?);
                }
                return Ok(Rc::new(Node::Arr(each)));
            }
        }
        // No name of a program begins with this.
        let own: Text = format!("#{}", self.out.len()).into();
        let first = Call {
            name: "First".into(),
            args: vec![Rc::clone(&listed)],
            at: true,
        };
        let one_item = Statement {
            value: Rc::new(Node::Call(first)),
            kind: Kind::Value,
        };
        self.out.insert(Rc::clone(&own), one_item);
        let one = Rc::new(Node::Ref(Rc::clone(&own)));
        let inside = around.inside(item, &one, self.budget)?;
        let drawn = self.node(drawn, &inside)?;
        let name = Rc::new(Node::Lit(Literal::Text(own)));
        Ok(Rc::new(Node::Call(Call {
            name: Rc::clone(&call.name),
            args: vec![listed, name, drawn],
            at: true,
        })))
    }

    /// The written list `listed` stands for, whose own loops are written out
    /// first.
    fn items(&mut self, listed: &N) -> Result<Option<N>, TooLarge> {
        let source = self.source;
        let mut names: IndexSet<Text> = IndexSet::new();
        let mut pending = vec![listed];
        while let Some(node) = pending.pop() {
            for part in walk(node) {
                self.budget.visit(part)?;
                let Node::Ref(name) = &**part else {
                    continue;
                };
                if self.complete.contains(name) || names.contains(name) {
                    continue;
                }
                if let Some(statement) = source.get(name) {
                    names.insert(Rc::clone(name));
                    pending.push(&statement.value);
                }
            }
        }
        for name in names.iter().rev() {
            self.statement(name)?;
        }
        self.complete.extend(names);
        let found = settled(&self.out, self.budget, listed)?;
        Ok(matches!(*found, Node::Arr(_)).then_some(found))
    }
}
