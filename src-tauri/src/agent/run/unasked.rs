//! The order calls a run approves itself: one of an automation the trader
//! lets trade on its own ([`crate::agent::routines::alone`]).
//!
//! **This is the only place where an order goes on without the trader.** It
//! stands between a batch and its pause: what it does not let through waits
//! on a card, as in every other run. It lets through a batch's calls only
//! where every one of them that needs an approval is an order tool's, carries
//! all its arguments, and was asked about by its tool and by nothing else; and
//! only where all of them fit into what the run may still make (the web's
//! `routine_trading.order_calls`). Then one after the other, each read anew.
//!
//! An order without an answer ends the run: nothing after it is called.

use super::calls::{BatchOutcome, Calls, PendingCall};
use super::output::FrameOut;
use crate::agent::contract::frames::{ErrorKind, Frame, NoticeLevel};
use crate::agent::routines::alone::{Stop, LOST};
use crate::agent::tools::orders::MUTATING_TOOLS;
use genai::chat::ToolResponse;

/// What the chat shows before the first of a batch's orders.
const NOT_ASKED: &str =
    "This automation trades on its own: the next orders go through without asking you.";

/// What the model reads of a call that stood behind an order with no answer.
const NOT_RUN: &str =
    "Not run: an order before it had no answer from the broker, so this run ends here.";

/// Whether a call that waits is an order's, whole, and nothing else asks
/// about it.
fn is_an_order(call: &PendingCall) -> bool {
    MUTATING_TOOLS.contains(&call.requirement.tool_name.as_str())
        && !call.requirement.tool_call_id.is_empty()
        && call.requirement.missing.is_empty()
        && call.mark.is_none()
}

/// The card says why the trader is asked about an order of an automation that
/// trades on its own.
fn asks(mut calls: Vec<PendingCall>, why: Stop) -> Vec<PendingCall> {
    for call in &mut calls {
        call.requirement.reason = Some(why.reason().into());
    }
    calls
}

impl Calls<'_> {
    /// Run the orders of `batch` that the run may approve itself; the batch
    /// with their answers, and with what still waits for the trader.
    pub(super) async fn let_through(
        &mut self,
        mut batch: BatchOutcome,
        out: &mut FrameOut,
    ) -> BatchOutcome {
        let Some(alone) = self.ctx.alone.clone() else {
            return batch;
        };
        if batch.pending.is_empty() || !batch.pending.iter().all(is_an_order) {
            return batch;
        }
        if let Err(why) = alone.has_room(batch.pending.len()) {
            batch.pending = asks(batch.pending, why);
            return batch;
        }
        let mut told = false;
        let mut waiting = std::mem::take(&mut batch.pending).into_iter();
        while let Some(call) = waiting.next() {
            if out.turn().steering().waits() {
                self.trader_wrote();
            }
            let asked = &call.requirement;
            let (id, name) = (asked.tool_call_id.clone(), asked.tool_name.clone());
            let approved = alone.approve(self.ctx, &id, &name, &asked.args).await;
            if let Err(why) = approved {
                let rest = std::iter::once(call).chain(waiting).collect();
                batch.pending = asks(rest, why);
                return batch;
            }
            if !std::mem::replace(&mut told, true) {
                out.send(Frame::Notice {
                    level: NoticeLevel::Info,
                    message: NOT_ASKED.into(),
                });
            }
            let answer = self.approved(call, out).await;
            batch.responses.push(ToolResponse::new(id, answer));
            if alone.is_lost() {
                let rest = waiting.map(|call| ToolResponse::new(call.call.call_id, NOT_RUN));
                batch.responses.extend(rest);
                return batch;
            }
        }
        batch
    }

    /// What the run ends with, where an order it placed on its own had no
    /// answer.
    pub(super) fn lost(&self) -> Option<Frame> {
        let lost = self.ctx.alone.as_ref().is_some_and(|a| a.is_lost());
        lost.then(|| Frame::Error {
            message: LOST.into(),
            kind: ErrorKind::Tool,
        })
    }

    /// The trader wrote into the run: its orders are theirs to approve from
    /// here on.
    pub(super) fn trader_wrote(&self) {
        if let Some(alone) = &self.ctx.alone {
            alone.end(Stop::Followed);
        }
    }
}
