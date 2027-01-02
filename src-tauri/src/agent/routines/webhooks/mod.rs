//! The address of an automation that a service calls, as TradingView and
//! Chartink do with their alerts (the web's `routine_triggers.py` and
//! `routine_calls.handle_webhook`).
//!
//! SECURITY: this is a door to the public, so:
//!
//! - **The address is the credential.** It is random, shown once, and only
//!   its digest is kept ([`address`]). Replacing it ends the one before at
//!   once, with the runs that one started and that still wait.
//! - **It says nothing of what it does not open.** An address that is not
//!   one, was replaced or deleted, whose automation is paused, whose bot may
//!   not run any, or that is called while nobody is signed in: each is
//!   [`Answered::Unknown`], and the route counts it as a wrong address (the
//!   web tells a paused one apart).
//! - **What is sent is text from outside**, cut, without keys ([`payload`]),
//!   in a block of its own. What the run does is the trader's task, and
//!   each of its orders waits for them.
//! - A call only records a run that waits ([`super::calls`]), which runs
//!   once, and no more than its limits let it.

pub mod address;
pub mod payload;
#[cfg(test)]
mod tests;

use super::calls::{self, Admitted};
use super::store::calls::{self as rows, Delivery, NewCall, Said};
use super::store::runs::Source;
use super::store::{self, Routine};
use super::switches;
use crate::agent::inbox::After;
use crate::db::sqlite::write_transaction;
use crate::error::Result;
use crate::session::of_the_app;
use crate::state::AppState;
use chrono::{DateTime, Utc};
use rusqlite::Connection;
use sha2::{Digest, Sha256};
use std::sync::Arc;

/// Where the addresses are; the token follows.
pub const PATH: &str = "/agent/webhook/";

pub const UNKNOWN: &str = "Unknown or replaced webhook address";
const REPLACED: &str = "Skipped: its address was replaced before this run started.";

/// The headers a sender names its delivery in, so that it is known when it
/// comes again.
pub const DELIVERY_HEADERS: [&str; 4] = [
    "Idempotency-Key",
    "X-Webhook-Id",
    "Webhook-Id",
    "X-GitHub-Delivery",
];

/// One call, as the route read it.
#[derive(Debug, Clone, Default)]
pub struct Call {
    pub body: Vec<u8>,
    pub content_type: String,
    /// What the sender calls this delivery.
    pub delivery: Option<String>,
}

/// What a call came to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Answered {
    /// The address opens nothing, whatever the reason.
    Unknown,
    /// Why what it sent cannot be read.
    Unreadable(String),
    Taken(Admitted),
}

/// The automation an address opens now.
fn opened(ctx: &AppState, conn: &Connection, token: &str) -> Result<Option<Routine>> {
    if !address::is_token(token) {
        return Ok(None);
    }
    let Some((_, user)) = of_the_app(ctx) else {
        return Ok(None);
    };
    let found = store::address::opens(conn, &address::digest(token))?;
    let Some((id, _)) = found.filter(|(_, owner)| *owner == user) else {
        return Ok(None);
    };
    let routine = store::get(conn, id, &user)?;
    Ok(match routine.filter(|routine| routine.fields.enabled) {
        Some(routine) if switches::may_run(conn, routine.owner.bot)? => Some(routine),
        _ => None,
    })
}

/// The number of the automation an address opens now: what the route asks
/// before it reads what was sent.
pub async fn find(app: &Arc<AppState>, token: &str) -> Result<Option<i64>> {
    let token = token.to_string();
    let found = app.blocking(move |ctx| opened(ctx, &*ctx.sqlite.conn()?, &token));
    Ok(found.await?.map(|routine| routine.id))
}

fn short_digest(bytes: &[u8]) -> String {
    hex::encode(&Sha256::digest(bytes)[..20])
}

fn delivery_of(call: &Call) -> Delivery {
    let named = call.delivery.as_deref().map(str::trim).unwrap_or_default();
    match named {
        "" => Delivery::Unnamed(format!("body:{}", short_digest(&call.body))),
        named => Delivery::Named(format!("id:{}", short_digest(named.as_bytes()))),
    }
}

/// Take one call in. The address is looked at again in the transaction that
/// records it: it may have been replaced, paused or signed out of since the
/// route asked.
pub async fn receive(app: &Arc<AppState>, token: &str, call: Call) -> Result<Answered> {
    let (token, now) = (token.to_string(), app.now());
    let taken = app.blocking(move |ctx| {
        let text = match payload::read(&call.body, &call.content_type) {
            Ok(text) => text,
            Err(why) => return Ok((Answered::Unreadable(why), None)),
        };
        let conn = ctx.sqlite.conn()?;
        let tx = write_transaction(&conn)?;
        let Some(routine) = opened(ctx, &tx, &token)? else {
            return Ok((Answered::Unknown, None));
        };
        let call = NewCall {
            source: Source::Webhook,
            delivery: &delivery_of(&call),
            said: &Said {
                happened: String::new(),
                text,
            },
        };
        let (admitted, told) = calls::admit(&tx, &routine, call, now)?;
        tx.commit()?;
        Ok((Answered::Taken(admitted), Some(told)))
    });
    let (answered, told): (Answered, Option<After>) = taken.await?;
    if let Some(told) = told {
        calls::tell(app, told);
    }
    Ok(answered)
}

/// Give an automation that a call starts an address, in the caller's
/// transaction; the token, which is kept nowhere. What the address before it
/// started and still waits does not run.
pub fn give(tx: &Connection, routine: &mut Routine, now: DateTime<Utc>) -> Result<String> {
    let token = address::new_token();
    store::address::set(tx, routine.id, &address::digest(&token))?;
    routine.has_address = true;
    end_waiting(tx, routine.id, &routine.owner.user, now)?;
    Ok(token)
}

/// The account is reset, in the caller's transaction: no address given under
/// it opens an automation again, and what one started and still waits does
/// not run. Each needs a new address.
pub fn forget_all(tx: &Connection, now: DateTime<Utc>) -> Result<()> {
    for (routine, user) in store::address::take_all(tx)? {
        end_waiting(tx, routine, &user, now)?;
    }
    Ok(())
}

fn end_waiting(tx: &Connection, routine: i64, user: &str, now: DateTime<Utc>) -> Result<()> {
    for run in rows::waiting(tx, user, 0)? {
        if run.routine == routine {
            calls::pass_by(tx, run.id, REPLACED, now)?;
        }
    }
    Ok(())
}
