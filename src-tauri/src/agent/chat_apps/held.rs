//! The requests that were sent to an app, each under a random token only its
//! buttons carry, or a number for an app where the answer is typed (the web's
//! `services/agent/channel_approvals.py`).
//!
//! They are in memory only, so a restart ends them, and so does everything
//! [`ChatApps::forget`](super::ChatApps::forget) is called for. One that was
//! answered stays, to tell a second press how it ended.

use super::card::position::Saw;
use super::store::{Account, Pairing, Tie};
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;
use chrono::{DateTime, Duration, Utc};
use parking_lot::Mutex;
use rand::rngs::OsRng;
use rand::{Rng, RngCore};
use std::collections::VecDeque;

/// Requests held at once; the oldest goes first (the web's `LIMIT`).
const MOST: usize = 64;
const KEPT_HOURS: i64 = 24;
const TOKEN_BYTES: usize = 9;
/// Three digits, so that it is quickly typed and never mistaken for a list's.
const NUMBERS: std::ops::Range<u16> = 100..1_000;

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
    /// The position its order was shown to start from, where that decides it.
    pub saw: Option<Saw>,
}

impl Card {
    /// Whether a press in `pairing`, in the app's session `session`, answers
    /// it.
    ///
    /// SECURITY: only for the account it was sent to, in the pairing and the
    /// state it was sent in. Unpaired, paired again, paused, its trading
    /// turned off or signed out meanwhile, it is answered in OpenAlgo only.
    pub(super) fn is_for(&self, pairing: &Pairing, session: &str) -> bool {
        self.was_sent_to(&pairing.account) && self.tie == pairing.tie() && self.session == session
    }

    fn was_sent_to(&self, account: &Account) -> bool {
        self.account.is(account)
    }
}

/// What the buttons of a request carry before its token (the web's
/// `APPROVE_PREFIX` and `DENY_PREFIX`).
const APPROVE: &str = "agent:ok:";
const DENY: &str = "agent:no:";

/// What an answer to a request names it by.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Button {
    /// For an app with buttons, which carry it.
    pub token: String,
    /// For one where the answer is typed: no other request that is held has
    /// it.
    pub number: u16,
}

impl Button {
    /// What its Approve carries.
    pub(super) fn approves(&self) -> String {
        format!("{APPROVE}{}", self.token)
    }

    /// What its Deny carries.
    pub(super) fn denies(&self) -> String {
        format!("{DENY}{}", self.token)
    }
}

/// The token of the request a button carrying `data` is of, and whether it
/// approves it; none for a button of another kind.
pub(super) fn answer_in(data: &str) -> Option<(&str, bool)> {
    let approves = data.strip_prefix(APPROVE).map(|token| (token, true));
    approves.or_else(|| Some((data.strip_prefix(DENY)?, false)))
}

struct Held {
    button: Button,
    card: Card,
    until: DateTime<Utc>,
}

#[derive(Default)]
pub(super) struct Cards(Mutex<VecDeque<Held>>);

impl Cards {
    /// Hold a request until it is answered: what an answer names it by.
    pub(super) fn hold(&self, card: Card, now: DateTime<Utc>) -> Button {
        let mut bytes = [0u8; TOKEN_BYTES];
        OsRng.fill_bytes(&mut bytes);
        let token = URL_SAFE_NO_PAD.encode(bytes);
        let mut held = self.0.lock();
        held.retain(|h| h.until > now);
        while held.len() >= MOST {
            held.pop_front();
        }
        let number = loop {
            let number = OsRng.gen_range(NUMBERS);
            if held.iter().all(|h| h.button.number != number) {
                break number;
            }
        };
        let button = Button { token, number };
        held.push_back(Held {
            button: button.clone(),
            card,
            until: now + Duration::hours(KEPT_HOURS),
        });
        button
    }

    /// The token of the request `account` was sent with `number`.
    pub(super) fn numbered(
        &self,
        account: &Account,
        number: u16,
        now: DateTime<Utc>,
    ) -> Option<String> {
        let held = self.0.lock();
        let found = held
            .iter()
            .find(|h| h.button.number == number && h.until > now && h.card.was_sent_to(account));
        found.map(|h| h.button.token.clone())
    }

    /// Whether `account` was sent any.
    pub(super) fn any_of(&self, account: &Account, now: DateTime<Utc>) -> bool {
        let held = self.0.lock();
        held.iter()
            .any(|h| h.until > now && h.card.was_sent_to(account))
    }

    /// The request a button with `token` is of.
    pub(super) fn of(&self, token: &str, now: DateTime<Utc>) -> Option<Card> {
        let held = self.0.lock();
        let found = held
            .iter()
            .find(|h| h.button.token == token && h.until > now)?;
        Some(found.card.clone())
    }

    /// A request that did not reach the app, or whose pairing has ended.
    pub(super) fn drop_one(&self, token: &str) {
        self.0.lock().retain(|h| h.button.token != token);
    }

    pub(super) fn forget(&self) {
        self.0.lock().clear();
    }
}

#[cfg(test)]
mod tests;
