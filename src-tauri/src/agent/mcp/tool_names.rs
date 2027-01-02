//! Rules on MCP tool names that hold for every connector, whoever added it
//! (the web's `services/agent/mcp/tool_names.py`).
//!
//! **No connector tool may place, modify, cancel or exit an order, square
//! off a position, or move money or securities.** Orders go only through
//! OpenAlgo's own order tools, the trader's approval and the order limits.
//! [`is_trading_action`] is the one test of that, and the registry never
//! offers or calls a tool it names. It reads the name only, so it is a
//! backstop, not a proof: a server can call its order tool anything.
//!
//! A tool name also reaches the model outside a `<tool_result>` block (in a
//! correction naming the tools offered), so only a plain name
//! ([`is_plain`]) is ever listed.
//!
//! The rules read the name in snake case (`placeOrder`, `place-order` and
//! `broker.place_order` alike). A trading action is a name that:
//!
//! - contains `square_off`, `squareoff` or `withdraw`;
//! - has an action word among its parts and mentions an order, a position,
//!   holdings, funds, margin, a trade or a payout;
//! - has an action word glued to one of those, or to `all` (`placeorder`,
//!   `exitall`);
//! - is made of action words and `all` only (`sell`, `exit_all`);
//! - starts or ends with `buy` or `sell` (`buy_stock`).

/// A tool with one of these as a part is named for an action.
const ORDER_VERBS: [&str; 5] = ["place", "modify", "cancel", "exit", "transfer"];

/// Words that make a name an action when it also names something a trader
/// owns ([`ORDER_VERBS`] among them).
const ACTION_WORDS: [&str; 19] = [
    "place", "modify", "cancel", "exit", "transfer", "amend", "buy", "close", "convert", "create",
    "delete", "edit", "execute", "new", "replace", "sell", "square", "submit", "update",
];

/// What a trader owns, with the word a longer one goes on with that makes
/// it something else (`fundamentals`, `trader`).
const TRADING_OBJECTS: [(&str, &str); 7] = [
    ("order", ""),
    ("position", ""),
    ("holding", ""),
    ("fund", "amental"),
    ("margin", ""),
    ("trade", "r"),
    ("payout", ""),
];

/// The longest tool name OpenAlgo lists.
const MAX_NAME_CHARS: usize = 64;

/// A name OpenAlgo lists: a letter, then up to 63 letters, digits, `_`,
/// `.` or `-`.
pub fn is_plain(name: &str) -> bool {
    name.len() <= MAX_NAME_CHARS
        && name.starts_with(|c: char| c.is_ascii_alphabetic())
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '-'))
}

/// `name` in lower snake case: camelCase split, `.`, `-` and white space
/// read as `_`.
fn snake_case(name: &str) -> String {
    let mut out = String::with_capacity(name.len() + 4);
    let mut previous = ' ';
    for c in name.chars() {
        if matches!(c, '.' | '-') || c.is_whitespace() {
            if !out.ends_with('_') {
                out.push('_');
            }
        } else {
            let word_starts = c.is_ascii_uppercase()
                && (previous.is_ascii_lowercase() || previous.is_ascii_digit());
            if word_starts {
                out.push('_');
            }
            out.extend(c.to_lowercase());
        }
        previous = c;
    }
    out
}

/// Whether `text` starts with something a trader owns.
fn starts_with_object(text: &str) -> bool {
    TRADING_OBJECTS.iter().any(|(object, not)| {
        text.strip_prefix(object)
            .is_some_and(|rest| not.is_empty() || !rest.starts_with(not))
    })
}

fn mentions_object(name: &str) -> bool {
    name.char_indices()
        .any(|(at, _)| starts_with_object(&name[at..]))
}

/// An action word glued to what it acts on: `placeorder`, `exitall`.
fn is_glued(part: &str) -> bool {
    ACTION_WORDS.iter().any(|action| {
        part.strip_prefix(action)
            .is_some_and(|rest| rest == "all" || starts_with_object(rest))
    })
}

/// Whether a name reads as placing, changing or closing a trade, or moving
/// money: no connector may offer such a tool.
pub fn is_trading_action(name: &str) -> bool {
    let name = snake_case(name);
    let parts: Vec<&str> = name.split('_').filter(|p| !p.is_empty()).collect();
    let (Some(first), Some(last)) = (parts.first(), parts.last()) else {
        return false;
    };
    let is_action = |part: &str| ACTION_WORDS.contains(&part);
    ["square_off", "squareoff", "withdraw"]
        .iter()
        .any(|always| name.contains(always))
        || (parts.iter().any(|p| is_action(p)) && mentions_object(&name))
        || parts.iter().any(|p| is_glued(p))
        || parts.iter().all(|p| is_action(p) || *p == "all")
        || [first, last].iter().any(|p| matches!(**p, "buy" | "sell"))
}

/// Whether a name has one of [`ORDER_VERBS`] as a part, or is a trading
/// action.
pub fn is_named_for_action(name: &str) -> bool {
    is_trading_action(name)
        || snake_case(name)
            .split('_')
            .any(|part| ORDER_VERBS.contains(&part))
}
