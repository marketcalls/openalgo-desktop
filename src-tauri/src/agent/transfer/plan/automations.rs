//! What a bot of a file brings of automations and price watches, beside those
//! the bot it goes into has (the web's `_routines` and `_watches` of
//! `transfer/plan.py`).
//!
//! They come in off whatever the bot they go into may do, so they need no
//! tick: the review names each, with its task, when it runs and the page it
//! looks at, before the trader takes the file.

use crate::agent::bots::store::Owner;
use crate::agent::check_backs::store::Bots;
use crate::agent::conversations::store::{iso, stamp};
use crate::agent::routines::pages::Check;
use crate::agent::routines::store::{self as routines, Fields, Trigger};
use crate::agent::routines::triggers::when;
use crate::agent::transfer::automations::left_out;
use crate::agent::transfer::package::{Automation, Bot, PriceWatch, MAX_ROUTINES};
use crate::agent::watches::store::{self as stored, Target, Watch, PER_CHAT, PER_TRADER};
use crate::error::Result;
use rusqlite::Connection;
use serde_json::{json, Value};
use std::collections::HashSet;

/// What of a bot's automations or watches comes in.
#[derive(Debug)]
pub struct Picked<'p, T> {
    pub added: Vec<&'p T>,
    /// How many are here already.
    pub skipped: usize,
}

impl<T> Default for Picked<'_, T> {
    fn default() -> Self {
        Picked {
            added: Vec::new(),
            skipped: 0,
        }
    }
}

/// How many watches the trader may still set, whichever bot's.
pub fn room_for_watches(conn: &Connection, user: &str) -> Result<usize> {
    let on = stored::on(conn, user, Bots::Every)?.len();
    let most = usize::try_from(PER_TRADER).unwrap_or(0);
    Ok(most.saturating_sub(on))
}

/// The same automation has the same name, task and time. The page it watches
/// is not looked at: a file holds only a part of its address.
fn named(trigger: Trigger, fields: &Fields) -> String {
    let (schedule, event) = (&fields.schedule, &fields.event);
    json!([fields.name, fields.task, trigger.as_str(), schedule, event]).to_string()
}

/// The automations of `source` that `owner`, a bot here, does not have yet;
/// none for a new bot.
pub fn automations<'p>(
    conn: &Connection,
    source: &'p Bot,
    owner: Option<&Owner>,
    said: &mut Vec<String>,
) -> Result<Picked<'p, Automation>> {
    let here = match owner {
        Some(owner) => routines::of_bot(conn, owner)?,
        None => Vec::new(),
    };
    let mut known: HashSet<String> = here.iter().map(|r| named(r.trigger, &r.fields)).collect();
    let mut picked = Picked::default();
    for automation in &source.automations {
        if !known.insert(named(automation.trigger, &automation.fields)) {
            picked.skipped += 1;
        } else if here.len() + picked.added.len() >= MAX_ROUTINES {
            let why = format!("a bot has at most {} automations.", MAX_ROUTINES);
            said.push(left_out(&automation.fields.name, &why));
        } else {
            picked.added.push(automation);
        }
    }
    Ok(picked)
}

fn price_of(watch: &Watch) -> Option<(String, String, bool, u64)> {
    let Target::Price(level) = &watch.target else {
        return None;
    };
    let (symbol, exchange) = (watch.symbol.clone(), watch.exchange.clone());
    Some((symbol, exchange, level.above, level.price.to_bits()))
}

/// The price watches of `source` that `owner` does not have on yet. They all
/// stand in one chat, and `room` is what the trader may still set.
pub fn watches<'p>(
    conn: &Connection,
    source: &'p Bot,
    owner: Option<&Owner>,
    room: &mut usize,
    said: &mut Vec<String>,
) -> Result<Picked<'p, PriceWatch>> {
    let here = match owner {
        Some(owner) => stored::on(conn, &owner.user, Bots::One(owner.bot))?,
        None => Vec::new(),
    };
    let mut known: HashSet<_> = here.iter().filter_map(price_of).collect();
    let in_chat = usize::try_from(PER_CHAT).unwrap_or(0);
    let mut left = in_chat.saturating_sub(here.len()).min(*room);
    let mut picked = Picked::default();
    for watch in &source.watches {
        let level = &watch.level;
        let (symbol, exchange) = (watch.symbol.clone(), watch.exchange.clone());
        if !known.insert((symbol, exchange, level.above, level.price.to_bits())) {
            picked.skipped += 1;
        } else if left == 0 {
            said.push(format!(
                "The watch on {} {} was left out: a chat holds at most {} watches, and you {} in all.",
                watch.symbol,
                level.words(),
                PER_CHAT,
                PER_TRADER
            ));
        } else {
            left -= 1;
            *room -= 1;
            picked.added.push(watch);
        }
    }
    Ok(picked)
}

/// An automation as the review names it.
pub fn automation_json(automation: &Automation) -> Value {
    let fields = &automation.fields;
    let page = match &fields.check {
        Some(Check::Url { url }) => Some(url),
        _ => None,
    };
    let script = fields.script.as_ref();
    json!({
        "name": fields.name,
        "task": fields.task,
        "trigger": automation.trigger.as_str(),
        "when": when(automation.trigger, fields),
        "page": page,
        "kind": fields.kind().as_str(),
        "code": script.map(|script| &script.code),
        "chart": script.map(|script| &script.chart),
        "ai_runs_per_day": fields.ai_runs_per_day,
        "web_search": fields.options.web_search,
        "notes": automation.said,
    })
}

/// A price watch as the review names it.
pub fn watch_json(watch: &PriceWatch) -> Value {
    json!({
        "symbol": watch.symbol,
        "exchange": watch.exchange,
        "when": watch.level.words(),
        "note": watch.note,
        "expires_at": iso(&stamp(watch.expires_at)),
    })
}
