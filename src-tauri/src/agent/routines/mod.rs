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
//!   [`script`]: one made of code, which asks no bot, or only when it says so.
//! - [`checks`], [`changes`], [`service`]: making and changing one.
//!   [`ahead`], [`seen`]: what the page shows.
//! - [`store`]: the tables. [`told`]: the lines in the Inbox.
//!
//! **An automation approves nothing, but for one switch.** A run is an answer
//! OpenAlgo starts itself ([`crate::agent::unattended`]): with the same guard,
//! kill switch, limits and trading switch as any other, and each order in it
//! waits for the trader, whatever level their bot has. "May offer orders"
//! decides only whether the run has the order tools at all. The switch that
//! lets a scheduled run place orders with nobody asked is [`alone`]'s, off
//! unless the trader turned it on for that one automation.

pub mod ahead;
pub mod alone;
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
pub mod script;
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

/// Whether what an answer was `started_for` is an automation that has been
/// deleted since: nothing it asks for is given any more.
///
/// Its run's row says so. A row goes with its automation, and otherwise only
/// once its run has ended; its id is never given again.
pub fn is_deleted(conn: &Connection, started_for: Option<StartedFor>) -> Result<bool> {
    match started_for {
        Some(run) if run.origin == TurnOrigin::Routine => Ok(!store::runs::exists(conn, run.row)?),
        _ => Ok(false),
    }
}
