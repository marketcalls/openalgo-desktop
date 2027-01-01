//! The requests that were sent to an app with buttons, each under a random
//! token only its buttons carry (the web's
//! `services/agent/channel_approvals.py`).
//!
//! They are in memory only, so a restart ends them, and so does everything
//! [`ChatApps::forget`](super::ChatApps::forget) is called for. One that was
//! answered stays, to tell a second press how it ended.

use super::store::{Account, Pairing, Tie};
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;
use chrono::{DateTime, Duration, Utc};
use parking_lot::Mutex;
use rand::rngs::OsRng;
use rand::RngCore;
use std::collections::VecDeque;

/// Requests held at once; the oldest goes first (the web's `LIMIT`).
const MOST: usize = 64;
const KEPT_HOURS: i64 = 24;
const TOKEN_BYTES: usize = 9;

/// A request as it was sent: to whom, and what its buttons answer.
#[derive(Debug, Clone)]
pub(super) struct Card {
    /// The account it was sent to, and its pairing as it was then.
    pub account: Account,
    pub tie: Tie,
    /// The app's own session it was asked in.
    pub session: String,
    /// The item of the Inbox it is about, which is one request and no other.
    pub item: i64,
    /// Whether all of it was shown, so that it may be approved there.
    pub can_approve: bool,
}

impl Card {
    /// Whether a press in `pairing`, in the app's session `session`, answers
    /// it.
    ///
    /// SECURITY: only for the account it was sent to, in the pairing and the
    /// state it was sent in. Unpaired, paired again, paused, its trading
    /// turned off or signed out meanwhile, it is answered in OpenAlgo only.
    pub(super) fn is_for(&self, pairing: &Pairing, session: &str) -> bool {
        let same_account = self.account.app == pairing.account.app
            && self.account.id == pairing.account.id
            && self.account.chat == pairing.account.chat;
        same_account && self.tie == pairing.tie() && self.session == session
    }
}

struct Held {
    token: String,
    card: Card,
    until: DateTime<Utc>,
}

#[derive(Default)]
pub(super) struct Cards(Mutex<VecDeque<Held>>);

impl Cards {
    /// Hold a request for its buttons: the token they carry.
    pub(super) fn hold(&self, card: Card, now: DateTime<Utc>) -> String {
        let mut bytes = [0u8; TOKEN_BYTES];
        OsRng.fill_bytes(&mut bytes);
        let token = URL_SAFE_NO_PAD.encode(bytes);
        let mut held = self.0.lock();
        held.retain(|h| h.until > now);
        while held.len() >= MOST {
            held.pop_front();
        }
        held.push_back(Held {
            token: token.clone(),
            card,
            until: now + Duration::hours(KEPT_HOURS),
        });
        token
    }

    /// The request a button with `token` is of.
    pub(super) fn of(&self, token: &str, now: DateTime<Utc>) -> Option<Card> {
        let held = self.0.lock();
        let found = held.iter().find(|h| h.token == token && h.until > now)?;
        Some(found.card.clone())
    }

    /// A request that did not reach the app, or whose pairing has ended.
    pub(super) fn drop_one(&self, token: &str) {
        self.0.lock().retain(|h| h.token != token);
    }

    pub(super) fn forget(&self) {
        self.0.lock().clear();
    }
}

#[cfg(test)]
mod tests;
