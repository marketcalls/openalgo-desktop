//! Why nothing is sent for a position, whatever the orders beside it leave of
//! it: OpenAlgo is signed in to no broker or to another account, the position
//! book that every exit reads first cannot be read, or no price reaches its
//! stop. An exit runs into the same things (`RiskMonitor::exit_blocked`,
//! `RiskMonitor::close`), so a message that says what a stop or a Close still
//! sends asks here first (`rest`).

use super::exits::protected_side;
use super::guard::{sends_nothing, Guard};
use super::{Inner, Leg, RiskMonitor};
use crate::scalping::store::MODE_LIVE;
use crate::services::live_owner::LiveOwner;
use crate::strategy::dispatch::{OrderGateway, RunMode};
use chrono::{DateTime, Utc};

/// A price that has come within this time says more than the last look at the
/// feed, which is as old at the most (`watch`).
const JUST_CAME_MS: i64 = 2_000;

/// Who was signed in to a broker when it was asked last. The answer can come
/// from the database, so it is asked outside the monitor's lock, and never by
/// the loop that judges the prices: that one goes by this.
pub(super) enum Session {
    SignedOut,
    Of(Option<LiveOwner>),
}

impl Session {
    /// Who is signed in now.
    fn now(gateway: &dyn OrderGateway) -> Self {
        match gateway.authorised(RunMode::Live) {
            Err(_) => Self::SignedOut,
            Ok(()) => Self::Of(LiveOwner::active(gateway)),
        }
    }
}

/// Why nothing is sent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Idle {
    SignedOut,
    /// OpenAlgo is signed in to `now`, and the position is in the account `of`.
    Elsewhere {
        now: String,
        of: String,
    },
    /// The position book could not be read for a while.
    BookUnread,
    /// No price reaches the stop: a Close still goes out.
    NoPrices,
}

impl Idle {
    /// What the trader is told of it, for a position with `guard` set, or with
    /// nothing. `close`: what a Close still does, when that goes out.
    pub(super) fn says(&self, guard: Option<Guard>, close: &str) -> String {
        match self {
            Self::SignedOut => " OpenAlgo is not signed in to your broker, so nothing is sent for this position. Watch it yourself until you have signed in.".to_string(),
            Self::Elsewhere { now, of } => format!(
                " OpenAlgo is signed in to {}, so nothing is sent for this position, which is in {}. Watch it yourself until you sign in to {}.",
                now, of, of
            ),
            Self::BookUnread => format!(
                " The position book could not be read for this contract when OpenAlgo tried last. Every exit reads it first, so {} until it can be read. Watch the position yourself until then.",
                sends_nothing(guard)
            ),
            Self::NoPrices => format!(
                " No prices reach OpenAlgo for this contract, so {} until they do.{} Watch the position yourself until then.",
                sends_nothing(guard), close
            ),
        }
    }
}

impl Inner {
    /// Why the stop on `side` of the leg `key`, or a Close when it has none,
    /// sends nothing now whatever is left of the position.
    pub(super) fn idle(&self, key: &str, side: i64, now: DateTime<Utc>) -> Option<Idle> {
        let stop = self.with_a_level(key);
        let stop = stop.filter(|l| protected_side(&l.sl) == side);
        let sent = self.attempts.get(key);
        if key.starts_with(MODE_LIVE) {
            match &self.session {
                Some(Session::SignedOut) => return Some(Idle::SignedOut),
                Some(Session::Of(Some(active))) => {
                    let orders = sent.map(|e| &e.leg.owner);
                    let mut owners = orders.into_iter().chain(stop.map(|l| &l.sl.owner));
                    if let Some(of) = owners.find(|o| o.refusal(Some(active)).is_some()) {
                        let (now, of) = (active.describe(), of.describe());
                        return Some(Idle::Elsewhere { now, of });
                    }
                }
                _ => {}
            }
        }
        // Without any order that took from it, a Close goes by the row.
        let reads_it = stop.is_some() || sent.is_some_and(|e| e.attempt.takes(side));
        if reads_it && sent.is_some_and(|e| self.reads.is_unread(&e.leg)) {
            return Some(Idle::BookUnread);
        }
        stop.filter(|l| !self.has_prices(l, now))
            .map(|_| Idle::NoPrices)
    }

    /// Prices reach the stop of `leg`.
    pub(super) fn has_prices(&self, leg: &Leg, now: DateTime<Utc>) -> bool {
        let since = |at: DateTime<Utc>| (now - at).num_milliseconds();
        let just_came = leg.priced.is_some_and(|(at, _)| since(at) < JUST_CAME_MS);
        just_came || self.streams(leg, now) == Some(true)
    }
}

impl RiskMonitor {
    /// Asks who is signed in, for what is said from here on. On the blocking
    /// pool: with no free connection the answer can take ten seconds.
    pub(super) async fn ask_who(&self) {
        let gateway = self.gateway.clone();
        let asked = tokio::task::spawn_blocking(move || Session::now(gateway.as_ref())).await;
        // Without an answer nobody knows.
        self.inner.lock().session = Some(asked.unwrap_or(Session::Of(None)));
    }

    /// The same for a page that waits for it.
    pub(super) fn ask_who_now(&self) {
        let session = Session::now(self.gateway.as_ref());
        self.inner.lock().session = Some(session);
    }
}
