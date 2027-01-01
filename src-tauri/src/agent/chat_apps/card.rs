//! A request for the trader's approval as an app shows it (the web's
//! `offer_of` in `services/agent/chat_bridge.py`).
//!
//! SECURITY: it may be approved there only when all of it is shown, as it
//! will run. What is not, or cannot be read for what it is, can only be denied
//! there: a call with an argument that is missing, masked, hidden or too long,
//! every save, whose text has to be read whole, and more than one call at
//! once.
//! Desktop: each argument of an order is shown, where the web shows one
//! sentence, and whether it is a live one; the web approves several calls with
//! one press.

use crate::agent::inbox::words::{call_kind, call_summary, lacks};
use crate::agent::reordering::can_hide;
use crate::agent::run::calls::PendingCall;
use crate::agent::run::PausedState;
use serde_json::Value;

/// The longest request that is shown whole, in the units Telegram and Discord
/// count. With the words around it, it fits the shortest message of the four
/// apps.
const MOST: usize = 1500;

const SAVES: &str = "Open OpenAlgo to read all of it and approve it there. You can deny it here.";
const SEVERAL: &str = "It asks for more than one thing at once, so it cannot be approved here. \
     Deny it, or answer it in OpenAlgo.";
const TOO_LONG: &str = "It is too long to show here in full, so it cannot be approved here. \
     Deny it, or answer it in OpenAlgo.";
const PART_HIDDEN: &str = "Part of it cannot be shown here, so it cannot be approved here. \
     Deny it, or answer it in OpenAlgo.";

/// A request on its way to an app.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct Shown {
    pub text: String,
    pub can_approve: bool,
}

/// `name` as a label: `price_type` is `Price type`.
fn label(name: &str) -> String {
    let words = name.replace('_', " ");
    let mut letters = words.chars();
    match letters.next() {
        Some(first) => first.to_uppercase().chain(letters).collect(),
        None => words,
    }
}

/// Whether `c` starts a line or moves the cursor.
fn breaks(c: char) -> bool {
    c.is_control() || matches!(c, '\u{2028}' | '\u{2029}')
}

/// An argument on one line. What would start another, or leaves a word looking
/// like a different one, is quoted and written out, so that no argument reads
/// as the next.
fn value(of: &Value) -> String {
    match of {
        Value::String(s) if !s.is_empty() && s.trim() == s && !s.contains(breaks) => s.clone(),
        other => other.to_string(),
    }
}

fn on_one_line(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn saves(call: &PendingCall) -> bool {
    call_kind(&call.requirement.tool_name) == "confirmation"
}

/// What one call does, and each of its arguments.
fn lines(call: &PendingCall) -> String {
    let asked = &call.requirement;
    let mut lines = vec![on_one_line(&call_summary(&asked.tool_name, &asked.args))];
    if !saves(call) {
        let args = asked.args.iter();
        lines.extend(args.map(|(name, v)| format!("{}: {}", label(name), value(v))));
    }
    lines.extend(asked.reason.as_deref().map(on_one_line));
    lines.join("\n")
}

/// The first of `what`, as long as a request may be.
fn cut(what: &str) -> String {
    let mut units = 0;
    let fits = |c: &char| {
        units += c.len_utf16();
        units <= MOST
    };
    what.chars().take_while(fits).chain("...".chars()).collect()
}

/// Why the request `what` of `paused` is not approved there; none when it may
/// be.
fn not_here(paused: &PausedState, what: &str) -> Option<String> {
    let calls = &paused.calls;
    if calls.is_empty() || calls.iter().any(saves) {
        return Some(SAVES.into());
    }
    if calls.len() > 1 {
        return Some(SEVERAL.into());
    }
    let missing = lacks(paused);
    if !missing.is_empty() {
        return Some(format!(
            "It lacks {}, so it cannot be approved. Deny it, or answer it in OpenAlgo.",
            missing.join(", ")
        ));
    }
    if what.encode_utf16().count() > MOST {
        return Some(TOO_LONG.into());
    }
    let hides = |c: char| c != '\n' && (breaks(c) || can_hide(c));
    // Masked or bounded for the card, a call is not what will run.
    let whole = calls.iter().all(|c| c.requirement.args == c.args);
    (!whole || what.contains(hides)).then(|| PART_HIDDEN.into())
}

/// The request of a paused run, as it may leave OpenAlgo: `masked` is how a
/// text does, and `shows_whole` whether the app shows it letter for letter.
pub(super) fn of(
    paused: &PausedState,
    level: Option<&str>,
    masked: impl Fn(&str) -> String,
    shows_whole: impl Fn(&str) -> bool,
) -> Shown {
    let calls = paused.calls.iter();
    let mut what = calls.map(lines).collect::<Vec<_>>().join("\n\n");
    let orders = |c: &PendingCall| call_kind(&c.requirement.tool_name) == "order";
    if paused.calls.iter().any(orders) {
        what.push_str(if paused.goes_to_the_sandbox() {
            "\nIt is for the sandbox."
        } else {
            "\nIt is for your live account."
        });
    }
    let not_here = not_here(paused, &what);
    if what.encode_utf16().count() > MOST {
        what = cut(&what);
    }
    let level = level.filter(|l| !l.is_empty());
    let level = level.map(|l| format!("\nApproval level in this chat: {}.", on_one_line(l)));
    let with = |asks: &str| {
        let level = level.as_deref().unwrap_or_default();
        format!("Your bot asks to:\n{}\n\n{}{}", what, asks, level)
    };
    if not_here.is_none() {
        let text = with("Approve it?");
        if masked(&text) == text && shows_whole(&text) {
            return Shown {
                text,
                can_approve: true,
            };
        }
    }
    Shown {
        text: masked(&with(not_here.as_deref().unwrap_or(PART_HIDDEN))),
        can_approve: false,
    }
}

#[cfg(test)]
mod tests;
