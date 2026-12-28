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
//! * Monitor exits never wait in the Action Center.
//! * A stop is cleared when its position is flat, not when its exit is
//!   accepted (LOG-05): the web clears on acceptance, which removes the
//!   protection of a position whose exit is then rejected.
//! * An order without a clear answer is never sent again before it is settled:
//!   the web repeats it at a Close pressed after the trader heard of it, and
//!   lets a stop go on after 30 seconds, or once the trader set it going again.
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
use store::MODE_ANALYZE;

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
/// the daily boundary). It also hears of every order in OpenAlgo, whoever
/// placed it: a position book read before that says nothing of its contract.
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
            Topic::OrderPlaced,
            Topic::OrderUnconfirmed,
            Topic::OrderUpdate,
            Topic::PositionClosed,
            Topic::SandboxOrderFilled,
            Topic::SandboxAutoSquareoff,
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
            Event::OrderPlaced {
                symbol, exchange, ..
            }
            | Event::OrderUnconfirmed {
                symbol, exchange, ..
            } => m.contract_traded(symbol, exchange),
            Event::OrderUpdate(u) => m.contract_traded(&u.symbol, &u.exchange),
            Event::PositionClosed { .. } => m.positions_moved(None),
            Event::SandboxOrderFilled { .. } | Event::SandboxAutoSquareoff { .. } => {
                m.positions_moved(Some(MODE_ANALYZE));
            }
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
