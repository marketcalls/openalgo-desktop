//! The kill switch (web `engage_kill_switch`): lock the webhook, then stop
//! the run that is open. The lock goes on first, so a signal that arrives
//! while the exits go out cannot open a position behind them.

use super::StrategyModule;
use crate::error::Result;
use crate::strategy::store::{EventFields, StrategyRow};
use serde_json::Value;
use std::time::Duration;

/// How often, and how far apart, the kill switch looks for the run of a
/// start that claimed the strategy just before the lock went on: that start
/// writes its run a few statements later.
const RUN_LOOKS: u32 = 40;
const RUN_LOOK_EVERY: Duration = Duration::from_millis(25);

/// What the kill switch did, besides locking the webhook.
#[derive(Debug, Clone, PartialEq)]
pub struct KillSwitch {
    /// The run is flat and ended.
    pub run_stopped: bool,
    /// Exits are working, or were refused and can be retried.
    pub stop_pending: bool,
    pub exits: Vec<Value>,
    pub message: String,
}

impl StrategyModule {
    /// Lock `strategy`'s webhook and stop its open run. An error means the
    /// webhook could not be locked, and nothing was stopped.
    pub async fn kill_switch(&self, strategy: &StrategyRow) -> Result<KillSwitch> {
        let user_id = strategy.user_id.as_str();
        self.store.set_webhook_locked(strategy.id, user_id, true)?;
        let run_id = self.run_after_lock(strategy).await;
        let (mut accepted, mut stop_pending, mut exits) = (false, false, vec![]);
        if let Some(run_id) = run_id {
            let r = self.stop_run(run_id, user_id, "manual").await;
            accepted = r.ok;
            stop_pending = r.stop_pending;
            exits = r.exits;
            if !accepted {
                tracing::error!(
                    "Kill switch on strategy {} locked the webhook but could not flatten run {}: {}",
                    strategy.id,
                    run_id,
                    r.error.unwrap_or_default()
                );
            }
        }
        let run_stopped = accepted && !stop_pending;
        let flatten = if run_stopped {
            " and open legs closed"
        } else if accepted {
            "; exit fills pending"
        } else if stop_pending {
            "; flatten refused, stop remains pending and can be retried"
        } else {
            ""
        };
        self.emit(
            strategy.id,
            user_id,
            "webhook_locked",
            &format!("Kill switch engaged{}", flatten),
            EventFields {
                run_id,
                severity: Some("critical"),
                ..Default::default()
            },
        )
        .await;
        Ok(KillSwitch {
            run_stopped,
            stop_pending,
            exits,
            message: format!("Webhook locked{}", flatten),
        })
    }

    /// The run to stop, read once the lock is on. The lock refuses every
    /// start that has not claimed the strategy yet; one that had is
    /// `running` with no run for a moment, and its run is waited for. Read
    /// before the lock, as the web does, that run was left open under a
    /// switch that said it was engaged.
    async fn run_after_lock(&self, strategy: &StrategyRow) -> Option<i64> {
        let id = strategy.id;
        for _ in 0..RUN_LOOKS {
            match self
                .store
                .blocking(move |s| s.get_strategy_unscoped(id))
                .await
            {
                Ok(Some(row)) if row.current_run_id.is_none() && row.status == "running" => {
                    tokio::time::sleep(RUN_LOOK_EVERY).await;
                }
                Ok(row) => return row.and_then(|r| r.current_run_id),
                Err(e) => {
                    tracing::error!("Could not read strategy {} again: {}", id, e);
                    return strategy.current_run_id;
                }
            }
        }
        tracing::error!("Strategy {} is claimed, but no run was opened for it", id);
        None
    }
}
