//! One Agent session's order count and duplicate registry (the web's
//! `RiskGuard` state: `_orders_claimed`, `_recent`, `_claims`), and the
//! claim made on them (rules 8 and 9).
//!
//! Pure: the caller loads the book, the check changes it, the caller saves
//! it, all inside one write transaction (`super::super::counters`), which
//! is the "one hold of one lock" the web takes: a second approval racing
//! the first cannot pass the same cap or slip through the same window.
//!
//! Desktop difference (D-003): the web keeps this in memory, so a restart
//! forgot the cap and the window; here it is persisted.
//!
//! The window spans the trader's chats (openalgo#2621): the order a chat
//! was just allowed is refused from another one too, unless one of the two
//! goes to the sandbox and the other to the broker.
//!
//! Desktop difference: the window ends at the trader's approval, not at the
//! check, and starts when the earlier order's outcome came, so an order
//! approved twice goes out once however long a price read, the database or
//! the broker takes ([`Moment`], [`Book::settle`]). The web measures from
//! check to check.

use super::intent::Intent;
use super::num::one_decimal;
use super::{blocked, RiskCode, Verdict};
use crate::agent::safety::limits::RiskLimits;
use chrono::{DateTime, Duration, Utc};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::collections::{BTreeMap, BTreeSet};

/// How many fingerprints and pending claims a book keeps (the web's
/// `_MAX_TRACKED_FINGERPRINTS` and `_MAX_PENDING_CLAIMS`).
pub const MAX_TRACKED_FINGERPRINTS: usize = 512;
pub const MAX_PENDING_CLAIMS: usize = 256;

/// How long an allowed order may be on its way, in seconds: the longest its
/// call waits for the platform's answer (the web's
/// `AGENT_DISPATCH_TIMEOUT_SECONDS`). One that has not settled by then, as
/// when the trader closed the page, has an unknown outcome from then on.
pub const DISPATCH_SECONDS: u64 = 120;

/// How long past the window an order is remembered, in seconds. A turn runs
/// 15 minutes at most (`run::MAX_TURN`), and an order approved as it began
/// may be checked as it ends.
pub const LONGEST_WAIT_SECONDS: u64 = 1800;

/// The two times of a check.
#[derive(Debug, Clone, Copy)]
pub struct Moment {
    /// When the trader approved the order. Its price and funds are read
    /// after that and may take a minute, and orders approved together run
    /// one after the other.
    pub approved: DateTime<Utc>,
    /// The time now, read once the write lock is held: no order in the books
    /// was allowed after it, unless the clock was set back.
    pub now: DateTime<Utc>,
}

impl Moment {
    /// Seconds since `stamp`, when an order of that time holds this one back:
    /// it went out less than `window` seconds before the approval, or after.
    ///
    /// A stamp ahead of the clock says the clock was set back. It counts only
    /// inside the window, or it would hold the order back for as long as the
    /// clock went back. Set back past this order's approval, it counts for
    /// this one order. A smaller step back looks like one before the approval.
    fn repeats(&self, stamp: DateTime<Utc>, window: i64) -> Option<f64> {
        let window = window as f64;
        let age = seconds_between(stamp, self.now);
        let set_back_before = self.now >= self.approved && -age >= window;
        let approved = self.approved.min(self.now);
        (seconds_between(stamp, approved) < window && !set_back_before).then_some(age.max(0.0))
    }
}

/// An order the guard allowed whose outcome has not come yet.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Claim {
    pub fingerprints: Vec<String>,
    /// The stamp each fingerprint had before the claim, so a release
    /// restores it rather than erasing a real duplicate.
    pub previous: BTreeMap<String, DateTime<Utc>>,
    pub created_at: DateTime<Utc>,
}

/// One session's counters.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Book {
    pub orders_claimed: i64,
    /// Fingerprint to the time its order was allowed.
    pub recent: BTreeMap<String, DateTime<Utc>>,
    /// Fingerprint to whether that order went to the sandbox. One without
    /// an entry (the toggle could not be read, or an earlier version wrote
    /// the book) may have gone to either.
    #[serde(default)]
    pub sandbox: BTreeMap<String, bool>,
    /// The fingerprints whose last order got no answer: it may have been
    /// placed.
    #[serde(default)]
    pub unanswered: BTreeSet<String>,
    /// Claim token to its claim.
    pub claims: BTreeMap<String, Claim>,
    /// The books of the trader's other chats, read with this one to check an
    /// order against them (`counters::with_other_chats`) and never saved in
    /// it.
    #[serde(skip)]
    pub other_chats: Vec<Book>,
}

/// An earlier order that holds a new one back.
struct Earlier {
    /// Seconds since it was allowed, or since its outcome came.
    age: f64,
    state: State,
}

#[derive(Clone, Copy, PartialEq)]
enum State {
    /// Placed.
    Placed,
    /// Allowed, and no outcome yet.
    OnItsWay,
    /// Sent, and no answer came.
    Unanswered,
}

/// What the claim step decided.
pub enum Claimed {
    /// Allowed and claimed under this token.
    Token(String),
    /// Allowed, nothing claimed (a dry run).
    DryRun,
}

impl Book {
    /// Rules 8 and 9 and the claim itself (the web's `_claim`). `sandbox`
    /// says where the order goes, `None` when that could not be read;
    /// `token` is the claim's identity, or `None` for a dry run that claims
    /// nothing.
    pub fn claim(
        &mut self,
        intents: &[Intent],
        limits: &RiskLimits,
        sandbox: Option<bool>,
        at: Moment,
        token: Option<&str>,
    ) -> Result<Claimed, Verdict> {
        let now = at.now;
        let window = limits.duplicate_order_window_seconds;
        let needed = intents.len() as i64;
        if self.orders_claimed + needed > limits.max_orders_per_session {
            return Err(blocked(
                RiskCode::SessionCapReached,
                format!(
                    "This session has already claimed {} of its {} permitted orders and this request needs {} more. Start a new conversation or raise max_orders_per_session.",
                    self.orders_claimed, limits.max_orders_per_session, needed
                ),
                json!({
                    "orders_claimed": self.orders_claimed,
                    "orders_allowed": limits.max_orders_per_session,
                    "requested": needed,
                }),
            ));
        }
        if window > 0 {
            self.check_duplicates(intents, sandbox, window, at)?;
        }
        let Some(token) = token else {
            return Ok(Claimed::DryRun);
        };
        let fingerprints: Vec<String> = intents.iter().map(Intent::fingerprint).collect();
        let previous = fingerprints
            .iter()
            .filter_map(|f| self.recent.get(f).map(|t| (f.clone(), *t)))
            .collect();
        for f in &fingerprints {
            self.recent.insert(f.clone(), now);
            match sandbox {
                Some(on) => self.sandbox.insert(f.clone(), on),
                None => self.sandbox.remove(f),
            };
        }
        self.orders_claimed += needed;
        self.claims.insert(
            token.to_string(),
            Claim {
                fingerprints,
                previous,
                created_at: now,
            },
        );
        self.prune(now, window);
        Ok(Claimed::Token(token.to_string()))
    }

    /// The order of this book that one of `fingerprint` would repeat: one on
    /// its way, else the last to go out inside the window.
    fn repeated(&self, fingerprint: &str, window: i64, at: Moment) -> Option<Earlier> {
        let earlier = |stamp, state| at.repeats(stamp, window).map(|age| Earlier { age, state });
        let mut found = Vec::new();
        for claim in self.claims.values() {
            if !claim.fingerprints.iter().any(|f| f == fingerprint) {
                continue;
            }
            let age = seconds_between(claim.created_at, at.now);
            if age.abs() < DISPATCH_SECONDS as f64 {
                return Some(Earlier {
                    age: age.max(0.0),
                    state: State::OnItsWay,
                });
            }
            let given_up = claim.created_at + Duration::seconds(DISPATCH_SECONDS as i64);
            found.extend(earlier(given_up, State::Unanswered));
        }
        if let Some(stamp) = self.recent.get(fingerprint) {
            let state = if self.unanswered.contains(fingerprint) {
                State::Unanswered
            } else {
                State::Placed
            };
            found.extend(earlier(*stamp, state));
        }
        found.into_iter().min_by(|a, b| a.age.total_cmp(&b.age))
    }

    /// Whether an order going to `sandbox` may be the one this book allowed
    /// under `fingerprint`: both go the same way, or one is not known.
    fn may_repeat(&self, fingerprint: &str, sandbox: Option<bool>) -> bool {
        match (self.sandbox.get(fingerprint), sandbox) {
            (Some(earlier), Some(now)) => *earlier == now,
            _ => true,
        }
    }

    fn check_duplicates(
        &self,
        intents: &[Intent],
        sandbox: Option<bool>,
        window: i64,
        at: Moment,
    ) -> Result<(), Verdict> {
        let mut seen: BTreeMap<String, usize> = BTreeMap::new();
        for (i, intent) in intents.iter().enumerate() {
            let index = i + 1;
            let fingerprint = intent.fingerprint();
            if let Some(earlier) = seen.get(&fingerprint) {
                return Err(blocked(
                    RiskCode::DuplicateOrder,
                    format!(
                        "Leg {} repeats leg {} exactly ({}). Send it once with the combined quantity if that is what you meant.",
                        index,
                        earlier,
                        intent.describe()
                    ),
                    json!({"symbol": intent.symbol, "leg": index, "duplicate_of": earlier}),
                ));
            }
            seen.insert(fingerprint.clone(), index);
            if let Some(earlier) = self.repeated(&fingerprint, window, at) {
                return Err(refused_repeat(intent, &earlier, window, false));
            }
            let elsewhere = self
                .other_chats
                .iter()
                .filter(|chat| chat.may_repeat(&fingerprint, sandbox))
                .filter_map(|chat| chat.repeated(&fingerprint, window, at))
                .min_by(|a, b| a.age.total_cmp(&b.age));
            if let Some(earlier) = elsewhere {
                return Err(refused_repeat(intent, &earlier, window, true));
            }
        }
        Ok(())
    }

    /// Undo a claim whose order was never sent (the web's `_rollback`):
    /// the count goes back and each fingerprint gets its earlier stamp.
    /// False when there is nothing to undo (released, committed, a dry
    /// run, or no claim at all).
    pub fn rollback(&mut self, token: Option<&str>) -> bool {
        let Some(record) = token.and_then(|t| self.claims.remove(t)) else {
            return false;
        };
        self.orders_claimed = (self.orders_claimed - record.fingerprints.len() as i64).max(0);
        for fingerprint in record.fingerprints {
            // An identical order allowed since has its own stamp to keep.
            if self.recent.get(&fingerprint) != Some(&record.created_at) {
                continue;
            }
            // Where the order of the earlier stamp went is not kept, so it
            // counts for both.
            self.sandbox.remove(&fingerprint);
            match record.previous.get(&fingerprint) {
                Some(stamp) => {
                    self.recent.insert(fingerprint, *stamp);
                }
                None => {
                    self.recent.remove(&fingerprint);
                }
            }
        }
        true
    }

    /// The order went out: keep the count and the fingerprint, drop the
    /// record that would undo them. The window starts now, when its outcome
    /// came, whether that is an answer or that none will come (`answered`
    /// false). False when there is nothing to settle.
    pub fn settle(&mut self, token: Option<&str>, now: DateTime<Utc>, answered: bool) -> bool {
        let Some(record) = token.and_then(|t| self.claims.remove(t)) else {
            return false;
        };
        for fingerprint in record.fingerprints {
            if answered {
                self.unanswered.remove(&fingerprint);
            } else {
                self.unanswered.insert(fingerprint.clone());
            }
            self.recent.insert(fingerprint, now);
        }
        true
    }

    /// Bound the registry and the pending claims: entries leave on age
    /// first, then the oldest on size (the web's `_prune`).
    fn prune(&mut self, now: DateTime<Utc>, window: i64) {
        let kept = window as f64 + LONGEST_WAIT_SECONDS as f64;
        self.recent
            .retain(|_, stamp| seconds_between(*stamp, now) < kept);
        self.claims
            .retain(|_, claim| seconds_between(claim.created_at, now) < kept);
        if self.recent.len() > MAX_TRACKED_FINGERPRINTS {
            let mut by_age: Vec<(String, DateTime<Utc>)> =
                self.recent.iter().map(|(k, v)| (k.clone(), *v)).collect();
            by_age.sort_by_key(|(_, stamp)| *stamp);
            for (fingerprint, _) in by_age
                .iter()
                .take(self.recent.len() - MAX_TRACKED_FINGERPRINTS)
            {
                self.recent.remove(fingerprint);
            }
        }
        let recent = &self.recent;
        self.sandbox.retain(|f, _| recent.contains_key(f));
        self.unanswered.retain(|f| recent.contains_key(f));
        if self.claims.len() > MAX_PENDING_CLAIMS {
            let mut by_age: Vec<(String, DateTime<Utc>)> = self
                .claims
                .iter()
                .map(|(k, v)| (k.clone(), v.created_at))
                .collect();
            by_age.sort_by_key(|(_, created)| *created);
            for (token, _) in by_age.iter().take(self.claims.len() - MAX_PENDING_CLAIMS) {
                self.claims.remove(token);
            }
        }
    }
}

/// Why nothing was sent for a repeated order, and what to do. The web's own
/// sentence where it holds: the earlier order was placed inside the window,
/// as the clock reads now.
fn refused_repeat(intent: &Intent, earlier: &Earlier, window: i64, elsewhere: bool) -> Verdict {
    let order = intent.describe();
    let (seconds, rounded) = one_decimal(earlier.age);
    let chat = if elsewhere { " in another chat" } else { "" };
    let reason = match earlier.state {
        State::Placed if earlier.age < window as f64 => format!(
            "An identical order ({}) was allowed {}s ago{}, inside the {}s duplicate window. Wait, or change the order.",
            order, seconds, chat, window
        ),
        State::Placed => format!(
            "Nothing was sent for this one: the same order ({}) went out{} {}s ago, while this one was being checked or just before you approved it. Look in the Order Book. If you want it a second time, ask for it again.",
            order, chat, seconds
        ),
        State::OnItsWay => format!(
            "Nothing was sent for this one: the same order ({}) was sent{} {}s ago and has no answer yet. Look in the Order Book in a minute. If it is not there, ask for it again.",
            order, chat, seconds
        ),
        State::Unanswered => format!(
            "Nothing was sent for this one: the same order ({}) was sent{} shortly before and no answer came, so it may have been placed. Look in the Order Book first, and ask for it again only if it is not there.",
            order, chat
        ),
    };
    let mut details = json!({
        "symbol": intent.symbol,
        "seconds_ago": rounded,
        "window_seconds": window,
    });
    if elsewhere {
        details["other_chat"] = json!(true);
    }
    blocked(RiskCode::DuplicateOrder, reason, details)
}

/// `(later - earlier).total_seconds()`, to the microsecond.
fn seconds_between(earlier: DateTime<Utc>, later: DateTime<Utc>) -> f64 {
    let micros = (later - earlier).num_microseconds().unwrap_or(i64::MAX);
    micros as f64 / 1_000_000.0
}
