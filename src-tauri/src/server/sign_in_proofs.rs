//! Sources that proved themselves by signing in completely (security
//! review 2026-12-20): the network address of a sign-in that issued a
//! session (IPv6 by its /64, as its budget is keyed), and the browser that
//! holds the known-browser cookie that sign-in handed out. A proven source
//! is not held by the account's remote sign-in budget
//! ([`crate::server::ratelimit::ACCOUNT_FAILURES_PER_HOUR`]), only by its own
//! and by the per-address request limit, so strangers spending the
//! account's budget cannot keep the owner out.
//!
//! A proof belongs to the account generation it was made under
//! (`SecurityManager::account_generation`): account setup, a password
//! change, a fresh start and an account reset each start a new generation,
//! and a proof from an earlier one counts for nothing. Proofs are made only
//! once a session was issued, under the lock that issues it
//! (`routes::auth::finish_sign_in`). In memory only, bounded, oldest first.

use crate::server::ratelimit::SignInSource;
use parking_lot::Mutex;
use std::collections::HashMap;
use std::time::{Duration, Instant};

/// How long a source that signed in completely stays proven.
pub const PROVEN_FOR: Duration = Duration::from_secs(30 * 24 * 60 * 60);
/// Proven addresses, and proven browsers, kept at most; the oldest proof
/// goes first.
pub const PROVEN_MAX: usize = 64;

/// When a proof was made, and under which account generation.
#[derive(Debug, Clone, Copy)]
struct Proof {
    at: Instant,
    generation: u64,
}

impl Proof {
    fn holds(&self, generation: u64, now: Instant) -> bool {
        self.generation == generation && now.saturating_duration_since(self.at) < PROVEN_FOR
    }
}

/// The source of a sign-in whose password and code were right, proven
/// once its session is issued ([`SignInProofs::prove`]).
#[derive(Debug, Clone, Copy)]
#[must_use = "a complete sign-in proves its source once its session is issued"]
pub struct ProvenSource(pub(crate) SignInSource);

/// What a sign-in attempt shows besides its source: the account
/// generation now, and whether it carries a known-browser cookie of it.
#[derive(Debug, Clone, Copy)]
pub struct Standing {
    pub generation: u64,
    pub known_browser: bool,
}

impl Standing {
    /// A check from a session that is signed in (a password change,
    /// two-factor settings, a device approval's password): it holds the
    /// proof of a complete sign-in as a known browser does, so strangers
    /// spending the account's budget cannot keep its owner from them
    /// (security audit 2026-12-21, M5). Its source's own budget and the
    /// per-address request limit hold as for anyone.
    pub fn signed_in(generation: u64) -> Self {
        Self {
            generation,
            known_browser: true,
        }
    }
}

#[derive(Default)]
pub struct SignInProofs {
    addresses: Mutex<HashMap<SignInSource, Proof>>,
    /// SHA-256 of each known-browser cookie handed out.
    browsers: Mutex<HashMap<[u8; 32], Proof>>,
}

impl SignInProofs {
    /// `source` signed in completely and its session was issued under
    /// `generation`: a network address is proven, and the returned
    /// known-browser cookie value proves the browser it is handed to.
    pub fn prove(&self, source: ProvenSource, generation: u64, now: Instant) -> String {
        let proof = Proof {
            at: now,
            generation,
        };
        if matches!(source.0, SignInSource::Network(_)) {
            let mut addresses = self.addresses.lock();
            addresses.insert(source.0, proof);
            prune(&mut addresses, generation, now);
        }
        let token = crate::session::web::random_token();
        let mut browsers = self.browsers.lock();
        browsers.insert(digest(&token), proof);
        prune(&mut browsers, generation, now);
        token
    }

    /// Whether a sign-in from `key` with `standing` is exempt from the
    /// account's remote budget.
    pub fn exempt(&self, key: SignInSource, standing: Standing, now: Instant) -> bool {
        standing.known_browser
            || (matches!(key, SignInSource::Network(_))
                && self
                    .addresses
                    .lock()
                    .get(&key)
                    .is_some_and(|p| p.holds(standing.generation, now)))
    }

    /// Whether `token` is a known-browser cookie handed out under
    /// `generation` within [`PROVEN_FOR`].
    pub fn knows_browser(&self, token: &str, generation: u64, now: Instant) -> bool {
        self.browsers
            .lock()
            .get(&digest(token))
            .is_some_and(|p| p.holds(generation, now))
    }

    #[cfg(test)]
    pub(crate) fn browsers_kept(&self) -> usize {
        self.browsers.lock().len()
    }
}

/// Keep `table` to proofs that still hold, at most [`PROVEN_MAX`] of them
/// (the oldest go first).
fn prune<K: Eq + std::hash::Hash + Clone>(
    table: &mut HashMap<K, Proof>,
    generation: u64,
    now: Instant,
) {
    table.retain(|_, p| p.holds(generation, now));
    while table.len() > PROVEN_MAX {
        let Some(oldest) = table
            .iter()
            .min_by_key(|(_, p)| p.at)
            .map(|(k, _)| k.clone())
        else {
            break;
        };
        table.remove(&oldest);
    }
}

fn digest(token: &str) -> [u8; 32] {
    use sha2::Digest;
    sha2::Sha256::digest(token.as_bytes()).into()
}
