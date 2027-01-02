//! Which figures of a view its author wrote, rather than read with a Query.
//!
//! A figure is written wherever a number in the program can reach the screen
//! as the value itself: a literal, a `$variable`'s starting value, one branch
//! of a choice, a fallback beside a read, an operand of a sum, an argument a
//! function passes on. A number that only decides or counts does not: a
//! condition, a comparison, a row index, the decimals of a round. A factor on
//! a read is not refused here, and the browser labels it.
//!
//! [`Figures::refusal`] is the rule `render_ui` applies to a dashboard: a
//! price, a candle, volume, open interest, a Greek or P&L is never written,
//! and a `$variable` holds what the trader picks, never a figure.

use super::budget::{number_text, Budget, Joined, TooLarge};
use super::figure_text::is_figure_text;
use super::labels::{names_market_figure, names_market_figures, names_ordinary_figure};
use super::library::{Library, Parameter, FIGURE};
use super::names::{index_key, settled, MAX_PATH};
use super::parse::{Kind, Statements};
use super::tree::{children, identity, walk, Call, Literal, Node, Text, N};
use crate::agent::settings::pyrepr::repr_str;
use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

/// Parameters that name every figure of their component and of the parts
/// inside it.
const NAMES: [&str; 5] = ["label", "name", "title", "subtitle", "description"];

/// Parameters that name one figure parameter of the same component.
const AXIS_NAMES: [(&str, &str); 9] = [
    ("xLabel", "xs"),
    ("yLabel", "ys"),
    ("sizeLabel", "sizes"),
    ("beforeLabel", "before"),
    ("afterLabel", "after"),
    ("valueLabel", "values"),
    ("centerLabel", "values"),
    ("endLabel", "values"),
    ("baselineLabel", "baseline"),
];

/// Parameters that name one entry of each figure list.
const ENTRY_NAMES: [&str; 5] = ["labels", "rows", "columns", "cohorts", "periods"];

/// Functions that pass their first argument's figures on.
const PASSES_ON: [&str; 12] = [
    "Round", "Abs", "Floor", "Ceil", "Sum", "Avg", "Min", "Max", "First", "Last", "Filter", "Sort",
];

const COMPARISONS: [&str; 6] = ["==", "!=", ">", "<", ">=", "<="];

/// How long a chain of `$variables`, each starting as the next, is read.
const MAX_VARIABLE_CHAIN: usize = 4;

/// A literal a value can show, and whether it came through a `$variable`.
#[derive(Debug, Clone)]
pub struct Held {
    pub value: Literal,
    through_state: bool,
}

impl Held {
    fn is_figure(&self, budget: &Budget) -> Answer<bool> {
        match &self.value {
            Literal::Text(text) => is_figure_text(text, budget),
            Literal::Number(_) => Ok(true),
            Literal::Null | Literal::Flag(_) => Ok(false),
        }
    }
}

/// A field or an index still to follow into a value.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
enum Step {
    Field(Text),
    /// The entry it names, or `None` when only the drawn view knows it.
    At(Option<Text>),
}

type Path = Vec<Step>;

/// The text of `path`, which is read wherever it is compared.
fn path_text(path: &[Step]) -> usize {
    let each = path.iter().map(|step| match step {
        Step::Field(key) | Step::At(Some(key)) => key.len(),
        Step::At(None) => 0,
    });
    each.sum()
}

/// `path` as one item of a list is followed.
///
/// A field of a list is that field of every item, so the first index picks
/// an item, wherever it stands: `rows.quote[0].ltp` is `quote.ltp` of a row.
fn in_item(path: &[Step]) -> Path {
    let mut path = path.to_vec();
    if let Some(at) = path.iter().position(|step| matches!(step, Step::At(_))) {
        path.remove(at);
    }
    path
}

fn entries(entries: &[(Text, N)], path: &[Step]) -> Vec<(N, Path)> {
    let Some((first, rest)) = path.split_first() else {
        let every = entries
            .iter()
            .map(|(_, value)| (Rc::clone(value), Path::new()));
        return every.collect();
    };
    let is_named = |name: &Text| match first {
        Step::Field(own) | Step::At(Some(own)) => own == name,
        Step::At(None) => true,
    };
    let named = entries.iter().filter(|(name, _)| is_named(name));
    named
        .map(|(_, value)| (Rc::clone(value), rest.to_vec()))
        .collect()
}

/// The argument of a function that its answer shows, with the path to follow
/// into it.
fn passed_on(call: &Call, path: &[Step]) -> Option<(N, Path)> {
    if let ("Each", [_, _, drawn, ..]) = (&*call.name, call.args.as_slice()) {
        return Some((Rc::clone(drawn), in_item(path)));
    }
    let first = call.args.first()?;
    if !PASSES_ON.contains(&&*call.name) {
        return None;
    }
    let mut inside = path.to_vec();
    if matches!(&*call.name, "First" | "Last") {
        inside.insert(0, Step::At(None));
    }
    Some((Rc::clone(first), inside))
}

/// What can show as `node`'s value at `path`, each part with the path left
/// in it.
fn parts(node: &Node, path: &[Step]) -> Vec<(N, Path)> {
    let after = |step: Step| {
        let mut inside = vec![step];
        inside.extend_from_slice(path);
        inside
    };
    match node {
        Node::Member { target, field } => {
            vec![(Rc::clone(target), after(Step::Field(Rc::clone(field))))]
        }
        Node::Index { target, index } => {
            vec![(Rc::clone(target), after(Step::At(index_key(index))))]
        }
        Node::Obj(own) => entries(own, path),
        Node::Arr(items) => {
            let inside = in_item(path);
            let each = items.iter().map(|item| (Rc::clone(item), inside.clone()));
            each.collect()
        }
        Node::Ternary {
            then, otherwise, ..
        } => vec![
            (Rc::clone(then), path.to_vec()),
            (Rc::clone(otherwise), path.to_vec()),
        ],
        Node::Call(call) => passed_on(call, path).into_iter().collect(),
        Node::Unary { op: "!", .. } => Vec::new(),
        other => {
            let each = children(other).into_iter();
            each.map(|part| (Rc::clone(part), path.to_vec())).collect()
        }
    }
}

/// Reads what one expression can show, each name once for each way it is
/// reached.
struct Reader<'a> {
    statements: &'a Statements,
    budget: &'a Budget,
    seen: HashSet<(Text, Path, bool)>,
}

/// A node to read, how many `$variables` led to it, and the path into it.
type Pending = (N, usize, Path);

impl<'a> Reader<'a> {
    fn new(statements: &'a Statements, budget: &'a Budget) -> Reader<'a> {
        Reader {
            statements,
            budget,
            seen: HashSet::new(),
        }
    }

    /// Every literal `node` can show as its value, or as a part of it.
    fn values(mut self, node: &N) -> Result<Vec<Held>, TooLarge> {
        let mut held = Vec::new();
        let mut pending: Vec<Pending> = vec![(Rc::clone(node), 0, Path::new())];
        while let Some((node, variables, path)) = pending.pop() {
            self.look_into(&node, &path)?;
            let mut next: Vec<Pending> = Vec::new();
            match &*node {
                Node::Lit(value) => {
                    if !path.iter().any(|step| matches!(step, Step::Field(_))) {
                        held.push(Held {
                            value: value.clone(),
                            through_state: variables > 0,
                        });
                    }
                }
                Node::Ref(_) | Node::State(_) => {
                    next.extend(self.named(&node, path, variables)?);
                }
                Node::Binary { op, left, right } => {
                    if let Some(value) = self.joined_sum(&node, op)? {
                        let through_state = variables > 0;
                        held.push(Held {
                            value,
                            through_state,
                        });
                        continue;
                    }
                    let parts = self.operands(op, left, right)?;
                    next.extend(
                        parts
                            .into_iter()
                            .map(|part| (part, variables, path.clone())),
                    );
                }
                Node::Call(call) if call.is_component() => {
                    if !path.is_empty() {
                        // A drawn part is an object too: `card.props.value`
                        // is its argument.
                        let each = call.args.iter();
                        next.extend(each.map(|arg| (Rc::clone(arg), variables, Path::new())));
                    }
                }
                other => {
                    let parts = parts(other, &path).into_iter();
                    next.extend(parts.map(|(part, left)| (part, variables, left)));
                }
            }
            pending.extend(next.into_iter().rev());
        }
        Ok(held)
    }

    /// Pay for a node and for what is made of it: each part under it, with
    /// what is left of the path.
    fn look_into(&self, node: &Node, path: &[Step]) -> Result<(), TooLarge> {
        if path.len() > MAX_PATH {
            return Err(TooLarge);
        }
        self.budget.visit(node)?;
        self.budget.spend(node.width() * (path.len() + 1))
    }

    /// What a name or a `$variable` stands for.
    fn named(
        &mut self,
        node: &Node,
        path: Path,
        variables: usize,
    ) -> Result<Option<Pending>, TooLarge> {
        let (name, variables) = match node {
            Node::State(name) => (name, variables + 1),
            Node::Ref(name) => (name, variables),
            _ => return Ok(None),
        };
        let found = self.statements.get(name);
        let found = found.filter(|s| matches!(s.kind, Kind::Value | Kind::State));
        let Some(statement) = found else {
            return Ok(None);
        };
        self.budget.spend(path.len())?;
        self.budget.text(path_text(&path))?;
        let reached = (Rc::clone(name), path.clone(), variables > 0);
        if self.seen.contains(&reached) {
            return Ok(None);
        }
        if variables > MAX_VARIABLE_CHAIN {
            return Err(TooLarge);
        }
        self.seen.insert(reached);
        Ok(Some((Rc::clone(&statement.value), variables, path)))
    }

    /// The operands of a calculation that its answer shows.
    fn operands(&self, op: &str, left: &N, right: &N) -> Result<Vec<N>, TooLarge> {
        let both = vec![Rc::clone(left), Rc::clone(right)];
        if COMPARISONS.contains(&op) {
            return Ok(Vec::new());
        }
        if op == "&&" {
            return Ok(vec![Rc::clone(right)]);
        }
        if !matches!(op, "*" | "/" | "%") {
            return Ok(both);
        }
        // A factor beside a read is only labelled: the browser says it was
        // typed. The left of a remainder is no factor: it is drawn as it is
        // whenever it is the smaller one.
        let mut drawn = Vec::new();
        if op == "%" || self.reads(left)? {
            drawn.push(Rc::clone(left));
        }
        if self.reads(right)? {
            drawn.push(Rc::clone(right));
        }
        Ok(if drawn.is_empty() { both } else { drawn })
    }

    fn joined_sum(&self, node: &N, op: &str) -> Result<Option<Literal>, TooLarge> {
        if op != "+" {
            return Ok(None);
        }
        self.joined(node)
    }

    /// Literals added or joined by `+`; `None` when anything else is among
    /// them.
    fn joined(&self, node: &N) -> Result<Option<Literal>, TooLarge> {
        self.budget.enter()?;
        let node = settled(self.statements, self.budget, node)?;
        let joined = match &*node {
            Node::Lit(value @ (Literal::Number(_) | Literal::Text(_))) => Some(value.clone()),
            Node::Binary {
                op: "+",
                left,
                right,
            } => match (self.joined(left)?, self.joined(right)?) {
                (Some(Literal::Number(a)), Some(Literal::Number(b))) => {
                    Some(Literal::Number(a + b))
                }
                (Some(left), Some(right)) => {
                    let mut text = Joined::new(self.budget);
                    text.push(&shown(&left))?;
                    text.push(&shown(&right))?;
                    Some(Literal::Text(text.finish()))
                }
                _ => None,
            },
            _ => None,
        };
        self.budget.leave();
        Ok(joined)
    }

    /// Whether a Query's answer can reach `node`'s value.
    fn reads(&self, node: &N) -> Result<bool, TooLarge> {
        let mut seen: HashSet<(Text, Path)> = HashSet::new();
        let mut pending: Vec<(N, Path)> = vec![(Rc::clone(node), Path::new())];
        while let Some((part, path)) = pending.pop() {
            self.look_into(&part, &path)?;
            match &*part {
                Node::Ref(name) | Node::State(name) => {
                    let Some(statement) = self.statements.get(name) else {
                        continue;
                    };
                    self.budget.spend(path.len())?;
                    self.budget.text(path_text(&path))?;
                    if !seen.insert((Rc::clone(name), path.clone())) {
                        continue;
                    }
                    if statement.kind == Kind::Query {
                        return Ok(true);
                    }
                    pending.push((Rc::clone(&statement.value), path));
                }
                Node::Call(call) if path.is_empty() || &*call.name == "Each" => {
                    let each = call.args.iter();
                    pending.extend(each.map(|arg| (Rc::clone(arg), Path::new())));
                }
                Node::Binary {
                    op: "&&", right, ..
                } => pending.push((Rc::clone(right), path)),
                Node::Binary { op, .. } if COMPARISONS.contains(op) => {}
                other => pending.extend(parts(other, &path)),
            }
        }
        Ok(false)
    }
}

fn shown(value: &Literal) -> Cow<'_, str> {
    match value {
        Literal::Text(text) => Cow::Borrowed(text),
        Literal::Number(number) => Cow::Owned(number_text(*number)),
        Literal::Flag(true) => Cow::Borrowed("true"),
        Literal::Flag(false) => Cow::Borrowed("false"),
        Literal::Null => Cow::Borrowed(""),
    }
}

/// Why a view is refused, and how to fix it.
#[derive(Debug)]
pub struct Refusal {
    pub reason: String,
    pub fix: String,
}

/// The figures of one dashboard, read within one budget for the whole
/// program. An answer is kept by the node it is about, which is kept with it.
pub struct Figures<'a> {
    /// The dashboard's statements, its loops over written lists written out.
    statements: &'a Statements,
    library: &'a Library,
    budget: &'a Budget,
    stands_for: HashMap<usize, (N, N)>,
    written: HashMap<usize, (bool, bool)>,
    named_parts: HashMap<Text, bool>,
    entries: HashMap<usize, Rc<[bool]>>,
    markets: HashMap<usize, MarketLabels>,
}

type Answer<T> = Result<T, TooLarge>;

/// The labels of a list that name a market figure, by where they stand.
type MarketLabels = Rc<[(usize, Text)]>;

impl<'a> Figures<'a> {
    pub fn new(
        statements: &'a Statements,
        library: &'a Library,
        budget: &'a Budget,
    ) -> Figures<'a> {
        Figures {
            statements,
            library,
            budget,
            stands_for: HashMap::new(),
            written: HashMap::new(),
            named_parts: HashMap::new(),
            entries: HashMap::new(),
            markets: HashMap::new(),
        }
    }

    /// Every literal `node` can show as its value, or as a part of it.
    fn held(&self, node: Option<&N>) -> Answer<Vec<Held>> {
        match node {
            Some(node) => Reader::new(self.statements, self.budget).values(node),
            None => Ok(Vec::new()),
        }
    }

    /// Every piece of written text `node` can show.
    pub fn texts(&self, node: Option<&N>) -> Answer<Vec<Text>> {
        let held = self.held(node)?.into_iter();
        let texts = held.filter_map(|part| match part.value {
            Literal::Text(text) => Some(text),
            _ => None,
        });
        Ok(texts.collect())
    }

    /// The arguments of a component by the name of their parameter.
    pub fn arguments<'c>(&self, call: &'c Call) -> Vec<(&'a Parameter, &'c N)> {
        let parameters = match self.library.parameters.get(&*call.name) {
            Some(parameters) if !call.at => parameters.as_slice(),
            _ => &[],
        };
        parameters.iter().zip(&call.args).collect()
    }

    /// Why the dashboard may not show the figures it writes, or `None` when
    /// each of them may be drawn.
    pub fn refusal(&mut self) -> Answer<Option<Refusal>> {
        let statements = self.statements;
        for statement in statements.values() {
            for node in walk(&statement.value) {
                let Some(call) = node.call().filter(|call| call.is_component()) else {
                    continue;
                };
                if let Some(label) = self.market_label(call)? {
                    let label: String = label.chars().take(60).collect();
                    return Ok(Some(market_refusal(&call.name, &label)));
                }
                if let Some(parameter) = self.state_figure(call)? {
                    return Ok(Some(state_refusal(&call.name, &parameter)));
                }
            }
        }
        Ok(None)
    }

    /// [`settled`], once for each node: the other answers are kept by what it
    /// returns.
    fn settled(&mut self, node: &N) -> Answer<N> {
        self.budget.spend(1)?;
        if let Some((_, settled)) = self.stands_for.get(&identity(node)) {
            return Ok(Rc::clone(settled));
        }
        let found = settled(self.statements, self.budget, node)?;
        // Both are kept, so no later node takes the address of either.
        let kept = (Rc::clone(node), Rc::clone(&found));
        self.stands_for.insert(identity(node), kept);
        Ok(found)
    }

    /// Whether `node` can show a written figure, and one that came through a
    /// `$variable`.
    fn writes(&mut self, node: Option<&N>) -> Answer<(bool, bool)> {
        let Some(node) = node else {
            return Ok((false, false));
        };
        let node = self.settled(node)?;
        if let Some(known) = self.written.get(&identity(&node)) {
            return Ok(*known);
        }
        let mut found = (false, false);
        for part in self.held(Some(&node))? {
            if part.is_figure(self.budget)? {
                found = (true, found.1 || part.through_state);
            }
        }
        self.written.insert(identity(&node), found);
        Ok(found)
    }

    fn figures_of<'c>(&self, call: &'c Call) -> Vec<(&'a Parameter, &'c N)> {
        let mut drawn = self.arguments(call);
        drawn.retain(|(parameter, _)| parameter.holds.as_deref() == Some(FIGURE));
        drawn
    }

    fn state_figure(&mut self, call: &Call) -> Answer<Option<String>> {
        for (parameter, node) in self.figures_of(call) {
            if self.writes(Some(node))?.1 {
                return Ok(Some(parameter.name.clone()));
            }
        }
        Ok(None)
    }

    fn part_writes(&mut self, call: &Call) -> Answer<bool> {
        for (_, node) in self.figures_of(call) {
            if self.writes(Some(node))?.0 {
                return Ok(true);
            }
        }
        Ok(false)
    }

    fn names_ordinary(&self, call: &Call) -> Answer<bool> {
        let args = self.arguments(call);
        for name in ["label", "name"] {
            let texts = self.texts(argument(&args, name))?;
            for label in &texts {
                if names_ordinary_figure(label, self.budget)? {
                    return Ok(true);
                }
            }
        }
        Ok(false)
    }

    /// Whether a component drawn under `node` writes a figure its own label
    /// does not already name as an ordinary one.
    fn written_inside(&mut self, node: &N) -> Answer<bool> {
        for part in walk(node) {
            self.budget.visit(part)?;
            let found = match &**part {
                Node::Call(call) if call.is_component() => {
                    self.part_writes(call)? && !self.names_ordinary(call)?
                }
                Node::Ref(name) => self.named_part_writes(name)?,
                _ => false,
            };
            if found {
                return Ok(true);
            }
        }
        Ok(false)
    }

    fn named_part_writes(&mut self, name: &Text) -> Answer<bool> {
        if let Some(known) = self.named_parts.get(name) {
            return Ok(*known);
        }
        // A name read in a circle is refused as undefined, so this only ends
        // the walk.
        self.named_parts.insert(Rc::clone(name), false);
        let statements = self.statements;
        let value = statements.get(name).filter(|s| s.kind == Kind::Value);
        let Some(statement) = value else {
            return Ok(false);
        };
        self.budget.enter()?;
        let found = self.written_inside(&statement.value)?;
        self.budget.leave();
        self.named_parts.insert(Rc::clone(name), found);
        Ok(found)
    }

    /// The first label of `call` that names a market figure whose number is
    /// written.
    fn market_label(&mut self, call: &Call) -> Answer<Option<Text>> {
        let args = self.arguments(call);
        for name in NAMES {
            for text in self.texts(argument(&args, name))? {
                if names_market_figure(&text, self.budget)? && self.writes_somewhere(call)? {
                    return Ok(Some(text));
                }
            }
        }
        for (name, figures) in AXIS_NAMES {
            for text in self.texts(argument(&args, name))? {
                if names_market_figure(&text, self.budget)?
                    && self.writes(argument(&args, figures))?.0
                {
                    return Ok(Some(text));
                }
            }
        }
        self.market_entry(call, &args)
    }

    /// Whether `call` or a part inside it writes a figure.
    fn writes_somewhere(&mut self, call: &Call) -> Answer<bool> {
        if self.part_writes(call)? {
            return Ok(true);
        }
        for arg in &call.args {
            if self.written_inside(arg)? {
                return Ok(true);
            }
        }
        Ok(false)
    }

    /// The first row, column or entry label that names a market figure
    /// written beside it.
    fn market_entry(&mut self, call: &Call, args: &[(&Parameter, &N)]) -> Answer<Option<Text>> {
        let own = self.figures_of(call).into_iter();
        let mut lists: Vec<N> = own.map(|(_, node)| Rc::clone(node)).collect();
        let listed = self.argument_list(args, "series")?;
        for part in written_items(listed.as_ref()) {
            let series = self.settled(part)?;
            if let Some(series) = series.call() {
                let drawn = self.figures_of(series).into_iter();
                lists.extend(drawn.map(|(_, node)| Rc::clone(node)));
            }
        }
        for name in ENTRY_NAMES {
            let found = self.written_beside(argument(args, name), &lists)?;
            if found.is_some() {
                return Ok(found);
            }
        }
        if &*call.name == "Table" {
            return self.market_row(args);
        }
        Ok(None)
    }

    /// What the argument `name` stands for.
    fn argument_list(&mut self, args: &[(&Parameter, &N)], name: &str) -> Answer<Option<N>> {
        let Some(node) = argument(args, name) else {
            return Ok(None);
        };
        Ok(Some(self.settled(node)?))
    }

    fn market_row(&mut self, args: &[(&Parameter, &N)]) -> Answer<Option<Text>> {
        let mut columns: Vec<N> = Vec::new();
        let listed = self.argument_list(args, "columns")?;
        for part in written_items(listed.as_ref()) {
            let column = self.settled(part)?;
            if let Some(column) = column.call() {
                columns.extend(argument(&self.arguments(column), "values").cloned());
            }
        }
        for labels in &columns {
            let found = self.written_beside(Some(labels), &columns)?;
            if found.is_some() {
                return Ok(found);
            }
        }
        Ok(None)
    }

    /// The first market label of a list whose entry in one of `lists` is
    /// written.
    fn written_beside(&mut self, labels: Option<&N>, lists: &[N]) -> Answer<Option<Text>> {
        let Some(labels) = labels else {
            return Ok(None);
        };
        let positions = self.market_positions(labels)?;
        if positions.is_empty() {
            return Ok(None);
        }
        let mut checked = HashSet::new();
        for node in lists {
            let listed = self.settled(node)?;
            if !checked.insert(identity(&listed)) {
                continue;
            }
            self.budget.spend(positions.len())?;
            let entries = self.written_entries(&listed)?;
            let one_answer = written_items(Some(&listed)).is_empty();
            for (at, text) in positions.iter() {
                let at = if one_answer { 0 } else { *at };
                if entries.get(at) == Some(&true) {
                    return Ok(Some(Rc::clone(text)));
                }
            }
        }
        Ok(None)
    }

    /// Which entries of a list are written figures; one answer for anything
    /// else.
    fn written_entries(&mut self, listed: &N) -> Answer<Rc<[bool]>> {
        if let Some(known) = self.entries.get(&identity(listed)) {
            return Ok(Rc::clone(known));
        }
        let items = match written_items(Some(listed)) {
            [] => std::slice::from_ref(listed),
            items => items,
        };
        self.budget.spend(items.len())?;
        let mut written = Vec::with_capacity(items.len());
        for item in items {
            written.push(self.writes(Some(item))?.0);
        }
        let written: Rc<[bool]> = written.into();
        self.entries.insert(identity(listed), Rc::clone(&written));
        Ok(written)
    }

    fn market_positions(&mut self, node: &N) -> Answer<MarketLabels> {
        let listed = self.settled(node)?;
        if let Some(known) = self.markets.get(&identity(&listed)) {
            return Ok(Rc::clone(known));
        }
        let mut labels: Vec<Text> = Vec::new();
        for item in written_items(Some(&listed)) {
            let first = self.texts(Some(item))?.into_iter().next();
            labels.push(first.unwrap_or_else(|| "".into()));
        }
        let flags = names_market_figures(&labels, self.budget)?;
        let named = labels.into_iter().enumerate().zip(flags);
        let named = named.filter_map(|(label, is_market)| is_market.then_some(label));
        let named: MarketLabels = named.collect();
        self.markets.insert(identity(&listed), Rc::clone(&named));
        Ok(named)
    }
}

/// The items of a written list, none for anything else.
fn written_items(listed: Option<&N>) -> &[N] {
    match listed.map(|listed| &**listed) {
        Some(Node::Arr(items)) => items,
        _ => &[],
    }
}

/// The argument passed for the parameter `name`.
pub fn argument<'c>(args: &[(&Parameter, &'c N)], name: &str) -> Option<&'c N> {
    let found = args.iter().find(|(parameter, _)| parameter.name == name);
    found.map(|(_, node)| *node)
}

fn market_refusal(component: &str, label: &str) -> Refusal {
    Refusal {
        reason: format!(
            "its {component} {} holds typed figures, and a price, a candle or anything worked out from them, volume, open interest, a Greek or P&L is never typed",
            repr_str(label)
        ),
        fix: "Read it with a Query and pass what it read, e.g. q = Query(\"multi_quotes\", {symbols: [...]}, {results: []}) and Column(\"LTP\", q.results.ltp), with no number as a fallback; or draw it with a market component in a root = Col( view.".to_string(),
    }
}

fn state_refusal(component: &str, parameter: &str) -> Refusal {
    Refusal {
        reason: format!(
            "its {component} takes {parameter} from a $variable that starts as a number, and a $variable holds what the trader picks, never a figure"
        ),
        fix: format!(
            "Read the figure with a Query. If it came from a web page or the operator, write it in {parameter} itself, where it is labelled."
        ),
    }
}
