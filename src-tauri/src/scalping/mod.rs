//! The scalping terminal backend (web `blueprints/scalping.py`,
//! `database/scalping_db.py`, `services/scalping_risk_monitor_service.py`).
//!
//! | File | Concern |
//! |---|---|
//! | `store` | `scalping_sl_state` and `scalping_tracked_symbol` |
//! | `expiry` | stops on contracts that have expired |
//! | `monitor` | the tick-driven stop / target / trailing monitor |
//! | `service` | what the `/scalping/api` routes do (validation, orders, exits) |
//! | `health` | the Health page's alert of a stop that needs the trader |
//!
//! Departures from the web, deliberate:
//!
//! * The monitor watches the stops of **both** modes and exits each leg in
//!   the mode it was opened in (`force_live` for a live leg, the sandbox for
//!   a sandbox leg). The web watches only the current mode and, when the
//!   analyzer toggle changed between a breach and its exit, skips the exit;
//!   the desktop keeps the leg protected instead.
//! * A position book that cannot be read refuses the exit (the leg stays
//!   managed); the web read it as flat and cleared the stop.
//! * Monitor exits never wait in the Action Center.
//! * A stop is cleared when its position is flat, not when its exit is
//!   accepted (LOG-05): the web clears on acceptance, which removes the
//!   protection of a position whose exit is then rejected.
//!
//! Lifecycle: the monitor starts when a broker session starts and stops
//! (task aborted, subscriptions released, legs forgotten) when it ends, by a
//! bus subscriber, and on app shutdown, once the exits on their way are sent
//! (`RiskMonitor::finish`). The same subscriber hears that the instrument
//! list was loaded: at a sign-in the monitor starts before it, and a stop's
//! contract cannot be asked for until then (`RiskMonitor::look_again`).

pub mod expiry;
mod health;
pub mod monitor;
pub mod service;
pub mod store;
pub mod unconfirmed;

use crate::events::{Event, Lane, Subscriber, Topic};
use crate::state::AppState;
use std::sync::{Arc, Weak};

pub use monitor::{MonitorDeps, RiskMonitor};
pub use store::Store;

/// One scalping backend per app context.
pub struct Scalping {
    pub store: Store,
    pub monitor: Arc<RiskMonitor>,
}

impl Scalping {
    pub fn new(deps: MonitorDeps) -> Arc<Self> {
        let store = deps.store.clone();
        Arc::new(Self {
            store,
            monitor: RiskMonitor::new(deps),
        })
    }

    pub async fn shutdown(&self) {
        self.monitor.stop().await;
    }
}

/// Starts the monitor with a broker session, has it look again when the
/// instrument list was loaded, and stops it when the session ends (logout,
/// the daily boundary).
struct Lifecycle {
    monitor: Weak<RiskMonitor>,
}

#[async_trait::async_trait]
impl Subscriber for Lifecycle {
    fn name(&self) -> &'static str {
        "scalping-monitor"
    }

    fn topics(&self) -> Vec<Topic> {
        vec![
            Topic::BrokerConnected,
            Topic::CacheLoaded,
            Topic::BrokerSessionEnded,
        ]
    }

    async fn handle(&self, event: Arc<Event>) {
        let Some(m) = self.monitor.upgrade() else {
            return;
        };
        match event.as_ref() {
            Event::BrokerConnected { .. } => m.start(),
            Event::CacheLoaded { .. } => m.look_again(),
            Event::BrokerSessionEnded { .. } => m.stop().await,
            _ => {}
        }
    }
}

/// Subscribe the monitor's lifecycle and its Health page alerts on the bus.
pub fn register(ctx: &Arc<AppState>) {
    ctx.bus.subscribe(
        Arc::new(Lifecycle {
            monitor: Arc::downgrade(&ctx.scalping.monitor),
        }),
        Lane::Critical,
    );
    ctx.bus.subscribe(
        Arc::new(health::HealthAlerts {
            ctx: Arc::downgrade(ctx),
        }),
        Lane::Critical,
    );
}
