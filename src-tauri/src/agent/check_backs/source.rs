//! Check-backs as work the clock starts ([`Source`]).
//!
//! A row is claimed in its table before anything starts, so two looks, or a
//! look and the trader's Cancel, never both have it. What could not start
//! says why on its row and in the Inbox, one item for a chat until an answer
//! started here gets through again.

use super::store::{self, CheckBack};
use super::times::label;
use crate::agent::also_send::deliver::{self, Keeper, Outgoing};
use crate::agent::events;
use crate::agent::inbox::store::{self as items, Kind, NewItem, SettledBy, Which};
use crate::agent::inbox::words::{one_line, PREVIEW_CHARS};
use crate::agent::inbox::{self, After};
use crate::agent::unattended::line::{Job, Key, Lane, Slot, Work, DUE_AT_ONCE};
use crate::agent::unattended::{
    self, standing, Ended, Opening, Source, Standing, StartedFor, TurnEnd, TurnOrigin, TurnStart,
};
use crate::db::sqlite::write_transaction;
use crate::error::Result;
use crate::messaging::channels::ChannelName;
use crate::state::AppState;
use async_trait::async_trait;
use chrono::{DateTime, Duration, Utc};
use rusqlite::Connection;
use std::sync::Arc;

pub static CHECK_BACKS: CheckBacks = CheckBacks;

/// The source, and the keeper of how the channels took an answer.
pub struct CheckBacks;

const NAME: &str = "check_back";

/// Later than this it is not started any more.
const LATE_LIMIT_HOURS: i64 = 12;
/// A start that was refused is tried again this often, and for this long.
const REFUSED_RETRY_MINUTES: i64 = 1;
const REFUSED_FOR_HOURS: i64 = 1;

const INTERRUPTED: &str = "OpenAlgo stopped while starting this check-back.";
const BROKE_OFF: &str = "OpenAlgo stopped while the bot was answering.";
const SETTLED: &str = "The bot has come back to this chat since.";

fn origin_of(row: &CheckBack) -> TurnOrigin {
    match row.watch {
        Some(_) => TurnOrigin::Watch,
        None => TurnOrigin::CheckBack,
    }
}

/// What a chat's item is about: one for the chat while it lasts.
fn about(chat: i64) -> String {
    format!("{NAME}:{chat}")
}

fn item(row: &CheckBack, why: &str) -> NewItem {
    let text = one_line(why, PREVIEW_CHARS);
    let origin = origin_of(row).as_str();
    NewItem {
        conversation: Some(row.conversation),
        request_id: Some(about(row.conversation)),
        ..NewItem::new(&row.user, Kind::Failed, origin, &row.subject(), &text)
    }
}

/// A claimed one does not start: why, on its row and in the Inbox.
fn give_up(conn: &Connection, row: &CheckBack, why: &str, now: DateTime<Utc>) -> Result<After> {
    let tx = write_transaction(conn)?;
    if !store::failed(&tx, row.id, why, now)? {
        return Ok(After::default());
    }
    let after = inbox::open_once(&tx, &item(row, why), now)?;
    tx.commit()?;
    Ok(after)
}

/// Close what was claimed, or was answering, when the app last stopped, and
/// what waited for an approval that was never given: nothing tells of those.
async fn close_what_is_over(app: &Arc<AppState>, user: &str) -> Result<()> {
    let of = user.to_string();
    let begun = app.blocking(move |ctx| store::begun(&*ctx.sqlite.conn()?, &of));
    for row in begun.await? {
        if let Some(run) = &row.run_id {
            if standing(app, run).await? != Standing::Over {
                continue;
            }
        }
        let chat = row.conversation;
        let closed = app.blocking(move |ctx| close_one(&*ctx.sqlite.conn()?, &row, ctx.now()));
        inbox::tell(app, closed.await?);
        events::check_backs_changed(app, chat);
    }
    Ok(())
}

fn close_one(conn: &Connection, row: &CheckBack, now: DateTime<Utc>) -> Result<After> {
    let Some(run) = &row.run_id else {
        return give_up(conn, row, INTERRUPTED, now);
    };
    let tx = write_transaction(conn)?;
    let mut after = After::default();
    let closed = store::close(&tx, row.id, run, now)?.is_some();
    // An approval that ended says so in an item of its own.
    if closed && unattended::store::state_of(&tx, run)?.as_deref() != Some("expired") {
        after = inbox::open_once(&tx, &item(row, BROKE_OFF), now)?;
    }
    tx.commit()?;
    Ok(after)
}

#[async_trait]
impl Source for CheckBacks {
    fn name(&self) -> &'static str {
        NAME
    }

    async fn due(&self, app: &Arc<AppState>, user: &str, now: DateTime<Utc>) -> Result<Vec<Work>> {
        close_what_is_over(app, user).await?;
        let user = user.to_string();
        let due = app
            .blocking(move |ctx| store::due(&*ctx.sqlite.conn()?, &user, now, DUE_AT_ONCE))
            .await?;
        let work = due.into_iter().map(|row| Work {
            key: Key {
                source: NAME,
                row: row.id,
            },
            lane: Lane::Ai,
            due: row.due_at,
            held: false,
            newer_due_replaces: false,
            job: Arc::new(ComeBack(row.id)),
        });
        Ok(work.collect())
    }

    async fn ended(&self, app: &Arc<AppState>, end: &TurnEnd) {
        let ours = matches!(
            end.started_for.origin,
            TurnOrigin::CheckBack | TurnOrigin::Watch
        );
        if !ours || end.ended == Ended::Waits {
            return;
        }
        let of = end.clone();
        let closed = app.blocking(move |ctx| closed_by(&*ctx.sqlite.conn()?, &of, ctx.now()));
        match closed.await {
            Ok(Some((row, after))) => {
                inbox::tell(app, after);
                events::check_backs_changed(app, end.conversation);
                if end.ended == Ended::Answered {
                    send_on(app, row, end).await;
                }
            }
            Ok(None) => {}
            Err(e) => tracing::error!("The end of a check-back could not be stored: {}", e),
        }
    }
}

/// Close the row whose answer has ended; none when that was done before, so
/// an answer is sent on once.
fn closed_by(
    conn: &Connection,
    end: &TurnEnd,
    now: DateTime<Utc>,
) -> Result<Option<(CheckBack, After)>> {
    let tx = write_transaction(conn)?;
    let Some(row) = store::close(&tx, end.started_for.row, &end.run_id, now)? else {
        return Ok(None);
    };
    let after = match &end.ended {
        Ended::Failed(why) => inbox::open_once(&tx, &item(&row, why), now)?,
        Ended::Answered => {
            let about = about(row.conversation);
            let which = Which::about(Kind::Failed, &about);
            After::changed(items::settle(
                &tx,
                &which,
                SettledBy::Resolved,
                SETTLED,
                now,
            )?)
        }
        Ended::Stopped | Ended::Waits => After::default(),
    };
    tx.commit()?;
    Ok(Some((row, after)))
}

/// Send an answer on, with the tables of what it drew.
async fn send_on(app: &Arc<AppState>, row: CheckBack, end: &TurnEnd) {
    let said = Some(&end.answer).filter(|said| !said.trim().is_empty());
    let parts: Vec<&str> = said.into_iter().chain(&end.tables).map(|p| &**p).collect();
    if row.set_with.to.is_empty() || parts.is_empty() {
        return;
    }
    let out = Outgoing {
        heading: inbox::words::subject_of(&row.opening(row.due_at)),
        text: parts.join("\n\n"),
        to: row.set_with.to,
        keeper: &CHECK_BACKS,
        row: row.id,
        question: None,
    };
    deliver::deliver(app, out).await;
}

#[async_trait]
impl Keeper for CheckBacks {
    async fn sent(&self, app: &Arc<AppState>, row: i64, channel: ChannelName, outcome: &str) {
        let outcome = outcome.to_string();
        let kept = app.blocking(move |ctx| {
            store::record_sent(&*ctx.sqlite.conn()?, row, channel.name(), &outcome)
        });
        if let Err(e) = kept.await {
            tracing::error!("How an alert channel took an answer was not stored: {}", e);
        }
    }
}

/// One check-back whose time has come.
struct ComeBack(i64);

impl ComeBack {
    /// Claim it: the row as it stands now, none when something else has it.
    async fn claim(&self, app: &Arc<AppState>) -> Option<CheckBack> {
        let id = self.0;
        let claimed = app.blocking(move |ctx| store::claim(&*ctx.sqlite.conn()?, id));
        claimed.await.unwrap_or_else(|e| {
            tracing::error!("A check-back could not be claimed: {}", e);
            None
        })
    }

    /// Write how the start of a claimed one went, and tell the page.
    async fn settle(
        app: &Arc<AppState>,
        chat: i64,
        write: impl FnOnce(&Connection, DateTime<Utc>) -> Result<After> + Send + 'static,
    ) {
        let written = app.blocking(move |ctx| write(&*ctx.sqlite.conn()?, ctx.now()));
        match written.await {
            Ok(after) => {
                inbox::tell(app, after);
                events::check_backs_changed(app, chat);
            }
            // It stays claimed, and the next look closes it.
            Err(e) => tracing::error!("How a check-back started was not stored: {}", e),
        }
    }
}

fn opening(row: &CheckBack, now: DateTime<Utc>) -> Opening {
    Opening {
        user: row.user.clone(),
        conversation: row.conversation,
        started_for: StartedFor {
            origin: origin_of(row),
            row: row.id,
        },
        message: row.opening(now),
        trading: row.set_with.trading_enabled,
        web_search: row.set_with.web_search,
        search_words: None,
        // Its chat was marked when its note or its words were stored.
        carries_outside: false,
        alone: None,
    }
}

#[async_trait]
impl Job for ComeBack {
    async fn start(&self, app: &Arc<AppState>, slot: Slot) -> bool {
        let Some(row) = self.claim(app).await else {
            return false;
        };
        let (id, chat, now) = (row.id, row.conversation, app.now());
        let late = now - row.late_from();
        if late > Duration::hours(LATE_LIMIT_HOURS) {
            let why = format!(
                "Missed: at {} OpenAlgo was closed, or you were signed out.",
                label(row.due_at)
            );
            Self::settle(app, chat, move |conn, now| give_up(conn, &row, &why, now)).await;
            return false;
        }
        match unattended::start(app, &opening(&row, now), slot).await {
            TurnStart::Started { run_id } => {
                let write = move |conn: &Connection, _| {
                    store::started(conn, id, &run_id)?;
                    Ok(After::default())
                };
                Self::settle(app, chat, write).await;
                true
            }
            TurnStart::Busy => {
                // Nothing changed for the page: it waits as before.
                let back = app.blocking(move |ctx| store::put_back(&*ctx.sqlite.conn()?, id, None));
                if let Err(e) = back.await {
                    tracing::error!("A check-back could not be given back: {}", e);
                }
                false
            }
            TurnStart::Refused(why) => {
                let write = move |conn: &Connection, now: DateTime<Utc>| {
                    if late >= Duration::hours(REFUSED_FOR_HOURS) {
                        return give_up(conn, &row, &why, now);
                    }
                    let again = now + Duration::minutes(REFUSED_RETRY_MINUTES);
                    store::put_back(conn, id, Some((again, &why)))?;
                    Ok(After::default())
                };
                Self::settle(app, chat, write).await;
                false
            }
        }
    }

    async fn skip(&self, app: &Arc<AppState>, _due: DateTime<Utc>, why: &str) {
        let Some(row) = self.claim(app).await else {
            return;
        };
        let (chat, why) = (row.conversation, why.to_string());
        Self::settle(app, chat, move |conn, now| give_up(conn, &row, &why, now)).await;
    }
}
