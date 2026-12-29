//! What the trader has to know about a stop, on the Health page: one alert
//! per leg, resolved once it is over.

use crate::events::{Event, Subscriber, Topic};
use crate::services::health_service;
use crate::state::AppState;
use std::sync::{Arc, Weak};

/// Keeps the Health page's stop alerts in step with the notices.
pub(super) struct HealthAlerts {
    pub(super) ctx: Weak<AppState>,
}

#[async_trait::async_trait]
impl Subscriber for HealthAlerts {
    fn name(&self) -> &'static str {
        "scalping-health"
    }

    fn topics(&self) -> Vec<Topic> {
        vec![Topic::ScalpingStopExit]
    }

    async fn handle(&self, event: Arc<Event>) {
        let Some(ctx) = self.ctx.upgrade() else {
            return;
        };
        let write = move |ctx: &AppState| {
            if let Event::ScalpingStop(notice) = event.as_ref() {
                health_service::scalping_notice(ctx, notice);
            }
        };
        if let Err(e) = ctx.off_runtime(write).await {
            tracing::warn!("A scalping stop's Health page alert was not written: {}", e);
        }
    }
}
