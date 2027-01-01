//! What a card or a view in an answer may read (the web's
//! `services/agent/views.py`).
//!
//! - **A registry, not a proxy.** Every entry names one read tool of one
//!   toolkit. No order, money or settings tool is listed, and nothing reaches
//!   a tool by a name the request supplied.
//! - **Arguments are checked twice**: here against the entry's own parameters
//!   (names, types, sizes), then by the tool's own argument guard, exactly as
//!   a model's call is.

use crate::agent::contract::tool::ToolGroup;
use crate::agent::tools::{account, market, option_viz, options, symbols};
use serde_json::{Map, Value};
use std::collections::BTreeSet;

/// Longest text, longest list and deepest nesting an argument may have.
const MAX_STRING_CHARS: usize = 120;
const MAX_LIST_ITEMS: usize = 40;
const MAX_KEY_CHARS: usize = 40;
const MAX_DEPTH: usize = 3;

/// Longest line naming what was read.
const MAX_SUBJECT_CHARS: usize = 120;

/// A read that is not served, with the HTTP status and the trader's words.
#[derive(Debug, Clone, PartialEq)]
pub struct ViewRefused {
    pub status: u16,
    pub message: String,
    pub state: RefusedState,
}

/// Why a read did not answer, as the card says it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RefusedState {
    Refused,
    Off,
    Failed,
    NoData,
    TooLarge,
}

impl RefusedState {
    pub fn as_str(self) -> &'static str {
        match self {
            RefusedState::Refused => "refused",
            RefusedState::Off => "off",
            RefusedState::Failed => "failed",
            RefusedState::NoData => "no_data",
            RefusedState::TooLarge => "too_large",
        }
    }
}

impl ViewRefused {
    /// Arguments a view may not send.
    fn arguments(message: String) -> ViewRefused {
        ViewRefused {
            status: 422,
            message,
            state: RefusedState::Refused,
        }
    }
}

/// The JSON type of one argument.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Text,
    Whole,
    Flag,
    List,
    /// Text that is one of these.
    OneOf(&'static [&'static str]),
}

/// One argument a read takes, by the tool's own name for it.
struct Param {
    name: &'static str,
    kind: Kind,
    required: bool,
}

/// How the tool's answer becomes the figures a card gets.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Figures {
    /// As the tool answered.
    AsRead,
    /// With the price a line of these candles is coloured against.
    WithReference,
    /// A chain as call and put open interest by strike.
    OpenInterest,
    /// The premium chart the tool drew, as rows of `{time, value}`.
    Premium,
}

const fn needed(name: &'static str, kind: Kind) -> Param {
    Param {
        name,
        kind,
        required: true,
    }
}

const fn optional(name: &'static str, kind: Kind) -> Param {
    Param {
        name,
        kind,
        required: false,
    }
}

/// One entry of the registry.
pub struct View {
    pub name: &'static str,
    /// The trader's word for it on the card's source line.
    pub label: &'static str,
    /// The toolkit whose tool it runs.
    pub group: &'static ToolGroup,
    pub tool: &'static str,
    params: &'static [Param],
    /// The arguments the source line names, such as the symbol.
    subject: &'static [&'static str],
    pub figures: Figures,
}

const INSTRUMENT: &[Param] = &[needed("symbol", Kind::Text), needed("exchange", Kind::Text)];
const INSTRUMENTS: &[Param] = &[needed("symbols", Kind::List)];
const CANDLES: &[Param] = &[
    needed("symbol", Kind::Text),
    needed("exchange", Kind::Text),
    optional("interval", Kind::Text),
    optional("start_date", Kind::Text),
    optional("end_date", Kind::Text),
    optional("sessions", Kind::Whole),
];

const EXPIRIES: &[Param] = &[
    needed("symbol", Kind::Text),
    needed("exchange", Kind::Text),
    needed("instrument_type", Kind::OneOf(&["options", "futures"])),
];
const SEARCH: &[Param] = &[
    needed("query", Kind::Text),
    optional("exchange", Kind::Text),
];
const CHAIN: &[Param] = &[
    needed("underlying", Kind::Text),
    needed("exchange", Kind::Text),
    needed("expiry_date", Kind::Text),
    optional("strike_count", Kind::Whole),
    optional("with_greeks", Kind::Flag),
];
const CHAIN_OI: &[Param] = &[
    needed("underlying", Kind::Text),
    needed("exchange", Kind::Text),
    needed("expiry_date", Kind::Text),
    optional("strike_count", Kind::Whole),
];
const PREMIUM: &[Param] = &[
    optional("underlying", Kind::Text),
    optional("exchange", Kind::Text),
    optional("expiry_date", Kind::Text),
    optional("legs", Kind::List),
    optional("interval", Kind::Text),
    optional("days", Kind::Whole),
];

/// A market read, answered as the tool answers.
const fn market_view(
    name: &'static str,
    label: &'static str,
    tool: &'static str,
    params: &'static [Param],
    subject: &'static [&'static str],
) -> View {
    View {
        name,
        label,
        group: &market::GROUP,
        tool,
        params,
        subject,
        figures: Figures::AsRead,
    }
}

/// A read of the trader's account, which takes no arguments.
const fn account_view(name: &'static str, label: &'static str, tool: &'static str) -> View {
    View {
        name,
        label,
        group: &account::GROUP,
        tool,
        params: &[],
        subject: &[],
        figures: Figures::AsRead,
    }
}

pub(super) static VIEWS: [View; 16] = [
    market_view("quotes", "Quote", "get_quote", INSTRUMENT, &["symbol"]),
    market_view(
        "multi_quotes",
        "Quotes",
        "get_quotes",
        INSTRUMENTS,
        &["symbols"],
    ),
    market_view(
        "depth",
        "Market depth",
        "get_depth",
        INSTRUMENT,
        &["symbol"],
    ),
    View {
        figures: Figures::WithReference,
        ..market_view(
            "history",
            "Candles",
            "get_history",
            CANDLES,
            &["symbol", "interval"],
        )
    },
    market_view("intervals", "Intervals", "get_intervals", &[], &[]),
    View {
        group: &symbols::GROUP,
        ..market_view(
            "expiries",
            "Expiries",
            "get_expiry_dates",
            EXPIRIES,
            &["symbol"],
        )
    },
    View {
        group: &symbols::GROUP,
        ..market_view(
            "symbol_search",
            "Symbol search",
            "search_symbols",
            SEARCH,
            &["query"],
        )
    },
    View {
        group: &options::GROUP,
        ..market_view(
            "option_chain",
            "Option chain",
            "get_option_chain",
            CHAIN,
            &["underlying", "expiry_date"],
        )
    },
    View {
        group: &options::GROUP,
        ..market_view(
            "option_greeks",
            "Greeks",
            "get_option_greeks",
            INSTRUMENT,
            &["symbol"],
        )
    },
    View {
        group: &options::GROUP,
        figures: Figures::OpenInterest,
        ..market_view(
            "oi_by_strike",
            "Open interest",
            "get_option_chain",
            CHAIN_OI,
            &["underlying", "expiry_date"],
        )
    },
    View {
        group: &option_viz::GROUP,
        figures: Figures::Premium,
        ..market_view(
            "combined_premium",
            "Combined premium",
            "plot_combined_premium",
            PREMIUM,
            &["underlying"],
        )
    },
    account_view("positions", "Positions", "get_positions"),
    account_view("holdings", "Holdings", "get_holdings"),
    account_view("order_book", "Order book", "get_orderbook"),
    account_view("trade_book", "Trade book", "get_tradebook"),
    account_view("funds", "Funds", "get_funds"),
];

/// The entry a card or a request names.
pub fn view(name: &str) -> Option<&'static View> {
    VIEWS.iter().find(|v| v.name == name)
}

impl View {
    /// The arguments, when they are this read's own, of its types and small.
    pub fn checked_args(&self, args: Option<&Value>) -> Result<Map<String, Value>, ViewRefused> {
        let empty = Map::new();
        let args = match args {
            None | Some(Value::Null) => &empty,
            Some(Value::Object(map)) => map,
            Some(_) => {
                return Err(ViewRefused::arguments(
                    "This view's arguments are not a set of named values.".into(),
                ))
            }
        };
        let extra: BTreeSet<&str> = args
            .keys()
            .map(String::as_str)
            .filter(|key| !self.params.iter().any(|p| p.name == *key))
            .collect();
        if !extra.is_empty() {
            let named: Vec<&str> = extra.into_iter().collect();
            let named: String = named.join(", ").chars().take(MAX_STRING_CHARS).collect();
            return Err(ViewRefused::arguments(format!(
                "{} does not take {}.",
                self.label, named
            )));
        }
        let mut out = Map::new();
        for param in self.params {
            if let Some(value) = self.checked(param, args.get(param.name))? {
                out.insert(param.name.into(), value);
            }
        }
        Ok(out)
    }

    fn checked(&self, param: &Param, value: Option<&Value>) -> Result<Option<Value>, ViewRefused> {
        let given = value.filter(|v| !v.is_null() && v.as_str() != Some(""));
        let Some(value) = given else {
            return match param.required {
                true => Err(ViewRefused::arguments(format!(
                    "{} needs {}.",
                    self.label, param.name
                ))),
                false => Ok(None),
            };
        };
        let right_type = match param.kind {
            Kind::Text | Kind::OneOf(_) => value.is_string(),
            Kind::Whole => value.is_i64() || value.is_u64(),
            Kind::Flag => value.is_boolean(),
            Kind::List => value.is_array(),
        };
        if !right_type || !bounded(value, 0) {
            return Err(ViewRefused::arguments(format!(
                "{}: {} has the wrong type or is too long.",
                self.label, param.name
            )));
        }
        match (param.kind, value.as_str()) {
            (Kind::OneOf(choices), Some(given)) if !choices.contains(&given) => {
                Err(ViewRefused::arguments(format!(
                    "{}: {} must be one of {}.",
                    self.label,
                    param.name,
                    choices.join(", ")
                )))
            }
            _ => Ok(Some(value.clone())),
        }
    }

    /// The trader's words for what one read is about, e.g. `Quote NIFTY`.
    pub fn subject_of(&self, args: &Map<String, Value>) -> String {
        let named = self
            .subject
            .iter()
            .filter_map(|name| match args.get(*name) {
                Some(Value::Array(items)) => instruments(items),
                Some(Value::String(text)) if !text.is_empty() => Some(text.clone()),
                _ => None,
            });
        let parts: Vec<String> = std::iter::once(self.label.to_string())
            .chain(named)
            .collect();
        parts.join(" ").chars().take(MAX_SUBJECT_CHARS).collect()
    }
}

/// The first three symbols of a list of instruments, and whether there are
/// more.
fn instruments(items: &[Value]) -> Option<String> {
    let symbols: Vec<&str> = items
        .iter()
        .filter_map(|item| item.get("symbol").unwrap_or(item).as_str())
        .collect();
    let more = if symbols.len() > 3 { " and more" } else { "" };
    let first = symbols
        .iter()
        .take(3)
        .copied()
        .collect::<Vec<_>>()
        .join(", ");
    (!symbols.is_empty()).then(|| format!("{first}{more}"))
}

/// Whether a value is small enough to travel as an argument.
fn bounded(value: &Value, depth: usize) -> bool {
    if depth > MAX_DEPTH {
        return false;
    }
    match value {
        Value::String(s) => s.chars().count() <= MAX_STRING_CHARS,
        Value::Array(items) => {
            items.len() <= MAX_LIST_ITEMS && items.iter().all(|v| bounded(v, depth + 1))
        }
        Value::Object(map) => {
            map.len() <= MAX_LIST_ITEMS
                && map
                    .iter()
                    .all(|(k, v)| k.chars().count() <= MAX_KEY_CHARS && bounded(v, depth + 1))
        }
        Value::Null | Value::Bool(_) | Value::Number(_) => true,
    }
}
