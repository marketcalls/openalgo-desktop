//! The tasks behind the watched prices, all owned by the app.
//!
//! - [`read`] takes every price of the market data feed and has it judged
//!   ([`super::prices`]). It waits for nothing else, so no price is skipped
//!   while the database or the broker is slow; one the feed itself drops is
//!   counted with its other losses.
//! - [`write`] stores what was met, and tries again until it is stored.
//! - [`follow`] keeps the feed subscribed to what is watched, asks the
//!   broker for a price of what the feed is quiet on (the web asks every 15
//!   seconds for all of them), and keeps the prices the pages show.
//!
//! Nothing is watched while nobody is signed in.

use super::notice::Silence;
use super::{fired, store, Watching};
use crate::agent::events;
use crate::brokers::common::streaming::{FeedEvent, MarketEvent};
use crate::state::AppState;
use crate::strategy::tick_feed::{FeedPrices, Key, PriceSource, Streaming, POLL_BATCH_MAX};
use crate::websocket::Reader;
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Weak};
use std::time::Duration;
use tokio::sync::broadcast::{error::RecvError, Receiver};
use tokio::time::Instant;
use tokio_util::sync::CancellationToken;

/// How often the sign-in and the feed are looked at.
const LOOK_EVERY: Duration = Duration::from_secs(2);
/// How often what is watched is read again, where nothing said it changed.
const READ_EVERY: Duration = Duration::from_secs(15);
/// What could not be stored is tried again after this long.
const STORE_AGAIN: Duration = Duration::from_secs(2);
/// An instrument the feed refused is asked for again after this long. Its
/// price is asked for meanwhile.
const REFUSED_AGAIN: Duration = Duration::from_secs(60);

pub(super) fn start(app: &Arc<AppState>) {
    let me = Arc::downgrade(app);
    let feed = FeedPrices::new(me.clone(), app.websocket.clone(), Reader::Agent);
    let source: Arc<dyn PriceSource> = Arc::new(feed);
    let (watching, quit) = (app.agent.watches().clone(), app.shutdown.clone());
    let ticks = source.ticks();
    app.spawn(read(watching.clone(), source.clone(), ticks, quit.clone()));
    app.spawn(write(me.clone(), watching.clone(), quit.clone()));
    app.spawn(follow(me, watching, source, quit));
}

async fn read(
    watching: Arc<Watching>,
    source: Arc<dyn PriceSource>,
    mut ticks: Receiver<MarketEvent>,
    quit: CancellationToken,
) {
    loop {
        let event = tokio::select! {
            _ = quit.cancelled() => return,
            event = ticks.recv() => event,
        };
        match event {
            Ok(event) => {
                if let FeedEvent::Tick(t) = event.as_ref() {
                    watching.prices.heard(&t.symbol, &t.exchange, t.ltp);
                }
            }
            Err(RecvError::Lagged(missed)) => {
                if !watching.prices.keys().is_empty() {
                    source.note_skipped(missed);
                }
            }
            Err(RecvError::Closed) => return,
        }
    }
}

async fn write(app: Weak<AppState>, watching: Arc<Watching>, quit: CancellationToken) {
    loop {
        tokio::select! {
            _ = quit.cancelled() => return,
            _ = watching.prices.bell.notified() => {}
        }
        loop {
            let Some(app) = app.upgrade() else { return };
            if store_met(&app).await {
                break;
            }
            drop(app);
            tokio::select! {
                _ = quit.cancelled() => return,
                _ = tokio::time::sleep(STORE_AGAIN) => {}
            }
        }
    }
}

/// Store what was met; false when some of it could not be.
async fn store_met(app: &Arc<AppState>) -> bool {
    let prices = &app.agent.watches().prices;
    let met = prices.met();
    let all: Vec<i64> = met.iter().map(|met| met.watch).collect();
    if crate::session::of_the_app(app).is_none() {
        // It is watched for again at the next sign-in, however soon.
        prices.settled(&all);
        app.agent.watches().changed();
        return true;
    }
    let saw = met.into_iter().map(|met| (met.watch, met.saw)).collect();
    let unstored = fired(app, saw).await;
    let stored: Vec<i64> = all
        .into_iter()
        .filter(|watch| !unstored.contains(watch))
        .collect();
    prices.settled(&stored);
    unstored.is_empty()
}

async fn follow(
    app: Weak<AppState>,
    watching: Arc<Watching>,
    source: Arc<dyn PriceSource>,
    quit: CancellationToken,
) {
    let mut follower = Follower::new(source);
    loop {
        let changed = tokio::select! {
            _ = quit.cancelled() => return,
            _ = watching.changed.notified() => true,
            _ = tokio::time::sleep(LOOK_EVERY) => false,
        };
        let Some(app) = app.upgrade() else { return };
        tokio::select! {
            _ = quit.cancelled() => return,
            _ = follower.look(&app, changed) => {}
        }
    }
}

struct Follower {
    source: Arc<dyn PriceSource>,
    /// What the feed took.
    held: HashSet<Key>,
    /// What it refused, and when.
    refused: HashMap<Key, Instant>,
    /// Who was signed in at the last look.
    user: Option<String>,
    read_at: Option<Instant>,
    silence: Silence,
}

impl Follower {
    fn new(source: Arc<dyn PriceSource>) -> Self {
        Self {
            source,
            held: HashSet::new(),
            refused: HashMap::new(),
            user: None,
            read_at: None,
            silence: Silence::default(),
        }
    }

    async fn look(&mut self, app: &Arc<AppState>, changed: bool) {
        let Some((_, user)) = crate::session::of_the_app(app) else {
            self.leave(app).await;
            return;
        };
        let due = changed
            || self.user.as_ref() != Some(&user)
            || self.read_at.is_none_or(|at| at.elapsed() >= READ_EVERY);
        if due && !self.read(app, &user).await {
            return;
        }
        let keys = app.agent.watches().prices.keys();
        let connected = app.get_broker_session().is_some();
        self.subscribe(&keys, connected).await;
        if connected {
            self.ask(app).await;
        }
        if due {
            show_moved(app).await;
            self.silence.look(app, &user, &keys, connected).await;
        }
    }

    /// Nobody is signed in: nothing is watched, and nothing is known.
    async fn leave(&mut self, app: &Arc<AppState>) {
        if self.user.take().is_none() {
            return;
        }
        app.agent.watches().prices.clear();
        let held: Vec<Key> = self.held.drain().collect();
        self.source.unsubscribe(&held).await;
        *self = Self::new(self.source.clone());
    }

    /// Read what is watched; false when it could not be read, and what was
    /// watched goes on.
    async fn read(&mut self, app: &Arc<AppState>, user: &str) -> bool {
        let of = user.to_string();
        let rows = app.blocking(move |ctx| store::prices(&*ctx.sqlite.conn()?, &of, ctx.now()));
        match rows.await {
            Ok(rows) => {
                app.agent.watches().prices.follow(&rows);
                self.user = Some(user.to_string());
                self.read_at = Some(Instant::now());
                true
            }
            Err(e) => {
                tracing::error!("The prices the bots watch for could not be read: {}", e);
                false
            }
        }
    }

    /// Hold in the feed what is watched, and nothing else. What the feed has
    /// dropped (a broker session ended, a reconnect was refused) is asked for
    /// again once a broker is connected.
    async fn subscribe(&mut self, keys: &[Key], connected: bool) {
        let source = &self.source;
        self.held
            .retain(|key| source.streaming(key) != Streaming::Gone);
        let gone: Vec<Key> = self
            .held
            .iter()
            .filter(|key| !keys.contains(key))
            .cloned()
            .collect();
        if !gone.is_empty() {
            self.held.retain(|key| !gone.contains(key));
            self.source.unsubscribe(&gone).await;
        }
        self.refused
            .retain(|key, at| keys.contains(key) && at.elapsed() < REFUSED_AGAIN);
        let new: Vec<Key> = keys
            .iter()
            .filter(|key| !self.held.contains(*key) && !self.refused.contains_key(*key))
            .cloned()
            .collect();
        if new.is_empty() || !connected {
            return;
        }
        let taken = self.source.subscribe(&new).await;
        let now = Instant::now();
        let refused = new.into_iter().filter(|key| !taken.contains(key));
        self.refused.extend(refused.map(|key| (key, now)));
        self.held.extend(taken);
    }

    /// Ask the broker for what the feed is quiet on.
    async fn ask(&self, app: &Arc<AppState>) {
        let prices = &app.agent.watches().prices;
        let quiet = prices.quiet(POLL_BATCH_MAX);
        if quiet.is_empty() {
            return;
        }
        let asked = Instant::now();
        for (key, price) in self.source.poll(&quiet).await {
            prices.answered(&key, price, asked);
        }
    }
}

/// Keep the prices the pages show beside a watch, and tell them.
async fn show_moved(app: &Arc<AppState>) {
    let moved = app.agent.watches().prices.moved();
    if moved.is_empty() {
        return;
    }
    let kept =
        app.blocking(move |ctx| store::record_prices(&*ctx.sqlite.conn()?, &moved, ctx.now()));
    match kept.await {
        Ok(chats) => chats
            .into_iter()
            .for_each(|chat| events::watches_changed(app, chat)),
        Err(e) => tracing::warn!("The prices beside the watches are out of date: {}", e),
    }
}
