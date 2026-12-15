//! References tied to the broker session that took them (CLAUDE.md "A
//! reference to the market-data manager belongs to the broker session that
//! took it").
//!
//! `disconnect` forgets every reference when a broker session ends. A
//! holder that keeps its own record of what it holds (strategies and
//! scalping stops through `FeedPrices`, the sandbox's feed worker, Flow)
//! ties each reference to the session it took it in, the bus's session
//! generation, gives back only one of the session running now, and takes
//! again in a new session what it held in an ended one. It names that
//! session with each take and release here, and whether the session has
//! ended is decided under the registry lock, so the holder's record and
//! the manager's count agree whichever comes first, the end or the take.
//!
//! A new session begins two generations (`BrokerRuntime::activate`): one
//! as the old session's teardown starts, and one once it is torn down. A
//! holder renewing in between took a reference for the first, in which no
//! session ever runs, after the feed had forgotten the old session's, and
//! nothing forgot it: once the holder took it again for the second and
//! let go, the feed kept streaming the instrument for nobody until the next
//! session change (lane 112, behind a Windows CI failure of
//! `a_new_broker_session_takes_a_runs_prices_again`). The runtime now ends
//! both generations here as the teardown starts (`end_session`). A take
//! for an ended session is answered as taken and forgotten with it, which
//! the holder already takes again in the session running now; a refusal
//! would leave a strategy that starts in that moment unpriced by the feed.

use super::WebSocketManager;
use crate::brokers::common::streaming::FeedSubscription;
use crate::error::Result;

impl WebSocketManager {
    /// Broker session `session` (the bus's session generation) and every
    /// one before it have ended: a holder that names one of them takes
    /// nothing and gives nothing back from here. Called as a session's
    /// teardown starts, before `disconnect` forgets what was taken earlier.
    pub fn end_session(&self, session: u64) {
        let mut reg = self.registry.lock();
        reg.live_from = reg.live_from.max(session.saturating_add(1));
    }

    /// `admit` for a holder that took its references in broker session
    /// `session`. For an ended session nothing is taken: each item is
    /// answered as taken and forgotten with its session.
    pub async fn admit_in(
        &self,
        session: u64,
        subs: Vec<FeedSubscription>,
    ) -> Vec<std::result::Result<(), String>> {
        self.admit_for(Some(session), subs).await
    }

    /// `subscribe` for a holder that took its references in broker
    /// session `session`; for an ended session nothing is taken.
    pub async fn subscribe_in(&self, session: u64, subs: Vec<FeedSubscription>) -> Result<()> {
        self.subscribe_for(Some(session), subs).await
    }

    /// `unsubscribe` for a holder that took its references in broker
    /// session `session`: nothing goes back for an ended session, whose
    /// references the feed forgot (another holder's may stand in their
    /// place).
    pub async fn unsubscribe_in(&self, session: u64, subs: Vec<FeedSubscription>) -> Result<()> {
        self.unsubscribe_for(Some(session), subs).await
    }
}
