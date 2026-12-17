//! When the Telegram bot tries Telegram again, and what the Telegram page
//! reads (web `services/telegram_bot_reconnect.py`, openalgo#2789).
//!
//! The bot keeps trying to reach Telegram for as long as the trader has it
//! started. These are the pieces of that which need no task or lock: how
//! long to wait before the next attempt, how a failed attempt is read, the
//! log line for it, and the connection status the page shows while it
//! settles.

use super::api::TgError;
use serde_json::{json, Value};
use std::time::Duration;
use tokio::time::Instant;

/// Seconds before the second attempt; each failed attempt doubles the wait
/// (web `FIRST_RETRY_SECONDS`).
pub const FIRST_RETRY: Duration = Duration::from_secs(10);
/// The longest wait between two attempts after a network error (web
/// `MAX_RETRY_SECONDS`).
pub const MAX_RETRY: Duration = Duration::from_secs(300);
/// The shortest wait, even when Telegram's flood control names less.
const MIN_RETRY_SECS: u64 = 1;
/// Doubling stops here: the wait has long reached its cap by then, and an
/// outage lasting days must not overflow the arithmetic.
const MAX_DOUBLINGS: u32 = 16;

/// Where the bot stands with Telegram (web `ConnectionState`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConnectionState {
    Stopped,
    Stopping,
    Connecting,
    Running,
    Retrying,
    FloodControl,
    TokenRejected,
}

impl ConnectionState {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Stopped => "stopped",
            Self::Stopping => "stopping",
            Self::Connecting => "connecting",
            Self::Running => "running",
            Self::Retrying => "retrying",
            Self::FloodControl => "flood_control",
            Self::TokenRejected => "token_rejected",
        }
    }
}

/// The wait after a failed attempt to reach Telegram (web `RetryWait`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RetryWait {
    /// Failed attempts so far, this one included.
    pub attempt: u32,
    /// When the next attempt is made.
    pub retry_at: Instant,
    /// Telegram named the wait, so Start Bot cannot shorten it.
    pub flood_control: bool,
}

/// What a failed attempt to reach Telegram means for the next one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Failure {
    /// Try again after the doubling wait: no connection, a timeout, an
    /// answer that was not the Bot API's, a 400, a 5xx, a 429 that names no
    /// wait, or any other code python-telegram-bot raises as `NetworkError`.
    Retry,
    /// Telegram's flood control: try again after exactly this many seconds.
    FloodControl(u64),
    /// Telegram refused the token (401 or 404): the attempts end.
    TokenRejected,
    /// Anything else ends the attempts: 403 Forbidden, 409 Conflict.
    Fatal,
}

impl Failure {
    pub fn of(e: &TgError) -> Self {
        match (e.code(), e.retry_after()) {
            (Some(401) | Some(404), _) => Self::TokenRejected,
            (Some(429), Some(secs)) => Self::FloodControl(secs),
            (Some(403) | Some(409), _) => Self::Fatal,
            _ => Self::Retry,
        }
    }
}

/// The wait after the `attempt`-th failed attempt in a row, counted from 1:
/// `first`, doubling each time, never above `max` (web `retry_delay`, 10 s
/// to 5 minutes).
pub fn retry_delay(attempt: u32, first: Duration, max: Duration) -> Duration {
    let doublings = attempt.saturating_sub(1).min(MAX_DOUBLINGS);
    first.saturating_mul(1u32 << doublings).min(max)
}

/// The wait Telegram's flood control named, at least a second (web
/// `flood_control_delay`).
pub fn flood_control_delay(retry_after_secs: u64) -> Duration {
    Duration::from_secs(retry_after_secs.max(MIN_RETRY_SECS))
}

/// The log line for a failed attempt to reach Telegram (web
/// `retry_warning`): the cause, the next attempt and what the trader can
/// do now. `resumed`: the bot came back at sign-in, not from a Start Bot
/// press.
pub fn retry_warning(resumed: bool, flood_control: bool, attempt: u32, wait: Duration) -> String {
    let subject = if resumed {
        "Telegram bot, resumed at sign-in,"
    } else {
        "Telegram bot"
    };
    let secs = wait.as_secs_f64().round();
    if flood_control {
        format!(
            "{subject} was told by Telegram to wait before connecting (attempt {attempt}). \
             Trying again in {secs} s, as Telegram asked."
        )
    } else {
        format!(
            "{subject} could not reach Telegram (attempt {attempt}). Trying again in {secs} s; \
             Start Bot on /telegram tries now."
        )
    }
}

/// What Start Bot answers while Telegram's flood control holds the bot back
/// (web `flood_control_answer`), with the wait left in whole seconds,
/// rounded up.
pub fn flood_control_answer(left: Duration) -> String {
    format!(
        "Telegram asked the bot to wait before connecting again. It tries again on its own in {} s.",
        ceil_secs(left).max(1)
    )
}

fn ceil_secs(d: Duration) -> u64 {
    d.as_secs() + u64::from(d.subsec_nanos() > 0)
}

/// What the page reads about the bot's task.
#[derive(Debug, Clone, Copy)]
pub struct Observed<'a> {
    /// The bot is polling Telegram.
    pub running: bool,
    /// The bot's task is alive: connecting, waiting to try again, or
    /// stopping.
    pub task_alive: bool,
    /// Stop Bot was pressed for the bot this task runs.
    pub stopping: bool,
    /// The wait between two attempts, when the bot is in one.
    pub wait: Option<&'a RetryWait>,
    /// Telegram refused the token, which ended the attempts.
    pub token_rejected: bool,
}

/// The `connection` field of the bot status (web `describe_connection`):
/// `state`, the failed attempts so far (`attempt`) and the seconds to the
/// next one (`retry_in_seconds`) while retrying or under flood control,
/// else null.
pub fn describe_connection(o: Observed<'_>, now: Instant) -> Value {
    let plain = |state: ConnectionState| json!({"state": state.as_str(), "attempt": 0, "retry_in_seconds": null});
    if o.task_alive && o.stopping {
        return plain(ConnectionState::Stopping);
    }
    if let (true, false, Some(w)) = (o.task_alive, o.running, o.wait) {
        let state = if w.flood_control {
            ConnectionState::FloodControl
        } else {
            ConnectionState::Retrying
        };
        return json!({
            "state": state.as_str(),
            "attempt": w.attempt,
            "retry_in_seconds": ceil_secs(w.retry_at.saturating_duration_since(now)),
        });
    }
    plain(if o.running {
        ConnectionState::Running
    } else if o.task_alive {
        ConnectionState::Connecting
    } else if o.token_rejected {
        ConnectionState::TokenRejected
    } else {
        ConnectionState::Stopped
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Web test_the_wait_doubles_to_five_minutes_and_never_overflows.
    #[test]
    fn the_wait_doubles_to_five_minutes_and_never_overflows() {
        let waits: Vec<u64> = (1..8)
            .map(|n| retry_delay(n, FIRST_RETRY, MAX_RETRY).as_secs())
            .collect();
        assert_eq!(waits, [10, 20, 40, 80, 160, 300, 300]);
        assert_eq!(retry_delay(100_000, FIRST_RETRY, MAX_RETRY), MAX_RETRY);
        assert_eq!(retry_delay(u32::MAX, FIRST_RETRY, MAX_RETRY), MAX_RETRY);
        assert_eq!(retry_delay(0, FIRST_RETRY, MAX_RETRY), FIRST_RETRY);
    }

    /// Web test_the_flood_control_wait_is_the_one_telegram_names.
    #[test]
    fn the_flood_control_wait_is_the_one_telegram_names() {
        assert_eq!(flood_control_delay(37), Duration::from_secs(37));
        assert_eq!(flood_control_delay(90), Duration::from_secs(90));
        assert_eq!(flood_control_delay(0), Duration::from_secs(1));
    }

    fn api(code: u16, retry_after: Option<u64>) -> TgError {
        TgError::Api {
            code,
            description: String::new(),
            retry_after,
        }
    }

    /// What ends the attempts and what is tried again, as python-telegram-bot
    /// reads each answer (`InvalidToken`, `RetryAfter`, `Forbidden`,
    /// `Conflict`, and `NetworkError` for the rest, `BadRequest` included).
    #[test]
    fn each_answer_is_read_as_the_web_reads_it() {
        assert_eq!(
            Failure::of(&TgError::Network("refused".into())),
            Failure::Retry
        );
        assert_eq!(Failure::of(&TgError::Decode), Failure::Retry);
        for code in [400, 429, 500, 502, 503, 420] {
            assert_eq!(Failure::of(&api(code, None)), Failure::Retry, "{code}");
        }
        assert_eq!(Failure::of(&api(429, Some(37))), Failure::FloodControl(37));
        assert_eq!(Failure::of(&api(401, None)), Failure::TokenRejected);
        assert_eq!(Failure::of(&api(404, None)), Failure::TokenRejected);
        assert_eq!(Failure::of(&api(403, None)), Failure::Fatal);
        assert_eq!(Failure::of(&api(409, None)), Failure::Fatal);
    }

    /// The log lines of web test_unreachable_longer_than_five_attempts_then_reachable_resumes
    /// and test_flood_control_at_boot_waits_as_long_as_telegram_says, with
    /// the desktop's subject: a bot resumes at sign-in, not at a restart.
    #[test]
    fn the_retry_lines_name_the_cause_and_the_next_attempt() {
        assert_eq!(
            retry_warning(true, false, 7, Duration::from_secs(300)),
            "Telegram bot, resumed at sign-in, could not reach Telegram (attempt 7). Trying again \
             in 300 s; Start Bot on /telegram tries now."
        );
        assert_eq!(
            retry_warning(true, true, 1, Duration::from_secs(37)),
            "Telegram bot, resumed at sign-in, was told by Telegram to wait before connecting \
             (attempt 1). Trying again in 37 s, as Telegram asked."
        );
        assert_eq!(
            retry_warning(false, false, 2, Duration::from_millis(19_600)),
            "Telegram bot could not reach Telegram (attempt 2). Trying again in 20 s; Start Bot \
             on /telegram tries now."
        );
    }

    /// The answer names the wait left rounded up, and never 0 (web #2830:
    /// a wait of 300 s read a few ulps over must not be named 301, which
    /// whole nanoseconds cannot produce).
    #[test]
    fn the_flood_answer_rounds_the_wait_up() {
        let said = |d| flood_control_answer(d);
        assert!(said(Duration::from_secs(300)).ends_with(" in 300 s."));
        assert!(said(Duration::from_millis(299_001)).ends_with(" in 300 s."));
        assert!(said(Duration::ZERO).ends_with(" in 1 s."));
    }

    /// Web test_the_connection_state, at `now` = 100 s.
    #[test]
    fn the_connection_state() {
        let base = Instant::now();
        let at = |secs: f64| base + Duration::from_secs_f64(secs);
        let now = at(100.0);
        let network = RetryWait {
            attempt: 3,
            retry_at: at(141.2),
            flood_control: false,
        };
        let flood = RetryWait {
            attempt: 2,
            retry_at: at(137.0),
            flood_control: true,
        };
        let passed = RetryWait {
            attempt: 3,
            retry_at: at(90.0),
            flood_control: false,
        };
        let cases = [
            (false, false, false, None, false, ("stopped", 0, None)),
            (false, true, false, None, false, ("connecting", 0, None)),
            (
                false,
                true,
                false,
                Some(&network),
                false,
                ("retrying", 3, Some(42)),
            ),
            (
                false,
                true,
                false,
                Some(&passed),
                false,
                ("retrying", 3, Some(0)),
            ),
            (
                false,
                true,
                false,
                Some(&flood),
                false,
                ("flood_control", 2, Some(37)),
            ),
            (true, true, false, None, false, ("running", 0, None)),
            (false, false, false, None, true, ("token_rejected", 0, None)),
            (
                false,
                false,
                false,
                Some(&network),
                false,
                ("stopped", 0, None),
            ),
            (
                false,
                true,
                true,
                Some(&network),
                false,
                ("stopping", 0, None),
            ),
            (true, true, true, None, false, ("stopping", 0, None)),
            (false, false, true, None, false, ("stopped", 0, None)),
        ];
        for (running, task_alive, stopping, wait, token_rejected, (state, attempt, secs)) in cases {
            let v = describe_connection(
                Observed {
                    running,
                    task_alive,
                    stopping,
                    wait,
                    token_rejected,
                },
                now,
            );
            assert_eq!(
                v,
                json!({"state": state, "attempt": attempt, "retry_in_seconds": secs}),
                "{running} {task_alive} {stopping} {wait:?} {token_rejected}"
            );
        }
    }
}
