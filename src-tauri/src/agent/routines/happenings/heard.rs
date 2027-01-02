//! An event of the app as an automation waits for it: what happened, in
//! OpenAlgo's words, and what the broker says of it.

use crate::agent::routines::store::calls::Said;
use crate::agent::routines::triggers::On;
use crate::agent::watches::order_state::{clean, OrderState};
use crate::events::{Event, Mode, OrderMeta, OrderUpdate};
use chrono::{DateTime, Utc};

const ID_CHARS: usize = 60;
const SYMBOL_CHARS: usize = 60;
const TEXT_CHARS: usize = 300;

/// Something that happened to an order or a position.
#[derive(Debug, Clone, PartialEq)]
pub struct Happening {
    pub on: On,
    /// The order it is about; none for orders to close every position.
    pub order: Option<String>,
    /// It happened in the sandbox.
    pub sandbox: bool,
    /// The name the request gave for who sent it, for one about no order.
    pub sent_by: Option<String>,
    /// What makes it the same when it is told again.
    pub key: String,
    pub symbol: String,
    pub said: Said,
    pub at: DateTime<Utc>,
}

/// A name from a broker or a caller, with nothing in it but what an order
/// number or a symbol is written with: it stands in OpenAlgo's own sentence.
fn plain(text: &str, limit: usize) -> String {
    let kept = |c: &char| c.is_ascii_alphanumeric() || "&_.:/+-".contains(*c);
    text.chars().filter(kept).take(limit).collect()
}

fn mode(sandbox: bool) -> &'static str {
    if sandbox {
        "sandbox (analyzer mode)"
    } else {
        "live"
    }
}

fn lines(facts: Vec<(&str, String)>) -> String {
    let known = facts.into_iter().filter(|(_, value)| !value.is_empty());
    let lines: Vec<String> = known
        .map(|(of, value)| format!("{}: {}", of, value))
        .collect();
    lines.join("\n")
}

fn key(on: On, sandbox: bool, account: Option<&str>, what: &str) -> String {
    let book = account.filter(|_| !sandbox).unwrap_or("sandbox");
    format!("{}:{}:{}", on.as_str(), book, what)
}

/// How an order ended; none for one that has not.
fn of_an_ending(
    orderid: &str,
    state: &OrderState,
    sandbox: bool,
    account: Option<&str>,
    at: DateTime<Utc>,
) -> Option<Happening> {
    let (on, became) = match state.status.as_str() {
        "complete" => (On::OrderFilled, "filled"),
        "rejected" => (On::OrderRejected, "was rejected"),
        "cancelled" => (On::OrderCancelled, "was cancelled"),
        _ => return None,
    };
    let order = plain(orderid, ID_CHARS);
    if order.is_empty() || (!sandbox && account.is_none()) {
        return None;
    }
    let symbol = plain(&state.symbol, SYMBOL_CHARS).to_uppercase();
    let words: Vec<String> = state
        .order()
        .split(' ')
        .map(|word| plain(word, SYMBOL_CHARS))
        .collect();
    let mut facts = vec![("order", order.clone())];
    facts.extend(state.facts());
    facts.push(("mode", mode(sandbox).to_string()));
    Some(Happening {
        on,
        key: key(on, sandbox, account, &order),
        said: Said {
            happened: format!("order {} ({}) {}", order, words.join(" "), became),
            text: lines(facts),
        },
        order: Some(order),
        sandbox,
        sent_by: None,
        symbol,
        at,
    })
}

/// How an order stands, by the update of its broker or of the sandbox.
pub fn of_update(
    update: &OrderUpdate,
    account: Option<&str>,
    at: DateTime<Utc>,
) -> Option<Happening> {
    // One fill of it is no word on the order, and a cancel that was refused
    // shows as the order's status.
    if update.fill_only || update.still_working {
        return None;
    }
    let state = OrderState::of_update(update);
    of_an_ending(
        &update.orderid,
        &state,
        update.mode == "analyze",
        account,
        at,
    )
}

/// An order of `account`'s that its broker was asked about.
pub fn of_state(
    orderid: &str,
    state: &OrderState,
    account: &str,
    at: DateTime<Utc>,
) -> Option<Happening> {
    of_an_ending(orderid, state, false, Some(account), at)
}

/// A field of a request, as somebody outside OpenAlgo may have written it.
fn field(meta: &OrderMeta, name: &str) -> String {
    let text = meta.request_data[name].as_str().unwrap_or_default();
    clean(text, TEXT_CHARS)
}

fn of_a_placing(event: &Event, account: Option<&str>, at: DateTime<Utc>) -> Option<Happening> {
    let Event::OrderPlaced {
        meta,
        strategy,
        symbol,
        exchange,
        action,
        quantity,
        pricetype,
        product,
        orderid,
    } = event
    else {
        return None;
    };
    let (order, sandbox) = (plain(orderid, ID_CHARS), meta.mode == Mode::Analyze);
    if order.is_empty() || (!sandbox && account.is_none()) {
        return None;
    }
    let on = On::OrderPlaced;
    let symbol = plain(symbol, SYMBOL_CHARS).to_uppercase();
    let happened = format!(
        "order {} ({} {} {}) was placed",
        order,
        plain(action, 8),
        quantity,
        symbol
    );
    let text = |value: &str| clean(value, TEXT_CHARS);
    let facts = vec![
        ("order", order.clone()),
        ("symbol", symbol.clone()),
        ("exchange", text(exchange)),
        ("action", text(action)),
        ("quantity", quantity.to_string()),
        ("price type", text(pricetype)),
        ("product", text(product)),
        ("strategy", text(strategy)),
        ("mode", mode(sandbox).to_string()),
    ];
    Some(Happening {
        on,
        key: key(on, sandbox, account, &order),
        said: Said {
            happened,
            text: lines(facts),
        },
        order: Some(order),
        sandbox,
        sent_by: None,
        symbol,
        at,
    })
}

fn of_a_close(event: &Event, account: Option<&str>, at: DateTime<Utc>) -> Option<Happening> {
    let Event::PositionClosed { meta, message } = event else {
        return None;
    };
    let sandbox = meta.mode == Mode::Analyze;
    let placed = meta.response_data["status"] == "success";
    if !placed || (!sandbox && account.is_none()) {
        return None;
    }
    let on = On::PositionClosed;
    let order = meta.response_data["orderid"].as_str().unwrap_or_default();
    let order = plain(order, ID_CHARS);
    let symbol = plain(&field(meta, "symbol"), SYMBOL_CHARS).to_uppercase();
    let what = match order.as_str() {
        "" => format!("{}:{}", symbol, at.format("%Y%m%d%H%M")),
        order => order.to_string(),
    };
    let happened = match symbol.as_str() {
        "" => "orders to close your positions (not yet confirmed filled) were placed".to_string(),
        symbol => format!(
            "an order to close your {} position (not yet confirmed filled) was placed",
            symbol
        ),
    };
    let facts = vec![
        ("symbol", symbol.clone()),
        ("exchange", field(meta, "exchange")),
        ("product", field(meta, "product")),
        ("order", order.clone()),
        (
            "message",
            clean(message.as_deref().unwrap_or_default(), TEXT_CHARS),
        ),
        ("mode", mode(sandbox).to_string()),
    ];
    Some(Happening {
        on,
        key: key(on, sandbox, account, &what),
        said: Said {
            happened,
            text: lines(facts),
        },
        order: Some(order).filter(|order| !order.is_empty()),
        sandbox,
        sent_by: Some(field(meta, "strategy")),
        symbol,
        at,
    })
}

/// What an event means to an automation; none for one it never waits for.
/// `account`: the mark of the broker account that is connected.
pub fn of_event(event: &Event, account: Option<&str>, at: DateTime<Utc>) -> Option<Happening> {
    match event {
        Event::OrderUpdate(update) => of_update(update, account, at),
        Event::OrderPlaced { .. } => of_a_placing(event, account, at),
        Event::PositionClosed { .. } => of_a_close(event, account, at),
        _ => None,
    }
}
