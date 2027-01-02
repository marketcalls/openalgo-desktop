//! Automations that watch a page (the web's `services/agent/routine_pages.py`
//! and its part of `routine_jobs.py`): each run reads the page first, and the
//! bot is asked only when its words changed, with what changed.
//!
//! - The first read is kept and asks nobody, and so is the first one by
//!   another provider or by this computer, which words the same page in another
//!   way.
//! - A page that cannot be read fails the run, and is never taken for a
//!   change.
//! - What a change was told of is kept once the bot's answer began: one that
//!   could not start is found again.
//!
//! SECURITY: the address is one the trader typed, on the page or in the chat
//! they asked in, read by the rules of `web_fetch`
//! ([`crate::agent::websearch::fetch_url`]): one a model made up could carry
//! something out in its path. What changed is text from outside, in its own
//! block, and so is the chat that holds it from then on.
//!
//! **What was read before is read again.** Reading a page takes a while, so
//! the automation, its page, its switches and its limit are those of the
//! transaction that writes what the read came to ([`Look::settle`]).

pub mod address;
pub mod reading;

#[cfg(test)]
mod tests;

use super::openings;
use super::running::{self, recovered, Claimed, Keeps, Taken, Told};
use super::schedule::Said;
use super::store::{chats, pages as rows, runs, Fields, Routine};
use crate::agent::also_send::deliver::{deliver, Outgoing};
use crate::agent::inbox::After;
use crate::agent::redact::REDACTED;
use crate::agent::tools::websearch::watched::{read_watched, Read, Unread};
use crate::agent::unattended::line::Slot;
use crate::agent::websearch::fetch_url::{self, NOT_GIVEN};
use crate::db::sqlite::write_transaction;
use crate::error::Result;
use crate::state::AppState;
use chrono::{DateTime, Utc};
use reading::{compare, Found, Kept};
use rusqlite::Connection;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashMap;
use std::sync::Arc;

const NO_ADDRESS: &str = "A page watch needs the address of the page.";
const HAS_KEY: &str = "That address holds a key, which you are not shown: the trader makes this one on the Automations page.";
const NOT_TYPED: &str =
    "The trader did not type that address here: ask them for the link to watch.";
const FIRST_READ: &str = "Read the page for the first time. The bot is asked when it changes.";
const OTHER_READER: &str = "The page was read in another way than before, so there was nothing to compare it with. The bot is asked when it changes.";
const SAME: &str = "The page has not changed.";

/// What an automation looks at before it asks its bot, as the web stores it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "lowercase")]
pub enum Check {
    /// A page, which has to have changed.
    Url { url: String },
    /// The script of the automation, one of whose alerts has to have fired
    /// ([`super::script`]).
    Code,
}

impl Check {
    /// A check as it was asked for. `typed`: what the trader typed in the
    /// chat where a bot asks; none on the page, where they typed the address
    /// itself.
    pub fn checked(raw: &Value, typed: Option<&str>) -> Said<Check> {
        if raw["type"] == "code" {
            return Ok(Check::Code);
        }
        let asked = raw["url"].as_str().unwrap_or_default().trim();
        if asked.is_empty() {
            return Err(NO_ADDRESS.into());
        }
        // What a bot reads of the trader's words has its keys taken out, and an
        // address without its key is another page.
        if typed.is_some() && asked.contains(REDACTED) {
            return Err(HAS_KEY.into());
        }
        let as_typed = |typed: &str| fetch_url::check(asked, typed, &HashMap::new(), &[]);
        if let fetch_url::Check::Refused(why) = as_typed(asked) {
            let why = match why.as_str() {
                NOT_GIVEN => "That is not the address of a page.",
                why => why,
            };
            return Err(format!("That page cannot be watched. {}", why));
        }
        match as_typed(typed.unwrap_or(asked)) {
            fetch_url::Check::Refused(_) => Err(NOT_TYPED.into()),
            fetch_url::Check::Allowed { url, .. } => Ok(Check::Url {
                url: in_its_scheme(asked, url),
            }),
        }
    }
}

/// An address the boundary let through begins with `https://` however it was
/// typed; a page on `http://` may have no other.
fn in_its_scheme(asked: &str, url: String) -> String {
    let plain = asked
        .get(..7)
        .is_some_and(|scheme| scheme.eq_ignore_ascii_case("http://"));
    match url.strip_prefix("https://").filter(|_| plain) {
        Some(rest) => format!("http://{}", rest),
        None => url,
    }
}

/// A run that reads its page before anything else.
#[derive(Debug, Clone)]
pub struct Look {
    pub(super) of: Taken,
    pub(super) url: String,
}

/// What a look came to.
pub(super) enum Next {
    /// The bot is asked.
    Asks(Box<Claimed>),
    /// It is over, with this left to tell.
    Over(After),
    /// It is over, and has a report for the channels it is also sent to.
    Told {
        inbox: After,
        report: Option<Box<Outgoing>>,
    },
}

/// Go on with what a run that looked first came to, in the place it held.
pub(super) async fn goes_on(app: &Arc<AppState>, run: i64, next: Result<Next>, slot: Slot) {
    match next {
        Ok(Next::Asks(claimed)) => {
            running::start(app, *claimed, slot).await;
        }
        Ok(Next::Over(inbox)) => Told { rows: true, inbox }.tell(app),
        Ok(Next::Told { inbox, report }) => {
            Told { rows: true, inbox }.tell(app);
            if let Some(report) = report {
                deliver(app, *report).await;
            }
        }
        // The next look of the clock finds the run and closes it.
        Err(e) => tracing::error!("What run {} looked at was not kept: {}", run, e),
    }
}

impl Look {
    /// Read the page, and ask the bot in `slot` when it changed. The place is
    /// held meanwhile, so no more pages are read at once than answers may run.
    pub(super) async fn take(self, app: &Arc<AppState>, slot: Slot) {
        let read = read_watched(app, &self.url).await;
        let run = self.of.run;
        let settled = app.blocking(move |ctx| self.settle(ctx, read, ctx.now()));
        goes_on(app, run, settled.await, slot).await;
    }

    /// Write what the read came to, by the automation as it is now.
    fn settle(
        &self,
        ctx: &AppState,
        read: std::result::Result<Read, Unread>,
        now: DateTime<Utc>,
    ) -> Result<Next> {
        let conn = ctx.sqlite.conn()?;
        let tx = write_transaction(&conn)?;
        let url = &self.url;
        let here = Some(Check::Url { url: url.clone() });
        let same_page = |fields: &Fields| fields.check == here;
        let Some(routine) = self.of.still(ctx, &tx, same_page, now)? else {
            tx.commit()?;
            return Ok(Next::Over(After::default()));
        };
        let next = match read {
            Ok(read) => self.found(&tx, routine, Kept::of(&read, url, now), now)?,
            Err(why) => {
                tracing::warn!(
                    "The page of automation {} was not read: {:?}",
                    routine.id,
                    why
                );
                let why = format!("The page could not be read: {}", why.said());
                let told = running::fail(&tx, self.of.run, &routine, self.of.source, &why, now)?;
                Next::Over(told)
            }
        };
        tx.commit()?;
        Ok(next)
    }

    fn found(
        &self,
        tx: &Connection,
        routine: Routine,
        page: Kept,
        now: DateTime<Utc>,
    ) -> Result<Next> {
        let (url, before) = (&self.url, rows::kept(tx, routine.id)?);
        let Taken {
            run, source, at, ..
        } = self.of;
        let outcome = match compare(before.as_ref(), &page) {
            Found::First => FIRST_READ,
            Found::OtherReader => OTHER_READER,
            Found::Same => SAME,
            Found::Changed(lines) => {
                let read_before = before.map_or(now, |before| before.at);
                let chat = chats::open_for_run(tx, &routine, at, now)?;
                runs::answers_in(tx, run, chat)?;
                rows::asks_the_bot(tx, run)?;
                return Ok(Next::Asks(Box::new(Claimed {
                    run,
                    chat,
                    source,
                    message: openings::of_a_change(
                        &routine,
                        (at, now),
                        (url, read_before),
                        &lines,
                    )?,
                    trading: routine.fields.options.trading_enabled,
                    alone: None,
                    carries_outside: true,
                    keeps: Some(Keeps::Page(url.clone(), page)),
                    routine,
                })));
            }
        };
        rows::keep(tx, routine.id, url, &page)?;
        rows::was_quiet(tx, run, outcome, now)?;
        recovered(tx, &routine, source, now).map(Next::Over)
    }
}
