//! The broker connections one manager opens for its market data, as the
//! web's `websocket_proxy/connection_manager.ConnectionPool` does (audit
//! C07): instruments go on the first connection with room, a new
//! connection opens once every open one is full, up to the broker's limit,
//! and an extra connection that carries nothing any more closes. Each has
//! its own socket task (`Supervisor`); all publish on the manager's one
//! event channel, and only the first relays the broker's order updates,
//! so a broker that sends them on every socket (Kite) is heard once.

use super::{Command, FeedStatus, Running, Supervisor, WebSocketManager};
use crate::brokers::common::streaming::{BrokerFeed, FeedSubscription};
use std::sync::Arc;
use tokio::sync::{mpsc, watch, Notify};

/// How many instruments one broker connection carries and how many
/// connections the feed may open for them (web `ConnectionPool`:
/// `MAX_SYMBOLS_PER_WEBSOCKET` 1,000 and `MAX_WEBSOCKET_CONNECTIONS` 3,
/// unless the broker's own limits are lower).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PoolLimits {
    pub per_connection: usize,
    pub connections: usize,
}

impl PoolLimits {
    /// The web's defaults (`websocket_proxy/base_adapter.py`).
    pub const WEB_DEFAULT: PoolLimits = PoolLimits {
        per_connection: 1000,
        connections: 3,
    };

    /// One connection carrying at most `per_connection` instruments.
    pub const fn single(per_connection: usize) -> Self {
        Self {
            per_connection,
            connections: 1,
        }
    }

    /// Instruments the pool can carry in all.
    pub fn total(&self) -> usize {
        self.per_connection.saturating_mul(self.connections)
    }
}

/// Makes the feed adapter for another connection of the same session.
pub type FeedFactory = Arc<dyn Fn() -> Option<Box<dyn BrokerFeed>> + Send + Sync>;

impl WebSocketManager {
    /// Start connection `conn` on `feed`. The first reports the manager's
    /// status; the others their own (`connection_states`).
    pub(super) fn spawn(&self, conn: usize, feed: Box<dyn BrokerFeed>) -> Running {
        let (tx, rx) = mpsc::channel(self.config.command_capacity.max(1));
        let (status, seen, ready) = if conn == 0 {
            (
                self.status.clone(),
                self.status.subscribe(),
                self.ready.clone(),
            )
        } else {
            let (status, seen) = watch::channel(FeedStatus::Disconnected);
            (status, seen, watch::channel(0).0)
        };
        let answers = feed.answers_admissions();
        let (sets, set_seen) = watch::channel(None);
        let wake = Arc::new(Notify::new());
        let task = tokio::spawn(
            Supervisor {
                feed,
                cmd: rx,
                registry: self.registry.clone(),
                events: self.events.clone(),
                packets: self.packets.clone(),
                session: self.packets.task_started(conn),
                status,
                ready,
                config: self.config.clone(),
                stats: self.stats.clone(),
                wake: wake.clone(),
                conn,
                synced: 0,
                sets,
                set_answer: None,
                generation: 0,
                gate: self.gate.clone(),
            }
            .run(),
        );
        Running {
            cmd: tx,
            task,
            status: seen,
            wake,
            sets: answers.then_some(set_seen),
        }
    }

    /// Open connection `conn` for instruments placed on it, from the
    /// session's feed factory; its first subscription sends them. Nothing
    /// without a factory (a single-connection feed) or a feed.
    pub(super) fn open_extra(&self, conn: usize) {
        let Some(factory) = self.factory.lock().clone() else {
            return;
        };
        let mut connections = self.connections.lock();
        if connections.get(conn).is_some_and(Option::is_some) {
            return;
        }
        let Some(feed) = factory() else {
            tracing::warn!("Another market data connection could not be opened");
            return;
        };
        if connections.len() <= conn {
            connections.resize_with(conn + 1, || None);
        }
        tracing::info!(conn, "Opening another market data connection");
        connections[conn] = Some(self.spawn(conn, feed));
    }

    /// Close the extra connections that carry nothing any more.
    pub(super) async fn close_idle(&self) {
        let idle: Vec<(usize, Running)> = {
            let reg = self.registry.lock();
            let mut connections = self.connections.lock();
            connections
                .iter_mut()
                .enumerate()
                .skip(1)
                .filter(|(c, _)| !reg.holds_on(*c))
                .filter_map(|(c, r)| Some((c, r.take()?)))
                .collect()
        };
        for (conn, r) in idle {
            stop(r).await;
            // Also one that closed before its socket was open.
            self.registry.lock().socket_replaced(conn);
        }
    }

    /// Which connections may take another instrument: those the broker has
    /// not refused or ended.
    pub(super) fn usable(&self) -> Vec<bool> {
        let n = self.registry.lock().limits.connections;
        let connections = self.connections.lock();
        (0..n)
            .map(|c| {
                !connections
                    .get(c)
                    .and_then(Option::as_ref)
                    .is_some_and(|r| r.status.borrow().refusal().is_some())
            })
            .collect()
    }

    /// Why no connection takes `s` as another instrument now, in the words
    /// `admit` would refuse it with; `None` when one does.
    pub(crate) fn full_for(&self, s: &FeedSubscription) -> Option<String> {
        let usable = self.usable();
        let open = |c: usize| usable.get(c).copied().unwrap_or(true);
        let reg = self.registry.lock();
        reg.place(s, &open).is_none().then(|| self.no_room(&reg))
    }

    /// The broker's words when it ended, for good, the connection that
    /// carries `s`: nothing streams `s` until it is placed elsewhere.
    pub(crate) fn refusal_for(&self, s: &FeedSubscription) -> Option<String> {
        let conn = self.registry.lock().conn_of(s)?;
        let connections = self.connections.lock();
        let running = connections.get(conn)?.as_ref()?;
        let status = running.status.borrow();
        status.refusal().map(String::from)
    }

    /// How the connection that carries this instrument stands; `None` when
    /// the feed does not hold the instrument (it was let go of, or the
    /// broker refused it when the feed connected again).
    pub(crate) fn carrier(&self, symbol: &str, exchange: &str) -> Option<FeedStatus> {
        let key = (exchange.to_string(), symbol.to_string());
        let conn = self.registry.lock().entries.get(&key)?.conn;
        let connections = self.connections.lock();
        let running = connections.get(conn).and_then(Option::as_ref);
        Some(running.map_or(FeedStatus::Disconnected, |r| r.status.borrow().clone()))
    }

    /// Each connection's instruments and state, first one first.
    pub fn connection_states(&self) -> Vec<(usize, FeedStatus)> {
        let per_conn = self.registry.lock().per_conn.clone();
        let connections = self.connections.lock();
        connections
            .iter()
            .enumerate()
            .filter_map(|(c, r)| {
                let r = r.as_ref()?;
                Some((
                    per_conn.get(c).copied().unwrap_or(0),
                    r.status.borrow().clone(),
                ))
            })
            .collect()
    }
}

/// Ask a connection's task to close, and abort it if it does not soon.
pub(super) async fn stop(r: Running) {
    let _ = r.cmd.try_send(Command::Stop);
    let mut task = r.task;
    if tokio::time::timeout(std::time::Duration::from_secs(2), &mut task)
        .await
        .is_err()
    {
        task.abort();
        let _ = task.await;
    }
}
