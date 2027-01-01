//! Telegram bot (web `services/telegram_bot_service.py` and
//! `services/telegram_alert_service.py`), on the Bot API directly.
//!
//! One owned polling task per start: `deleteWebhook` (dropping the backlog,
//! as the web's `drop_pending_updates=True`), then `getUpdates` long polls,
//! each update handled in turn. While Telegram cannot be reached the task
//! keeps trying for as long as the bot is started (web openalgo#2789): a
//! network error, a 5xx, a 400 or a 429 that names no wait after a wait
//! that doubles from 10 seconds to five minutes, flood control after
//! exactly the wait Telegram names; a token Telegram refuses, a 403 or a
//! 409 ends the attempts (`reconnect`). Start Bot during a network wait
//! tries at once on the same task, so there is never a second poller. A
//! running poll retries network errors forever with a capped backoff. Every
//! wait is cancellable, so a stop or the app exit ends the task at once;
//! the task holds only a weak reference to the app context.
//!
//! Alerts and admin sends use `sendMessage` with the stored token directly,
//! independent of the polling task, as the web's alert service does. Order
//! alerts are sent only while the bot is started (web issue #1577).

pub mod api;
pub mod bot;
pub mod chart;
pub mod db;
pub mod manage;
mod pacing;
pub mod page;
mod reconnect;
mod texts;

#[cfg(test)]
mod lifecycle_tests;

use crate::events::OrderMeta;
use crate::messaging::alerts;
use crate::messaging::channels::formatting::AlertMessage;
use crate::security::Secret;
use crate::state::AppState;
use api::{BotApi, TgError, DEFAULT_API_BASE};
use parking_lot::RwLock;
use reconnect::{Failure, Observed, RetryWait};
use serde_json::Value;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Weak};
use std::time::Duration;
use tokio::sync::Notify;
use tokio::task::JoinHandle;
use tokio::time::Instant;
use tokio_util::sync::CancellationToken;

/// Seconds a start waits for the bot to begin polling before it answers.
pub const BOT_START_WAIT: Duration = Duration::from_secs(5);
/// Seconds a stop waits for the polling task to finish.
pub const BOT_STOP_JOIN: Duration = Duration::from_secs(10);
/// What a start is told while another one is still in progress.
pub const BOT_BUSY_MESSAGE: &str =
    "The bot is still starting or stopping. Check its status in a few seconds.";
/// What a start is told when Telegram has not answered yet. The bot keeps
/// trying until it gets through or is stopped.
pub const BOT_RECONNECTING_MESSAGE: &str = "Telegram has not answered yet. The bot keeps trying \
and starts on its own once Telegram answers; the Telegram page shows the next attempt.";
/// What a start is told when its task ended without reaching Telegram.
pub const BOT_START_FAILED_MESSAGE: &str =
    "The bot could not be started. Check the server logs for the cause.";
/// What the trader reads when Telegram refuses the bot token.
pub const TOKEN_REJECTED_MESSAGE: &str =
    "Telegram did not accept this bot token. Copy it again from BotFather and save it.";
/// What the token check answers when Telegram did not settle it either way.
const TOKEN_STORED_MESSAGE: &str = "Token stored (will validate on start)";
/// What a start is told when the started state could not be saved.
pub const START_NOT_SAVED: &str = "The bot could not be started because OpenAlgo could not save \
that it is on. Try again in a moment; if it keeps happening, check the Logs page.";
/// What a stop is told when the stopped state could not be saved.
pub const STOP_NOT_SAVED: &str = "The bot is still running because OpenAlgo could not save that \
it is off. Try again in a moment; if it keeps happening, check the Logs page.";

/// Timings, adjustable by tests.
#[derive(Debug, Clone, Copy)]
pub struct Timing {
    /// `getUpdates` long-poll seconds.
    pub poll_timeout_secs: u64,
    /// The wait after the first failed attempt to reach Telegram, doubled
    /// after each further one up to `retry_max` (web `retry_delay`).
    pub retry_first: Duration,
    pub retry_max: Duration,
    /// First retry delay of a failing poll, doubled up to `poll_backoff_max`.
    pub poll_backoff: Duration,
    pub poll_backoff_max: Duration,
    /// The window of the Rate Limit setting ("messages per minute").
    pub alert_window: Duration,
}

impl Default for Timing {
    fn default() -> Self {
        Self {
            poll_timeout_secs: 25,
            retry_first: reconnect::FIRST_RETRY,
            retry_max: reconnect::MAX_RETRY,
            poll_backoff: Duration::from_secs(1),
            poll_backoff_max: Duration::from_secs(30),
            alert_window: Duration::from_secs(60),
        }
    }
}

struct PollRun {
    gen: u64,
    cancel: CancellationToken,
    /// Ends the task's wait between two attempts, so it tries at once.
    wake: Arc<Notify>,
    join: JoinHandle<()>,
}

/// Where the current generation's task stands with Telegram, shared with
/// the task, which writes only while its generation is the current one.
#[derive(Debug, Default)]
struct Connection {
    gen: u64,
    task_alive: bool,
    /// Stop Bot is ending this generation's task.
    stopping: bool,
    /// The wait between two attempts to reach Telegram, while in one.
    wait: Option<RetryWait>,
    /// Telegram refused the token, which ended the attempts.
    token_rejected: bool,
    /// Why the task gave up, when it knows.
    failure: Option<&'static str>,
}

pub struct TelegramService {
    api_base: RwLock<String>,
    timing: RwLock<Timing>,
    /// The bot is polling (web `is_running`).
    running: Arc<AtomicBool>,
    /// Start and stop are one at a time.
    lifecycle: tokio::sync::Mutex<Option<PollRun>>,
    /// Polls completed, for tests and diagnostics.
    polls: Arc<AtomicU64>,
    conn: Arc<parking_lot::Mutex<Connection>>,
    /// The Rate Limit setting's turns, per user.
    pacer: pacing::AlertPacer,
}

impl Default for TelegramService {
    fn default() -> Self {
        Self::new()
    }
}

impl TelegramService {
    pub fn new() -> Self {
        Self {
            api_base: RwLock::new(DEFAULT_API_BASE.to_string()),
            timing: RwLock::new(Timing::default()),
            running: Arc::new(AtomicBool::new(false)),
            lifecycle: tokio::sync::Mutex::new(None),
            polls: Arc::new(AtomicU64::new(0)),
            conn: Arc::new(parking_lot::Mutex::new(Connection::default())),
            pacer: pacing::AlertPacer::default(),
        }
    }

    /// Point the bot at another Bot API server (tests use a local fake).
    pub fn set_api_base(&self, base: &str) {
        *self.api_base.write() = base.to_string();
    }

    pub fn set_timing(&self, t: Timing) {
        *self.timing.write() = t;
    }

    pub fn timing(&self) -> Timing {
        *self.timing.read()
    }

    pub fn is_running(&self) -> bool {
        self.running.load(Ordering::SeqCst)
    }

    pub fn poll_count(&self) -> u64 {
        self.polls.load(Ordering::SeqCst)
    }

    /// Whether a polling task exists (running, connecting or backing off).
    pub async fn task_alive(&self) -> bool {
        self.lifecycle
            .lock()
            .await
            .as_ref()
            .map(|r| !r.join.is_finished())
            .unwrap_or(false)
    }

    /// Wait until the polling task has ended on its own, up to `within`.
    /// True when no task is left; a finished task is reaped. The task is
    /// not cancelled, so this observes a start that gave up rather than
    /// causing it.
    pub async fn wait_task_end(&self, within: Duration) -> bool {
        let mut lc = self.lifecycle.lock().await;
        let Some(run) = lc.as_mut() else {
            return true;
        };
        if tokio::time::timeout(within, &mut run.join).await.is_err() {
            return false;
        }
        lc.take();
        true
    }

    pub fn api(&self, ctx: &AppState, token: Secret) -> BotApi {
        BotApi::new(ctx.http.clone(), &self.api_base.read(), token)
    }

    fn config(ctx: &AppState) -> crate::error::Result<db::BotConfig> {
        let conn = ctx.sqlite.conn()?;
        db::get_bot_config(&conn, &ctx.security)
    }

    /// Save whether the bot is on: the flag the notify endpoints, order
    /// alerts and the sign-in auto-start read (web `is_active`).
    fn save_active(ctx: &AppState, active: bool) -> crate::error::Result<()> {
        let conn = ctx.sqlite.conn()?;
        db::update_bot_config(
            &conn,
            &ctx.security,
            db::ConfigUpdate {
                is_active: Some(active),
                ..Default::default()
            },
            ctx.now(),
        )
    }

    fn update_config(ctx: &AppState, u: db::ConfigUpdate) {
        let res = ctx
            .sqlite
            .conn()
            .and_then(|c| db::update_bot_config(&c, &ctx.security, u, ctx.now()));
        if let Err(e) = res {
            tracing::error!("Could not update the Telegram bot settings: {}", e);
        }
    }

    /// Web `initialize_bot_sync`: one bounded `getMe`. Only a token
    /// Telegram refuses (401 or 404) is refused; any other failure, from no
    /// answer to a server error or a 429, stores nothing new and lets the
    /// start go ahead, which tries Telegram itself and keeps trying until it
    /// gets through (openalgo#2789).
    pub async fn initialize(&self, ctx: &AppState, token: &Secret) -> (bool, String) {
        match self.api(ctx, token.clone()).get_me().await {
            Ok(me) => {
                let name = me
                    .get("username")
                    .and_then(Value::as_str)
                    .unwrap_or("unknown")
                    .to_string();
                Self::update_config(
                    ctx,
                    db::ConfigUpdate {
                        bot_username: Some(name.clone()),
                        ..Default::default()
                    },
                );
                tracing::info!("Telegram bot validated: @{}", name);
                (true, format!("Bot initialized successfully: @{}", name))
            }
            Err(TgError::Network(e)) => {
                tracing::warn!("Telegram token check could not reach Telegram: {}", e);
                (true, TOKEN_STORED_MESSAGE.into())
            }
            Err(e) if Failure::of(&e) == Failure::TokenRejected => {
                tracing::warn!("Telegram refused the bot token ({})", e);
                (false, TOKEN_REJECTED_MESSAGE.into())
            }
            Err(e) => {
                tracing::warn!(
                    "Telegram did not confirm the bot token ({}); the bot checks it again when it connects",
                    e
                );
                (true, TOKEN_STORED_MESSAGE.into())
            }
        }
    }

    /// Web `start_bot`: single flight; waits up to five seconds for an
    /// outcome. A bot waiting to try Telegram again after a network error is
    /// told to try now instead, on the same task; one held back by
    /// Telegram's flood control keeps its wait, and the answer says how long
    /// is left.
    pub async fn start(&self, ctx: &Arc<AppState>) -> (bool, String) {
        if self.conn.lock().stopping {
            return (false, BOT_BUSY_MESSAGE.into());
        }
        let mut lc = self.lifecycle.lock().await;
        if let Some(run) = lc.as_ref().filter(|r| !r.join.is_finished()) {
            if self.is_running() {
                return (false, "Bot is already running".into());
            }
            let Some(wait) = self.conn.lock().wait else {
                return (false, BOT_BUSY_MESSAGE.into());
            };
            if wait.flood_control {
                let left = wait.retry_at.saturating_duration_since(Instant::now());
                return (false, reconnect::flood_control_answer(left));
            }
            run.wake.notify_one();
            drop(lc);
            tracing::info!(
                "Start Bot pressed while the Telegram bot waits to reconnect; trying now."
            );
            return self.await_polling(wait.attempt).await;
        }
        // Reap a finished task before replacing it.
        if let Some(old) = lc.take() {
            let _ = old.join.await;
        }
        let token = match Self::config(ctx) {
            Ok(c) => match c.token {
                Some(t) => t,
                None => return (false, "Bot token not configured".into()),
            },
            Err(e) => {
                tracing::error!("Could not read the Telegram bot settings: {}", e);
                return (false, BOT_START_FAILED_MESSAGE.into());
            }
        };
        self.launch(ctx, &mut lc, token, false);
        drop(lc);
        self.await_polling(0).await
    }

    /// Bring the bot back at sign-in when the trader left it started (web
    /// `resume_after_restart`; the desktop's keys open the token only once
    /// the trader signs in). Returns at once: the task reaches Telegram, and
    /// keeps trying while Telegram cannot be reached, until Stop Bot. A bot
    /// whose task is alive is left alone. The settings are read once it is
    /// this call's turn: read before, a Stop Bot or a sign-out it had waited
    /// for was undone by the "started" and the token of the moment before.
    pub async fn resume(&self, ctx: &Arc<AppState>) {
        let mut lc = self.lifecycle.lock().await;
        let cfg = match Self::config(ctx) {
            Ok(c) => c,
            Err(e) => {
                tracing::warn!(
                    "The Telegram bot's settings could not be read at sign-in, so it was not resumed. If it should run, press Start Bot on /telegram. ({})",
                    e
                );
                return;
            }
        };
        let (true, Some(token)) = (cfg.is_active, cfg.token) else {
            return;
        };
        if lc.as_ref().is_some_and(|r| !r.join.is_finished()) {
            return;
        }
        if let Some(old) = lc.take() {
            let _ = old.join.await;
        }
        self.launch(ctx, &mut lc, token, true);
        tracing::debug!("Resuming the Telegram bot at sign-in");
    }

    /// Begin a new generation and spawn its task. Call with the lifecycle
    /// lock held, after finding no live task.
    fn launch(&self, ctx: &Arc<AppState>, lc: &mut Option<PollRun>, token: Secret, resumed: bool) {
        let gen = {
            let mut c = self.conn.lock();
            let gen = c.gen + 1;
            *c = Connection {
                gen,
                task_alive: true,
                ..Connection::default()
            };
            gen
        };
        self.running.store(false, Ordering::SeqCst);
        let cancel = ctx.shutdown.child_token();
        let wake = Arc::new(Notify::new());
        let task = PollTask {
            ctx: Arc::downgrade(ctx),
            api: self.api(ctx, token),
            gen,
            resumed,
            cancel: cancel.clone(),
            wake: wake.clone(),
            timing: self.timing(),
            running: self.running.clone(),
            polls: self.polls.clone(),
            conn: self.conn.clone(),
        };
        let join = tokio::spawn(task.run());
        *lc = Some(PollRun {
            gen,
            cancel,
            wake,
            join,
        });
    }

    /// Wait up to five seconds for the attempt under way to poll, fail or
    /// wait again; `failed_before` is the failed attempts counted before it.
    async fn await_polling(&self, failed_before: u32) -> (bool, String) {
        let deadline = Instant::now() + BOT_START_WAIT;
        loop {
            if let Some(outcome) = self.start_outcome(failed_before) {
                return outcome;
            }
            if Instant::now() >= deadline {
                break;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        self.start_outcome(failed_before)
            .unwrap_or_else(|| (false, BOT_RECONNECTING_MESSAGE.into()))
    }

    /// What a start answers once its attempt has an outcome, else `None`.
    fn start_outcome(&self, failed_before: u32) -> Option<(bool, String)> {
        if self.is_running() {
            return Some((true, "Bot started successfully".into()));
        }
        let c = self.conn.lock();
        if let Some(w) = c.wait.filter(|w| w.attempt > failed_before) {
            let left = w.retry_at.saturating_duration_since(Instant::now());
            return Some(if w.flood_control {
                (false, reconnect::flood_control_answer(left))
            } else {
                (false, BOT_RECONNECTING_MESSAGE.into())
            });
        }
        if c.task_alive {
            return None;
        }
        if c.token_rejected {
            return Some((false, TOKEN_REJECTED_MESSAGE.into()));
        }
        Some((false, c.failure.unwrap_or(BOT_START_FAILED_MESSAGE).into()))
    }

    /// Where the bot stands with Telegram: the `connection` field of the
    /// bot status the Telegram page reads (web `connection_status`).
    pub fn connection_status(&self) -> Value {
        let running = self.is_running();
        let c = self.conn.lock();
        reconnect::describe_connection(
            Observed {
                running,
                task_alive: c.task_alive,
                stopping: c.stopping,
                wait: c.wait.as_ref(),
                token_rejected: c.token_rejected,
            },
            Instant::now(),
        )
    }

    /// Cancel the task and wait for it (aborting after `BOT_STOP_JOIN`),
    /// with the page told it is stopping meanwhile.
    async fn end_run(&self, run: PollRun) {
        let gen = run.gen;
        self.with_generation(gen, |c| c.stopping = true);
        run.cancel.cancel();
        let mut join = run.join;
        if tokio::time::timeout(BOT_STOP_JOIN, &mut join)
            .await
            .is_err()
        {
            tracing::warn!("Telegram bot did not stop cleanly");
            join.abort();
            let _ = join.await;
        }
        self.with_generation(gen, |c| {
            c.stopping = false;
            c.task_alive = false;
            c.wait = None;
        });
    }

    fn with_generation(&self, gen: u64, f: impl FnOnce(&mut Connection)) {
        let mut c = self.conn.lock();
        if c.gen == gen {
            f(&mut c);
        }
    }

    /// Web `stop_bot`, including a bot that is still connecting or waiting
    /// to try Telegram again.
    pub async fn stop(&self, ctx: &AppState) -> (bool, String) {
        let mut lc = self.lifecycle.lock().await;
        let alive = lc.as_ref().map(|r| !r.join.is_finished()).unwrap_or(false);
        if !self.is_running() && !alive {
            if let Some(run) = lc.take() {
                let _ = run.join.await;
            }
            return (false, "Bot is not running".into());
        }
        // Saved before anything stops: from here the notify endpoints and
        // order alerts treat the bot as off, so none is accepted against
        // it once "stopped" is answered. A save that fails changes nothing.
        if let Err(e) = Self::save_active(ctx, false) {
            tracing::error!("Could not save that the Telegram bot is off: {}", e);
            return (false, STOP_NOT_SAVED.into());
        }
        if let Some(run) = lc.take() {
            self.end_run(run).await;
        }
        self.running.store(false, Ordering::SeqCst);
        drop(lc);
        tracing::info!("Telegram bot stopped");
        (true, "Bot stopped successfully".into())
    }

    /// App exit and sign-out: end the task without touching `is_active`, so
    /// the bot comes back on the next launch as the web's does. A start
    /// waits for it, as for a stop: one let through while the old task was
    /// ending had its bot marked as not running.
    pub async fn shutdown(&self) {
        let mut lc = self.lifecycle.lock().await;
        if let Some(run) = lc.take() {
            self.end_run(run).await;
        }
        self.running.store(false, Ordering::SeqCst);
    }

    /// Web `is_bot_active`: the persisted flag start sets and stop clears.
    pub fn is_bot_active(ctx: &AppState) -> bool {
        Self::config(ctx).map(|c| c.is_active).unwrap_or(false)
    }

    /// The bot's token while the trader has the bot on and the keys are
    /// unlocked.
    pub(crate) fn token_while_on(ctx: &AppState) -> Option<Secret> {
        let config = Self::config(ctx).ok().filter(|c| c.is_active)?;
        config.token
    }

    /// Web `send_alert_sync`: Markdown, retried as plain text when Telegram
    /// cannot parse it; queued in `notification_queue` when it fails. Sent
    /// in its turn under the Rate Limit setting (`pacing`).
    pub async fn send_alert(&self, ctx: &AppState, telegram_id: i64, message: &str) -> bool {
        let config = match Self::config(ctx) {
            Ok(c) => Some(c),
            Err(e) => {
                tracing::error!("Could not read the Telegram bot settings: {}", e);
                None
            }
        };
        let Some((token, per_minute)) =
            config.and_then(|c| c.token.map(|t| (t, c.rate_limit_per_minute)))
        else {
            tracing::error!("No Telegram bot token configured, queueing notification");
            Self::queue(ctx, telegram_id, message);
            return false;
        };
        if !self.wait_turn(telegram_id, per_minute).await {
            Self::queue(ctx, telegram_id, message);
            return false;
        }
        let api = self.api(ctx, token);
        let mut res = api.send_message(telegram_id, message, true, None).await;
        if matches!(&res, Err(e) if e.is_parse_error()) {
            tracing::warn!(
                "Telegram could not parse the message formatting, sending as plain text"
            );
            res = api.send_message(telegram_id, message, false, None).await;
        }
        match res {
            Ok(_) => {
                tracing::info!("Telegram notification sent");
                true
            }
            Err(e) => {
                tracing::error!("Telegram notification failed: {}", e);
                Self::queue(ctx, telegram_id, message);
                false
            }
        }
    }

    /// Wait for this user's next turn under the Rate Limit setting; false
    /// when it is more than a window away.
    async fn wait_turn(&self, telegram_id: i64, per_minute: i64) -> bool {
        let window = self.timing().alert_window;
        match self
            .pacer
            .book(telegram_id, per_minute, window, tokio::time::Instant::now())
        {
            pacing::Turn::Now => true,
            pacing::Turn::After(wait) => {
                tracing::debug!(
                    "Telegram Rate Limit: next message to this user in {} ms",
                    wait.as_millis()
                );
                tokio::time::sleep(wait).await;
                true
            }
            pacing::Turn::TooFar => {
                tracing::warn!(
                    "Telegram message not sent: more than {} a minute for this user (the Rate Limit setting); kept in the notification queue",
                    per_minute
                );
                false
            }
        }
    }

    fn queue(ctx: &AppState, telegram_id: i64, message: &str) {
        let res = ctx
            .sqlite
            .conn()
            .and_then(|c| db::add_notification(&c, telegram_id, message, 8, ctx.now()));
        if let Err(e) = res {
            tracing::error!("Could not queue a Telegram notification: {}", e);
        }
    }

    /// The linked Telegram account an alert goes to: only while the bot is
    /// started (web issue #1577), and only to the account's linked user
    /// with notifications on.
    pub(crate) fn alert_recipient(ctx: &AppState) -> Option<i64> {
        if !Self::is_bot_active(ctx) {
            tracing::debug!("Telegram bot is stopped; skipping alert");
            return None;
        }
        let username = crate::messaging::account_username(ctx)?;
        match ctx
            .sqlite
            .conn()
            .and_then(|c| db::get_user_by_username(&c, &username))
        {
            Ok(Some(u)) => u.notifications_enabled.then_some(u.telegram_id),
            Ok(None) => {
                tracing::debug!("No Telegram user linked for the account");
                None
            }
            Err(e) => {
                tracing::error!("Could not read the linked Telegram user: {}", e);
                None
            }
        }
    }

    /// Web `send_order_alert` for one bus event.
    pub async fn send_order_alert(&self, ctx: &AppState, meta: &OrderMeta) {
        let Some(telegram_id) = Self::alert_recipient(ctx) else {
            return;
        };
        let text = alerts::order_alert_text(
            &meta.api_type,
            &meta.request_data,
            &meta.response_data,
            alerts::is_analyze(meta),
            &alerts::local_time(ctx),
        );
        self.send_alert(ctx, telegram_id, &text).await;
    }

    /// An alert OpenAlgo writes itself (the WhatsApp logout notice), to the
    /// same linked account and under the same rules as an order alert.
    pub async fn send_notice(&self, ctx: &AppState, message: &AlertMessage) {
        let Some(telegram_id) = Self::alert_recipient(ctx) else {
            return;
        };
        self.send_alert(ctx, telegram_id, &alerts::notice_text(message))
            .await;
    }
}

/// One polling run.
struct PollTask {
    ctx: Weak<AppState>,
    api: BotApi,
    gen: u64,
    /// The bot came back at sign-in, not from a Start Bot press.
    resumed: bool,
    cancel: CancellationToken,
    wake: Arc<Notify>,
    timing: Timing,
    running: Arc<AtomicBool>,
    polls: Arc<AtomicU64>,
    conn: Arc<parking_lot::Mutex<Connection>>,
}

/// Marks the task ended when it returns, however it returns.
struct TaskEnd {
    conn: Arc<parking_lot::Mutex<Connection>>,
    gen: u64,
}

impl Drop for TaskEnd {
    fn drop(&mut self) {
        let mut c = self.conn.lock();
        if c.gen == self.gen {
            c.task_alive = false;
            c.wait = None;
        }
    }
}

impl PollTask {
    /// Change the shared connection, if this generation is still current.
    fn with_current(&self, f: impl FnOnce(&mut Connection)) {
        let mut c = self.conn.lock();
        if c.gen == self.gen {
            f(&mut c);
        }
    }

    fn is_current(&self) -> bool {
        self.conn.lock().gen == self.gen
    }

    /// Sleep unless cancelled; true when cancelled.
    async fn sleep_or_stop(&self, d: Duration) -> bool {
        tokio::select! {
            _ = self.cancel.cancelled() => true,
            _ = tokio::time::sleep(d) => false,
        }
    }

    async fn run(self) {
        let _end = TaskEnd {
            conn: self.conn.clone(),
            gen: self.gen,
        };
        let Some(failed) = self.connect().await else {
            self.running.store(false, Ordering::SeqCst);
            return;
        };
        if self.publish_running(failed) {
            self.serve().await;
        }
        self.running.store(false, Ordering::SeqCst);
    }

    /// Reach Telegram, trying again while the bot is started (web
    /// `_start_bot_isolated`). The failed attempts before it got through, or
    /// `None` once stopped or once an answer ended the attempts.
    async fn connect(&self) -> Option<u32> {
        let mut failed = 0u32;
        loop {
            let res = tokio::select! {
                _ = self.cancel.cancelled() => return None,
                r = self.api.delete_webhook() => r,
            };
            let e = match res {
                Ok(_) => return Some(failed),
                Err(e) => e,
            };
            let (wait, flood_control) = match Failure::of(&e) {
                Failure::TokenRejected => {
                    self.refuse_token();
                    return None;
                }
                Failure::Fatal => {
                    tracing::error!("Telegram refused the bot connection: {}", e);
                    return None;
                }
                Failure::FloodControl(secs) => {
                    failed += 1;
                    (reconnect::flood_control_delay(secs), true)
                }
                Failure::Retry => {
                    failed += 1;
                    tracing::debug!("Telegram connection attempt failed: {}", e);
                    let t = &self.timing;
                    (
                        reconnect::retry_delay(failed, t.retry_first, t.retry_max),
                        false,
                    )
                }
            };
            // A stop during the attempt announces no next one.
            if self.cancel.is_cancelled() {
                return None;
            }
            tracing::warn!(
                "{}",
                reconnect::retry_warning(self.resumed, flood_control, failed, wait)
            );
            let w = RetryWait {
                attempt: failed,
                retry_at: Instant::now() + wait,
                flood_control,
            };
            if self.wait_to_retry(w).await {
                return None;
            }
        }
    }

    /// Wait until the next attempt, which Start Bot brings forward unless
    /// Telegram named the wait. True when stopped during the wait.
    async fn wait_to_retry(&self, w: RetryWait) -> bool {
        self.with_current(|c| c.wait = Some(w));
        let stopped = tokio::select! {
            _ = self.cancel.cancelled() => true,
            _ = tokio::time::sleep_until(w.retry_at) => false,
            _ = self.wake.notified(), if !w.flood_control => false,
        };
        self.with_current(|c| c.wait = None);
        stopped
    }

    /// End the attempts on a token Telegram refuses, and say why. The
    /// trader's choice (`is_active`) is left as it is.
    fn refuse_token(&self) {
        tracing::error!(
            "Telegram did not accept the bot token, so the Telegram bot stays stopped. Copy the token again from BotFather, save it on /telegram/config and press Start Bot on /telegram."
        );
        self.with_current(|c| c.token_rejected = true);
    }

    /// Mark this generation as polling, unless it was stopped or replaced.
    /// The "on" is saved first, which is what a start answers on: a notify
    /// sent right after "started" reads the saved flag (it was refused as
    /// stopped while this write was still waiting for the database). Not
    /// saved, nothing runs.
    fn publish_running(&self, failed: u32) -> bool {
        let Some(ctx) = self.ctx.upgrade() else {
            return false;
        };
        if self.cancel.is_cancelled() || !self.is_current() {
            return false;
        }
        if let Err(e) = TelegramService::save_active(&ctx, true) {
            tracing::error!("Could not save that the Telegram bot is on: {}", e);
            self.with_current(|c| c.failure = Some(START_NOT_SAVED));
            return false;
        }
        self.running.store(true, Ordering::SeqCst);
        let who = TelegramService::config(&ctx)
            .ok()
            .and_then(|c| c.bot_username)
            .map(|name| format!("Telegram bot @{}", name))
            .unwrap_or_else(|| "Telegram bot".into());
        if self.resumed {
            tracing::info!("{} resumed at sign-in.", who);
        } else if failed > 0 {
            tracing::info!("{} reached Telegram after {} failed attempts.", who, failed);
        } else {
            tracing::info!("Telegram bot started and is polling for updates");
        }
        true
    }

    /// Poll until stopped, handling each update in turn.
    async fn serve(&self) {
        let mut offset = 0i64;
        let mut backoff = self.timing.poll_backoff;
        let mut bot = bot::Bot::new(self.api.clone());
        loop {
            let res = tokio::select! {
                _ = self.cancel.cancelled() => break,
                r = self.api.get_updates(offset, self.timing.poll_timeout_secs) => r,
            };
            self.polls.fetch_add(1, Ordering::SeqCst);
            match res {
                Ok(updates) => {
                    backoff = self.timing.poll_backoff;
                    for u in updates {
                        if let Some(id) = u.get("update_id").and_then(Value::as_i64) {
                            offset = offset.max(id + 1);
                        }
                        let Some(ctx) = self.ctx.upgrade() else {
                            return;
                        };
                        tokio::select! {
                            _ = self.cancel.cancelled() => return,
                            _ = bot.handle_update(&ctx, &u) => {}
                        }
                    }
                }
                Err(e) => {
                    match e.code() {
                        Some(401) | Some(404) => {
                            tracing::error!(
                                "Telegram no longer accepts the bot token; the bot has stopped."
                            );
                            self.with_current(|c| c.token_rejected = true);
                            break;
                        }
                        Some(409) => tracing::error!(
                            "Telegram reports another copy of this bot running with the same token, so this one can miss messages. Stop the other copy."
                        ),
                        _ => tracing::warn!("Telegram polling failed: {}. Retrying.", e),
                    }
                    if self.sleep_or_stop(backoff).await {
                        break;
                    }
                    backoff = (backoff * 2).min(self.timing.poll_backoff_max);
                }
            }
        }
    }
}
