//! What an order that is sized from the position held does now: a smart order,
//! whose own words name only the position it ends in, and a close.
//!
//! SECURITY: a smart order is one exact order only together with what is held.
//! It is approved from a phone only when the message says both, and the claim
//! then records that position ([`Saw`]), so that the tool sends nothing from
//! another one.
//!
//! A close says what is held too, and may be approved when that cannot be read:
//! the tool (`tools::orders::plans::close_position`) sends a smart order with a
//! target and a quantity of zero, and the service decides it from the position
//! it reads itself, under the position's lock. That sells what is long, buys
//! back what is short, sends nothing when nothing is held, and is refused when
//! the position cannot be read. So whatever is held by then, it can bring that
//! one position to zero and do nothing else.

use crate::agent::inbox::words::side_of;
use crate::agent::run::calls::PendingCall;
use crate::agent::run::PausedState;
use crate::agent::tools::orders::{position_to_close, smart_order_now, NotKnown};
use crate::quantity::Quantity;
use crate::services::order_service::SmartDecision;
use crate::state::AppState;
use std::sync::Arc;

const NOT_READ: &str =
    "The position held now could not be read, so the order this sends is not known.";
const NOT_VALID: &str = "OpenAlgo would not send this order as it is.";
const CLOSE_NOT_READ: &str =
    "The position held now could not be read. This closes what is held of \
     it when it is sent.";
const CLOSE_NOTHING: &str = "You hold none of it now, so nothing would be sent.";

/// What a smart order was shown to start from, which its approval from there
/// holds to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Saw {
    /// What its record goes by.
    pub order: String,
    pub held: Quantity,
}

/// What a request says of the position its order is sized from.
#[derive(Debug, Default, PartialEq, Eq)]
pub(in crate::agent::chat_apps) struct Position {
    /// None for an order that says its own size.
    pub words: Option<String>,
    /// For a smart order that sends something, and only then.
    pub saw: Option<Saw>,
}

/// Whether `paused` waits for an order that cannot be approved without the
/// position it starts from.
pub(crate) fn is_sized_from_it(paused: &PausedState) -> bool {
    let smart = |call: &PendingCall| call.call.fn_name == "place_smart_order";
    paused.calls.iter().any(smart)
}

fn holding(held: Quantity) -> String {
    match held.signum() {
        1 => format!("You hold {}.", held),
        -1 => format!("You are short {}.", -held),
        _ => "You hold none of it.".into(),
    }
}

/// What the one order `paused` waits for does from the position held now.
pub(in crate::agent::chat_apps) async fn of(
    app: &Arc<AppState>,
    user: &str,
    run_id: &str,
    paused: &PausedState,
) -> Position {
    let [call] = paused.calls.as_slice() else {
        return Position::default();
    };
    match call.call.fn_name.as_str() {
        "place_smart_order" => match smart_order_now(app, user, Some(run_id), &call.args).await {
            Ok(now) => smart(now.held, now.sends(), now.key()),
            Err(NotKnown::Unread { .. }) => only(NOT_READ.into()),
            Err(NotKnown::Refused(_)) => only(NOT_VALID.into()),
        },
        "close_position" => only(close(
            position_to_close(app, user, run_id, &call.args).await,
        )),
        _ => Position::default(),
    }
}

fn only(words: String) -> Position {
    Position {
        words: Some(words),
        saw: None,
    }
}

fn smart(held: Quantity, sends: SmartDecision<Quantity>, order: String) -> Position {
    let holds = holding(held);
    match sends {
        SmartDecision::Place { action, quantity } => Position {
            words: Some(format!(
                "{} This sends: {} {}.",
                holds,
                side_of(&action),
                quantity
            )),
            saw: Some(Saw { order, held }),
        },
        SmartDecision::NoAction(_) => only(format!("{} Nothing would be sent.", holds)),
    }
}

fn close(held: Option<Quantity>) -> String {
    let Some(held) = held else {
        return CLOSE_NOT_READ.into();
    };
    let does = match held.signum() {
        1 => "sells",
        -1 => "buys back",
        _ => return CLOSE_NOTHING.into(),
    };
    format!(
        "{} This {} all that is held of it when it is sent.",
        holding(held),
        does
    )
}

#[cfg(test)]
mod tests;
