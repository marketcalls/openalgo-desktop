//! Reading one page for an automation that watches it. It goes the way of
//! `web_fetch`: the same providers and keys, the same refusal of an address,
//! where a page ended up included, and the same count of the day. What
//! differs:
//!
//! - The page is read as it is now ([`Age::Now`]): a copy a provider kept
//!   would hide what changed on it.
//! - One provider reads it, and the answer says which: another words the same
//!   page in another way, which would look like a change.
//! - What went wrong is said to the trader, not to a model.

use super::run_state::bounded_text;
use super::{keyed_in_order, mark_used};
use crate::agent::websearch::fetch_url::{self, redirect_refusal, Check};
use crate::agent::websearch::providers::{self, Age};
use crate::agent::websearch::settings::{self, Config};
use crate::agent::websearch::{keyed, today, FETCH_PROVIDERS};
use crate::state::AppState;
use std::collections::HashMap;
use std::sync::Arc;

const NO_KEY: &str = "Reading a page needs an Exa, Firecrawl or TinyFish key: add one under Web search in the agent settings.";
const NOT_READ: &str = "The web search settings could not be read.";

/// A page as it was read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Read {
    /// Who read it.
    pub provider: &'static str,
    pub text: String,
}

/// Why no page can be read, whatever its address: no provider that reads one
/// has a key. None when one has.
pub fn no_reader(app: &AppState) -> Option<&'static str> {
    FETCH_PROVIDERS
        .iter()
        .all(|provider| settings::stored_key(app, provider).is_none())
        .then_some(NO_KEY)
}

/// Read a page the trader gave the address of; or why not.
pub async fn read_watched(app: &Arc<AppState>, url: &str) -> Result<Read, String> {
    // What was refused when it was stored is refused when it is read.
    if let Check::Refused(why) = fetch_url::check(url, url, &HashMap::new(), &[]) {
        return Err(why);
    }
    let day = today(app.now());
    let of_day = day.clone();
    let read = app.blocking(move |ctx| {
        let conn = ctx.sqlite.conn()?;
        Ok((Config::read(&conn), settings::usage(&conn, &of_day)))
    });
    let (config, used) = read.await.map_err(|e| {
        tracing::error!("A watched page was not read: {}", e);
        NOT_READ.to_string()
    })?;
    let readers = keyed_in_order(app, FETCH_PROVIDERS, config.fetch_provider).await;
    let (provider, key) = readers.into_iter().next().ok_or(NO_KEY)?;
    if used >= config.daily_cap {
        return Err(format!(
            "Today's {} web calls are used. You can raise the limit under Web search in the agent settings.",
            config.daily_cap
        ));
    }
    let page = keyed::fetch_with(&providers::net(), provider, url, &key, Age::Now).await;
    mark_used(app, &page).await;
    if !page.ok {
        return Err(page.error);
    }
    if let Some(why) = redirect_refusal(&page.final_url) {
        return Err(format!("It leads to another address. {}", why));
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
