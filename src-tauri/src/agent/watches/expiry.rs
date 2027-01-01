//! The watches whose time is over end at a look of the clock, a paused one
//! too. Nothing starts for them: the strip shows that they expired.

use super::store;
use crate::agent::events;
use crate::agent::unattended::line::Work;
use crate::agent::unattended::Source;
use crate::error::Result;
use crate::state::AppState;
use async_trait::async_trait;
use chrono::{DateTime, Utc};
use std::sync::Arc;

pub static WATCHES: Watches = Watches;

pub struct Watches;

#[async_trait]
impl Source for Watches {
    fn name(&self) -> &'static str {
        "watch"
    }

    async fn due(&self, app: &Arc<AppState>, user: &str, now: DateTime<Utc>) -> Result<Vec<Work>> {
        let user = user.to_string();
        let ended = app.blocking(move |ctx| store::expire(&*ctx.sqlite.conn()?, &user, now));
        let ended = ended.await?;
        if !ended.is_empty() {
            app.agent.watches().changed();
        }
        for chat in ended {
            events::watches_changed(app, chat);
        }
        Ok(Vec::new())
    }
}
