//! What Close leg answers when not all of its exits were accepted.
//!
//! After a flip a leg can hold two positions, its old and its new side, so
//! one exit can go out while the other cannot. The page then says of each
//! what became of it, what was sent first: a trader who reads only "Exit
//! refused" closes the same shares again at the broker.

use super::{meanwhile, UNFILLED_EXIT};
use crate::strategy::store::OrderRow;
use serde_json::{json, Value};

/// The kind Close leg's exits are recorded as.
pub(super) const CLOSE_LEG: &str = "exit_leg_manual";

/// What became of one exit, in the order the page tells them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Answer {
    Accepted,
    /// It may be at the broker.
    Unconfirmed,
    Refused,
}

fn answer_of(exit: &Value) -> Answer {
    if exit["ok"] == json!(true) {
        Answer::Accepted
    } else if exit["unconfirmed"] == json!(true) {
        Answer::Unconfirmed
    } else {
        Answer::Refused
    }
}

fn reason_of(exit: &Value) -> &str {
    exit["error"].as_str().unwrap_or("refused")
}

/// What follows an exit the broker did not confirm.
fn not_confirmed() -> String {
    format!(
        "but the broker did not confirm it. It may have been placed, so it is not sent again; check the order book. {}",
        meanwhile(CLOSE_LEG)
    )
}

/// The answer in `/api/v1`'s words, which are the web's except for an exit
/// without an answer (the web does not know it).
pub(super) fn error(exits: &[Value]) -> String {
    if exits.iter().any(|e| answer_of(e) == Answer::Unconfirmed) {
        return format!("The exit was sent, {}", not_confirmed());
    }
    let refused = exits.iter().filter(|e| answer_of(e) == Answer::Refused);
    let reasons: Vec<&str> = refused.map(reason_of).collect();
    format!("Exit refused: {}", reasons.join("; "))
}

/// The page's own words, when one of the two sides' exits was sent: each
/// exit by the order it was (`orders`, the run's) and the side it closes.
pub(super) fn page_error(leg_id: i64, exits: &[Value], orders: &[OrderRow]) -> Option<String> {
    let sent = |e: &Value| answer_of(e) != Answer::Refused;
    if exits.len() < 2 || !exits.iter().any(sent) {
        return None;
    }
    let mut told: Vec<&Value> = exits.iter().collect();
    told.sort_by_key(|e| answer_of(e));
    let sentences: Vec<String> = told.iter().map(|e| sentence(leg_id, e, orders)).collect();
    Some(sentences.join(" "))
}

/// What became of the exit of one side.
fn sentence(leg_id: i64, exit: &Value, orders: &[OrderRow]) -> String {
    let side = if exit["exit_owner"] == json!("superseded") {
        "old side"
    } else {
        "new side"
    };
    let position = exit["position_ref"].as_str();
    let mine = |o: &&OrderRow| o.kind == CLOSE_LEG && o.position_ref.as_deref() == position;
    let order = match orders.iter().rev().find(mine) {
        Some(o) => format!("{} {} {}", o.action, o.qty, o.symbol),
        None => "An exit".to_string(),
    };
    match answer_of(exit) {
        Answer::Accepted => format!("{order} was sent to close the {side} of leg {leg_id}."),
        Answer::Unconfirmed => format!(
            "{order} was sent to close the {side} of leg {leg_id}, {}",
            not_confirmed()
        ),
        Answer::Refused if reason_of(exit) == UNFILLED_EXIT => "The new entry has not filled in full yet, so the new side cannot be closed now. Use Close leg again once it has.".into(),
        Answer::Refused => format!(
            "The exit of the {side} was refused ({}), so that side is still open.",
            reason_of(exit)
        ),
    }
}
