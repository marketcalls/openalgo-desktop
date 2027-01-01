//! Nobody reads the watched prices while no broker is logged in. The trader
//! is told once, in the Inbox, when that has lasted while a market they
//! watch is open; the item settles when a broker is connected again.

use crate::agent::inbox::store::{self as items, Kind, NewItem, SettledBy, Which};
use crate::agent::inbox::{self, After};
use crate::agent::tools::live::calendar_exchange;
use crate::agent::unattended::TurnOrigin;
use crate::db::sqlite::write_transaction;
use crate::error::Result;
use crate::services::market_calendar_service::{timings_for, today_ist};
use crate::state::AppState;
use crate::strategy::tick_feed::Key;
use chrono::{DateTime, Duration, Utc};
use std::collections::HashSet;
use std::sync::Arc;

/// What the item is about: there is one of it at a time.
const ABOUT: &str = "watches";
const LASTED_MINUTES: i64 = 10;

const SUBJECT: &str = "The prices your bots watch for";
const WHY: &str = "No broker is logged in, so these prices are not read and no watch on a price is met. Log in to your broker to go on.";
const READ_AGAIN: &str = "A broker is logged in, and the prices are read again.";

/// Since when nobody reads the prices, and whether the trader was told.
#[derive(Default)]
pub(super) struct Silence {
    since: Option<DateTime<Utc>>,
    /// None while it is not known whether an item is open from before.
    told: Option<bool>,
}

impl Silence {
    /// The watched instruments `keys` are read (`connected`), or not.
    pub(super) async fn look(
        &mut self,
        app: &Arc<AppState>,
        user: &str,
        keys: &[Key],
        connected: bool,
    ) {
        if connected || keys.is_empty() {
            self.since = None;
            if self.told != Some(false) && change(app, settled).await {
                self.told = Some(false);
            }
            return;
        }
        if self.told == Some(true) {
            return;
        }
        if !a_market_is_open(app, keys).await {
            self.since = None;
            return;
        }
        let since = *self.since.get_or_insert(app.now());
        if app.now() - since < Duration::minutes(LASTED_MINUTES) {
            return;
        }
        let origin = TurnOrigin::Watch.as_str();
        let item = NewItem {
            request_id: Some(ABOUT.into()),
            ..NewItem::new(user, Kind::Failed, origin, SUBJECT, WHY)
        };
        if change(app, move |ctx| opened(ctx, &item)).await {
            self.told = Some(true);
        }
    }
}

fn opened(app: &AppState, item: &NewItem) -> Result<After> {
    let conn = app.sqlite.conn()?;
    let tx = write_transaction(&conn)?;
    let after = inbox::open_once(&tx, item, app.now())?;
    tx.commit()?;
    Ok(after)
}

fn settled(app: &AppState) -> Result<After> {
    let about = Which::about(Kind::Failed, ABOUT);
    let conn = app.sqlite.conn()?;
    items::settle(&conn, &about, SettledBy::Resolved, READ_AGAIN, app.now()).map(After::changed)
}

/// Change the Inbox and tell; false when it could not be stored.
async fn change(
    app: &Arc<AppState>,
    work: impl FnOnce(&AppState) -> Result<After> + Send + 'static,
) -> bool {
    match app.blocking(work).await {
        Ok(after) => {
            inbox::tell(app, after);
            true
        }
        Err(e) => {
            tracing::error!(
                "The Inbox's item on the watched prices was not stored: {}",
                e
            );
            false
        }
    }
}

/// Whether one of `keys` trades now. A calendar that cannot be read says no,
/// and is read again at the next look.
async fn a_market_is_open(app: &Arc<AppState>, keys: &[Key]) -> bool {
    let exchanges: HashSet<String> = keys
        .iter()
        .map(|(_, exchange)| calendar_exchange(exchange))
        .collect();
    let open = app.blocking(move |ctx| {
        let now = ctx.now();
        let sessions = timings_for(ctx, today_ist(now))?;
        let now = now.timestamp_millis();
        Ok(sessions.iter().any(|session| {
            exchanges.contains(&session.exchange)
                && (session.start_time..session.end_time).contains(&now)
        }))
    });
    open.await.unwrap_or_else(|e| {
        tracing::warn!("Whether a watched market is open could not be read: {}", e);
        false
    })
}
