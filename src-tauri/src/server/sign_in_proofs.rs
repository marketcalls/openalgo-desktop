//! Sources that proved themselves by signing in completely (security
//! review 2026-12-20): the network address of a sign-in that issued a
//! session (IPv6 by its /64, as its budget is keyed), and the browser that
//! holds the known-browser cookie that sign-in handed out. A proven source
//! is not held by the account's remote sign-in budget
//! ([`crate::server::ratelimit::ACCOUNT_FAILURES_PER_HOUR`]), only by its own
//! and by the sign-in request limits, so strangers spending the account's
//! budget cannot keep the owner out.
//!
//! Its own budget is one strangers can neither spend nor fill ([`Standing`],
//! [`SignInProofs::own_key`]): a known browser and a signed-in session are
//! counted on themselves, a proven address always on its own entry, never
//! on the entry new addresses share while the table is full (pre-release
//! review 2026-12-22, H1). Only a complete sign-in makes one, so strangers
//! cannot make more of them either.
//!
//! A proof belongs to the account generation it was made under
//! (`SecurityManager::account_generation`): account setup, a password
//! change, a fresh start and an account reset each start a new generation,
//! and a proof from an earlier one counts for nothing. A sign-in's proof is
//! made only once its session was issued, under the lock that issues it
//! (`routes::auth::finish_sign_in`); the one other proof is that of the
//! browser whose signed-in session changed the password
//! (`sign_in_guard::keep_browser`). Bounded, oldest first, and kept across
//! restarts as digests only ([`saved`]).

pub mod saved;

use crate::server::ratelimit::SignInSource;
use chrono::{DateTime, Utc};
use parking_lot::Mutex;
use std::collections::HashMap;
use std::net::IpAddr;
use std::time::{Duration, Instant};

/// How long a source that signed in completely stays proven.
pub const PROVEN_FOR: Duration = Duration::from_secs(30 * 24 * 60 * 60);
/// Proven addresses, and proven browsers, kept at most; the oldest proof
/// goes first.
pub const PROVEN_MAX: usize = 64;

/// The digest a proven address, a known browser or a signed-in session is
/// known by; what it was made from is kept nowhere.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct Holder([u8; 32]);

impl std::fmt::Debug for Holder {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Holder(..)")
    }
}

impl Holder {
    /// `kind` keeps a value of one kind from standing for one of another.
    fn new(kind: &str, value: &str) -> Self {
        use sha2::Digest;
        let mut d = sha2::Sha256::new();
        d.update(kind.as_bytes());
        d.update([0u8]);
        d.update(value.as_bytes());
        Self(d.finalize().into())
    }

    fn browser(cookie: &str) -> Self {
        Self::new("browser", cookie)
    }

    fn address(ip: IpAddr) -> Self {
        Self::new("address", &ip.to_string())
    }

    /// Its own window in the request limits
    /// ([`crate::server::middleware::keyed_limiter_key`]).
    fn window(&self) -> IpAddr {
        crate::server::middleware::keyed_limiter_key("sign_in", &hex::encode(self.0))
    }
}

/// Until when a proof holds, and under which account generation.
#[derive(Debug, Clone, Copy)]
struct Proof {
    until: Instant,
    /// The same moment on the wall clock, for the copy a restart reads.
    until_at: DateTime<Utc>,
    generation: u64,
}

impl Proof {
    fn new(generation: u64, now: Instant, at: DateTime<Utc>) -> Self {
        Self {
            until: now + PROVEN_FOR,
            until_at: at + PROVEN_FOR,
            generation,
        }
    }

    fn holds(&self, generation: u64, now: Instant) -> bool {
        self.generation == generation && now < self.until
    }
}

/// The source of a sign-in whose password and code were right, proven
/// once its session is issued ([`SignInProofs::prove`]).
#[derive(Debug, Clone, Copy)]
#[must_use = "a complete sign-in proves its source once its session is issued"]
pub struct ProvenSource(pub(crate) SignInSource);

/// What a caller of the sign-in checks shows besides its address: the
/// account generation now, and what of its own it holds, if anything, that
/// only a complete sign-in or the server's own terminal hands out.
#[derive(Debug, Clone, Copy)]
pub struct Standing {
    generation: u64,
    holder: Option<Holder>,
}

impl Standing {
    /// Nothing but its address.
    pub fn stranger(generation: u64) -> Self {
        Self {
            generation,
            holder: None,
        }
    }

    /// A check from a session that is signed in (a password change,
    /// two-factor settings, a device approval's password, a broker
    /// sign-in): it holds the proof of a complete sign-in as a known
    /// browser does, so strangers spending the account's budget cannot keep
    /// its owner from them (security audit 2026-12-21, M5). Its own budget
    /// and the per-address request limit hold as for anyone.
    pub fn signed_in(generation: u64, session_id: &str) -> Self {
        Self {
            generation,
            holder: Some(Holder::new("session", session_id)),
        }
    }

    /// The current one-time setup link's `token`, already checked
    /// (`services::setup_link`): only the server's terminal hands it out,
    /// so strangers' wrong links never hold it up.
    pub fn with_setup_link(generation: u64, token: &str) -> Self {
        Self {
            generation,
            holder: Some(Holder::new("setup_link", token)),
        }
    }
}

#[derive(Default)]
pub struct SignInProofs {
    addresses: Mutex<HashMap<Holder, Proof>>,
    /// By the digest of each known-browser cookie handed out.
    browsers: Mutex<HashMap<Holder, Proof>>,
}

impl SignInProofs {
    /// `source` signed in completely and its session was issued under
    /// `generation`: a network address is proven, and the returned
    /// known-browser cookie value proves the browser it is handed to.
    pub fn prove(
        &self,
        source: ProvenSource,
        generation: u64,
        now: Instant,
        at: DateTime<Utc>,
    ) -> String {
        if let SignInSource::Network(ip) = source.0 {
            let mut addresses = self.addresses.lock();
            addresses.insert(Holder::address(ip), Proof::new(generation, now, at));
            prune(&mut addresses, generation, now);
        }
        self.prove_browser(generation, now, at)
    }

    /// Prove the browser the returned known-browser cookie value is handed
    /// to, and not its address.
    pub fn prove_browser(&self, generation: u64, now: Instant, at: DateTime<Utc>) -> String {
        let token = crate::session::web::random_token();
        let mut browsers = self.browsers.lock();
        browsers.insert(Holder::browser(&token), Proof::new(generation, now, at));
        prune(&mut browsers, generation, now);
        token
    }

    /// How a sign-in stands whose browser sent the known-browser cookie
    /// value `cookie`, if any: known only by one handed out under
    /// `generation` within [`PROVEN_FOR`].
    pub fn standing(&self, cookie: Option<&str>, generation: u64, now: Instant) -> Standing {
        let holder = cookie.map(Holder::browser).filter(|h| {
            self.browsers
                .lock()
                .get(h)
                .is_some_and(|p| p.holds(generation, now))
        });
        Standing { generation, holder }
    }

    /// The budget that belongs to a caller from `source` alone, whatever
    /// strangers do, when `standing` or its address proves it; `None` for
    /// anyone else. Not needed at this computer, whose budget nobody else
    /// spends.
    pub fn own_key(
        &self,
        source: SignInSource,
        standing: Standing,
        now: Instant,
    ) -> Option<SignInSource> {
        if source == SignInSource::Local {
            return None;
        }
        if let Some(h) = standing.holder {
            return Some(SignInSource::Holder(h));
        }
        let SignInSource::Network(ip) = source else {
            return None;
        };
        self.addresses
            .lock()
            .get(&Holder::address(ip))
            .is_some_and(|p| p.holds(standing.generation, now))
            .then_some(source)
    }

    /// The window of its own that a proven caller ([`Self::own_key`]) has
    /// in the sign-in request limits, beside the ones it shares with
    /// strangers.
    pub fn own_window(
        &self,
        source: SignInSource,
        standing: Standing,
        now: Instant,
    ) -> Option<IpAddr> {
        match self.own_key(source, standing, now)? {
            SignInSource::Holder(h) => Some(h.window()),
            SignInSource::Network(ip) => Some(Holder::address(ip).window()),
            _ => None,
        }
    }

    #[cfg(test)]
    pub(crate) fn browsers_kept(&self) -> usize {
        self.browsers.lock().len()
    }
}

/// Keep `table` to proofs that still hold, at most [`PROVEN_MAX`] of them
/// (the oldest go first).
fn prune(table: &mut HashMap<Holder, Proof>, generation: u64, now: Instant) {
    table.retain(|_, p| p.holds(generation, now));
    while table.len() > PROVEN_MAX {
        let Some(oldest) = table.iter().min_by_key(|(_, p)| p.until).map(|(k, _)| *k) else {
            break;
        };
        table.remove(&oldest);
    }
}
