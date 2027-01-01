//! The one-time codes that pair a chat app (the web's
//! `services/agent/channels.py`): twelve symbols, ten minutes, once.
//!
//! - Only a code's SHA-256 is kept, and only in memory: a restart ends it, and
//!   so does the end of the app's session it was made in.
//! - A new code replaces the trader's earlier one for that app.
//! - Five wrong codes from one account within five minutes, and the account
//!   waits five minutes; a right one does not count then either.
//!
//! Twelve of 31 symbols are 59 bits, so what strangers can try from many
//! accounts at once leads nowhere. What is remembered of them is bounded
//! ([`MAX_TRYING`]).

use crate::messaging::channels::ChannelName;
use chrono::{DateTime, Duration, Utc};
use parking_lot::Mutex;
use rand::RngCore;
use sha2::{Digest, Sha256};
use std::collections::{HashMap, VecDeque};

/// The symbols of a code: none that is read as another (the web's).
pub const ALPHABET: &[u8] = b"ABCDEFGHJKMNPQRSTUVWXYZ23456789";
const LENGTH: usize = 12;
const GROUP: usize = 4;
/// How long a code works.
const LIFE_MINUTES: i64 = 10;
/// Wrong codes of one account within [`WINDOW_MINUTES`] before it waits.
const TRIES: usize = 5;
const WINDOW_MINUTES: i64 = 5;
const PAUSE_MINUTES: i64 = 5;
/// Accounts whose wrong codes are remembered at once.
const MAX_TRYING: usize = 1_000;

pub const WRONG: &str =
    "That code is not right, or it has expired. Make a new one in OpenAlgo, then send it here.";
pub const LOCKED: &str = "Too many wrong codes. Wait five minutes, then send a new one.";

/// A code made for the trader, as they type it, and when it stops working.
pub struct Code {
    pub text: String,
    pub expires_at: DateTime<Utc>,
}

/// A code that waits to be sent.
struct Open {
    digest: [u8; 32],
    /// Who made it, and in which session of the app.
    user: String,
    session: String,
    expires_at: DateTime<Utc>,
}

/// One account's wrong codes.
#[derive(Default)]
struct Tries {
    at: VecDeque<DateTime<Utc>>,
    paused_until: Option<DateTime<Utc>>,
}

impl Tries {
    /// Whether anything of it still counts.
    fn counts(&self, now: DateTime<Utc>) -> bool {
        let recent = now - Duration::minutes(WINDOW_MINUTES);
        self.paused_until.is_some_and(|until| until > now)
            || self.at.back().is_some_and(|last| *last > recent)
    }
}

#[derive(Default)]
struct State {
    open: HashMap<ChannelName, Open>,
    wrong: HashMap<(ChannelName, String), Tries>,
}

#[derive(Default)]
pub struct Codes(Mutex<State>);

fn digest(text: &str) -> [u8; 32] {
    Sha256::digest(text.as_bytes()).into()
}

/// A typed code without spaces, dashes or case, as it was made.
fn normalized(typed: &str) -> String {
    typed
        .to_uppercase()
        .chars()
        .filter(|c| c.is_alphanumeric())
        .collect()
}

/// Whether `typed` has the form of a code.
pub(super) fn is_one(typed: &str) -> bool {
    let symbols = normalized(typed);
    symbols.len() == LENGTH && symbols.bytes().all(|b| ALPHABET.contains(&b))
}

/// A new code's symbols, each as likely as any other.
fn random_symbols() -> String {
    // The largest multiple of the alphabet a byte holds: what is above it
    // would favour the first symbols.
    let fair = u8::MAX - u8::MAX % ALPHABET.len() as u8;
    let mut text = String::with_capacity(LENGTH);
    let mut bytes = [0u8; 32];
    while text.len() < LENGTH {
        rand::rngs::OsRng.fill_bytes(&mut bytes);
        let taken = bytes.iter().filter(|b| **b < fair);
        for b in taken.take(LENGTH - text.len()) {
            text.push(char::from(ALPHABET[usize::from(*b) % ALPHABET.len()]));
        }
    }
    text
}

fn in_groups(text: &str) -> String {
    let symbols: Vec<char> = text.chars().collect();
    let groups = symbols.chunks(GROUP);
    groups
        .map(|g| g.iter().collect::<String>())
        .collect::<Vec<_>>()
        .join("-")
}

impl Codes {
    /// A fresh code that pairs `app` with `user`.
    pub fn make(&self, user: &str, session: &str, app: ChannelName, now: DateTime<Utc>) -> Code {
        let text = random_symbols();
        let expires_at = now + Duration::minutes(LIFE_MINUTES);
        self.0.lock().open.insert(
            app,
            Open {
                digest: digest(&text),
                user: user.to_string(),
                session: session.to_string(),
                expires_at,
            },
        );
        Code {
            text: in_groups(&text),
            expires_at,
        }
    }

    /// Take the code `account` typed, once: whose it is, or why it pairs
    /// nobody. `session` is the app's own now.
    pub fn take(
        &self,
        app: ChannelName,
        account: &str,
        typed: &str,
        session: Option<&str>,
        now: DateTime<Utc>,
    ) -> Result<String, &'static str> {
        let mut state = self.0.lock();
        state.open.retain(|_, code| code.expires_at > now);
        let who = (app, account.to_string());
        let paused = state.wrong.get(&who).and_then(|t| t.paused_until);
        if paused.is_some_and(|until| until > now) {
            return Err(LOCKED);
        }
        let typed = digest(&normalized(typed));
        let right = state
            .open
            .get(&app)
            .is_some_and(|c| c.digest == typed && Some(c.session.as_str()) == session);
        if right {
            state.wrong.remove(&who);
            return state.open.remove(&app).map(|c| c.user).ok_or(WRONG);
        }
        Err(state.missed(who, now))
    }

    /// End every code, and forget who typed wrong ones.
    pub fn forget(&self) {
        *self.0.lock() = State::default();
    }

    /// End the code `typed` is, sent where others can read it: whether there
    /// was one.
    pub fn burn(&self, typed: &str) -> bool {
        let typed = digest(&normalized(typed));
        let mut state = self.0.lock();
        let before = state.open.len();
        state.open.retain(|_, code| code.digest != typed);
        state.open.len() < before
    }
}

impl State {
    /// Count a wrong code: what its account is told.
    fn missed(&mut self, who: (ChannelName, String), now: DateTime<Utc>) -> &'static str {
        if !self.wrong.contains_key(&who) && self.wrong.len() >= MAX_TRYING {
            self.wrong.retain(|_, tries| tries.counts(now));
            if self.wrong.len() >= MAX_TRYING {
                return WRONG;
            }
        }
        let tries = self.wrong.entry(who).or_default();
        let recent = now - Duration::minutes(WINDOW_MINUTES);
        tries.at.retain(|at| *at > recent);
        tries.at.push_back(now);
        if tries.at.len() < TRIES {
            return WRONG;
        }
        tries.at.clear();
        tries.paused_until = Some(now + Duration::minutes(PAUSE_MINUTES));
        LOCKED
    }
}

#[cfg(test)]
mod tests;
