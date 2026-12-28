//! `closeposition` without a symbol: close everything open.

use super::positions::{self, CloseOutcome};
use super::replies::{CloseAllReply, Message, ANALYZE, SUCCESS};
use super::types::SbResult;
use super::Sandbox;
use crate::brokers::common::mapping::same_product;

/// A position somebody else closes in a close-all (the scalping terminal,
/// which is its one sender).
#[derive(Debug, Clone)]
pub struct Apart {
    pub symbol: String,
    pub exchange: String,
    pub product: String,
    /// Whether its exit was sent; none when nothing of it was open.
    pub sent: Option<bool>,
}

/// How many positions are closed, wait for a price, or could not be closed.
#[derive(Default)]
struct Tally {
    closed: i64,
    pending: i64,
    failed: i64,
}

impl Tally {
    fn count(&mut self, outcome: CloseOutcome) {
        match outcome {
            CloseOutcome::Filled => self.closed += 1,
            CloseOutcome::Pending => self.pending += 1,
            CloseOutcome::Failed => self.failed += 1,
        }
    }

    fn message(&self) -> String {
        let mut message = format!("Closed {} positions", self.closed);
        if self.pending > 0 {
            let orders = if self.pending == 1 { "order" } else { "orders" };
            message.push_str(&format!(
                " ({} close {orders} waiting for a price)",
                self.pending
            ));
        }
        if self.failed > 0 {
            message.push_str(&format!(" (Failed to close {} positions)", self.failed));
        }
        message
    }
}

impl Sandbox {
    /// `closeposition` without a symbol: close everything open. Only a
    /// position whose close filled counts as closed; a close still waiting
    /// for a price is named in the message, and asking again does not place
    /// a second one. (The web counted every placed close as closed.)
    pub async fn close_all_positions(&self) -> SbResult<CloseAllReply> {
        self.close_all_beside(&[]).await
    }

    /// The same for all but the positions `apart`, which are only counted.
    pub async fn close_all_beside(&self, apart: &[Apart]) -> SbResult<CloseAllReply> {
        let (rows, _) = positions::open_positions(self.core(), true).await?;
        let mut open: Vec<_> = rows.iter().filter(|p| p.quantity != 0).collect();
        let mut tally = Tally::default();
        for leg in apart {
            let all = open.len();
            open.retain(|p| {
                let same = p.symbol == leg.symbol
                    && p.exchange.eq_ignore_ascii_case(&leg.exchange)
                    && same_product(&leg.exchange, p.product.as_str(), &leg.product);
                !same
            });
            match (leg.sent, open.len() < all) {
                (Some(true), false) => tally.count(CloseOutcome::Filled),
                (Some(true), true) => tally.count(CloseOutcome::Pending),
                (_, true) => tally.count(CloseOutcome::Failed),
                (_, false) => {}
            }
        }
        if rows.is_empty() && tally.closed == 0 {
            return Ok(CloseAllReply::Nothing(Message::new(
                "No open positions to close",
            )));
        }
        for p in open {
            let leg = (&p.symbol, &p.exchange, p.product.as_str());
            let closed = positions::close_position_outcome(self.core(), leg.0, leg.1, leg.2).await;
            tally.count(closed.map_or(CloseOutcome::Failed, |r| r.outcome));
        }
        Ok(CloseAllReply::Closed {
            status: SUCCESS,
            message: tally.message(),
            closed_positions: tally.closed,
            failed_closures: tally.failed,
            mode: ANALYZE,
        })
    }
}
