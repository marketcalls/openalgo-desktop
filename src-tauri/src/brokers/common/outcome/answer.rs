//! Whether an error answer to an order proves that no order exists (web
//! `utils/order_outcome.py`, openalgo#2909).
//!
//! Brokers have answered an error for an order that they had taken, so an
//! answer that says only that something broke, or that the order may be
//! there, is no refusal. This reads the broker's own bytes: an adapter's
//! message for the trader often drops the code or the words that tell.
//! When in doubt the order is unknown: that costs the trader a look at the
//! order book, and the other mistake sends the order twice.

use regex::Regex;
use serde_json::{Map, Value};
use std::sync::LazyLock;

/// Texts and codes that say the order may be at the broker, or that nobody
/// knows. Sent for orders that were placed: IIFL Capital and Alice Blue
/// EC003, Angel One AB1004, IndMoney "no order number in RS response".
/// Kotak says "Client OrderID already exists" when it has one. "successful"
/// is read apart ([`may_exist`]): the regex crate has no look-behind for
/// "unsuccessful".
static MAY_EXIST: LazyLock<Option<Regex>> = LazyLock::new(|| {
    compile(concat!(
        r"already exists|duplicate|no order number|being processed",
        r"|status (is )?(not known|unknown)",
        r"|(check|verify|see|refer to) (in )?(the |your )?(order|trade|position)s?[ -]?",
        r"(book|status|history|list|report)",
        r"|\bEC003\b|\bAB1004\b|\bAB200[01]\b|\bGA003\b|\bDH-9(08|09|10)\b",
    ))
});

static SUCCESSFUL: LazyLock<Option<Regex>> = LazyLock::new(|| compile(r"(un)?successful"));

/// Texts that say only that something broke, like Upstox's "Something went
/// wrong", which it has sent for an order that was placed.
static BROKE: LazyLock<Option<Regex>> = LazyLock::new(|| {
    compile(concat!(
        r"time[d -]*out|internal[ _]?(server[ _]?)?error|network ?(error|exception)",
        r"|data ?exception|went wrong|unable to (serve|communicate|process)",
        r"|try (again )?(later|after some ?time)|no response|bad gateway|server error",
        r"|unknown error|not specified|not reachable",
        r"|connection (reset|refused|closed|lost|error)",
    ))
});

static RATE_LIMITED: LazyLock<Option<Regex>> = LazyLock::new(|| {
    compile(r"rate ?limit|too many request|exceeds limit|exceeding (the )?access rate")
});

fn compile(pattern: &str) -> Option<Regex> {
    Regex::new(&format!("(?i){pattern}")).ok()
}

/// Whether `text` matches. A pattern that did not compile matches all: the
/// order is then unknown, never refused. The tests hold every pattern.
fn says(pattern: &LazyLock<Option<Regex>>, text: &str) -> bool {
    pattern.as_ref().is_none_or(|r| r.is_match(text))
}

fn may_exist(text: &str) -> bool {
    says(&MAY_EXIST, text)
        || SUCCESSFUL
            .as_ref()
            .is_none_or(|r| r.captures_iter(text).any(|found| found.get(1).is_none()))
}

/// Where a broker puts the outcome of the order inside its envelope.
const INNER_KEYS: [&str; 5] = ["result", "data", "body", "payload", "head"];
/// Where a broker puts its reason, the first one that says something.
const REASON_KEYS: [&str; 16] = [
    "message",
    "emsg",
    "errmsg",
    "errormessage",
    "error_message",
    "msg",
    "description",
    "statusmessage",
    "statusdescription",
    "remark",
    "remarks",
    "reason",
    "error",
    "errors",
    "validationerrors",
    "code",
];

/// A status that answers nothing about the order: a redirect, a timeout
/// (408, and 499, a gateway's word for one) or a server error.
pub(crate) fn is_no_answer(status: u16) -> bool {
    matches!(status, 300..=399 | 408 | 499 | 500..=599)
}

/// Whether the broker turned the request away because too much was asked,
/// in whatever form it says so: nothing was taken.
pub(crate) fn is_rate_limit(status: u16, body: &[u8]) -> bool {
    let said = String::from_utf8_lossy(body);
    (status == 429 || (status == 403 && says(&RATE_LIMITED, &said))) && !may_exist(&said)
}

/// [`is_rate_limit`] for a broker that says so in a form only its adapter
/// knows: whether an answer that reads as one leaves nothing open. On a
/// status that is no answer, or with words that the order may be there, it
/// proves nothing.
pub(crate) fn turns_away(status: u16, body: &[u8]) -> bool {
    !is_no_answer(status) && !may_exist(&String::from_utf8_lossy(body))
}

/// Whether this answer, which the adapter reads as an error, leaves open
/// that the order is at the broker.
pub(super) fn leaves_open(status: u16, body: &[u8]) -> bool {
    if is_no_answer(status) {
        return true;
    }
    if is_rate_limit(status, body) {
        return false;
    }
    let Ok(payload) = serde_json::from_slice::<Value>(body) else {
        return true;
    };
    let Value::Object(answer) = first(&payload) else {
        return true;
    };
    // An answer that reads as a success is judged by its words only.
    if (status >= 400 || says_failed(answer)) && !gives_reason(first(&payload)) {
        return true;
    }
    let mut said = String::new();
    add_texts(first(&payload), &mut said);
    may_exist(&said) || (says(&BROKE, &said) && !says(&RATE_LIMITED, &said))
}

/// The first element of a list, or the value itself.
fn first(v: &Value) -> &Value {
    v.as_array().and_then(|a| a.first()).unwrap_or(v)
}

/// The value of `key`, in whatever case the broker writes it.
fn field<'a>(o: &'a Map<String, Value>, key: &str) -> Option<&'a Value> {
    o.iter()
        .find(|(k, _)| k.eq_ignore_ascii_case(key))
        .map(|(_, v)| v)
}

/// Every text in the answer, however deep, one after the other.
fn add_texts(v: &Value, said: &mut String) {
    match v {
        Value::String(s) => {
            said.push_str(s);
            said.push(' ');
        }
        Value::Array(a) => a.iter().for_each(|x| add_texts(x, said)),
        Value::Object(o) => o.values().for_each(|x| add_texts(x, said)),
        _ => {}
    }
}

/// Whether the broker says why, in any place that carries a reason.
fn gives_reason(v: &Value) -> bool {
    match first(v) {
        Value::String(s) => !s.trim().is_empty(),
        Value::Object(o) => REASON_KEYS
            .iter()
            .chain(&INNER_KEYS)
            .filter_map(|k| field(o, k))
            .any(gives_reason),
        _ => false,
    }
}

/// Whether the answer, or the order's part inside it, says that it failed.
fn says_failed(answer: &Map<String, Value>) -> bool {
    node_failed(answer)
        || INNER_KEYS
            .iter()
            .filter_map(|k| field(answer, k))
            .any(|v| first(v).as_object().is_some_and(node_failed))
}

fn node_failed(node: &Map<String, Value>) -> bool {
    const FAILED: [&str; 8] = [
        "error", "failure", "failed", "fail", "not_ok", "notok", "rejected", "false",
    ];
    let word = |k: &str| {
        field(node, k).map(|v| match v {
            Value::String(s) => s.trim().to_ascii_lowercase(),
            other => other.to_string(),
        })
    };
    let words: Vec<String> = ["status", "stat", "s", "type", "success"]
        .iter()
        .filter_map(|k| word(k))
        .collect();
    let failed = |w: &String| FAILED.contains(&w.as_str()) || is_error_code(w);
    if words.iter().any(failed) || word("order_status").is_some_and(|w| failed(&w)) {
        return true;
    }
    if field(node, "statusdescription").is_some() {
        // 5paisa's envelope: "0" is a request it read.
        return word("status").as_deref() != Some("0");
    }
    if field(node, "brokerorderid").is_some_and(|id| !is_set(id)) {
        // 5paisa: 0 is accepted, any other number a rejection.
        return field(node, "status")
            .and_then(Value::as_i64)
            .is_some_and(|n| n != 0);
    }
    let worked = |w: &String| matches!(w.as_str(), "success" | "ok" | "true");
    let names_an_error = ["error", "errorcode", "errortype"]
        .iter()
        .any(|k| field(node, k).is_some_and(is_set));
    names_an_error && !words.iter().any(worked)
}

/// IIFL Capital and Alice Blue put their error code (`EC` and three digits)
/// where others say "error".
pub(crate) fn is_error_code(word: &str) -> bool {
    let word = word.trim().as_bytes();
    word.len() == 5
        && word[..2].eq_ignore_ascii_case(b"ec")
        && word[2..].iter().all(u8::is_ascii_digit)
}

fn is_set(v: &Value) -> bool {
    match v {
        Value::Null => false,
        Value::Bool(b) => *b,
        Value::Number(n) => n.as_f64() != Some(0.0),
        Value::String(s) => !s.is_empty(),
        Value::Array(a) => !a.is_empty(),
        Value::Object(o) => !o.is_empty(),
    }
}

#[cfg(test)]
mod tests;
