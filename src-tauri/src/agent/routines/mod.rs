//! Automations: a bot does a task each time its time comes, each run in a
//! chat of its own (the web's `services/agent/routines.py` and what is
//! around it). The tables call one a routine, as the web's do; the trader
//! reads "automation".
//!
//! - [`schedule`]: when one is due. [`running`]: the clock's source, and a
//!   run from its claim to its end. [`limits`], [`switches`]: what holds one
//!   back. [`openings`]: what the bot is told. [`reports`]: what the trader
//!   is told.
//! - [`triggers`]: what starts one besides a time. [`happenings`]: what
//!   happens to the trader's orders, and whose an order is. [`webhooks`]:
//!   the addresses a service calls. [`calls`]: the runs such a thing starts.
//!   [`pages`]: a page that is read first, the bot asked only when it changed.
//! - [`checks`], [`changes`], [`service`]: making and changing one.
//!   [`ahead`], [`seen`]: what the page shows.
//! - [`store`]: the tables. [`told`]: the lines in the Inbox.
//!
//! **An automation approves nothing.** A run is an answer OpenAlgo starts
//! itself ([`crate::agent::unattended`]): with the same guard, kill switch,
//! limits and trading switch as any other, and each order in it waits for
//! the trader, whatever level their bot has. "May offer orders" decides only
//! whether the run has the order tools at all.

pub mod ahead;
pub mod at_close;
pub mod by_bot;
pub mod calls;
pub mod changes;
pub mod checks;
pub mod happenings;
pub mod limits;
pub mod openings;
pub mod pages;
pub mod reports;
pub mod running;
pub mod schedule;
pub mod seen;
pub mod service;
pub mod store;
pub mod switches;
#[cfg(test)]
mod tests;
pub mod told;
pub mod triggers;
pub mod webhooks;

use crate::agent::bots::store::Owner;
use crate::agent::run::PausedState;
use crate::agent::unattended::{StartedFor, TurnOrigin};
use crate::error::Result;
use chrono::{DateTime, Utc};
use rusqlite::Connection;

/// A bot is deleted: its automations go with it, and what waited about them.
pub fn bot_deleted(tx: &Connection, owner: &Owner, now: DateTime<Utc>) -> Result<()> {
    for routine in store::of_bot_ids(tx, owner)? {
        told::deleted(tx, routine, now)?;
        store::delete(tx, routine, &owner.user)?;
    }
    Ok(())
}

/// Why what a run of an automation asked for is given no more.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Withheld {
    Deleted,
    /// The trader paused it: by its own switch, its bot's, or Pause all.
    Paused,
    /// It is on, and may offer no orders now: an order of it is withheld.
    NoOrders,
}

impl Withheld {
    /// What the trader is told.
    pub fn words(self) -> &'static str {
        match self {
            Withheld::Deleted => "The automation that asked this was deleted, so nothing was done.",
            Withheld::Paused => "The automation that asked this was paused, so nothing was done.",
            Withheld::NoOrders => {
                "The automation that asked this may not offer orders any more, so nothing was done."
            }
        }
    }
}

/// The row of the run an answer was `started_for`; none when no automation
/// started it.
fn run_of(started_for: Option<StartedFor>) -> Option<i64> {
    let run = started_for.filter(|by| by.origin == TurnOrigin::Routine)?;
    Some(run.row)
}

/// Whether what an answer was `started_for` is an automation that has been
/// deleted since: nothing it asks for is given any more.
pub fn is_deleted(conn: &Connection, started_for: Option<StartedFor>) -> Result<bool> {
    match run_of(started_for) {
        Some(run) => Ok(store::of_run(conn, run)?.is_none()),
        None => Ok(false),
    }
}

/// Why what a run asked for, and waits for, is given no more; none while it
/// is, and for what no automation started.
///
/// The web still places the order of an automation that was paused, or may
/// offer no orders, since it asked.
pub fn withheld(
    conn: &Connection,
    asked: &PausedState,
    now: DateTime<Utc>,
) -> Result<Option<Withheld>> {
    let Some(run) = run_of(asked.started_for) else {
        return Ok(None);
    };
    let Some(routine) = store::of_run(conn, run)? else {
        return Ok(Some(Withheld::Deleted));
    };
    if routine.was_turned_off(now) || switches::is_paused(conn, routine.owner.bot)? {
        return Ok(Some(Withheld::Paused));
    }
    let may_offer = routine.fields.options.trading_enabled;
    Ok((!may_offer && asked.asks_for_an_order()).then_some(Withheld::NoOrders))
}
