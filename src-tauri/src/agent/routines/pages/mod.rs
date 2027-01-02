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

use super::checks::NO_CODE;
use super::openings;
use super::running::{self, may_start, recovered, Claimed, Told};
use super::schedule::Said;
use super::store::runs::{self, Source, Status};
use super::store::{self, chats, pages as rows};
use crate::agent::inbox::After;
use crate::agent::redact::REDACTED;
use crate::agent::tools::websearch::watched::{read_watched, Read, Unread};
use crate::agent::unattended::line::Slot;
use crate::agent::websearch::fetch_url::{self, NOT_GIVEN};
use crate::db::sqlite::write_transaction;
use crate::error::Result;
use crate::session::of_the_app;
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
}

impl Check {
    /// A check as it was asked for. `typed`: what the trader typed in the
    /// chat where a bot asks; none on the page, where they typed the address
    /// itself.
    pub fn checked(raw: &Value, typed: Option<&str>) -> Said<Check> {
        if raw["type"] == "code" {
            return Err(NO_CODE.into());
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

/// A run that reads its page before anything else. It has its row, and no
/// chat yet.
#[derive(Debug, Clone)]
pub struct Look {
    pub(super) run: i64,
    pub(super) routine: i64,
    pub(super) user: String,
    pub(super) source: Source,
    /// The time it is for.
    pub(super) at: DateTime<Utc>,
    pub(super) check: Check,
}

/// What a read came to.
enum Next {
    /// The bot is asked.
    Asks(Box<Claimed>),
    /// It is over, with this left to tell.
    Over(After),
}

impl Look {
    /// Read the page, and ask the bot in `slot` when it changed. The place is
    /// held meanwhile, so no more pages are read at once than answers may run.
    pub(super) async fn take(self, app: &Arc<AppState>, slot: Slot) {
        let Check::Url { url } = &self.check;
        let read = read_watched(app, url).await;
        let run = self.run;
        let settled = app.blocking(move |ctx| self.settle(ctx, read, ctx.now()));
        match settled.await {
            Ok(Next::Asks(claimed)) => {
                running::start(app, *claimed, slot).await;
            }
            Ok(Next::Over(inbox)) => Told { rows: true, inbox }.tell(app),
            // The next look of the clock finds the run and closes it.
            Err(e) => tracing::error!("What run {} read was not kept: {}", run, e),
        }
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
        let open = runs::get(&tx, self.run)?;
        if open.is_none_or(|run| run.status != Status::Starting.as_str()) {
            return Ok(Next::Over(After::default()));
        }
        let Some(routine) = store::get(&tx, self.routine, &self.user)? else {
            return Ok(Next::Over(After::default()));
        };
        let here = of_the_app(ctx).is_some_and(|(_, user)| user == self.user);
        let same_page = routine.fields.check.as_ref() == Some(&self.check);
        if !here || !same_page || !may_start(&tx, &routine, self.source, self.at, now)? {
            runs::give_back(&tx, self.run)?;
            tx.commit()?;
            return Ok(Next::Over(After::default()));
        }
        let next = match read {
            Ok(read) => {
                let Check::Url { url } = &self.check;
                self.found(&tx, routine, Kept::of(&read, url, now), now)?
            }
            Err(why) => {
                tracing::warn!(
                    "The page of automation {} was not read: {:?}",
                    routine.id,
                    why
                );
                let why = format!("The page could not be read: {}", why.said());
                let told = running::fail(&tx, self.run, &routine, self.source, &why, now)?;
                Next::Over(told)
            }
        };
        tx.commit()?;
        Ok(next)
    }

    fn found(
        &self,
        tx: &Connection,
        routine: store::Routine,
        page: Kept,
        now: DateTime<Utc>,
    ) -> Result<Next> {
        let (Check::Url { url }, before) = (&self.check, rows::kept(tx, routine.id)?);
        let outcome = match compare(before.as_ref(), &page) {
            Found::First => FIRST_READ,
            Found::OtherReader => OTHER_READER,
            Found::Same => SAME,
            Found::Changed(lines) => {
                let read_before = before.map_or(now, |before| before.at);
                let chat = chats::open_for_run(tx, &routine, self.at, now)?;
                runs::answers_in(tx, self.run, chat)?;
                rows::asks_the_bot(tx, self.run)?;
                return Ok(Next::Asks(Box::new(Claimed {
                    run: self.run,
                    chat,
                    source: self.source,
                    message: openings::of_a_change(
                        &routine,
                        (self.at, now),
                        (url, read_before),
                        &lines,
                    )?,
                    trading: routine.fields.options.trading_enabled,
                    alone: None,
                    carries_outside: true,
                    keeps: Some((url.clone(), page)),
                    routine,
                })));
            }
        };
        rows::keep(tx, routine.id, url, &page)?;
        rows::was_quiet(tx, self.run, outcome, now)?;
        recovered(tx, &routine, self.source, now).map(Next::Over)
    }
}
