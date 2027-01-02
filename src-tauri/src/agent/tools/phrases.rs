//! Every tool of the Agent, said the way a trader would say it (the web's
//! `services/agent/tool_phrases.py`, openalgo#2779).
//!
//! The line under a running answer reads "Checking the NIFTY price", never
//! `get_quotes` and never its arguments as JSON. Each tool has a row here,
//! built from its arguments, and a kind of step that names no symbol, query
//! or file, so the list of chats may show it.
//!
//! A symbol, an underlying or an indicator is shown only when it looks like
//! one; a query is quoted, cut short and masked. A tool without a row reads
//! as plain work, and `every_tool_has_words` fails for it.

use crate::agent::contract::frames::Step;
use crate::agent::redact::{redact_secrets, REDACTED};
use serde_json::{Map, Value};

/// What a tool is doing, for one call.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Working {
    pub phrase: String,
    pub step: Step,
}

type Args = Map<String, Value>;

/// The longest quoted query in a phrase.
const QUERY_MAX: usize = 32;

/// How a row makes its words.
enum Say {
    Plain(&'static str),
    /// `with` names the symbol under `key` in place of `{}`; `without` is
    /// said when it does not look like one.
    About {
        key: &'static str,
        with: &'static str,
        without: &'static str,
    },
    /// Made from the arguments by this.
    By(fn(&Args) -> String),
}

use Say::{By, Plain};

const fn about(key: &'static str, with: &'static str, without: &'static str) -> Say {
    Say::About { key, with, without }
}

/// Every tool, by the name its frames carry.
const PHRASES: &[(&str, Step, Say)] = &[
    // Account
    ("get_funds", Step::Account, Plain("Checking your funds")),
    (
        "get_positions",
        Step::Account,
        Plain("Looking at your positions"),
    ),
    (
        "get_holdings",
        Step::Account,
        Plain("Looking at your holdings"),
    ),
    (
        "get_orderbook",
        Step::Account,
        Plain("Reading your order book"),
    ),
    (
        "get_tradebook",
        Step::Account,
        Plain("Reading your trade book"),
    ),
    (
        "get_open_position",
        Step::Account,
        about(
            "symbol",
            "Checking your {} position",
            "Checking an open position",
        ),
    ),
    (
        "get_order_status",
        Step::Account,
        Plain("Checking an order's status"),
    ),
    // Questions
    ("ask_trader", Step::Asking, Plain("Writing you a question")),
    // Chart panel
    ("read_chart", Step::Charts, Plain("Reading the chart")),
    ("analyse_chart", Step::Charts, Plain("Studying the chart")),
    (
        "find_patterns",
        Step::Charts,
        Plain("Looking for chart patterns"),
    ),
    (
        "draw_levels",
        Step::Charts,
        Plain("Drawing levels on the chart"),
    ),
    ("draw_trendline", Step::Charts, Plain("Drawing a trendline")),
    (
        "draw_zone",
        Step::Charts,
        Plain("Marking a zone on the chart"),
    ),
    (
        "clear_drawings",
        Step::Charts,
        Plain("Clearing the chart drawings"),
    ),
    (
        "list_chart_indicators",
        Step::Charts,
        Plain("Looking through chart indicators"),
    ),
    (
        "add_chart_indicator",
        Step::Charts,
        Plain("Adding an indicator to the chart"),
    ),
    (
        "remove_chart_indicator",
        Step::Charts,
        Plain("Removing a chart indicator"),
    ),
    // Building
    ("validate_flow", Step::Building, Plain("Checking a flow")),
    ("save_flow", Step::Building, Plain("Saving a flow")),
    (
        "run_backtest",
        Step::Analysis,
        about(
            "symbol",
            "Backtesting a strategy on {}",
            "Backtesting a strategy",
        ),
    ),
    (
        "indicator_help",
        Step::Reading,
        Plain("Reading about indicators"),
    ),
    (
        "list_openscripts",
        Step::Building,
        Plain("Looking through your OpenScripts"),
    ),
    (
        "save_openscript",
        Step::Building,
        Plain("Saving an OpenScript"),
    ),
    // Indicators
    (
        "list_indicators",
        Step::Analysis,
        Plain("Looking through indicators"),
    ),
    (
        "describe_indicator",
        Step::Analysis,
        Plain("Reading about an indicator"),
    ),
    ("compute_indicator", Step::Analysis, By(compute)),
    (
        "compute_indicators_batch",
        Step::Analysis,
        about(
            "symbol",
            "Working out indicators on {}",
            "Working out indicators",
        ),
    ),
    ("scan_symbols", Step::Analysis, By(scan)),
    // Market
    (
        "show_instrument",
        Step::Prices,
        about("symbol", "Pulling up {}", "Pulling up an instrument"),
    ),
    ("stream_quotes", Step::Prices, By(stream_quotes)),
    (
        "stream_combo",
        Step::Prices,
        about(
            "underlying",
            "Opening a live {} combo",
            "Opening a live combo",
        ),
    ),
    (
        "get_quote",
        Step::Prices,
        about("symbol", "Checking the {} price", "Checking a price"),
    ),
    ("get_quotes", Step::Prices, By(quotes)),
    (
        "get_depth",
        Step::Prices,
        about(
            "symbol",
            "Reading the {} market depth",
            "Reading the market depth",
        ),
    ),
    (
        "get_history",
        Step::Prices,
        about(
            "symbol",
            "Reading {} price history",
            "Reading price history",
        ),
    ),
    (
        "get_intervals",
        Step::Prices,
        Plain("Checking the chart intervals"),
    ),
    // Memory and skills
    ("memory_update", Step::Memory, Plain("Noting that down")),
    (
        "memory_search",
        Step::Memory,
        Plain("Looking through its notes"),
    ),
    ("skill_manage", Step::Memory, Plain("Updating a skill")),
    (
        "propose_setup",
        Step::Planning,
        Plain("Writing its setup for you to read"),
    ),
    // Coming back
    (
        "check_back",
        Step::Planning,
        Plain("Setting a time to look again"),
    ),
    (
        "watch_price",
        Step::Planning,
        about("symbol", "Setting a watch on {}", "Setting a price watch"),
    ),
    (
        "watch_order",
        Step::Planning,
        Plain("Setting a watch on an order"),
    ),
    // Automations
    (
        "routine_manage",
        Step::Building,
        Plain("Working on an automation"),
    ),
    (
        "routine_resume",
        Step::Building,
        Plain("Resuming an automation"),
    ),
    (
        "routine_delete",
        Step::Building,
        Plain("Deleting an automation"),
    ),
    // Reading up
    (
        "get_skill_instructions",
        Step::Reading,
        Plain("Reading a skill"),
    ),
    (
        "get_skill_reference",
        Step::Reading,
        Plain("Reading a skill's notes"),
    ),
    (
        "usage_report",
        Step::Reading,
        Plain("Reading the agent's usage"),
    ),
    (
        "read_ui_guide",
        Step::Reading,
        Plain("Reading how to draw a view"),
    ),
    (
        "read_sdk_guide",
        Step::Reading,
        Plain("Reading the OpenAlgo guide"),
    ),
    (
        "show_setting",
        Step::Reading,
        Plain("Finding the setting for that"),
    ),
    (
        "show_skill_setting",
        Step::Reading,
        Plain("Finding the setting for that"),
    ),
    (
        "describe_tools",
        Step::Reading,
        Plain("Looking through its tools"),
    ),
    ("call_tool", Step::Working, Plain("Working on it")),
    // Views and charts
    ("render_ui", Step::Charts, Plain("Drawing a view")),
    ("show_data", Step::Charts, Plain("Drawing the figures")),
    (
        "plot_combined_premium",
        Step::Charts,
        about(
            "underlying",
            "Charting the {} premium",
            "Charting a combined premium",
        ),
    ),
    (
        "plot_payoff",
        Step::Charts,
        about("underlying", "Drawing the {} payoff", "Drawing the payoff"),
    ),
    (
        "plot_price_chart",
        Step::Charts,
        about("symbol", "Charting {}", "Drawing a price chart"),
    ),
    (
        "plot_open_interest",
        Step::Charts,
        about(
            "underlying",
            "Charting {} open interest",
            "Charting open interest",
        ),
    ),
    (
        "plot_gamma_exposure",
        Step::Charts,
        about(
            "underlying",
            "Charting {} gamma exposure",
            "Charting gamma exposure",
        ),
    ),
    (
        "plot_volatility_surface",
        Step::Charts,
        about(
            "underlying",
            "Charting the {} volatility surface",
            "Charting a volatility surface",
        ),
    ),
    // Options
    (
        "get_option_chain",
        Step::Options,
        about(
            "underlying",
            "Reading the {} option chain",
            "Reading an option chain",
        ),
    ),
    (
        "get_option_symbol",
        Step::Options,
        about("underlying", "Finding the {} option", "Finding an option"),
    ),
    (
        "get_option_greeks",
        Step::Options,
        about(
            "symbol",
            "Working out the {} greeks",
            "Working out the greeks",
        ),
    ),
    (
        "get_synthetic_future",
        Step::Options,
        about(
            "underlying",
            "Working out the {} synthetic future",
            "Working out a synthetic future",
        ),
    ),
    // Orders
    ("place_order", Step::Orders, Plain("Preparing your order")),
    (
        "place_smart_order",
        Step::Orders,
        Plain("Preparing your order"),
    ),
    (
        "modify_order",
        Step::Orders,
        Plain("Preparing the order change"),
    ),
    ("cancel_order", Step::Orders, Plain("Cancelling an order")),
    (
        "cancel_all_orders",
        Step::Orders,
        Plain("Cancelling your orders"),
    ),
    (
        "close_position",
        Step::Orders,
        about("symbol", "Closing your {} position", "Closing a position"),
    ),
    (
        "close_all_positions",
        Step::Orders,
        Plain("Closing your positions"),
    ),
    // Symbols
    ("search_symbols", Step::Symbols, By(search)),
    (
        "get_symbol",
        Step::Symbols,
        about("symbol", "Looking up {}", "Looking up a symbol"),
    ),
    (
        "get_expiry_dates",
        Step::Symbols,
        about("symbol", "Checking {} expiries", "Checking expiries"),
    ),
    // The web
    ("web_search", Step::Web, By(web_search)),
    ("web_research", Step::Web, By(web_research)),
    ("web_fetch", Step::Web, By(web_fetch)),
    // Connectors, which say their own name ([`in_connector`])
    (
        "list_mcp_tools",
        Step::Connector,
        Plain("Looking at a connector"),
    ),
    (
        "call_mcp_tool",
        Step::Connector,
        Plain("Working in a connector"),
    ),
    (
        "request_mcp_action",
        Step::Connector,
        Plain("Asking to act in a connector"),
    ),
    ("show_media", Step::Connector, Plain("Showing a picture")),
];

/// The names of every tool with a row.
pub fn names() -> impl Iterator<Item = &'static str> {
    PHRASES.iter().map(|(name, ..)| *name)
}

/// What a call of `name` with `args` is doing; never the tool's name.
pub fn working(name: &str, args: &Args) -> Working {
    let Some((_, step, say)) = PHRASES.iter().find(|(known, ..)| *known == name) else {
        return Working {
            phrase: "Working on it".into(),
            step: Step::Working,
        };
    };
    let phrase = match say {
        Say::Plain(words) => words.to_string(),
        Say::About { key, with, without } => or_else(with, symbol(args.get(*key)), without),
        Say::By(words) => words(args),
    };
    Working {
        phrase,
        step: *step,
    }
}

/// What a connector's tool is doing, the connector named; `name` is ours.
pub fn in_connector(name: &str, title: &str) -> Working {
    let title: String = title.trim().chars().take(40).collect();
    let mut doing = working(name, &Args::new());
    if !title.is_empty() {
        doing.phrase = match name {
            "list_mcp_tools" => format!("Looking at what {} can do", title),
            "request_mcp_action" => format!("Asking to act in {}", title),
            _ => format!("Working in {}", title),
        };
    }
    doing
}

/// `with` holding the value, or `without` when there is none to show.
fn or_else(with: &str, value: Option<String>, without: &str) -> String {
    value.map_or_else(|| without.to_string(), |v| with.replace("{}", &v))
}

/// An argument as a symbol, or none when it does not look like one.
fn symbol(value: Option<&Value>) -> Option<String> {
    let text = value?.as_str()?.trim().to_uppercase();
    let plain = |c: char| c.is_ascii_uppercase() || c.is_ascii_digit();
    let looks_like_one = text.len() <= 30
        && text.starts_with(plain)
        && text.chars().all(|c| plain(c) || "&_.-".contains(c));
    looks_like_one.then_some(text)
}

/// The showable symbols of a list of symbols or `{symbol, exchange}` items,
/// and how many it holds.
fn symbols(args: &Args) -> (Vec<String>, usize) {
    let listed = args.get("symbols").and_then(Value::as_array);
    let listed = listed.map(Vec::as_slice).unwrap_or_default();
    let shown = listed
        .iter()
        .filter_map(|item| symbol(Some(item.get("symbol").unwrap_or(item))))
        .collect();
    (shown, listed.len())
}

/// A query in quotes, masked and cut short; none when there is none.
fn quoted(value: Option<&Value>) -> Option<String> {
    let masked = redact_secrets(value?.as_str()?).replace(REDACTED, "redacted");
    let text = masked.split_whitespace().collect::<Vec<_>>().join(" ");
    if text.is_empty() {
        return None;
    }
    if text.chars().count() <= QUERY_MAX {
        return Some(format!("\u{201c}{}\u{201d}", text));
    }
    let head: String = text.chars().take(QUERY_MAX - 1).collect();
    let words = head.rsplit_once(' ').map_or(head.as_str(), |(w, _)| w);
    Some(format!("\u{201c}{}\u{2026}\u{201d}", words.trim_end()))
}

/// The host of a web address, without `www.`.
fn site(value: Option<&Value>) -> Option<String> {
    let url = url::Url::parse(value?.as_str()?.trim()).ok()?;
    let host = url.host_str()?;
    let host = host.strip_prefix("www.").unwrap_or(host);
    (!host.is_empty()).then(|| host.chars().take(40).collect())
}

fn indicator(value: Option<&Value>) -> Option<String> {
    let text = value?.as_str()?.trim();
    let looks_like_one = text.len() <= 24
        && text.starts_with(|c: char| c.is_ascii_alphabetic())
        && text
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == ' ');
    let text = looks_like_one.then(|| text.replace('_', " "))?;
    Some(if text.len() <= 5 {
        text.to_uppercase()
    } else {
        text
    })
}

fn quotes(args: &Args) -> String {
    let (shown, count) = symbols(args);
    match (count, shown.as_slice()) {
        (3.., _) => format!("Checking {} prices", count),
        (2, [one, other]) => format!("Checking {} and {} prices", one, other),
        (2, _) => "Checking two prices".into(),
        (_, [one, ..]) => format!("Checking the {} price", one),
        _ => "Checking a price".into(),
    }
}

fn scan(args: &Args) -> String {
    match symbols(args).1 {
        count @ 2.. => format!("Scanning {} symbols", count),
        _ => "Scanning symbols".into(),
    }
}

fn stream_quotes(args: &Args) -> String {
    match symbols(args) {
        (_, count @ 2..) => format!("Opening live prices for {} symbols", count),
        (mut shown, _) => or_else("Opening live {} prices", shown.pop(), "Opening live prices"),
    }
}

fn compute(args: &Args) -> String {
    match (indicator(args.get("indicator")), symbol(args.get("symbol"))) {
        (Some(name), Some(on)) => format!("Working out {} on {}", name, on),
        (Some(name), None) => format!("Working out {}", name),
        (None, on) => or_else(
            "Working out an indicator on {}",
            on,
            "Working out an indicator",
        ),
    }
}

fn search(args: &Args) -> String {
    or_else(
        "Looking up {}",
        quoted(args.get("query")),
        "Looking up symbols",
    )
}

fn web_search(args: &Args) -> String {
    or_else(
        "Searching the web for {}",
        quoted(args.get("query")),
        "Searching the web",
    )
}

fn web_research(args: &Args) -> String {
    or_else(
        "Researching {}",
        quoted(args.get("question")),
        "Researching",
    )
}

fn web_fetch(args: &Args) -> String {
    or_else("Reading {}", site(args.get("url")), "Reading a page")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agent::contract::frames::STATUS_PHRASE_MAX;
    use crate::agent::run::status::names_or_reads_as_code;
    use crate::agent::tools::specs;
    use serde_json::json;

    fn say(name: &str, args: Value) -> (String, Step) {
        let doing = working(name, args.as_object().unwrap());
        (doing.phrase, doing.step)
    }

    /// The web's `test_every_tool_a_bot_can_run_has_words_a_trader_would_use`:
    /// a tool added without a row fails here.
    #[test]
    fn every_tool_has_words() {
        let offered = specs::names();
        assert!(offered.len() > 60, "{}", offered.len());
        let missing: Vec<&String> = offered
            .iter()
            .filter(|n| !names().any(|known| known == n.as_str()))
            .collect();
        assert!(missing.is_empty(), "{:?}", missing);
        for name in names() {
            let (phrase, _) = say(name, json!({}));
            assert!(
                !phrase.contains('_') && !phrase.contains(name),
                "{}",
                phrase
            );
            assert!(phrase.starts_with(|c: char| c.is_ascii_uppercase()));
            assert!(phrase.chars().count() <= STATUS_PHRASE_MAX, "{}", phrase);
            assert!(!names_or_reads_as_code(&phrase), "{}: {}", name, phrase);
        }
        let mut rows: Vec<&str> = names().collect();
        rows.sort_unstable();
        rows.dedup();
        assert_eq!(rows.len(), names().count(), "a tool has two rows");
    }

    /// The web's `test_a_tool_is_said_from_its_arguments`.
    #[test]
    fn a_tool_is_said_from_its_arguments() {
        for (name, args, phrase, step) in [
            (
                "get_quotes",
                json!({"symbols": [{"symbol": "NIFTY", "exchange": "NSE_INDEX"}]}),
                "Checking the NIFTY price",
                Step::Prices,
            ),
            (
                "get_quotes",
                json!({"symbols": [{"symbol": "NIFTY"}, {"symbol": "BANKNIFTY"}]}),
                "Checking NIFTY and BANKNIFTY prices",
                Step::Prices,
            ),
            (
                "get_quotes",
                json!({"symbols": [{"symbol": "A"}, {"symbol": "B"}, {"symbol": "C"}]}),
                "Checking 3 prices",
                Step::Prices,
            ),
            (
                "get_quotes",
                json!({"symbols": [{"symbol": "A"}, {"symbol": "{b}"}]}),
                "Checking two prices",
                Step::Prices,
            ),
            (
                "get_quote",
                json!({"symbol": "reliance", "exchange": "NSE"}),
                "Checking the RELIANCE price",
                Step::Prices,
            ),
            (
                "get_option_chain",
                json!({"underlying": "NIFTY", "exchange": "NSE_INDEX"}),
                "Reading the NIFTY option chain",
                Step::Options,
            ),
            (
                "get_positions",
                json!({}),
                "Looking at your positions",
                Step::Account,
            ),
            (
                "place_order",
                json!({"symbol": "SBIN", "quantity": 1}),
                "Preparing your order",
                Step::Orders,
            ),
            (
                "web_search",
                json!({"query": "nifty outlook"}),
                "Searching the web for \u{201c}nifty outlook\u{201d}",
                Step::Web,
            ),
            (
                "web_fetch",
                json!({"url": "https://www.nseindia.com/market"}),
                "Reading nseindia.com",
                Step::Web,
            ),
            (
                "compute_indicator",
                json!({"symbol": "NIFTY", "indicator": "rsi"}),
                "Working out RSI on NIFTY",
                Step::Analysis,
            ),
            (
                "close_position",
                json!({"symbol": "SBIN"}),
                "Closing your SBIN position",
                Step::Orders,
            ),
        ] {
            assert_eq!(say(name, args), (phrase.to_string(), step), "{}", name);
        }
    }

    #[test]
    fn a_connector_is_named_and_an_unknown_tool_is_plain_work() {
        let connector = |name: &str, title: &str| in_connector(name, title).phrase;
        assert_eq!(
            connector("call_mcp_tool", "Market Pulse"),
            "Working in Market Pulse"
        );
        assert_eq!(
            connector("list_mcp_tools", "Market Pulse"),
            "Looking at what Market Pulse can do"
        );
        assert_eq!(connector("call_mcp_tool", " "), "Working in a connector");
        assert_eq!(
            say("mcp__x__strange_tool", json!({"a": 1})),
            ("Working on it".to_string(), Step::Working)
        );
    }

    /// The web's `test_arguments_that_do_not_look_like_a_symbol_or_carry_a_
    /// secret_are_never_shown`.
    #[test]
    fn an_argument_that_is_no_symbol_or_holds_a_secret_is_not_shown() {
        for odd in [json!("{\"a\": 1}"), json!(["NIFTY"]), json!("NIFTY FUT")] {
            assert_eq!(
                say("get_quote", json!({"symbol": odd})).0,
                "Checking a price"
            );
        }
        let secret = ["sk-", &"a".repeat(24)].concat();
        let (phrase, _) = say("web_search", json!({"query": format!("key {}", secret)}));
        assert_eq!(phrase, "Searching the web for \u{201c}key redacted\u{201d}");
        let (long, _) = say("web_search", json!({"query": "word ".repeat(40)}));
        assert!(long.chars().count() <= STATUS_PHRASE_MAX && long.ends_with("\u{2026}\u{201d}"));
    }
}
