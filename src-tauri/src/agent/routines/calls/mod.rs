//! Runs that something outside a chat starts (the web's `routine_calls.py`).
//!
//! What came is only recorded ([`admit`]), as a run that waits; the clock
//! gives it its turn like any other ([`Called`]), so whoever called has an
//! answer at once and every run starts in one place.
//!
//! - **It runs once.** The same thing told again finds its run.
//! - It does not run while the run before it waits, starts or answers, past
//!   [`RUNS_PER_HOUR`], or past the daily limit: it is recorded as skipped.
//! - One that has not had its turn after ten minutes, as when OpenAlgo was
//!   closed in between, is skipped too: what it is about is over.
//!
//! **What was read before is read again.** The automation, its switches and
//! its limit are those of the transaction that gives the run its turn
//! ([`take`]), and so is the task it is told.

#[cfg(test)]
mod tests;

use super::running::{self, Begun, Claim, Claimed, Taken};
use super::store::calls::{self as rows, NewCall, WaitingRun};
use super::store::runs::{self, NewRun, Source as By, Status};
use super::store::{self, chats, Routine};
use super::{limits, openings, switches, told};
use crate::agent::events;
use crate::agent::inbox::{self, After};
use crate::agent::tools::account::bot_reads_account;
use crate::agent::unattended::line::{Job, Key, Slot, Work, MAX_WAIT};
use crate::agent::unattended::{Source, TurnEnd};
use crate::db::sqlite::write_transaction;
use crate::error::Result;
use crate::state::AppState;
use async_trait::async_trait;
use chrono::{DateTime, Duration, Utc};
use rusqlite::Connection;
use std::sync::Arc;

/// Events and calls one automation takes on in an hour.
pub const RUNS_PER_HOUR: i64 = 30;
/// Past the line's own wait, which is counted from when it was first seen.
const GRACE: Duration = Duration::minutes(1);

const LIMITED: &str = "Skipped: more than 30 calls and events in an hour.";
const PAUSED: &str = "Skipped: the automation was paused before this run started.";
const SWITCHED_OFF: &str =
    "Skipped: its bot's automations, or Pause all, were switched off before it started.";
const TOO_LATE: &str =
    "Skipped: OpenAlgo was closed, or you were signed out, for more than 10 minutes after it came.";

const SOURCE: &str = "routine_call";

/// Names a called run's place in the line.
pub fn key(run: i64) -> Key {
    Key {
        source: SOURCE,
        row: run,
    }
}

/// What became of an event or a call.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Admitted {
    /// It has a run, which waits for its turn.
    Accepted(i64),
    /// It came before, and has this run.
    Repeated(i64),
    /// It does not run, and why. `limited`: for how many there were.
    Skipped { why: String, limited: bool },
}

/// Record an event or a call for an automation that is on, in the
/// transaction that read it.
pub fn admit(
    tx: &Connection,
    routine: &Routine,
    call: NewCall<'_>,
    now: DateTime<Utc>,
) -> Result<(Admitted, After)> {
    if let Some(run) = rows::delivered(tx, routine.id, call.delivery, now)? {
        return Ok((Admitted::Repeated(run), After::default()));
    }
    let limit = routine.fields.ai_runs_per_day;
    let an_hour_ago = now - Duration::hours(1);
    let (why, limited) = if rows::taken_on_since(tx, routine.id, an_hour_ago)? >= RUNS_PER_HOUR {
        (LIMITED.to_string(), true)
    } else if limits::used_today(tx, routine.id, now)? >= limit {
        (limits::reason(limit), true)
    } else if runs::is_running(tx, routine.id)? {
        (running::BUSY.to_string(), false)
    } else {
        let run = rows::wait(tx, routine, call, now)?;
        return Ok((Admitted::Accepted(run), After::default()));
    };
    let skipped = NewRun {
        routine: routine.id,
        user: &routine.owner.user,
        scheduled_for: now,
        source: call.source,
        status: Status::Skipped,
        outcome: Some(&why),
    };
    runs::skip(tx, &skipped, now)?;
    let told = told_of(tx, routine, &why, now)?;
    Ok((Admitted::Skipped { why, limited }, told))
}

/// The trader is told of the daily limit once a day, of code they have not
/// approved until it runs, and of nothing else.
fn told_of(tx: &Connection, routine: &Routine, why: &str, now: DateTime<Utc>) -> Result<After> {
    if why == limits::reason(routine.fields.ai_runs_per_day) {
        return limits::tell_once(tx, routine, now);
    }
    if why == running::UNREAD {
        return told::code_is_unread(tx, routine, now);
    }
    Ok(After::default())
}

/// The runs that wait for their turn.
pub struct Called;

#[async_trait]
impl Source for Called {
    fn name(&self) -> &'static str {
        SOURCE
    }

    async fn due(&self, app: &Arc<AppState>, user: &str, now: DateTime<Utc>) -> Result<Vec<Work>> {
        let user = user.to_string();
        let found = app.blocking(move |ctx| find(&*ctx.sqlite.conn()?, &user, now));
        let (work, passed) = found.await?;
        if let Some(told) = passed {
            events::routines_changed(app);
            inbox::tell(app, told);
        }
        Ok(work)
    }

    /// How a run ended is [`running::Scheduled`]'s to keep, whatever started
    /// it.
    async fn ended(&self, _app: &Arc<AppState>, _end: &TurnEnd) {}
}

/// Why a run that waits will not have its turn, by its automation as it is
/// now; none for one that may.
fn over(
    conn: &Connection,
    routine: &Routine,
    run: &WaitingRun,
    now: DateTime<Utc>,
) -> Result<Option<String>> {
    let longest = Duration::from_std(MAX_WAIT).unwrap_or_default() + GRACE;
    let limit = routine.fields.ai_runs_per_day;
    Ok(
        if !routine.fields.enabled || !running::still_due(routine, run.at) {
            Some(PAUSED.into())
        } else if !switches::may_run(conn, routine.owner.bot)? {
            Some(SWITCHED_OFF.into())
        } else if now - run.at > longest {
            Some(TOO_LATE.into())
        } else if !routine.script_is_approved() {
            Some(running::UNREAD.into())
        } else if limits::used_today(conn, routine.id, now)? >= limit {
            Some(limits::reason(limit))
        } else {
            None
        },
    )
}

/// The waiting runs as work for the line, and what is left to tell when one
/// was passed by.
fn find(conn: &Connection, user: &str, now: DateTime<Utc>) -> Result<(Vec<Work>, Option<After>)> {
    let (mut work, mut passed) = (Vec::new(), None::<After>);
    for run in rows::waiting(conn, user, 0)? {
        let tx = write_transaction(conn)?;
        let Some(routine) = store::get(&tx, run.routine, user)? else {
            continue;
        };
        if let Some(why) = over(&tx, &routine, &run, now)? {
            if pass_by(&tx, run.id, &why, now)? {
                let told = told_of(&tx, &routine, &why, now)?;
                passed = Some(passed.unwrap_or_default().and(told));
            }
            tx.commit()?;
            continue;
        }
        work.push(Work {
            key: key(run.id),
            lane: routine.fields.kind().lane(),
            due: run.at,
            held: runs::is_running_beside(&tx, run.routine, run.id)?,
            newer_due_replaces: false,
            job: Arc::new(Turn {
                run: run.id,
                user: user.to_string(),
            }),
        });
    }
    Ok((work, passed))
}

/// A run that waits will not have its turn, and why.
pub(super) fn pass_by(tx: &Connection, run: i64, why: &str, now: DateTime<Utc>) -> Result<bool> {
    let passed = rows::pass_by(tx, run, why, now)?;
    rows::forget_said(tx, run)?;
    Ok(passed)
}

/// Give a waiting run its turn, in the caller's transaction, one that asks the
/// bot with a chat of its own; none when it is not to start, or not yet. A
/// script is told nothing of what came: it reads bars alone.
///
/// SECURITY: an event tells of an order or a position, which is the account's
/// to tell, so a bot whose account tools are off hears only that it happened.
fn take(
    app: &AppState,
    tx: &Connection,
    user: &str,
    run: i64,
    now: DateTime<Utc>,
) -> Result<Option<Claim>> {
    let Some(run) = rows::waiting(tx, user, run)?.pop() else {
        return Ok(None);
    };
    let Some(routine) = store::get(tx, run.routine, user)? else {
        return Ok(None);
    };
    let may = over(tx, &routine, &run, now)?.is_none()
        && !runs::is_running_beside(tx, routine.id, run.id)?;
    if !may || !rows::take(tx, run.id)? {
        return Ok(None);
    }
    let taken = Taken {
        run: run.id,
        routine: routine.id,
        user: user.to_string(),
        source: run.source,
        at: run.at,
    };
    if let Some(look) = Claim::of_a_look(tx, &routine, taken)? {
        return Ok(Some(look));
    }
    let chat = chats::open_for_run(tx, &routine, run.at, now)?;
    runs::answers_in(tx, run.id, chat)?;
    let tells = run.source != By::Event || bot_reads_account(app, tx, routine.owner.bot, user);
    Ok(Some(Claim::Asks(Box::new(Claimed {
        run: run.id,
        chat,
        source: run.source,
        message: match tells {
            true => openings::of_a_call(&routine, &run)?,
            false => openings::of_an_untold_event(&routine, run.at),
        },
        trading: routine.fields.options.trading_enabled,
        alone: None,
        carries_outside: tells,
        keeps: None,
        routine,
    }))))
}

/// One run that waits for its turn.
struct Turn {
    run: i64,
    user: String,
}

#[async_trait]
impl Job for Turn {
    async fn start(&self, app: &Arc<AppState>, slot: Slot) -> bool {
        let (run, user, now) = (self.run, self.user.clone(), app.now());
        let taken = app.blocking(move |ctx| {
            let conn = ctx.sqlite.conn()?;
            let tx = write_transaction(&conn)?;
            let taken = take(ctx, &tx, &user, run, now)?;
            tx.commit()?;
            Ok(taken)
        });
        match taken.await {
            Ok(Some(claimed)) => {
                matches!(claimed.begin(app, slot).await, Begun::Started(_))
            }
            Ok(None) => false,
            Err(e) => {
                tracing::error!("The called run {} could not be started: {}", run, e);
                false
            }
        }
    }

    async fn skip(&self, app: &Arc<AppState>, _due: DateTime<Utc>, why: &str) {
        let (run, why, now) = (self.run, why.to_string(), app.now());
        let passed = app.blocking(move |ctx| pass_by(&*ctx.sqlite.conn()?, run, &why, now));
        match passed.await {
            Ok(_) => events::routines_changed(app),
            Err(e) => tracing::error!("The called run {} was not passed by: {}", run, e),
        }
    }
}

/// Tell the pages and the clock of what was admitted.
pub fn tell(app: &AppState, told: After) {
    events::routines_changed(app);
    inbox::tell(app, told);
    app.agent.unattended().ring();
}
