//! Per-IP moving-window rate limits, matching the web's Flask-Limiter setup.
//!
//! | Bucket       | Limit           | Applies to                                        |
//! |--------------|-----------------|---------------------------------------------------|
//! | Api          | per endpoint    | each `/api/v1` route in its own window, at the web's limit on it ([`api_limits`]) |
//! | LoginMinute  | 5 per minute    | `/auth/login`, `/auth/login/totp` (and `-setup`), broker logins |
//! | LoginHour    | 25 per hour     | same                                              |
//! | ApiKeyFail   | 10 per minute   | failed API-key checks; over it the key is not even tried |
//! | StrategyWebhook | 100 per minute | `/strategy/webhook/<token>` per caller address |
//! | FlowWebhook  | 100 per minute  | `/flow/webhook/<token>[/<symbol>]` per caller address, and per token |
//! | AutomationCall | 10 per minute | `/agent/webhook/<token>` per automation, whoever calls |
//! | WebhookFail  | 10 per minute   | failed strategy, Chartink, Flow and automation webhook authentications, and wrong ChatGPT import codes, per caller |
//!
//! Sign-in to OpenAlgo itself also has a failure budget per source
//! ([`LoginBackoff`]), whatever name is typed. Callers behind a tunnel share
//! one address; for a stable credential checked against a stored secret
//! (webhook address, strategy token, API key) their failures are counted per
//! credential (`middleware::limiter_key`), never for sign-in.
//!
//! No rate-limit headers are sent (web contract). Memory is bounded: windows
//! are trimmed on every check and the table is swept when it grows.

mod api_limits;

pub use api_limits::Endpoint;
use parking_lot::Mutex;
use std::collections::{HashMap, VecDeque};
use std::net::IpAddr;
use std::time::{Duration, Instant};

use crate::server::sign_in_proofs::{Holder, ProvenSource, SignInProofs, Standing};

pub const MAX_ENTRIES: usize = 8192;

/// Where hits from new addresses are counted while the table is full of
/// live entries: one shared bucket, so a full table fails closed instead of
/// forgetting anyone's count. In `100:0:0:2::/64` of the discard-only
/// `100::/64` range: an address nothing is sent to or banned.
pub const OVERFLOW: IpAddr = IpAddr::V6(std::net::Ipv6Addr::new(0x100, 0, 0, 2, 0, 0, 0, 0));

/// A per-credential key (`middleware::limiter_key`, `100:0:0:1::/64`): the
/// window of a valid credential behind a tunnel, recreated on its next
/// request. Callers cannot mint these with invented credentials (their
/// failures count per caller), but they are the first to go when the
/// table is full.
fn minted(ip: &IpAddr) -> bool {
    matches!(ip, IpAddr::V6(v) if v.segments()[..4] == [0x100, 0, 0, 1])
}

/// A request window: it holds no failure and no penalty, so it may be
/// dropped to make room (that caller's window starts afresh). Failure
/// budgets and sign-in limits are never dropped while they count.
fn request_window(bucket: Bucket, ip: &IpAddr) -> bool {
    // The shared overflow window and a network's aggregate are never
    // dropped: a fresh one would not limit anyone.
    *ip != OVERFLOW
        && !crate::server::addr::is_aggregate(*ip)
        && !matches!(bucket, Bucket::LoginMinute | Bucket::LoginHour)
        && (minted(ip)
            || matches!(
                bucket,
                Bucket::Api(_)
                    | Bucket::Guard
                    | Bucket::StrategyWebhook
                    | Bucket::ChartinkWebhook
                    | Bucket::FlowWebhook
                    | Bucket::AutomationCall
                    | Bucket::AgentApi
                    | Bucket::AgentStream
                    | Bucket::AgentTest
                    | Bucket::AgentViews
                    | Bucket::AgentViewState
                    | Bucket::AgentTransfer
                    | Bucket::AgentMedia
                    | Bucket::AgentPages
                    | Bucket::AgentPageAsks
                    | Bucket::AgentBacktests
                    | Bucket::AlertTest
                    | Bucket::ChartSyncSave
                    | Bucket::ChartSyncSummary
                    | Bucket::ChartSyncState
                    | Bucket::ChartSyncModule
                    | Bucket::ChartSyncInstrument
                    | Bucket::DeviceWatchlists
                    | Bucket::Device(_)
            ))
}

/// How many times one device's limit an aggregate allows: every device of
/// one of this machine's own IPv6 networks together
/// (`addr::aggregate_key`), well above a household's legitimate use.
pub const AGGREGATE_FACTOR: usize = 5;

/// Keys that always get their own entry, so a full table never puts this
/// computer, the shared tunnel and MCP identities (`100::/64`) or a
/// network's aggregate in the overflow bucket. A handful of keys.
fn reserved(ip: &IpAddr) -> bool {
    if crate::server::addr::is_aggregate(*ip) {
        return true;
    }
    match ip {
        IpAddr::V4(v) => v.is_loopback(),
        IpAddr::V6(v) => {
            v.is_loopback()
                || v.to_ipv4_mapped().is_some_and(|m| m.is_loopback())
                || v.segments()[..4] == [0x100, 0, 0, 0]
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Bucket {
    /// One `/api/v1` endpoint's window, at the web's limit on it.
    Api(Endpoint),
    LoginMinute,
    LoginHour,
    /// Failed API keys, MCP tokens and feed keys by caller, one budget for
    /// all three (`middleware::failures_exhausted`). Spent, it refuses
    /// further invalid attempts early; never a valid credential.
    ApiKeyFail,
    /// Every request by caller: a resource guard well above legitimate use
    /// (`middleware::peer_layer`, the feed's `authenticate`).
    Guard,
    /// `/strategy/webhook/<token>` by caller address (web
    /// `WEBHOOK_RATE_LIMIT`, 100 per minute).
    StrategyWebhook,
    /// `/chartink/webhook/<id>` by caller address (web
    /// `WEBHOOK_RATE_LIMIT`, 100 per minute).
    ChartinkWebhook,
    /// `/flow/webhook/<token>` and `/flow/webhook/<token>/<symbol>`, one
    /// budget for both spellings: by caller address, and by token under a
    /// keyed digest (`middleware::limiter_key`), so a leaked token is capped
    /// however many addresses replay it (web `WEBHOOK_RATE_LIMIT`, scopes
    /// `flow_webhook_caller` and `flow_webhook_workflow`, 100 per minute).
    FlowWebhook,
    /// An automation's address by the automation, under a keyed digest
    /// (`middleware::keyed_limiter_key`), whoever calls it: each call can
    /// start an answer of a model (web `ROUTINE_ADDRESS_RATE_LIMIT`, 10 per
    /// minute).
    AutomationCall,
    /// Failed strategy and Chartink webhook authentications (unknown
    /// address, caller outside the allowlist) by caller. Spent, it refuses
    /// further invalid attempts early; never a valid webhook address.
    WebhookFail,
    /// The Agent's ordinary routes together (web `AGENT_RATE_LIMIT`, 240 per
    /// minute, one shared scope so alternating routes draws no fresh budget).
    AgentApi,
    /// The Agent's streaming routes (web `AGENT_STREAM_RATE_LIMIT`, 30 per
    /// minute): a stream holds a connection and bills a provider.
    AgentStream,
    /// The Agent's routes that reach a provider to test it (web
    /// `AGENT_TEST_RATE_LIMIT`, 12 per minute).
    AgentTest,
    /// The reads the cards of an answer make (web `VIEW_DATA_RATE_LIMIT`,
    /// 300 per minute), apart from the other Agent routes.
    AgentViews,
    /// What the trader picks in a view, kept with the answer.
    AgentViewState,
    /// Reading a file for an import, and importing it (web
    /// `TRANSFER_RATE_LIMIT`, 20 per minute): each reads the whole file.
    AgentTransfer,
    /// The images, videos and sound of a chat (web `MEDIA_RATE_LIMIT`, 600
    /// per minute): a page loads many at once, and a video asks for a part
    /// with every jump.
    AgentMedia,
    /// The pages of connectors in a chat (web `PAGE_RATE_LIMIT` in
    /// `blueprints/agent_apps.py`, 600 per minute).
    AgentPages,
    /// What those pages ask of their connector (web `APP_RPC_RATE_LIMIT`, 120
    /// per minute).
    AgentPageAsks,
    /// A kept backtest's page and its trades (web `BACKTEST_RATE_LIMIT`, 120
    /// per minute).
    AgentBacktests,
    /// An alert channel's test message (web `TEST_RATE_LIMIT` in
    /// `blueprints/alert_channels.py`, 5 per minute): a real send to a real
    /// account.
    AlertTest,
    /// Chart sync's routes (web `blueprints/chart_sync.py`): a save and a
    /// state read 60 per minute, the summary 30, a module 300. Counted per
    /// browser session, or per device (its grant), under a keyed digest
    /// (`middleware::keyed_limiter_key`), so no other caller can spend the
    /// desktop window's (the web counts a browser per account).
    ChartSyncSave,
    ChartSyncSummary,
    ChartSyncState,
    ChartSyncModule,
    /// A device's instrument facts, 120 per minute per device (its grant).
    ChartSyncInstrument,
    /// A device's read of the watchlists (web `blueprints/watchlist.py`),
    /// chart sync's state read rate, 60 per minute per device.
    DeviceWatchlists,
    /// Device sign-in's request windows (`device_auth::limits`).
    Device(crate::device_auth::limits::DeviceLimit),
}

impl Bucket {
    pub fn limit(&self) -> (usize, Duration) {
        match self {
            Bucket::Api(endpoint) => {
                let (n, secs) = endpoint.rate().limit();
                (n, Duration::from_secs(secs))
            }
            Bucket::LoginMinute => (5, Duration::from_secs(60)),
            Bucket::LoginHour => (25, Duration::from_secs(3600)),
            Bucket::ApiKeyFail => (10, Duration::from_secs(60)),
            Bucket::Guard => (1000, Duration::from_secs(1)),
            Bucket::StrategyWebhook | Bucket::ChartinkWebhook | Bucket::FlowWebhook => {
                (100, Duration::from_secs(60))
            }
            Bucket::AutomationCall | Bucket::WebhookFail => (10, Duration::from_secs(60)),
            Bucket::AgentApi => (240, Duration::from_secs(60)),
            Bucket::AgentStream => (30, Duration::from_secs(60)),
            Bucket::AgentTest => (12, Duration::from_secs(60)),
            Bucket::AgentViews => (300, Duration::from_secs(60)),
            Bucket::AgentViewState => (60, Duration::from_secs(60)),
            Bucket::AgentTransfer => (20, Duration::from_secs(60)),
            Bucket::AgentMedia | Bucket::AgentPages => (600, Duration::from_secs(60)),
            Bucket::AgentPageAsks | Bucket::AgentBacktests => (120, Duration::from_secs(60)),
            Bucket::AlertTest => (5, Duration::from_secs(60)),
            Bucket::ChartSyncSave | Bucket::ChartSyncState | Bucket::DeviceWatchlists => {
                (60, Duration::from_secs(60))
            }
            Bucket::ChartSyncSummary => (30, Duration::from_secs(60)),
            Bucket::ChartSyncModule => (300, Duration::from_secs(60)),
            Bucket::ChartSyncInstrument => (120, Duration::from_secs(60)),
            Bucket::Device(limit) => limit.limit(),
        }
    }

    /// Flask-Limiter's description, which is the web's 429 body for /api/v1.
    pub fn describe(&self) -> String {
        let (n, w) = self.limit();
        match w.as_secs() {
            1 => format!("{} per 1 second", n),
            60 => format!("{} per 1 minute", n),
            _ => format!("{} per 1 hour", n),
        }
    }

    /// The window an `/api/v1` path counts against: its endpoint's own
    /// (docs-19).
    pub fn for_api_path(path: &str) -> Bucket {
        Bucket::Api(api_limits::endpoint_for(path))
    }
}

/// Failed sign-ins tolerated before a wait is imposed.
pub const BACKOFF_FREE_FAILURES: u32 = 5;
/// The first wait; it doubles with each further failure.
pub const BACKOFF_FIRST: Duration = Duration::from_secs(30);
/// The longest wait: a delay, never a long lockout of the account.
pub const BACKOFF_MAX: Duration = Duration::from_secs(5 * 60);
/// Failures are forgotten after this long without a new one.
pub const BACKOFF_FORGET: Duration = Duration::from_secs(60 * 60);

/// Failed sign-ins from every source but this computer together that are
/// checked in one minute: the account's own budget across addresses, so a
/// botnet's guesses at the account do not grow with its addresses (web login
/// eval `guesses-at-one-account-are-bounded`: at most 25 checked a minute
/// from 20 addresses). A throughput cap, not a doubling lockout: the window
/// starts over each minute (security review 2026-12-20).
pub const ACCOUNT_FAILURES_PER_MINUTE: u32 = 20;
/// The window [`ACCOUNT_FAILURES_PER_MINUTE`] counts in.
pub const ACCOUNT_WINDOW: Duration = Duration::from_secs(60);
/// The same budget over an hour: at most 2,400 guesses a day at the one
/// account from the whole internet, where the minute cap alone allowed
/// 28,800. Five minutes of a full minute cap, so a burst like the web
/// eval's (100 guesses from 20 addresses) is held to its 20 checked in the
/// first minute and spends the hour after five such minutes. The owner is
/// not kept out by it: a proven source
/// ([`crate::server::sign_in_proofs`]) is exempt.
pub const ACCOUNT_FAILURES_PER_HOUR: u32 = 100;
/// The window [`ACCOUNT_FAILURES_PER_HOUR`] counts in.
pub const ACCOUNT_HOUR: Duration = Duration::from_secs(60 * 60);

/// Network sources tracked one by one; past this, new ones share
/// [`SignInSource::Overflow`]. This computer and the tunnel never count
/// toward it and are never dropped.
pub const BACKOFF_NETWORK_SOURCES: usize = 1024;
/// Known browsers and signed-in sessions with a budget of their own
/// ([`SignInSource::Holder`]) at once: twice the known browsers there can
/// be, with room for sessions. Each took a complete sign-in, so strangers
/// add none; past it, one is counted on its address as anyone is.
pub const BACKOFF_HOLDERS: usize = 256;

/// Where a sign-in attempt comes from. Each source has its own failure
/// budget for the one account on this computer, so a caller from one source
/// can never delay a sign-in from another: above all, nothing remote can
/// delay the trader at the desktop.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SignInSource {
    /// A program on this computer (a loopback peer that did not come through
    /// a tunnel or proxy). A malicious local process already owns the OS
    /// account, so only it can delay this budget.
    Local,
    /// Every caller behind a tunnel or proxy on this computer, together:
    /// the app cannot see their addresses.
    Tunnel,
    /// A device on the network. IPv6 addresses are grouped by their /64,
    /// which one device can rotate through freely.
    Network(IpAddr),
    /// Network sources beyond [`BACKOFF_NETWORK_SOURCES`], together.
    Overflow,
    /// A known browser, a signed-in session or the holder of the setup
    /// link ([`crate::server::sign_in_proofs`]), wherever it calls from:
    /// strangers can neither spend this budget nor push it into another.
    Holder(Holder),
    /// Not a source: the account's budget that every source but `Local`
    /// also spends ([`ACCOUNT_FAILURES_PER_MINUTE`]).
    Remote,
    /// Not a source: the same budget over the hour
    /// ([`ACCOUNT_FAILURES_PER_HOUR`]).
    RemoteHour,
}

/// One claimed sign-in attempt ([`LoginBackoff::claim`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Claim {
    /// The budget it was counted in.
    pub key: SignInSource,
    /// Where it came from: what a complete sign-in proves.
    source: SignInSource,
    /// The failure count right after it was claimed.
    count: u32,
    /// Whether it was also counted in the account's remote windows (every
    /// source but this computer).
    remote: bool,
}

#[derive(Debug, Clone, Copy)]
struct BackoffState {
    /// Attempts counted as failures (including ones still being checked).
    failures: u32,
    /// No attempt is checked before this instant.
    until: Option<Instant>,
    last_attempt: Instant,
}

/// The wait `failures` failures impose when `free` are tolerated.
fn backoff_wait(failures: u32, free: u32) -> Duration {
    match failures.saturating_sub(free) {
        0 => Duration::ZERO,
        over => BACKOFF_FIRST
            .saturating_mul(1u32 << (over - 1).min(16))
            .min(BACKOFF_MAX),
    }
}

/// The sign-in failure budget of the one account on this computer, per
/// [`SignInSource`]: wrong passwords, wrong authenticator codes, and
/// sign-ins with a name that is not the account's all spend the budget of
/// the source they came from. After [`BACKOFF_FREE_FAILURES`] failures each
/// further failure imposes a wait that doubles from [`BACKOFF_FIRST`] up to
/// [`BACKOFF_MAX`]; while it runs no attempt from that source is checked,
/// the right password included. It is a delay, never a lockout: once the
/// wait has passed the right password works. A complete sign-in clears the
/// source's budget; failures are forgotten after [`BACKOFF_FORGET`] without
/// one.
///
/// An attempt is claimed ([`Self::claim`]) before the password or code is
/// checked, and counts as a failure from that moment, under the same lock
/// that checks the wait: requests sent in parallel cannot all pass before
/// the first failure is recorded. The outcome then clears the budget
/// ([`Self::succeed`]), keeps the failure, or gives the attempt back
/// ([`Self::release`]) when nothing was checked or the password was right
/// but a code is still needed.
///
/// Keyed by source, never by the name typed, so a flood of made-up names
/// spends only its own source's budget and cannot push another source's
/// count out of the table. Every source but this computer also spends the
/// account's remote budget ([`SignInSource::Remote`]: at most
/// [`ACCOUNT_FAILURES_PER_MINUTE`] failures a minute and
/// [`ACCOUNT_FAILURES_PER_HOUR`] an hour), so guesses from many addresses
/// are bounded together; nothing remote ever delays a sign-in at this
/// computer, and a proven source ([`crate::server::sign_in_proofs`]) is not
/// held by the account's budget, only by one of its own that strangers can
/// neither spend nor fill. A refused attempt is stored nowhere, so callers
/// that are held up add nothing to the table. A complete sign-in gives its
/// own attempt back to the remote budget but does not clear the window.
/// Cross-site requests are
/// refused before they get here, so a web page cannot spend the budget of
/// this computer.
#[derive(Default)]
pub struct LoginBackoff {
    map: Mutex<HashMap<SignInSource, BackoffState>>,
    /// Sources that signed in completely (locked after `map` when both are
    /// held).
    pub proofs: SignInProofs,
}

impl LoginBackoff {
    /// The budget `source` is counted in: itself, or [`SignInSource::Overflow`]
    /// for a new network source when the table is full of recent ones.
    fn slot(
        map: &mut HashMap<SignInSource, BackoffState>,
        source: SignInSource,
        now: Instant,
    ) -> SignInSource {
        let network = |k: &SignInSource| matches!(k, SignInSource::Network(_));
        if !network(&source) || Self::fits(map, source, network, BACKOFF_NETWORK_SOURCES, now) {
            source
        } else {
            SignInSource::Overflow
        }
    }

    /// The budget of a proven caller, `own`
    /// ([`SignInProofs::own_key`]): never the one new sources share.
    fn own_slot(
        map: &mut HashMap<SignInSource, BackoffState>,
        own: SignInSource,
        source: SignInSource,
        now: Instant,
    ) -> SignInSource {
        let holder = |k: &SignInSource| matches!(k, SignInSource::Holder(_));
        if !holder(&own) || Self::fits(map, own, holder, BACKOFF_HOLDERS, now) {
            own
        } else {
            Self::slot(map, source, now)
        }
    }

    /// Whether `key` has a budget already, or there is room for one more
    /// of its `kind` under `cap`. Makes room only by dropping budgets that
    /// are spent and forgotten: never one still waiting or still counting.
    fn fits(
        map: &mut HashMap<SignInSource, BackoffState>,
        key: SignInSource,
        kind: impl Fn(&SignInSource) -> bool,
        cap: usize,
        now: Instant,
    ) -> bool {
        let held = |m: &HashMap<SignInSource, BackoffState>| m.keys().filter(|k| kind(k)).count();
        if map.contains_key(&key) || held(map) < cap {
            return true;
        }
        map.retain(|k, s| {
            !kind(k) || now.saturating_duration_since(s.last_attempt) < BACKOFF_FORGET
        });
        held(map) < cap
    }

    /// `key`'s state, started over when its failures are forgotten.
    fn state(
        map: &mut HashMap<SignInSource, BackoffState>,
        key: SignInSource,
        now: Instant,
    ) -> &mut BackoffState {
        let s = map.entry(key).or_insert(BackoffState {
            failures: 0,
            until: None,
            last_attempt: now,
        });
        if now.saturating_duration_since(s.last_attempt) >= BACKOFF_FORGET {
            *s = BackoffState {
                failures: 0,
                until: None,
                last_attempt: now,
            };
        }
        s
    }

    /// One of the account's remote windows (`key` [`SignInSource::Remote`]
    /// or [`SignInSource::RemoteHour`]), started over once it has run its
    /// length; `last_attempt` holds its start.
    fn remote_window(
        map: &mut HashMap<SignInSource, BackoffState>,
        key: SignInSource,
        now: Instant,
    ) -> &mut BackoffState {
        let len = Self::window_len(key);
        let s = map.entry(key).or_insert(BackoffState {
            failures: 0,
            until: None,
            last_attempt: now,
        });
        if now.saturating_duration_since(s.last_attempt) >= len {
            *s = BackoffState {
                failures: 0,
                until: None,
                last_attempt: now,
            };
        }
        s
    }

    fn window_len(key: SignInSource) -> Duration {
        if key == SignInSource::RemoteHour {
            ACCOUNT_HOUR
        } else {
            ACCOUNT_WINDOW
        }
    }

    /// Count a failure in a remote window; full, it waits out the rest of
    /// its length.
    fn count_remote(s: &mut BackoffState, key: SignInSource) {
        s.failures = s.failures.saturating_add(1);
        Self::hold_if_full(s, key);
    }

    /// A remote window's wait: the rest of its length while it holds its
    /// cap of failures, none below it.
    fn hold_if_full(s: &mut BackoffState, key: SignInSource) {
        let cap = if key == SignInSource::RemoteHour {
            ACCOUNT_FAILURES_PER_HOUR
        } else {
            ACCOUNT_FAILURES_PER_MINUTE
        };
        s.until = (s.failures >= cap).then(|| s.last_attempt + Self::window_len(key));
    }

    /// Give an attempt back to the account's remote windows. The wait
    /// follows the count: a proven source's sign-in, counted past a full
    /// window, must not lift the wait the strangers' failures set.
    fn give_back_remote(map: &mut HashMap<SignInSource, BackoffState>) {
        for key in [SignInSource::Remote, SignInSource::RemoteHour] {
            if let Some(s) = map.get_mut(&key) {
                s.failures = s.failures.saturating_sub(1);
                Self::hold_if_full(s, key);
            }
        }
    }

    /// The account's remote wait still running, if any: the minute's or
    /// the hour's, whichever is longer.
    fn account_wait(
        map: &mut HashMap<SignInSource, BackoffState>,
        now: Instant,
    ) -> Option<Duration> {
        let minute = Self::running(Self::remote_window(map, SignInSource::Remote, now), now);
        let hour = Self::running(Self::remote_window(map, SignInSource::RemoteHour, now), now);
        minute.max(hour)
    }

    /// The wait still running on `s`, if any.
    fn running(s: &BackoffState, now: Instant) -> Option<Duration> {
        s.until
            .map(|u| u.saturating_duration_since(now))
            .filter(|d| !d.is_zero())
    }

    /// Count a failure on `s`, starting its wait past `free`; the new count.
    fn count(s: &mut BackoffState, now: Instant, free: u32) -> u32 {
        s.failures = s.failures.saturating_add(1);
        s.last_attempt = now;
        let wait = backoff_wait(s.failures, free);
        s.until = (!wait.is_zero()).then(|| now + wait);
        s.failures
    }

    /// Claim an attempt from `source` before checking anything: `Err` with
    /// the remaining wait while one runs (the source's, or the account's
    /// remote one for a source that is not this computer); otherwise the
    /// attempt is counted as a failure now, and the claim is returned for
    /// [`Self::succeed`] or [`Self::release`].
    pub fn claim(&self, source: SignInSource, now: Instant) -> Result<Claim, Duration> {
        self.claim_as(source, None, now)
    }

    /// [`Self::claim`] for a sign-in with its `standing`. A proven source
    /// ([`SignInProofs::own_key`]) is not held by the account's budget, so
    /// a botnet spending it cannot keep the owner out, nor by the one new
    /// addresses share once a botnet has filled the table: it is counted
    /// on its own, which holds as for anyone, and its failures still count
    /// in the account's.
    pub fn claim_as(
        &self,
        source: SignInSource,
        standing: Option<Standing>,
        now: Instant,
    ) -> Result<Claim, Duration> {
        let mut map = self.map.lock();
        let own = standing.and_then(|st| self.proofs.own_key(source, st, now));
        let key = match own {
            Some(own) => Self::own_slot(&mut map, own, source, now),
            None => Self::slot(&mut map, source, now),
        };
        let remote = source != SignInSource::Local;
        let account_wait = if remote && own.is_none() {
            Self::account_wait(&mut map, now)
        } else {
            None
        };
        // Read, never stored: a refused attempt that took a place in the
        // table let strangers fill it with addresses that had not failed
        // once (pre-release review 2026-12-22, H1).
        let own_wait = map.get(&key).and_then(|s| Self::running(s, now));
        if let Some(wait) = own_wait.or(account_wait) {
            return Err(wait);
        }
        let count = Self::count(Self::state(&mut map, key, now), now, BACKOFF_FREE_FAILURES);
        if remote {
            for window in [SignInSource::Remote, SignInSource::RemoteHour] {
                Self::count_remote(Self::remote_window(&mut map, window, now), window);
            }
        }
        Ok(Claim {
            key,
            source,
            count,
            remote,
        })
    }

    /// The claimed attempt succeeded completely: the budgets of whoever
    /// made it and of where it came from start over, and the attempt is
    /// given back to the account's remote budget.
    /// The source to prove once its session is issued
    /// ([`SignInProofs::prove`]).
    pub fn succeed(&self, claim: &Claim) -> ProvenSource {
        let mut map = self.map.lock();
        map.remove(&claim.key);
        map.remove(&claim.source);
        if claim.remote {
            Self::give_back_remote(&mut map);
        }
        ProvenSource(claim.source)
    }

    /// Clear `key`'s budget (a complete sign-in proven another way).
    pub fn clear(&self, key: SignInSource) {
        self.map.lock().remove(&key);
    }

    /// Give a claimed attempt back: nothing was checked, or the password was
    /// right and a code is still to come. Earlier failures stay counted.
    /// No wait was running when it was claimed, so when no other attempt
    /// was claimed since, none runs after it either; otherwise the waits
    /// the later claims set are kept.
    pub fn release(&self, claim: &Claim) {
        let mut map = self.map.lock();
        Self::give_back(&mut map, claim.key, claim.count);
        if claim.remote {
            Self::give_back_remote(&mut map);
        }
    }

    /// One attempt counted on `key` (its count was `count` right after the
    /// claim) given back.
    fn give_back(map: &mut HashMap<SignInSource, BackoffState>, key: SignInSource, count: u32) {
        if let Some(s) = map.get_mut(&key) {
            if s.failures == count {
                s.until = None;
            }
            s.failures = s.failures.saturating_sub(1);
            if s.failures == 0 {
                map.remove(&key);
            }
        }
    }

    /// How long `source` must still wait, if at all.
    pub fn wait(&self, source: SignInSource, now: Instant) -> Option<Duration> {
        self.map
            .lock()
            .get(&source)
            .and_then(|s| s.until)
            .map(|u| u.saturating_duration_since(now))
            .filter(|d| !d.is_zero())
    }

    /// Failures counted for `source` so far (and not yet forgotten).
    pub fn failures(&self, source: SignInSource) -> u32 {
        self.map.lock().get(&source).map_or(0, |s| s.failures)
    }

    /// Budgets held (bounded by [`BACKOFF_NETWORK_SOURCES`],
    /// [`BACKOFF_HOLDERS`], the proven addresses and the fixed sources).
    pub fn len(&self) -> usize {
        self.map.lock().len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

/// How a request window answered ([`RateLimiter::admit`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Admission {
    /// Within the window.
    Allowed,
    /// Over the caller's own window.
    Over(Duration),
    /// Over a window this caller shares with others: the overflow window a
    /// new caller is counted in while the table is full, or its network's
    /// aggregate (`addr::aggregate_key`). Others can fill these, so refuse
    /// the caller only if it does not present a valid credential.
    OverflowOver(Duration),
}

#[derive(Default)]
pub struct RateLimiter {
    /// Per-account sign-in failure budget.
    pub backoff: LoginBackoff,
    /// Each signed-in session's own budget of password and code checks.
    pub session_checks: crate::server::session_checks::SessionChecks,
    map: Mutex<HashMap<(Bucket, IpAddr), VecDeque<Instant>>>,
    /// The table's size; 0 means [`MAX_ENTRIES`]. Tests shrink it so a full
    /// table takes hundreds of callers, not thousands.
    capacity: std::sync::atomic::AtomicUsize,
    /// Tests pin time so a window cannot slide while a slow runner (Windows,
    /// coverage instrumentation) is still sending the requests that fill it.
    frozen: Mutex<Option<Instant>>,
}

impl RateLimiter {
    pub fn new() -> Self {
        Self::default()
    }

    /// How many entries the table holds before it makes room.
    fn capacity(&self) -> usize {
        match self.capacity.load(std::sync::atomic::Ordering::Relaxed) {
            0 => MAX_ENTRIES,
            n => n,
        }
    }

    /// Shrink the table (tests only).
    #[cfg(test)]
    pub fn set_capacity(&self, n: usize) {
        self.capacity.store(n, std::sync::atomic::Ordering::Relaxed);
    }

    /// The instant callers should count a hit at.
    pub fn now(&self) -> Instant {
        self.frozen.lock().unwrap_or_else(Instant::now)
    }

    /// Pin the limiter's clock (tests only, the integration tests
    /// included); `None` releases it.
    #[cfg(any(test, feature = "test-support"))]
    pub fn freeze(&self, at: Option<Instant>) {
        *self.frozen.lock() = at;
    }

    /// Count a hit. `Err(retry_after)` when over the limit (the hit is not
    /// recorded, so a client that backs off recovers). A request window
    /// that should not refuse a caller with a valid credential uses
    /// [`RateLimiter::admit`] instead.
    pub fn check(&self, bucket: Bucket, ip: IpAddr, now: Instant) -> Result<(), Duration> {
        match self.admit(bucket, ip, now) {
            Admission::Allowed => Ok(()),
            Admission::Over(wait) | Admission::OverflowOver(wait) => Err(wait),
        }
    }

    /// Count a hit, and say whether the refusal (if any) came from the
    /// caller's own window or from the shared [`OVERFLOW`] window a new
    /// caller is counted in while the table is full of live failure counts.
    /// Two tiers: a per-address IPv6 key also counts against its network's
    /// aggregate (`addr::aggregate_key`, [`AGGREGATE_FACTOR`] times the
    /// limit), in every bucket, so no surface charges one tier only. The hit
    /// is recorded in both or neither.
    pub fn admit(&self, bucket: Bucket, ip: IpAddr, now: Instant) -> Admission {
        let (limit, window) = bucket.limit();
        let mut map = self.map.lock();
        let own = Self::slot(&mut map, self.capacity(), bucket, ip, now);
        let aggregate = crate::server::addr::aggregate_key(ip);
        let mut tiers = vec![(own, limit)];
        if let Some(net) = aggregate {
            tiers.push((net, limit * AGGREGATE_FACTOR));
        }
        for (tier, (key, limit)) in tiers.iter().enumerate() {
            let q = map.entry((bucket, *key)).or_default();
            while q
                .front()
                .map(|t| now.saturating_duration_since(*t) >= window)
                .unwrap_or(false)
            {
                q.pop_front();
            }
            if q.len() >= *limit {
                let oldest = q.front().copied().unwrap_or(now);
                let wait = window.saturating_sub(now.saturating_duration_since(oldest));
                // The caller's own window, or one it shares with others.
                let shared = tier > 0 || (*key == OVERFLOW && ip != OVERFLOW);
                return if shared {
                    Admission::OverflowOver(wait)
                } else {
                    Admission::Over(wait)
                };
            }
        }
        for (key, _) in &tiers {
            map.entry((bucket, *key)).or_default().push_back(now);
        }
        Admission::Allowed
    }

    /// Whether `bucket` is exhausted for `ip` (its own window, or its
    /// network's aggregate), without counting a hit.
    pub fn is_exhausted(&self, bucket: Bucket, ip: IpAddr, now: Instant) -> bool {
        let (limit, window) = bucket.limit();
        let map = self.map.lock();
        let full = |key: IpAddr, limit: usize| {
            map.get(&(bucket, key))
                .map(|q| {
                    q.iter()
                        .filter(|t| now.saturating_duration_since(**t) < window)
                        .count()
                        >= limit
                })
                .unwrap_or(false)
        };
        // A caller without its own entry while the table is full is counted
        // in the overflow bucket.
        let own = if !map.contains_key(&(bucket, ip))
            && map.len() >= self.capacity()
            && !reserved(&ip)
            && !minted(&ip)
        {
            OVERFLOW
        } else {
            ip
        };
        full(own, limit)
            || crate::server::addr::aggregate_key(ip)
                .is_some_and(|net| full(net, limit * AGGREGATE_FACTOR))
    }

    /// Hits inside the window of `bucket` for `key` (tests).
    #[cfg(test)]
    pub fn hits(&self, bucket: Bucket, key: IpAddr, now: Instant) -> usize {
        let (_, window) = bucket.limit();
        self.map
            .lock()
            .get(&(bucket, key))
            .map(|q| {
                q.iter()
                    .filter(|t| now.saturating_duration_since(**t) < window)
                    .count()
            })
            .unwrap_or(0)
    }

    /// The key a hit for `ip` is recorded under. A failure count still
    /// inside its window is never dropped to make room, or a caller could
    /// flush every lockout by filling the table: expired entries go first,
    /// then request windows (oldest first; they hold no failure, and that
    /// caller's window starts afresh). Only when every entry is live does a
    /// new caller go to the shared, bounded [`OVERFLOW`] bucket, which still
    /// limits it; the callers of request windows refuse an overflow only
    /// for a caller without a valid credential ([`Admission::OverflowOver`]).
    /// This computer, the shared identities and valid credentials' windows
    /// always get their own entry.
    fn slot(
        map: &mut HashMap<(Bucket, IpAddr), VecDeque<Instant>>,
        capacity: usize,
        bucket: Bucket,
        ip: IpAddr,
        now: Instant,
    ) -> IpAddr {
        if map.len() < capacity || map.contains_key(&(bucket, ip)) {
            return ip;
        }
        Self::sweep(map, now);
        if map.len() >= capacity {
            // Down to seven eighths, so a stream of new callers does not
            // sort the table on every hit.
            let mut windows: Vec<((Bucket, IpAddr), Instant)> = map
                .iter()
                .filter(|((b, k), _)| request_window(*b, k))
                .map(|(k, q)| (*k, q.back().copied().unwrap_or(now)))
                .collect();
            windows.sort_by_key(|(_, last)| *last);
            let target = capacity - capacity / 8;
            for (k, _) in windows {
                if map.len() <= target {
                    break;
                }
                map.remove(&k);
            }
        }
        if map.len() < capacity || reserved(&ip) || minted(&ip) {
            ip
        } else {
            OVERFLOW
        }
    }

    /// Drop the entries whose window has passed.
    fn sweep(map: &mut HashMap<(Bucket, IpAddr), VecDeque<Instant>>, now: Instant) {
        map.retain(|(b, _), q| {
            let (_, w) = b.limit();
            q.back()
                .map(|t| now.saturating_duration_since(*t) < w)
                .unwrap_or(false)
        });
    }

    pub fn len(&self) -> usize {
        self.map.lock().len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

#[cfg(test)]
mod tests {

    use SignInSource::{Local, Network, Overflow, Tunnel};

    /// Fail `n` claimed attempts from `src` at `t`, each after the wait.
    fn fail_n(b: &LoginBackoff, src: SignInSource, n: u32, mut t: Instant) -> Instant {
        for _ in 0..n {
            if let Some(w) = b.wait(src, t) {
                t += w;
            }
            b.claim(src, t).unwrap();
        }
        t
    }

    #[test]
    fn sign_in_backoff_doubles_and_is_capped_then_clears() {
        let b = LoginBackoff::default();
        let t0 = Instant::now();
        for _ in 0..BACKOFF_FREE_FAILURES {
            assert!(b.claim(Local, t0).is_ok());
        }
        assert!(b.wait(Local, t0).is_none());
        assert!(b.claim(Local, t0).is_ok());
        assert_eq!(b.claim(Local, t0), Err(BACKOFF_FIRST));
        let t1 = t0 + BACKOFF_FIRST;
        assert!(b.claim(Local, t1).is_ok());
        assert_eq!(b.wait(Local, t1), Some(BACKOFF_FIRST * 2));
        let t2 = fail_n(&b, Local, 20, t1);
        assert_eq!(b.wait(Local, t2), Some(BACKOFF_MAX), "capped at 5 minutes");
        assert!(b.wait(Local, t2 + BACKOFF_MAX).is_none());
        b.clear(Local);
        assert_eq!(b.failures(Local), 0);
        assert!(b.claim(Local, t2).is_ok());
    }

    #[test]
    fn a_released_attempt_is_not_a_failure() {
        let b = LoginBackoff::default();
        let t0 = Instant::now();
        let t = fail_n(&b, Tunnel, BACKOFF_FREE_FAILURES, t0);
        // The sixth attempt is claimed (and would start the wait) ...
        let key = b.claim(Tunnel, t).unwrap();
        assert_eq!(b.wait(Tunnel, t), Some(BACKOFF_FIRST));
        // ... but the password was right and a code is still due.
        b.release(&key);
        assert_eq!(b.failures(Tunnel), BACKOFF_FREE_FAILURES);
        assert!(b.wait(Tunnel, t).is_none());
        // A wait already served is not started again by a released attempt.
        b.claim(Tunnel, t).unwrap();
        let t1 = t + BACKOFF_FIRST;
        let key = b.claim(Tunnel, t1).unwrap();
        b.release(&key);
        assert!(b.wait(Tunnel, t1).is_none());
        assert_eq!(b.failures(Tunnel), BACKOFF_FREE_FAILURES + 1);
        // With another attempt claimed in between, its wait is kept.
        let first = b.claim(Tunnel, t1).unwrap();
        assert!(b.claim(Tunnel, t1).is_err(), "the wait is running");
        let t2 = t1 + BACKOFF_FIRST * 2;
        let _second = b.claim(Tunnel, t2).unwrap();
        b.release(&first);
        assert!(b.wait(Tunnel, t2).is_some());
    }

    #[test]
    fn sources_have_their_own_budgets() {
        let b = LoginBackoff::default();
        let t0 = Instant::now();
        let lan: IpAddr = "192.168.1.50".parse().unwrap();
        fail_n(&b, Tunnel, BACKOFF_FREE_FAILURES + 1, t0);
        fail_n(&b, Network(lan), BACKOFF_FREE_FAILURES + 1, t0);
        assert!(b.wait(Tunnel, t0).is_some());
        assert!(b.wait(Network(lan), t0).is_some());
        assert!(b.wait(Local, t0).is_none());
        assert!(
            b.claim(Local, t0).is_ok(),
            "remote failures never delay this computer"
        );
    }

    #[test]
    fn many_network_sources_never_evict_another_budget() {
        let b = LoginBackoff::default();
        let t0 = Instant::now();
        let first: IpAddr = "10.9.0.1".parse().unwrap();
        fail_n(&b, Local, BACKOFF_FREE_FAILURES + 1, t0);
        fail_n(&b, Tunnel, BACKOFF_FREE_FAILURES + 1, t0);
        fail_n(&b, Network(first), BACKOFF_FREE_FAILURES + 1, t0);
        for i in 0..10_000u32 {
            let ip = IpAddr::V4(Ipv4Addr::from(0x0a00_0000 + i));
            // The account's remote budget would stop the flood after
            // ACCOUNT_FAILURES_PER_MINUTE; lifted here to fill the table.
            b.clear(SignInSource::Remote);
            b.clear(SignInSource::RemoteHour);
            let _ = b.claim(Network(ip), t0);
        }
        assert!(b.len() <= BACKOFF_NETWORK_SOURCES + 5);
        for src in [Local, Tunnel, Network(first)] {
            assert_eq!(b.failures(src), BACKOFF_FREE_FAILURES + 1, "{:?}", src);
            assert!(b.wait(src, t0).is_some(), "{:?}", src);
        }
        // The flood's extra sources share one budget, which is throttled.
        assert!(b.wait(Overflow, t0).is_some());
        // Spent budgets are dropped once forgotten, making room again.
        let later = t0 + BACKOFF_FORGET + Duration::from_secs(1);
        let fresh = IpAddr::V4(Ipv4Addr::new(172, 16, 0, 1));
        assert_eq!(b.claim(Network(fresh), later).unwrap().key, Network(fresh));
    }

    /// Web login eval `guesses-at-one-account-are-bounded`: 20 addresses
    /// guessing 5 times each get at most 25 guesses checked in a minute,
    /// and this computer is never delayed by them.
    #[test]
    fn guesses_from_many_addresses_share_the_accounts_budget() {
        let b = LoginBackoff::default();
        let t0 = Instant::now();
        let mut checked = 0;
        for a in 0..20u8 {
            for _ in 0..5 {
                if b.claim(Network(IpAddr::V4(Ipv4Addr::new(203, 0, 113, 100 + a))), t0)
                    .is_ok()
                {
                    checked += 1;
                }
            }
        }
        assert_eq!(checked, ACCOUNT_FAILURES_PER_MINUTE);
        assert!(checked <= 25);
        let fresh = Network(IpAddr::V4(Ipv4Addr::new(198, 51, 100, 9)));
        assert_eq!(
            b.claim(fresh, t0),
            Err(ACCOUNT_WINDOW),
            "a new address waits for the minute too"
        );
        assert_eq!(b.claim(Tunnel, t0), Err(ACCOUNT_WINDOW), "and the tunnel");
        assert!(
            b.claim(Local, t0).is_ok(),
            "this computer never waits for them"
        );
        // A cap, never a lockout: the next minute checks again, with no
        // longer wait for the failures before it.
        let t1 = t0 + ACCOUNT_WINDOW;
        assert!(b.claim(fresh, t1).is_ok());
        assert!(b.claim(Tunnel, t1).is_ok());
        assert_eq!(b.failures(SignInSource::Remote), 2);
        // Full again, it waits only the rest of that minute.
        let t2 = t1 + Duration::from_secs(10);
        for i in 0..(ACCOUNT_FAILURES_PER_MINUTE - 2) {
            let a = Network(IpAddr::V4(Ipv4Addr::new(198, 51, 100, 20 + i as u8)));
            b.claim(a, t2).unwrap();
        }
        assert_eq!(
            b.claim(Network(IpAddr::V4(Ipv4Addr::new(198, 51, 100, 99))), t2),
            Err(ACCOUNT_WINDOW - Duration::from_secs(10))
        );
    }

    /// The account takes at most [`ACCOUNT_FAILURES_PER_HOUR`] failures an
    /// hour from everyone but this computer, however they are spread: ten
    /// new addresses a minute, under every minute's cap, are held once the
    /// hour's are spent, until the hour has passed.
    #[test]
    fn the_account_takes_at_most_its_hourly_failures() {
        let b = LoginBackoff::default();
        let t0 = Instant::now();
        let mut checked = 0;
        for minute in 0..60u32 {
            let t = t0 + Duration::from_secs(60 * u64::from(minute));
            for a in 0..10u32 {
                let ip = Network(IpAddr::V4(Ipv4Addr::from(0x0a10_0000 + minute * 16 + a)));
                if b.claim(ip, t).is_ok() {
                    checked += 1;
                }
            }
        }
        assert_eq!(checked, ACCOUNT_FAILURES_PER_HOUR);
        assert!(b.claim(Local, t0 + Duration::from_secs(3000)).is_ok());
        let next_hour = t0 + ACCOUNT_HOUR;
        assert!(b
            .claim(Network("198.51.100.1".parse().unwrap()), next_hour)
            .is_ok());
    }

    /// An address no test has used yet.
    fn stranger(n: u32) -> SignInSource {
        Network(IpAddr::V4(Ipv4Addr::from(0x0a20_0000 + n)))
    }

    /// Sign `source` in completely under `generation` at `t`: the
    /// known-browser cookie value it is handed.
    fn sign_in(b: &LoginBackoff, source: SignInSource, generation: u64, t: Instant) -> String {
        let ok = b.claim(source, t).unwrap();
        let at = chrono::DateTime::from_timestamp(1_790_000_000, 0).unwrap();
        b.proofs.prove(b.succeed(&ok), generation, t, at)
    }

    /// A botnet that spends the account's minute and hour does not keep
    /// the owner out: the address that signed in completely, and a browser
    /// holding the known-browser cookie of that sign-in, are not held by
    /// the account's budget (their own still holds), for 30 days and only
    /// under the account generation they signed in under.
    #[test]
    fn the_owner_gets_in_while_the_accounts_budget_is_spent() {
        use crate::server::sign_in_proofs::{PROVEN_FOR, PROVEN_MAX};
        let b = LoginBackoff::default();
        let t0 = Instant::now();
        let generation = 7;
        let st = |cookie: Option<&str>, t| Some(b.proofs.standing(cookie, generation, t));
        let home = Network("198.51.100.7".parse().unwrap());
        let cookie = sign_in(&b, home, generation, t0);
        let office = Network("198.51.100.200".parse().unwrap());
        sign_in(&b, office, generation, t0);
        for minute in 0..5u32 {
            let t = t0 + Duration::from_secs(60 * u64::from(minute));
            for a in 0..20u32 {
                b.claim_as(stranger(minute * 32 + a), st(None, t), t)
                    .unwrap();
            }
        }
        let later = t0 + Duration::from_secs(10 * 60);
        let nobody = Network("203.0.113.50".parse().unwrap());
        assert!(
            b.claim_as(nobody, st(None, later), later).is_err(),
            "the hour is spent"
        );
        assert!(
            b.claim_as(home, st(None, later), later).is_ok(),
            "the address that signed in"
        );
        let phone = Network("203.0.113.60".parse().unwrap());
        assert!(b.claim_as(phone, st(None, later), later).is_err());
        assert!(b
            .claim_as(phone, st(Some("a-made-up-cookie"), later), later)
            .is_err());
        let known = b.claim_as(phone, st(Some(&cookie), later), later);
        assert!(known.is_ok(), "the browser that signed in");
        b.release(&known.unwrap());
        assert!(
            b.claim_as(nobody, st(None, later), later).is_err(),
            "the owner's attempt given back does not lift the strangers' wait"
        );
        // Its own budget still holds a proven source: one failure claimed
        // above, the rest of its free ones, then one that starts the wait.
        for _ in 0..BACKOFF_FREE_FAILURES {
            b.claim_as(home, st(None, later), later).unwrap();
        }
        assert!(b.claim_as(home, st(None, later), later).is_err());
        // A new login (setup, password change, fresh start, reset) is a new
        // account generation: the proofs of the old one count for nothing.
        let next = |cookie| Some(b.proofs.standing(cookie, generation + 1, later));
        assert!(b.claim_as(office, st(None, later), later).is_ok());
        assert!(b.claim_as(office, next(None), later).is_err());
        assert!(b.claim_as(phone, next(Some(&cookie)), later).is_err());
        // A proof lasts 30 days, and the tables stay bounded.
        let own = |t| b.proofs.own_key(phone, st(Some(&cookie), t).unwrap(), t);
        assert!(own(t0 + PROVEN_FOR - Duration::from_secs(1)).is_some());
        assert!(own(t0 + PROVEN_FOR).is_none());
        for i in 0..(PROVEN_MAX as u64 * 2) {
            sign_in(&b, Local, generation, later + Duration::from_secs(i));
        }
        assert!(b.proofs.browsers_kept() <= PROVEN_MAX);
    }

    /// Pre-release review 2026-12-22, H1: a botnet with more addresses than
    /// the table holds, its shared entry spent as well, holds up neither the
    /// address that signed in nor the browser that did, wherever it is now.
    /// Each has its own budget, which its own failures still spend.
    #[test]
    fn a_full_table_holds_up_no_proven_caller() {
        let b = LoginBackoff::default();
        let t0 = Instant::now();
        let st = |cookie: Option<&str>| Some(b.proofs.standing(cookie, 1, t0));
        let home = Network("198.51.100.7".parse().unwrap());
        let cookie = sign_in(&b, home, 1, t0);
        for n in 0..(BACKOFF_NETWORK_SOURCES as u32 + 50) {
            // Addresses that failed over the hours before, which the
            // account's budget let through a few at a time.
            b.clear(SignInSource::Remote);
            b.clear(SignInSource::RemoteHour);
            let _ = b.claim_as(stranger(n), st(None), t0);
        }
        b.clear(SignInSource::Remote);
        b.clear(SignInSource::RemoteHour);
        let nobody = Network("203.0.113.50".parse().unwrap());
        assert!(b.wait(Overflow, t0).is_some());
        assert!(b.claim_as(nobody, st(None), t0).is_err());
        let phone = Network("203.0.113.60".parse().unwrap());
        for (caller, cookie) in [
            (home, None),
            (phone, Some(cookie.as_str())),
            (Tunnel, Some(&cookie)),
        ] {
            let claim = b.claim_as(caller, st(cookie), t0).unwrap();
            assert_ne!(claim.key, Overflow);
            b.release(&claim);
        }
        for caller in [(home, None), (phone, Some(cookie.as_str()))] {
            for _ in 0..=BACKOFF_FREE_FAILURES {
                b.claim_as(caller.0, st(caller.1), t0).unwrap();
            }
            assert!(b.claim_as(caller.0, st(caller.1), t0).is_err());
        }
        assert!(b.len() <= BACKOFF_NETWORK_SOURCES + BACKOFF_HOLDERS + 5);
    }

    /// H1's other half: an attempt refused before anything was checked
    /// leaves nothing in the table, so strangers who are held up cannot
    /// fill it with addresses that never failed once.
    #[test]
    fn a_refused_attempt_takes_no_place_in_the_table() {
        let b = LoginBackoff::default();
        let t0 = Instant::now();
        for n in 0..ACCOUNT_FAILURES_PER_MINUTE {
            b.claim(stranger(n), t0).unwrap();
        }
        let held = b.len();
        for n in 100..2_100 {
            assert!(b.claim(stranger(n), t0).is_err());
        }
        assert_eq!(b.len(), held);
    }

    /// A complete or released sign-in gives its attempt back to the
    /// account's budget; a success does not clear the failures before it.
    #[test]
    fn the_accounts_budget_counts_failures_only() {
        let b = LoginBackoff::default();
        let t0 = Instant::now();
        let lan = Network("192.168.1.50".parse().unwrap());
        fail_n(&b, Tunnel, 3, t0);
        let ok = b.claim(lan, t0).unwrap();
        let _ = b.succeed(&ok);
        let pending = b.claim(lan, t0).unwrap();
        b.release(&pending);
        assert_eq!(b.failures(SignInSource::Remote), 3);
        assert_eq!(b.failures(lan), 0);
        b.claim(Local, t0).unwrap();
        assert_eq!(
            b.failures(SignInSource::Remote),
            3,
            "this computer's own budget"
        );
    }

    #[test]
    fn sign_in_failures_are_forgotten_after_an_hour_without_one() {
        let b = LoginBackoff::default();
        let t0 = Instant::now();
        let t = fail_n(&b, Local, BACKOFF_FREE_FAILURES + 1, t0);
        // Within the hour the count carries on.
        let t1 = t + BACKOFF_FORGET - Duration::from_secs(1);
        b.claim(Local, t1).unwrap();
        assert_eq!(b.wait(Local, t1), Some(BACKOFF_FIRST * 2));
        // An hour after the last attempt it starts over.
        let t2 = t1 + BACKOFF_FORGET;
        b.claim(Local, t2).unwrap();
        assert_eq!(b.failures(Local), 1);
    }

    use super::*;
    use std::net::Ipv4Addr;

    fn ip(n: u8) -> IpAddr {
        IpAddr::V4(Ipv4Addr::new(10, 0, 0, n))
    }

    /// A route at the general limit (`/api/v1/funds`).
    fn api() -> Bucket {
        Bucket::for_api_path("/api/v1/funds")
    }

    #[test]
    fn api_allows_100_per_second_then_429() {
        let rl = RateLimiter::new();
        let t0 = Instant::now();
        for _ in 0..100 {
            assert!(rl.check(api(), ip(1), t0).is_ok());
        }
        assert!(rl.check(api(), ip(1), t0).is_err());
        // Another IP is unaffected.
        assert!(rl.check(api(), ip(2), t0).is_ok());
        // Moving window: after a second the oldest hits age out.
        assert!(rl
            .check(api(), ip(1), t0 + Duration::from_millis(1001))
            .is_ok());
    }

    /// docs-19: each endpoint counts in its own window, as Flask-Limiter
    /// scopes a route's limit by its endpoint. Ten places and ten cancels
    /// in the same instant all pass; the eleventh place does not.
    #[test]
    fn each_endpoint_has_its_own_window() {
        let rl = RateLimiter::new();
        let t0 = Instant::now();
        let place = Bucket::for_api_path("/api/v1/placeorder");
        let cancel = Bucket::for_api_path("/api/v1/cancelorder");
        for _ in 0..10 {
            assert!(rl.check(place, ip(1), t0).is_ok());
            assert!(rl.check(cancel, ip(1), t0).is_ok());
        }
        assert!(rl.check(place, ip(1), t0).is_err());
        assert!(rl.check(cancel, ip(1), t0).is_err());
        assert!(rl
            .check(Bucket::for_api_path("/api/v1/modifyorder"), ip(1), t0)
            .is_ok());
    }

    #[test]
    fn moving_window_is_not_a_fixed_window() {
        let rl = RateLimiter::new();
        let t0 = Instant::now();
        for i in 0..5 {
            rl.check(Bucket::LoginMinute, ip(1), t0 + Duration::from_secs(i * 10))
                .unwrap();
        }
        // 59 s after the first hit: still 5 in the window.
        assert!(rl
            .check(Bucket::LoginMinute, ip(1), t0 + Duration::from_secs(59))
            .is_err());
        // 61 s: the first hit left the window.
        assert!(rl
            .check(Bucket::LoginMinute, ip(1), t0 + Duration::from_secs(61))
            .is_ok());
    }

    /// The 429 body is Flask-Limiter's description of the endpoint's limit.
    #[test]
    fn endpoint_limits_are_described_as_flask_limiter_does() {
        let describe = |p: &str| Bucket::for_api_path(p).describe();
        assert_eq!(describe("/api/v1/placeorder"), "10 per 1 second");
        assert_eq!(describe("/api/v1/placesmartorder"), "10 per 1 second");
        assert_eq!(describe("/api/v1/funds"), "100 per 1 second");
        assert_eq!(describe("/api/v1/strategy/start"), "100 per 1 second");
        assert_eq!(describe("/api/v1/telegram/notify"), "30 per 1 minute");
        assert_eq!(describe("/api/v1/telegram/broadcast"), "5 per 1 minute");
        assert_eq!(describe("/api/v1/telegram/webhook"), "100 per 1 second");
        assert_eq!(describe("/api/v1/optiongreeks"), "30 per 1 minute");
        assert_eq!(describe("/api/v1/whatsapp/notify"), "30 per 1 minute");
    }

    #[test]
    fn table_stays_bounded() {
        let rl = RateLimiter::new();
        let t0 = Instant::now();
        for i in 0..(MAX_ENTRIES as u32 + 500) {
            let a = IpAddr::V4(Ipv4Addr::from(i));
            let _ = rl.check(api(), a, t0 + Duration::from_secs(2 * (i as u64 / 1000)));
        }
        assert!(rl.len() <= MAX_ENTRIES + 1);
    }

    fn credential(n: u32) -> IpAddr {
        let [a, b, c, d] = n.to_be_bytes();
        IpAddr::V6(std::net::Ipv6Addr::new(
            0x100,
            0,
            0,
            1,
            u16::from_be_bytes([a, b]),
            u16::from_be_bytes([c, d]),
            0,
            0,
        ))
    }

    /// Filling the table with per-credential windows never flushes a live
    /// lockout of an address.
    #[test]
    fn per_credential_windows_never_flush_a_lockout() {
        let rl = RateLimiter::new();
        let t0 = Instant::now();
        let lan = ip(7);
        for _ in 0..10 {
            rl.check(Bucket::ApiKeyFail, lan, t0).unwrap();
            rl.check(Bucket::WebhookFail, lan, t0).unwrap();
        }
        for n in 0..(3 * MAX_ENTRIES as u32) {
            let _ = rl.check(Bucket::ApiKeyFail, credential(n), t0);
            let _ = rl.check(Bucket::WebhookFail, credential(n), t0);
        }
        assert!(rl.is_exhausted(Bucket::ApiKeyFail, lan, t0));
        assert!(rl.is_exhausted(Bucket::WebhookFail, lan, t0));
        assert!(rl.check(Bucket::ApiKeyFail, lan, t0).is_err());
        assert!(rl.len() <= MAX_ENTRIES);
        // A new credential is still recorded.
        let last = credential(3 * MAX_ENTRIES as u32 - 1);
        assert!(rl.check(Bucket::ApiKeyFail, last, t0).is_ok());
    }

    /// Flooding with new callers' request windows and failures never drops
    /// a failure count still inside its window; request windows make room.
    #[test]
    fn active_failures_are_never_evicted_by_flooding() {
        let rl = RateLimiter::new();
        let t0 = Instant::now();
        let lan = ip(9);
        for _ in 0..10 {
            rl.check(Bucket::ApiKeyFail, lan, t0).unwrap();
        }
        let addr = |n: u32| IpAddr::V4(Ipv4Addr::from(0x0b00_0000 + n));
        for n in 0..(3 * MAX_ENTRIES as u32) {
            let _ = rl.check(Bucket::Guard, addr(n), t0);
            let _ = rl.check(api(), addr(n), t0);
            if n % 3 == 0 {
                let _ = rl.check(Bucket::WebhookFail, addr(n), t0);
            }
        }
        assert!(rl.is_exhausted(Bucket::ApiKeyFail, lan, t0));
        assert!(rl.check(Bucket::ApiKeyFail, lan, t0).is_err());
        // One shared overflow entry per kind of bucket at most.
        assert!(rl.len() <= MAX_ENTRIES + 8, "{}", rl.len());
    }

    /// A table full of live failure counts still limits new callers: they
    /// share one bounded overflow window, reported as such so a caller
    /// with a valid credential is not refused by it. This computer keeps
    /// its own window.
    #[test]
    fn a_full_table_still_limits_new_callers() {
        let rl = RateLimiter::new();
        let t0 = Instant::now();
        let addr = |n: u32| IpAddr::V4(Ipv4Addr::from(0x0c00_0000 + n));
        for n in 0..MAX_ENTRIES as u32 {
            rl.check(Bucket::ApiKeyFail, addr(n), t0).unwrap();
        }
        for n in 0..100 {
            let fresh = addr(MAX_ENTRIES as u32 + n);
            assert_eq!(rl.admit(api(), fresh, t0), Admission::Allowed);
        }
        let next = addr(MAX_ENTRIES as u32 + 500);
        assert!(matches!(
            rl.admit(api(), next, t0),
            Admission::OverflowOver(_)
        ));
        assert!(rl.check(api(), next, t0).is_err());
        let local: IpAddr = "127.0.0.1".parse().unwrap();
        assert_eq!(rl.admit(api(), local, t0), Admission::Allowed);
        // Every live failure count is still there.
        assert!(rl.check(Bucket::ApiKeyFail, addr(0), t0).is_ok());
        assert!(rl.len() <= MAX_ENTRIES + 4);
    }

    /// Ten thousand rotated addresses of our own IPv6 network (link-local
    /// here) sending invalid keys hit the network's aggregate: a fresh
    /// address of it is then over the budget too.
    #[test]
    fn ten_thousand_rotated_addresses_in_our_network_hit_the_aggregate() {
        use crate::server::source::Source;
        let rl = RateLimiter::new();
        let t0 = Instant::now();
        let key = |n: u32| -> IpAddr {
            let a: IpAddr = format!("fe80::{:x}:{:x}", (n >> 16) + 1, n & 0xffff)
                .parse()
                .unwrap();
            Source::Lan(a).ip()
        };
        let mut refused = 0;
        for n in 0..10_000 {
            if rl.check(Bucket::ApiKeyFail, key(n), t0).is_err() {
                refused += 1;
            }
        }
        let (limit, _) = Bucket::ApiKeyFail.limit();
        assert_eq!(refused, 10_000 - limit * AGGREGATE_FACTOR);
        assert!(rl.is_exhausted(Bucket::ApiKeyFail, key(99_999), t0));
    }

    /// Ten thousand addresses of one IPv6 /64 are one caller: one entry.
    #[test]
    fn an_ipv6_device_is_one_caller_across_its_64() {
        use crate::server::source::Source;
        let rl = RateLimiter::new();
        let t0 = Instant::now();
        for n in 0..10_000u128 {
            let a = IpAddr::V6(std::net::Ipv6Addr::from(
                0x2001_0db8_0001_0002_0000_0000_0000_0000_u128 | (n * 7919),
            ));
            let _ = rl.check(Bucket::ApiKeyFail, Source::Lan(a).ip(), t0);
        }
        assert_eq!(rl.len(), 1);
        let one: IpAddr = "2001:db8:1:2::".parse().unwrap();
        assert!(rl.is_exhausted(Bucket::ApiKeyFail, one, t0));
        // IPv4 stays per address.
        let v4 = |n: u8| Source::Lan(IpAddr::V4(Ipv4Addr::new(10, 0, 0, n))).ip();
        assert_ne!(v4(1), v4(2));
    }

    /// A table full of live addresses fails closed: new addresses share
    /// the overflow bucket, nobody's count is dropped, and this computer
    /// still gets its own entry.
    #[test]
    fn a_full_table_fails_closed_into_one_bucket() {
        let rl = RateLimiter::new();
        let t0 = Instant::now();
        // Distinct devices (IPv4: no network aggregate).
        let addr = |n: u32| IpAddr::V4(Ipv4Addr::from(0x0d00_0000 + n));
        for n in 0..MAX_ENTRIES as u32 {
            rl.check(Bucket::ApiKeyFail, addr(n), t0).unwrap();
        }
        for _ in 0..9 {
            rl.check(Bucket::ApiKeyFail, addr(0), t0).unwrap();
        }
        assert!(rl.is_exhausted(Bucket::ApiKeyFail, addr(0), t0));
        // Ten new addresses fail once each: the shared bucket is used up,
        // and the next new address is refused too.
        for n in 0..10 {
            let fresh = addr(MAX_ENTRIES as u32 + n);
            assert!(!rl.is_exhausted(Bucket::ApiKeyFail, fresh, t0));
            rl.check(Bucket::ApiKeyFail, fresh, t0).unwrap();
        }
        let next = addr(MAX_ENTRIES as u32 + 99);
        assert!(rl.is_exhausted(Bucket::ApiKeyFail, next, t0));
        assert!(rl.check(Bucket::ApiKeyFail, next, t0).is_err());
        assert!(rl.is_exhausted(Bucket::ApiKeyFail, addr(0), t0));
        let local: IpAddr = "127.0.0.1".parse().unwrap();
        assert!(!rl.is_exhausted(Bucket::ApiKeyFail, local, t0));
        assert!(rl.check(Bucket::ApiKeyFail, local, t0).is_ok());
        assert!(rl.len() <= MAX_ENTRIES + 2);
        // Once the windows pass, the table frees up.
        let later = t0 + Duration::from_secs(61);
        assert!(rl.check(Bucket::ApiKeyFail, next, later).is_ok());
        assert!(rl.len() < 10);
    }

    #[test]
    fn exhausted_does_not_count() {
        let rl = RateLimiter::new();
        let t0 = Instant::now();
        for _ in 0..10 {
            rl.check(Bucket::ApiKeyFail, ip(3), t0).unwrap();
        }
        assert!(rl.is_exhausted(Bucket::ApiKeyFail, ip(3), t0));
        assert!(!rl.is_exhausted(Bucket::ApiKeyFail, ip(4), t0));
    }
}
