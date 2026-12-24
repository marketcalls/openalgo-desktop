//! `/closeall`: the question, and the button that closes every position.

use super::{Bot, From, LINK_FIRST, RULE};
use crate::messaging::openalgo::is_success;
use crate::state::AppState;
use serde_json::{json, Value};
use std::collections::VecDeque;
use std::sync::Arc;

/// Questions remembered as answered, newest last.
const MAX_ANSWERED: usize = 64;

/// Said to a press on a question that was already answered: its buttons are
/// still there when Telegram could not take them away, and a press without a
/// word looked accepted. Positions first: the orders of the first press may
/// still be filling.
pub(super) const ALREADY_ANSWERED: &str = "This question was already answered, so nothing more \
     was sent. Check /positions, and send /closeall to ask again if a position is still open.";

/// The questions (chat, message) whose Yes or Cancel was pressed. A second
/// tap on "Yes, close all" before Telegram takes the buttons away arrives as
/// another press; the positions the first one is closing can still be in the
/// broker's book then, and closing them again would open the opposite side.
/// So a question is answered once (the web closes on every press), and a
/// later press is told so.
#[derive(Default)]
pub(super) struct Answered(VecDeque<(i64, i64)>);

impl Answered {
    /// Whether this is the first answer to the question in message `mid`;
    /// it is remembered.
    pub(super) fn first(&mut self, chat: i64, mid: i64) -> bool {
        if self.0.contains(&(chat, mid)) {
            return false;
        }
        if self.0.len() == MAX_ANSWERED {
            self.0.pop_front();
        }
        self.0.push_back((chat, mid));
        true
    }
}

impl Bot {
    /// `/closeall`: ask to confirm closing every open position.
    pub(super) async fn cmd_closeall(&self, ctx: &Arc<AppState>, chat: i64, from: &From) {
        if Self::user(ctx, from.id).is_none() {
            self.send(chat, LINK_FIRST, false, None).await;
            return;
        }
        let kb = json!({"inline_keyboard": [
            [{"text": "Yes, close all", "callback_data": "confirm_closeall"}],
            [{"text": "Cancel", "callback_data": "cancel_action"}],
        ]});
        let text = format!(
            "*Close All Positions*\n{RULE}\n\nThis will close ALL open positions across all strategies.\n\nAre you sure?"
        );
        Self::log(ctx, from.id, "closeall", chat);
        self.send(chat, &text, true, Some(kb)).await;
    }

    /// The "Yes, close all" button: close every position and say how it
    /// went.
    pub(super) async fn on_confirm_closeall(
        &self,
        ctx: &Arc<AppState>,
        chat: i64,
        mid: i64,
        from: &From,
        data: &str,
    ) {
        if Self::user(ctx, from.id).is_none() {
            self.edit(chat, mid, LINK_FIRST, false, None).await;
            return;
        }
        let Some(client) = Self::client(ctx, from.id) else {
            self.edit(chat, mid, "Failed to connect to OpenAlgo", false, None)
                .await;
            return;
        };
        self.edit(chat, mid, "Closing all positions...", false, None)
            .await;
        let resp = client.closeposition().await;
        Self::log(ctx, from.id, data, chat);
        let message = |r: &Option<Value>, d: &str| {
            r.as_ref()
                .and_then(|v| v.get("message"))
                .map(crate::messaging::format::py_str)
                .unwrap_or_else(|| d.into())
        };
        if is_success(&resp) {
            let text = format!(
                "*Positions Closed*\n{RULE}\n\n{}",
                message(&resp, "All positions closed")
            );
            self.send(chat, &text, true, None).await;
        } else {
            let err = if resp.is_some() {
                message(&resp, "Unknown error")
            } else {
                "No response".into()
            };
            self.send(
                chat,
                &format!("*Failed to close positions*\n\n{}", err),
                true,
                None,
            )
            .await;
        }
    }
}
