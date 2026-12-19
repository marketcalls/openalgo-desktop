//! Pacing for CoinDCX REST calls (web `api/rate_limiter.py`).
//!
//! What CoinDCX publishes: about 4 order writes a second, 10 calls a second
//! in aggregate against `api.coindcx.com`, 960 a minute in its FAQ, and
//! per-minute ceilings for a few spot calls (Cancel All 30, Active Orders
//! 300). `public.coindcx.com` publishes nothing and sits behind Cloudflare,
//! which answers a burst with HTTP 429 and then blocks the address for a
//! while, so it is paced well under what the api host allows.
//!
//! Three layers, as on the web:
//!
//! * each clock spaces its calls and caps them per minute
//!   (`common::ratelimit::Budget`, a window of one call per interval);
//! * every api-host clock also claims the host's aggregate clock in the
//!   same hold, so orders and reads together stay inside 10 a second;
//! * a throttle answer cools the whole host down for 5, 20, then 60 s in a
//!   row (forgotten after 120 s without one). A call made while the host
//!   cools down for longer than ten seconds is refused at once with
//!   [`LIMITED_MESSAGE`] instead of feeding the block.
//!
//! A call waits at most `ratelimit::MAX_QUEUE_WAIT` for its turn, as every
//! desktop pacer does.

use crate::brokers::common::outcome;
use crate::brokers::common::ratelimit::{Budget, Denied, Limits, Rolling, MAX_QUEUE_WAIT};
use crate::error::{AppError, Result};
use parking_lot::Mutex;
use std::time::Duration;
use tokio::time::Instant;

/// What a trader reads when CoinDCX has limited this computer.
pub const LIMITED_MESSAGE: &str = "CoinDCX is limiting requests from this computer. Wait about a minute, close extra option chain or tool pages, and try again.";

/// A cool-down longer than this is refused at once instead of waited out.
pub const MAX_COOLDOWN_WAIT: Duration = Duration::from_secs(10);
/// Cool-down after the first, second and later throttle answers in a row.
pub const COOLDOWNS: [Duration; 3] = [
    Duration::from_secs(5),
    Duration::from_secs(20),
    Duration::from_secs(60),
];
/// Strikes are forgotten after this long without a throttle answer.
pub const STRIKE_MEMORY: Duration = Duration::from_secs(120);
/// Times a throttled call is sent again (web `MAX_RETRIES`).
pub const MAX_RETRIES: u32 = 2;

/// The pacing lane a call takes (web `_SPECS`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Clock {
    /// Signed reads and public reads on the api host.
    Private,
    /// Order writes: about 4 a second.
    Order,
    /// Spot `active_orders`: 300 a minute.
    ActiveOrders,
    /// Spot `cancel_all`: 30 a minute.
    CancelAll,
    /// `public.coindcx.com`.
    Public,
}

/// The two hosts, each with its own cool-down.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Host {
    Api,
    Public,
}

impl Clock {
    pub fn host(self) -> Host {
        match self {
            Clock::Public => Host::Public,
            _ => Host::Api,
        }
    }
}

fn spaced(interval_ms: u64, per_minute: Option<u32>) -> Budget {
    let mut windows = vec![Rolling {
        max: 1,
        span: Duration::from_millis(interval_ms),
    }];
    if let Some(n) = per_minute {
        windows.push(Rolling::per_minute(n));
    }
    Budget::new(Limits {
        windows,
        per_day: None,
    })
}

#[derive(Debug, Default, Clone, Copy)]
struct Strikes {
    blocked_until: Option<Instant>,
    count: usize,
    last: Option<Instant>,
}

/// Every clock of one adapter, shared by all its calls.
#[derive(Debug)]
pub struct Pacing {
    api: Budget,
    private: Budget,
    order: Budget,
    active_orders: Budget,
    cancel_all: Budget,
    public: Budget,
    api_strikes: Mutex<Strikes>,
    public_strikes: Mutex<Strikes>,
    cooldowns: [Duration; 3],
}

impl Default for Pacing {
    fn default() -> Self {
        Self {
            api: spaced(100, Some(900)),
            private: spaced(100, None),
            order: spaced(250, None),
            active_orders: spaced(250, Some(280)),
            cancel_all: spaced(2000, Some(28)),
            public: spaced(500, Some(100)),
            api_strikes: Mutex::new(Strikes::default()),
            public_strikes: Mutex::new(Strikes::default()),
            cooldowns: COOLDOWNS,
        }
    }
}

impl Pacing {
    /// Clocks spaced a millisecond apart with no per-minute ceilings, and
    /// the given cool-downs (tests against a local fake CoinDCX, where real
    /// spacing would only slow them; the real clocks are tested with paused
    /// time below).
    pub fn unpaced(cooldowns: [Duration; 3]) -> Self {
        Self {
            api: spaced(1, None),
            private: spaced(1, None),
            order: spaced(1, None),
            active_orders: spaced(1, None),
            cancel_all: spaced(1, None),
            public: spaced(1, None),
            api_strikes: Mutex::new(Strikes::default()),
            public_strikes: Mutex::new(Strikes::default()),
            cooldowns,
        }
    }

    fn budget(&self, clock: Clock) -> &Budget {
        match clock {
            Clock::Private => &self.private,
            Clock::Order => &self.order,
            Clock::ActiveOrders => &self.active_orders,
            Clock::CancelAll => &self.cancel_all,
            Clock::Public => &self.public,
        }
    }

    fn strikes(&self, host: Host) -> &Mutex<Strikes> {
        match host {
            Host::Api => &self.api_strikes,
            Host::Public => &self.public_strikes,
        }
    }

    fn host_budgets(&self, host: Host) -> Vec<&Budget> {
        match host {
            Host::Api => vec![
                &self.api,
                &self.private,
                &self.order,
                &self.active_orders,
                &self.cancel_all,
            ],
            Host::Public => vec![&self.public],
        }
    }

    /// Wait for this clock's turn (web `consume`). Refused before anything
    /// is booked while the host cools down for longer than ten seconds, or
    /// when the turn is further away than the shared queue limit.
    pub async fn consume(&self, clock: Clock) -> Result<()> {
        let now = Instant::now();
        let blocked = self.strikes(clock.host()).lock().blocked_until;
        if blocked.is_some_and(|until| until > now + MAX_COOLDOWN_WAIT) {
            return Err(outcome::busy(LIMITED_MESSAGE));
        }
        let outer = (clock.host() == Host::Api).then_some(&self.api);
        match self
            .budget(clock)
            .acquire_with(outer, now + MAX_QUEUE_WAIT)
            .await
        {
            Ok(()) => Ok(()),
            Err(Denied::Wait(_)) | Err(Denied::Daily(_)) => Err(outcome::busy(
                crate::brokers::common::ratelimit::BUSY_MESSAGE,
            )),
        }
    }

    /// CoinDCX throttled this host: cool every clock on it down, longer for
    /// each repeat (web `penalize`). Returns the cool-down.
    pub fn penalize(&self, clock: Clock) -> Duration {
        let now = Instant::now();
        let cooldown = {
            let mut s = self.strikes(clock.host()).lock();
            if s.last
                .is_none_or(|t| now.saturating_duration_since(t) > STRIKE_MEMORY)
            {
                s.count = 0;
            }
            s.count += 1;
            s.last = Some(now);
            let cooldown = self.cooldowns[s.count.min(self.cooldowns.len()) - 1];
            let until = now + cooldown;
            if s.blocked_until.is_none_or(|t| t < until) {
                s.blocked_until = Some(until);
            }
            cooldown
        };
        for b in self.host_budgets(clock.host()) {
            b.cool_down(now + cooldown);
        }
        tracing::warn!(
            "CoinDCX limited the {:?} host: pausing its calls for {}s",
            clock.host(),
            cooldown.as_secs()
        );
        cooldown
    }

    /// A call went through: the next throttle starts from the shortest
    /// cool-down (web `reset_strikes`).
    pub fn reset_strikes(&self, clock: Clock) {
        self.strikes(clock.host()).lock().count = 0;
    }
}

/// The refusal for a call the limit stopped (web `BrokerBusyError` with
/// [`LIMITED_MESSAGE`]): nothing reached CoinDCX's books.
pub fn limited() -> AppError {
    outcome::busy(LIMITED_MESSAGE)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test(start_paused = true)]
    async fn orders_are_spaced_a_quarter_second_apart() {
        let p = Pacing::default();
        let t0 = Instant::now();
        p.consume(Clock::Order).await.unwrap();
        p.consume(Clock::Order).await.unwrap();
        assert!(Instant::now() - t0 >= Duration::from_millis(250));
    }

    #[tokio::test(start_paused = true)]
    async fn an_order_and_a_read_share_the_api_aggregate() {
        let p = Pacing::default();
        let t0 = Instant::now();
        p.consume(Clock::Order).await.unwrap();
        p.consume(Clock::Private).await.unwrap();
        assert!(Instant::now() - t0 >= Duration::from_millis(100));
        // The public host is apart.
        let t1 = Instant::now();
        p.consume(Clock::Public).await.unwrap();
        assert_eq!(Instant::now(), t1);
    }

    #[tokio::test(start_paused = true)]
    async fn repeated_throttles_escalate_and_a_long_cooldown_is_refused() {
        let p = Pacing::default();
        assert_eq!(p.penalize(Clock::Public), Duration::from_secs(5));
        assert_eq!(p.penalize(Clock::Public), Duration::from_secs(20));
        assert_eq!(p.penalize(Clock::Public), Duration::from_secs(60));
        assert_eq!(p.penalize(Clock::Public), Duration::from_secs(60));
        let e = p.consume(Clock::Public).await.unwrap_err();
        assert!(matches!(e, AppError::Busy(ref m) if m == LIMITED_MESSAGE));
        // The api host is not blocked by the public host's throttle.
        p.consume(Clock::Private).await.unwrap();
    }

    #[tokio::test(start_paused = true)]
    async fn a_short_cooldown_is_waited_out_and_success_resets_the_strikes() {
        let p = Pacing::default();
        let t0 = Instant::now();
        p.penalize(Clock::Order);
        p.consume(Clock::Private).await.unwrap();
        assert!(Instant::now() - t0 >= Duration::from_secs(5));
        p.reset_strikes(Clock::Private);
        assert_eq!(p.penalize(Clock::Private), Duration::from_secs(5));
    }

    #[tokio::test(start_paused = true)]
    async fn strikes_are_forgotten_after_two_quiet_minutes() {
        let p = Pacing::default();
        p.penalize(Clock::Public);
        tokio::time::advance(STRIKE_MEMORY + Duration::from_secs(1)).await;
        assert_eq!(p.penalize(Clock::Public), Duration::from_secs(5));
    }
}
