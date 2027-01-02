//! Reading one page for an automation that watches it. It goes the way of
//! `web_fetch`: the same providers and keys, this computer where no provider
//! has one (the web reads every watched page so), the same refusal of an
//! address, where a page ended up included, and the same count of the day.
//! What differs:
//!
//! - The page is read as it is now ([`Age::Now`]): a copy a provider kept
//!   would hide what changed on it.
//! - One of them reads it, and the answer says which: another words the same
//!   page in another way, which would look like a change.
//! - What went wrong is said to the trader, in a sentence of OpenAlgo's own
//!   ([`Unread`]).

use super::fetch::{read_by, readers};
use super::mark_used;
use super::run_state::bounded_text;
use crate::agent::websearch::fetch_url::{self, redirect_refusal, Check};
use crate::agent::websearch::providers::{self, Age, Failure};
use crate::agent::websearch::settings::{self, Config};
use crate::agent::websearch::{label, today, DIRECT, FETCH_PROVIDERS};
use crate::state::AppState;
use std::collections::HashMap;
use std::sync::Arc;

const NO_READER: &str = "Reading a page needs an Exa, Firecrawl or TinyFish key, or reading pages from this computer switched on: both are under Web search in the agent settings.";

/// A page as it was read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Read {
    /// Who read it.
    pub provider: &'static str,
    pub text: String,
}

/// Why a page was not read.
///
/// SECURITY: each has its own sentence, with nothing in it that a provider or
/// a page wrote, which may quote the address with its key: how a run ended is
/// kept, and goes to the Inbox and the channels. Printed as it is, it is the
/// kind alone, for the log.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Unread {
    /// The address is refused, as one in a chat would be.
    Address,
    NoSettings,
    NoReader,
    /// The day's web calls are used: so many.
    DayUsed(i64),
    /// This provider, or this computer, did not read it.
    By(&'static str, Failure),
}

impl Unread {
    /// What the trader is told.
    pub fn said(&self) -> String {
        match self {
            Unread::Address => {
                "OpenAlgo does not read that address: it is a private or local one, or not that of a page.".into()
            }
            Unread::NoSettings => "The web search settings could not be read.".into(),
            Unread::NoReader => NO_READER.into(),
            Unread::DayUsed(calls) => format!(
                "Today's {} web calls are used. You can raise the limit under Web search in the agent settings.",
                calls
            ),
            Unread::By(_, Failure::Elsewhere) => {
                "It leads to a private or local address, which OpenAlgo does not read.".into()
            }
            Unread::By(_, Failure::TooLarge) => "It is too large to read.".into(),
            Unread::By(DIRECT, failure) => from_here(*failure).into(),
            Unread::By(provider, failure) => by(label(provider), *failure),
        }
    }
}

fn by(provider: &str, failure: Failure) -> String {
    match failure {
        Failure::NoAnswer => format!("No answer came from {}.", provider),
        Failure::Refused => format!(
            "{} refused to read it. Check its key under Web search in the agent settings.",
            provider
        ),
        Failure::UsedUp => format!(
            "The {} account is out of credits, or was asked too often.",
            provider
        ),
        Failure::TooLarge | Failure::Elsewhere | Failure::NotReadable => {
            format!("{} found nothing there that it can read.", provider)
        }
    }
}

/// What a page that this computer asked for came to.
fn from_here(failure: Failure) -> &'static str {
    match failure {
        Failure::NoAnswer => "The page did not answer.",
        Failure::Refused => "The site has no such page, or does not show it to OpenAlgo.",
        Failure::UsedUp => "The site was asked too often.",
        Failure::TooLarge | Failure::Elsewhere | Failure::NotReadable => {
            "Nothing there can be read as text from this computer. An Exa, Firecrawl or TinyFish key under Web search in the agent settings reads more pages."
        }
    }
}

/// Why no page can be read, whatever its address: no provider that reads one
/// has a key, and the trader switched reading from this computer off. None
/// when one of them reads.
pub fn no_reader(app: &AppState) -> Option<&'static str> {
    let here = app.sqlite.conn().map(|conn| Config::read(&conn));
    if here.is_ok_and(|config| config.fetch_direct) {
        return None;
    }
    FETCH_PROVIDERS
        .iter()
        .all(|provider| settings::stored_key(app, provider).is_none())
        .then_some(NO_READER)
}

/// Read a page the trader gave the address of; or why not.
pub async fn read_watched(app: &Arc<AppState>, url: &str) -> Result<Read, Unread> {
    // What was refused when it was stored is refused when it is read.
    if let Check::Refused(_) = fetch_url::check(url, url, &HashMap::new(), &[]) {
        return Err(Unread::Address);
    }
    let day = today(app.now());
    let of_day = day.clone();
    let read = app.blocking(move |ctx| {
        let conn = ctx.sqlite.conn()?;
        Ok((Config::read(&conn), settings::usage(&conn, &of_day)))
    });
    let (config, used) = read.await.map_err(|e| {
        tracing::error!("A watched page was not read: {}", e);
        Unread::NoSettings
    })?;
    let readers = readers(app, &config).await;
    let reader = readers.first().ok_or(Unread::NoReader)?;
    if used >= config.daily_cap {
        return Err(Unread::DayUsed(config.daily_cap));
    }
    let page = read_by(&providers::net(), reader, url, Age::Now).await;
    let provider = page.provider;
    mark_used(app, &page).await;
    if !page.ok {
        return Err(Unread::By(provider, page.failure));
    }
    if redirect_refusal(&page.final_url).is_some() {
        return Err(Unread::By(provider, Failure::Elsewhere));
    }
    let counted = app.blocking(move |ctx| settings::count_one(&*ctx.sqlite.conn()?, &day));
    if let Err(e) = counted.await {
        tracing::error!("Could not count a web call against today's cap: {}", e);
    }
    Ok(Read {
        provider,
        text: bounded_text(&page.text),
    })
}
