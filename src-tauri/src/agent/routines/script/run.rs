//! One run of a script, from its row to its end (the web's `routine_jobs.py`).
//!
//! - **Code**: what it found stands in a chat of the run's own, as text from
//!   outside, and is the run's report. Nobody was asked.
//! - **Check then AI**: an alert wakes the bot with the task and what the
//!   script found. Its orders wait for the trader, whatever the automation is
//!   allowed.
//! - A run that found nothing new is kept as one that was quiet, and tells
//!   nothing.
//!
//! **What was read before is read again.** Running a script takes a while, so
//! the automation, its script, the trader's approval of it, its switches and
//! its limit are those of the transaction that writes what it came to
//! ([`Taken::still`]).

use super::found::{Found, Since};
use super::{job, Kind, Script};
use crate::agent::bots::lasting::remember_outside;
use crate::agent::conversations::store::{insert_message, NewMessage};
use crate::agent::inbox::After;
use crate::agent::routines::openings;
use crate::agent::routines::pages::{goes_on, Next};
use crate::agent::routines::reports;
use crate::agent::routines::running::{self, recovered, Claimed, Keeps, Taken};
use crate::agent::routines::store::runs::{self, Source};
use crate::agent::routines::store::scripts as rows;
use crate::agent::routines::store::{chats, pages, Fields, Routine};
use crate::agent::unattended::line::Slot;
use crate::agent::unattended::TurnOrigin;
use crate::db::sqlite::write_transaction;
use crate::error::Result;
use crate::state::AppState;
use chrono::{DateTime, Utc};
use rusqlite::Connection;
use std::sync::Arc;

const NOTHING: &str = "Its code found nothing new, so nothing was sent.";
const NO_ALERT: &str =
    "Its code has no alert(), so it can never ask the bot: add one that fires when the bot should look.";
const NOT_WOKEN: &str = "Its code raised no new alert, so the bot was not asked.";

/// Why a script found nothing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Failed {
    /// Not now: every place is taken, or whoever asked is gone. The run waits
    /// for its turn again.
    Later(String),
    /// A sentence for the trader.
    Why(String),
}

/// What a script came to, and how long it took.
pub struct Ran {
    pub found: std::result::Result<Found, Failed>,
    pub took_ms: i64,
}

/// A run that runs its script first.
#[derive(Debug, Clone)]
pub struct Look {
    pub(in crate::agent::routines) of: Taken,
    pub(in crate::agent::routines) script: Script,
}

impl Look {
    /// Run the script, and go on with what it found. The place is held
    /// meanwhile.
    pub(in crate::agent::routines) async fn take(self, app: &Arc<AppState>, slot: Slot) {
        let ran = job::run(app, &self.script).await;
        let run = self.of.run;
        let settled = app.blocking(move |ctx| self.settle(ctx, ran, ctx.now()));
        goes_on(app, run, settled.await, slot).await;
    }

    /// Write what the script came to, by the automation as it is now.
    pub(super) fn settle(&self, ctx: &AppState, ran: Ran, now: DateTime<Utc>) -> Result<Next> {
        let conn = ctx.sqlite.conn()?;
        let tx = write_transaction(&conn)?;
        let same = |fields: &Fields| fields.script.as_ref() == Some(&self.script);
        let next = match self.of.still(ctx, &tx, same, now)? {
            None => Next::Over(After::default()),
            Some(routine) => self.came_to(&tx, routine, ran, now)?,
        };
        tx.commit()?;
        Ok(next)
    }

    fn came_to(
        &self,
        tx: &Connection,
        routine: Routine,
        ran: Ran,
        now: DateTime<Utc>,
    ) -> Result<Next> {
        let Taken { run, source, .. } = self.of;
        let found = match ran.found {
            Ok(found) => found,
            // The trader who pressed Run now waits for an answer, not a turn.
            Err(Failed::Later(_)) if source != Source::Manual => {
                running::give_back(tx, run, source)?;
                return Ok(Next::Over(After::default()));
            }
            Err(Failed::Later(why) | Failed::Why(why)) => {
                rows::said(tx, run, None, ran.took_ms)?;
                return running::fail(tx, run, &routine, source, &why, now).map(Next::Over);
            }
        };
        let since = Since {
            bar: rows::seen_bar(tx, routine.id)?,
            asked: source == Source::Manual,
        };
        let text = found.told(&self.script.chart, since);
        rows::said(tx, run, text.as_deref(), ran.took_ms)?;
        let kind = routine.fields.kind();
        if kind == Kind::Check && !found.can_alert {
            return running::fail(tx, run, &routine, source, NO_ALERT, now).map(Next::Over);
        }
        match (text, kind) {
            (Some(text), Kind::Check) if found.wakes(since) => {
                self.asks(tx, routine, (&text, found.bar), now)
            }
            (Some(text), Kind::Code) => {
                rows::saw(tx, routine.id, found.bar)?;
                self.tells(tx, &routine, &text, now)
            }
            (_, kind) => {
                rows::saw(tx, routine.id, found.bar)?;
                let outcome = match kind {
                    Kind::Code => NOTHING,
                    _ => NOT_WOKEN,
                };
                pages::was_quiet(tx, run, outcome, now)?;
                recovered(tx, &routine, source, now).map(Next::Over)
            }
        }
    }

    /// The bot is asked, with what the script found. The bar counts as seen
    /// once its answer has begun.
    fn asks(
        &self,
        tx: &Connection,
        routine: Routine,
        (text, bar): (&str, i64),
        now: DateTime<Utc>,
    ) -> Result<Next> {
        let Taken {
            run, source, at, ..
        } = self.of;
        let chat = chats::open_for_run(tx, &routine, at, now)?;
        runs::answers_in(tx, run, chat)?;
        pages::asks_the_bot(tx, run)?;
        Ok(Next::Asks(Box::new(Claimed {
            run,
            chat,
            source,
            message: openings::of_an_alert(&routine, (at, now), text)?,
            trading: routine.fields.options.trading_enabled,
            alone: None,
            carries_outside: true,
            keeps: Some(Keeps::Bar(bar)),
            routine,
        })))
    }

    /// What the script found, in a chat of the run's own and as its report.
    fn tells(
        &self,
        tx: &Connection,
        routine: &Routine,
        text: &str,
        now: DateTime<Utc>,
    ) -> Result<Next> {
        let Taken {
            run, source, at, ..
        } = self.of;
        let chat = chats::open_for_run(tx, routine, at, now)?;
        runs::answers_in(tx, run, chat)?;
        let content = openings::of_a_script(routine, at, text)?;
        let message = NewMessage {
            role: "user",
            content: &content,
            tools: None,
            notices: None,
            sent_mid_turn: false,
            origin: Some(TurnOrigin::Routine),
        };
        insert_message(tx, chat, &message, now)?;
        remember_outside(tx, chat)?;
        rows::ran(tx, run, now)?;
        let report = reports::of_a_script(tx, (run, &self.of.user), text, now)?;
        let inbox = recovered(tx, routine, source, now)?;
        Ok(Next::Told {
            inbox,
            report: report.map(Box::new),
        })
    }
}

#[cfg(test)]
mod tests;
