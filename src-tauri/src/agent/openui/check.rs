//! What a view may not hold, each a correction the model can act on.
//!
//! - **No entry.** A program must begin `root = Col(...)` or
//!   `root = Dashboard(...)`; without one it draws nothing at all.
//! - **A component written as an object**, `{type: "element", typeName: ...}`.
//!   The renderer draws such a value as the component it names, past every
//!   check below.
//! - **An address outside `WebSources`**, and HTML, a script or data address,
//!   a link or an event handler inside a text. The library draws texts as
//!   text, so none would run there; no stored view carries one to a renderer
//!   that might.
//! - **An unknown component, function or action, a `Mutation`, `@OpenUrl`, or
//!   `@Run` on anything but a Query.** Nothing in a view writes, and nothing
//!   in a view opens a page.
//! - **A Query on anything but a view read**, with defaults that hold data, or
//!   with a refresh the read cannot bear. OpenUI shows a Query's defaults
//!   until the first answer, so one that is not empty is a typed number in
//!   disguise.
//! - **A call the library's schema refuses**: too many arguments, a required
//!   one missing, or a word its parameter does not take.
//! - **A name that is never defined**, and a loop inside another that reuses
//!   its variable, where the outer item would be drawn for both.
//! - **A dashboard that types a market figure** ([`super::dashboard`]).
//! - **A program nested deeper, or reusing its names more, than is followed.**

use super::budget::{number_text, Budget, TooLarge};
use super::connectors::{self, ConnectorRead};
use super::constant::{constant, scalar};
use super::dashboard;
use super::figures::Refusal;
use super::library::{library, Library, Parameter, COL, DASHBOARD, MAPS};
use super::names::{resolved, reused_loop_variable};
use super::parse::{holds_inline_query, parse, Fault, Kind, Program, BUILTIN_FUNCTIONS};
use super::reader::MAX_DEPTH;
use super::tree::{children, identity, walk, Call, Literal, Node, N};
use super::web_pages::{self, WebPages};
use crate::agent::settings::pyrepr::repr_str;
use crate::agent::views::connector::connector_tool;
use crate::agent::views::registry::{
    is_card, is_live_field, is_server_read, query_names, MIN_REFRESH_SECONDS,
};
use regex::Regex;
use std::collections::{BTreeSet, HashSet};
use std::fmt;
use std::sync::LazyLock;

/// The tool that answers the guide a view is written from.
pub const UI_GUIDE_TOOL: &str = "read_ui_guide";

/// The component a view cites web pages with, and how many one view cites.
pub const WEB_SOURCES: &str = "WebSources";
const MAX_CITED_PAGES: usize = 8;

const ALLOWED_ACTIONS: [&str; 4] = ["Set", "Reset", "Run", "ToAssistant"];

struct Patterns {
    /// A fetchable address anywhere: `http(s)://`, or a protocol-relative
    /// `//host.tld`. The second half needs a dot, so `50//50` and `a // b`
    /// are left alone.
    address: Regex,
    open_url: Regex,
    /// HTML tags, script schemes, data addresses, links and event handlers.
    markup: Regex,
}

static PATTERNS: LazyLock<Result<Patterns, regex::Error>> = LazyLock::new(|| {
    Ok(Patterns {
        address: Regex::new(r"(?i)https?://|//[^\s/]*\.[a-z]")?,
        open_url: Regex::new(r"(?i)open_?url")?,
        markup: Regex::new(
            r"(?i)</?(?:script|foreignobject|iframe|object|embed|img|image|use|svg|style|link|meta|a)\b|\b(?:xlink:)?href\b|\bsrc\s*=|\bon(?:load|error|click|dblclick|mouse\w*|pointer\w*|key\w*|focus\w*|blur|begin|end|repeat|animation\w*|transition\w*|toggle|input|change|submit|wheel|scroll)\s*=|\b(?:javascript|vbscript)\s*:|\bdata:[a-z]+/",
        )?,
    })
});

/// What a checked view is stored and sent with.
#[derive(Debug, Default, PartialEq)]
pub struct Checked {
    /// The addresses its `WebSources` cite, as written, once each.
    pub pages: Vec<String>,
    /// Values its entry does not reach, which are not shown.
    pub orphans: Vec<String>,
    /// The connectors' tools it reads, which the caller has to check.
    pub connectors: Vec<ConnectorRead>,
}

type Check = Result<(), Refusal>;

impl From<TooLarge> for Refusal {
    fn from(_: TooLarge) -> Refusal {
        Refusal {
            reason: "it reuses its lists and names in too many places to check".into(),
            fix: "Write a smaller view: fewer parts, each reading its own list.".into(),
        }
    }
}

pub(super) fn refuse<T>(reason: impl Into<String>, fix: impl Into<String>) -> Result<T, Refusal> {
    Err(Refusal {
        reason: reason.into(),
        fix: fix.into(),
    })
}

/// Read a whole program and refuse what a view may not hold. `pages` are the
/// ones this turn's web steps returned or opened, the only ones it may cite.
pub fn check(text: &str, pages: &WebPages) -> Result<Checked, Refusal> {
    let (Ok(patterns), Some(agent), Some(dashboard)) =
        (PATTERNS.as_ref(), library(COL), library(DASHBOARD))
    else {
        // Unchecked, no view is drawn.
        return refuse(
            "OpenAlgo cannot check a view just now",
            "Answer in markdown instead.",
        );
    };
    if patterns.open_url.is_match(text) {
        return refuse(
            "it opens a page, and a view never does",
            "Remove the OpenUrl action.",
        );
    }
    let budget = Budget::default();
    let program = parse(text, agent, &budget);
    let known = if is_dashboard(&program) {
        dashboard
    } else {
        agent
    };
    check_read(&program, text, patterns)?;
    check_element_literals(&program, &budget)?;
    let cited = Citations::of(&program)?;
    check_texts(&program, text, &cited, patterns)?;
    cited.check(pages)?;
    check_calls(&program, known)?;
    check_arguments(&program, known)?;
    let connectors = check_queries(&program, &budget)?;
    check_names(&program, known, &budget)?;
    if !program.unresolved.is_empty() {
        let names: BTreeSet<&str> = program.unresolved.iter().map(|name| &**name).collect();
        let names: Vec<&str> = names.into_iter().take(6).collect();
        return refuse(
            format!(
                "it uses {} but never defines it, or defines it in a loop",
                names.join(", ")
            ),
            "Define every name you use, once, outside any cycle.",
        );
    }
    Ok(Checked {
        pages: cited.distinct(),
        orphans: program.orphans.iter().map(ToString::to_string).collect(),
        connectors,
    })
}

fn check_names(program: &Program, known: &Library, budget: &Budget) -> Check {
    if let Some(item) = reused_loop_variable(program, budget)? {
        return refuse(
            format!(
                "an @Each inside another names its item {} as the outer one does, and the outer item would be drawn for both",
                repr_str(&item)
            ),
            "Give each @Each its own name, e.g. @Each(rows, \"row\", @Each(row.legs, \"leg\", Text(leg.symbol))).",
        );
    }
    if known.root == DASHBOARD {
        return dashboard::check(program, known, budget);
    }
    Ok(())
}

/// Whether the entry is a `Dashboard`, which the dashboard library draws.
pub(super) fn is_dashboard(program: &Program) -> bool {
    let entry = program.entry_value();
    let entry = entry.map(|value| resolved(&program.statements, value));
    let call = entry.as_ref().and_then(|value| value.call());
    call.is_some_and(|call| !call.at && &*call.name == DASHBOARD)
}

/// Whether the text was read as a program at all.
fn check_read(program: &Program, text: &str, patterns: &Patterns) -> Check {
    if program.has(Fault::TooDeep) {
        return refuse(
            format!(
                "it nests its parts, or chains names that read the next one, more than {MAX_DEPTH} levels deep"
            ),
            "Write a flatter view: fewer layers inside each other, and each name read directly by the component that shows it.",
        );
    }
    if program.has(Fault::TooLarge) {
        return Err(TooLarge.into());
    }
    if !program.has(Fault::ParseFailed) {
        return Ok(());
    }
    if patterns.address.is_match(text) {
        return refuse_address();
    }
    refuse(
        "it is not an OpenUI Lang program",
        format!(
            "Call {UI_GUIDE_TOOL} with topic openui, or topic dashboard for a root = Dashboard( view, and write the program the way it shows."
        ),
    )
}

fn refuse_address<T>() -> Result<T, Refusal> {
    refuse(
        "it carries a URL outside WebSources, and a rendered card never fetches one",
        "Remove the link or image and state the fact in text. To name a page this turn's web search returned, cite it in WebSources.",
    )
}

fn check_element_literals(program: &Program, budget: &Budget) -> Check {
    for statement in program.statements.values() {
        for node in walk(&statement.value) {
            let kind = match node.entry("type") {
                Some(kind) => scalar(kind, None, budget)?,
                None => None,
            };
            let is_element = kind.is_some_and(|kind| kind.text() == Some("element"));
            if is_element || node.entry("typeName").is_some() {
                return refuse(
                    "it writes a component as an object literal, {type: \"element\", typeName: ...}, which would draw it past the checks a component gets",
                    "Call the component by its name instead, e.g. WebSources([{url: \"...\", title: \"...\"}]) or Text(\"...\").",
                );
            }
        }
    }
    Ok(())
}

/// The addresses a program's `WebSources` cite, and the literals that hold
/// them.
struct Citations {
    urls: Vec<String>,
    literals: HashSet<usize>,
}

impl Citations {
    fn of(program: &Program) -> Result<Citations, Refusal> {
        let mut cited = Citations {
            urls: Vec::new(),
            literals: HashSet::new(),
        };
        for (_, _, call) in program.calls() {
            if !call.at && &*call.name == WEB_SOURCES {
                cited.add(call)?;
            }
        }
        if cited.urls.len() > MAX_CITED_PAGES {
            return refuse(
                format!(
                    "it cites {} pages, more than the {MAX_CITED_PAGES} a view may",
                    cited.urls.len()
                ),
                "Cite the pages the figures came from.",
            );
        }
        Ok(cited)
    }

    fn add(&mut self, call: &Call) -> Check {
        let pages =
            match call.args.first().map(|pages| &**pages) {
                Some(Node::Arr(pages)) if !pages.is_empty() => pages,
                _ => return refuse(
                    "its WebSources does not list its pages in the call itself",
                    "Write each page in place, e.g. WebSources([{url: \"...\", title: \"...\"}]).",
                ),
            };
        for page in pages {
            let Some((literal, url)) = written_page(page) else {
                return refuse(
                    "its WebSources names a page with something other than written-out text",
                    "Write each page out as {url: \"...\", title: \"...\"}, the URL exactly as the web search returned it.",
                );
            };
            self.urls.push(url.to_string());
            self.literals.insert(identity(literal));
        }
        Ok(())
    }

    fn distinct(&self) -> Vec<String> {
        let mut seen = HashSet::new();
        let urls = self.urls.iter().filter(|url| seen.insert(url.as_str()));
        urls.cloned().collect()
    }

    /// Only a public page that this turn's web steps returned or opened.
    fn check(&self, pages: &WebPages) -> Check {
        for url in &self.urls {
            let shown: String = url.chars().take(200).collect();
            let shown = repr_str(&shown);
            if let Some(reason) = web_pages::refusal(url) {
                return refuse(
                    format!("its WebSources cites {shown}, and {reason}"),
                    "Cite the http or https address exactly as this turn's web search or page read returned it.",
                );
            }
            if !pages.has(url) {
                return refuse(
                    format!(
                        "its WebSources cites {shown}, which no web search or page read of this turn returned"
                    ),
                    "Open the page, then cite the address you opened, exactly as written. Or leave the page out.",
                );
            }
        }
        Ok(())
    }
}

/// The address of a page written out as `{url, title}` and nothing else.
fn written_page(page: &N) -> Option<(&N, &str)> {
    let Node::Obj(entries) = &**page else {
        return None;
    };
    let literal = page.entry("url")?;
    let has_text_title = page
        .entry("title")
        .is_none_or(|title| title.text().is_some());
    let is_plain = entries
        .iter()
        .all(|(key, _)| matches!(&**key, "url" | "title"));
    (has_text_title && is_plain).then_some((literal, literal.text()?))
}

/// The texts, keys and field names a program holds, the cited addresses left
/// out.
fn texts<'a>(program: &'a Program, cited: &'a Citations) -> impl Iterator<Item = &'a str> {
    let nodes = program.statements.values().flat_map(|s| walk(&s.value));
    nodes.flat_map(|node| match &**node {
        Node::Lit(Literal::Text(text)) if !cited.literals.contains(&identity(node)) => {
            vec![&**text]
        }
        Node::Obj(entries) => entries.iter().map(|(key, _)| &**key).collect(),
        Node::Member { field, .. } => vec![&**field],
        _ => Vec::new(),
    })
}

fn check_texts(program: &Program, text: &str, cited: &Citations, patterns: &Patterns) -> Check {
    let mut rest = text.to_string();
    for url in &cited.urls {
        rest = rest.replace(&format!("\"{url}\""), "\"\"");
        rest = rest.replace(&format!("'{url}'"), "''");
    }
    let mut held = texts(program, cited);
    if patterns.address.is_match(&rest) || held.any(|text| patterns.address.is_match(text)) {
        return refuse_address();
    }
    if program.has(Fault::NoRoot) {
        return refuse(
            "it binds no 'root' to a component, so it would render nothing at all",
            "Begin with a line binding root, such as root = Col([title, chart]).",
        );
    }
    if texts(program, cited).any(|text| patterns.markup.is_match(text)) {
        return refuse(
            "a string in it holds HTML, a script, a link or an event handler, and a view draws strings only as text",
            "Write plain words. Draw shapes with Svg and its own shape components, which take no link, script or event.",
        );
    }
    Ok(())
}

fn check_calls(program: &Program, known: &Library) -> Check {
    let mut unknown: BTreeSet<&str> = BTreeSet::new();
    for (_, _, call) in program.calls() {
        let name = &*call.name;
        if call.at {
            check_function(program, call, known)?;
        } else if name == "Mutation" {
            return refuse(
                "it holds a Mutation, and nothing in a view writes",
                "Remove the Mutation.",
            );
        } else if MAPS.contains(&name) {
            return refuse(
                "it draws a map, and OpenAlgo Desktop shows none",
                "Rank the places with Leaderboard(labels, values) in a root = Dashboard([...]) view, or list them in a Table. Do not draw the map with Svg either.",
            );
        } else if call.is_component() && !known.components.contains(name) {
            unknown.insert(name);
        }
    }
    if !unknown.is_empty() {
        let names: Vec<&str> = unknown.iter().take(6).copied().collect();
        return refuse(
            format!("it uses {}, which this chat cannot draw", names.join(", ")),
            unknown_fix(&unknown, known),
        );
    }
    if holds_inline_query(program) {
        return refuse(
            "it writes a Query inside another expression",
            "Give each Query its own line, e.g. q = Query(...), and read q in the component.",
        );
    }
    Ok(())
}

fn check_function(program: &Program, call: &Call, known: &Library) -> Check {
    let name = &*call.name;
    if BUILTIN_FUNCTIONS.contains(&name) || name == "Action" || known.functions.contains(name) {
        return Ok(());
    }
    if name == "Run" {
        return check_run(program, call);
    }
    if ALLOWED_ACTIONS.contains(&name) || known.actions.iter().any(|action| action == name) {
        return Ok(());
    }
    let own: Vec<String> = known.actions.iter().map(|a| format!("@{a}")).collect();
    refuse(
        format!("@{name} is not an action or function a view has"),
        format!(
            "Use @ToAssistant, @Set, @Reset, @Run, the listed @functions, or {}.",
            own.join(", ")
        ),
    )
}

fn unknown_fix(unknown: &BTreeSet<&str>, known: &Library) -> String {
    let (other, topic) = if known.root == DASHBOARD {
        (COL, "openui")
    } else {
        (DASHBOARD, "dashboard")
    };
    let root = &known.root;
    let is_other = library(other).is_some_and(|library| {
        unknown
            .iter()
            .all(|name| library.components.contains(*name))
    });
    if is_other {
        return format!(
            "Those are parts of the other library: write the view as root = {other}([...]), as {UI_GUIDE_TOOL} topic {topic} shows, or use only the components {UI_GUIDE_TOOL} lists for root = {root}(."
        );
    }
    format!("Use only the components {UI_GUIDE_TOOL} lists.")
}

fn check_run(program: &Program, call: &Call) -> Check {
    let is_query = |target: &N| match &**target {
        Node::Ref(name) => {
            let statement = program.statements.get(name);
            statement.is_some_and(|statement| statement.kind == Kind::Query)
        }
        _ => false,
    };
    if call.args.iter().all(is_query) {
        return Ok(());
    }
    refuse(
        "@Run names something other than a Query, and a view runs nothing else",
        "Pass @Run the name of a Query statement, e.g. @Run(pos).",
    )
}

fn check_arguments(program: &Program, known: &Library) -> Check {
    for (statement, _, call) in program.calls() {
        let Some(parameters) = known.parameters.get(&*call.name).filter(|_| !call.at) else {
            continue;
        };
        let place = Place {
            component: &call.name,
            statement,
            parameters,
        };
        if call.args.len() > parameters.len() {
            return refuse(
                format!(
                    "the {place} takes {} arguments and it passes {}",
                    parameters.len(),
                    call.args.len()
                ),
                format!("Pass them in this order: {}.", place.signature()),
            );
        }
        for (at, parameter) in parameters.iter().enumerate() {
            let passed = call.args.get(at);
            let passed = passed.map(|passed| resolved(&program.statements, passed));
            check_argument(&place, parameter, passed.as_deref())?;
        }
    }
    Ok(())
}

/// A component's call, written out only when it is refused.
struct Place<'a> {
    component: &'a str,
    statement: &'a str,
    parameters: &'a [Parameter],
}

impl fmt::Display for Place<'_> {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(out, "{} in statement {}", self.component, self.statement)
    }
}

impl Place<'_> {
    fn signature(&self) -> String {
        let listed = self.parameters.iter().map(|parameter| {
            let optional = if parameter.required { "" } else { "?" };
            format!("{}{optional}", parameter.name)
        });
        let listed: Vec<String> = listed.collect();
        format!("{}({})", self.component, listed.join(", "))
    }
}

fn check_argument(place: &Place<'_>, parameter: &Parameter, passed: Option<&Node>) -> Check {
    let name = &parameter.name;
    let Some(passed) = passed.filter(|node| !matches!(node, Node::Lit(Literal::Null))) else {
        if !parameter.required {
            return Ok(());
        }
        return refuse(
            format!("the {place} has no {name}, which it needs"),
            format!(
                "Pass every argument without a ?, in this order: {}.",
                place.signature()
            ),
        );
    };
    let (Some(words), Node::Lit(value)) = (&parameter.words, passed) else {
        return Ok(());
    };
    let is_taken = |value: &Literal| match value {
        Literal::Text(text) => words.iter().any(|word| **word == **text),
        _ => false,
    };
    if is_taken(value) {
        return Ok(());
    }
    let shown = match value {
        Literal::Text(text) => serde_json::Value::from(&**text).to_string(),
        Literal::Number(number) => number_text(*number),
        Literal::Flag(flag) => flag.to_string(),
        Literal::Null => "null".to_string(),
    };
    let allowed: Vec<String> = words.iter().map(|word| format!("\"{word}\"")).collect();
    refuse(
        format!("the {place} sets {name} to {shown}, which it does not draw"),
        format!("Write one of {} for {name}.", allowed.join(", ")),
    )
}

/// Check every Query, and take out those that read a connector.
fn check_queries(program: &Program, budget: &Budget) -> Result<Vec<ConnectorRead>, Refusal> {
    let mut connectors = Vec::new();
    for (name, statement) in &program.statements {
        if let Some(call) = statement.value.call() {
            if statement.kind == Kind::Query {
                connectors.extend(check_query(name, call, budget)?);
            }
        }
    }
    Ok(connectors)
}

fn check_query(name: &str, call: &Call, budget: &Budget) -> Result<Option<ConnectorRead>, Refusal> {
    let place = format!("Query {name}");
    let mut args = call.args.iter();
    let tool = match args.next() {
        Some(tool) => scalar(tool, None, budget)?,
        None => None,
    };
    let Some(tool) = tool.as_ref().and_then(|tool| tool.text()) else {
        return refuse(
            format!("{place} names its read with an expression"),
            "Name it with a plain string.",
        );
    };
    check_readable(&place, tool)?;
    let sent = args.next();
    if sent.is_some_and(|args| !matches!(**args, Node::Obj(_))) {
        return refuse(
            format!("{place} passes its arguments as something other than {{...}}"),
            "Pass them as an object, e.g. {symbol: \"NIFTY\", exchange: \"NSE_INDEX\"}.",
        );
    }
    let holds_data = match args.next() {
        Some(defaults) => {
            let defaults = constant(defaults, None, budget)?;
            defaults.is_none_or(|defaults| !defaults.is_empty_shape())
        }
        None => false,
    };
    if holds_data {
        return refuse(
            format!("{place} has defaults that hold data, which the card would show as if read"),
            "Give the default its result's shape with empty lists and no figures, as Default values for Query results lists it: {positions: []} for positions, or {} or [].",
        );
    }
    check_refresh(&place, tool, args.next(), budget)?;
    connectors::read_of(&place, tool, sent, budget)
}

fn check_readable(place: &str, tool: &str) -> Check {
    if is_server_read(tool) || is_live_field(tool) || connector_tool(tool).is_some() {
        return Ok(());
    }
    let fix = if is_card(tool) {
        "Draw that with its market component instead.".to_string()
    } else {
        let names: Vec<&str> = query_names().into_iter().collect();
        format!(
            "Read one of: {}, or mcp:<connector>/<tool> for a connector tool set to Allow.",
            names.join(", ")
        )
    };
    refuse(
        format!("{place} reads {}, which a view cannot read", repr_str(tool)),
        fix,
    )
}

fn check_refresh(place: &str, tool: &str, refresh: Option<&N>, budget: &Budget) -> Check {
    let refresh = match refresh.filter(|node| !matches!(***node, Node::Lit(Literal::Null))) {
        Some(node) => scalar(node, None, budget)?.and_then(|refresh| refresh.number()),
        None => Some(0.0),
    };
    let Some(refresh) = refresh else {
        return refuse(
            format!("{place} sets its refresh with an expression"),
            "Use a plain number of seconds.",
        );
    };
    if is_live_field(tool) {
        if refresh == 1.0 {
            return Ok(());
        }
        return refuse(
            format!("{place} reads a live field without refresh 1"),
            format!(
                "Pass 1 as the fourth argument: Query({}, {{...}}, {{}}, 1).",
                repr_str(tool)
            ),
        );
    }
    if refresh != 0.0 && refresh < f64::from(MIN_REFRESH_SECONDS) {
        return refuse(
            format!("{place} reruns every {refresh} seconds, faster than a server read may"),
            format!("Use 0, or {MIN_REFRESH_SECONDS} or more; for ticking prices read live_quote or live_ltp with refresh 1."),
        );
    }
    Ok(())
}

/// The nodes directly under `node` that stand for a call, through the names
/// they read.
pub(super) fn listed_calls(program: &Program, node: &N) -> Vec<N> {
    let listed = resolved(&program.statements, node);
    let Node::Arr(_) = &*listed else {
        return Vec::new();
    };
    let each = children(&listed).into_iter();
    each.map(|item| resolved(&program.statements, item))
        .filter(|item| item.call().is_some())
        .collect()
}
