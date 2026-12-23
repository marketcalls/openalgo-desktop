//! Whether this Upstox session is served 30-level books (web
//! `upstox_adapter.py` `_grant_depth_level`, openalgo#2898).
//!
//! `full_d30` is for Upstox Plus accounts, on NSE and NFO only (BSE, BFO,
//! MCX and CDS keys subscribed in it still carry 5), for at most 50 keys a
//! connection, and no API reports the plan. A connection that Upstox closes
//! after `full_d30` was asked for and before any 30-level tick came is read
//! as a refusal: books are 5 levels from then on, so an account without
//! Plus keeps its feed instead of reconnecting forever. One 30-level tick
//! settles it the other way for the session. Shared by the session's
//! connections, since the plan is the account's.

use crate::brokers::common::streaming::{DeepRoom, FeedMode, FeedSubscription};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

/// Book levels of `full_d30`.
pub const LEVELS: u8 = 30;

#[derive(Debug, Default)]
pub struct ThirtyLevels {
    /// A 30-level tick has come.
    confirmed: AtomicBool,
    /// Upstox closed the connection instead of sending one.
    refused: AtomicBool,
}

impl ThirtyLevels {
    /// The book levels `exchange` may be asked for now.
    pub(super) fn levels_on(&self, exchange: &str) -> Vec<u8> {
        if self.refused() || !matches!(exchange, "NSE" | "NFO") {
            return vec![5];
        }
        vec![5, LEVELS]
    }

    /// Whether `s` goes out as `full_d30`.
    pub(super) fn carries(&self, s: &FeedSubscription) -> bool {
        s.mode == FeedMode::Depth && s.depth >= LEVELS && !self.refused()
    }

    fn refused(&self) -> bool {
        self.refused.load(Ordering::Acquire)
    }

    /// A tick came in `full_d30`: the account has Plus.
    pub(super) fn confirm(&self) {
        self.confirmed.store(true, Ordering::Release);
    }

    /// Upstox closed a connection that had asked for `full_d30`.
    pub(super) fn closed_unanswered(&self) {
        if self.confirmed.load(Ordering::Acquire) || self.refused.swap(true, Ordering::AcqRel) {
            return;
        }
        tracing::warn!(
            "Upstox closed the connection before sending any 30-level depth; using 5-level depth \
             from now on. 30 levels need an Upstox Plus account."
        );
    }

    /// The session ended: the next login may have another plan.
    pub(super) fn reset(&self) {
        self.confirmed.store(false, Ordering::Release);
        self.refused.store(false, Ordering::Release);
    }

    /// How many 30-level books one connection carries.
    pub(super) fn room() -> DeepRoom {
        DeepRoom {
            above: 5,
            per_connection: super::streaming::mode_key_limit("full_d30"),
            full: Arc::new(|s| {
                format!(
                    "Depth {} requested for {}.{}; serving 5 levels. Upstox gives 30 levels to \
                     Plus accounts only, on NSE and NFO, for up to 50 symbols per connection.",
                    s.depth, s.symbol, s.exchange
                )
            }),
        }
    }
}
