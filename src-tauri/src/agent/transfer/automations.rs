//! The automations and the price watches of a file, read into what an import
//! stores (the web's `transfer/reader.py` and the routines of its
//! `transfer/assistant.py`).
//!
//! An automation is checked by the rules one made here keeps
//! ([`checks::made`]). One that no longer fits (its time passed, its code is
//! the web's Python) is left out with a sentence, and the rest of the file
//! comes in.
//!
//! SECURITY: **whatever the file says, one comes in switched off**
//! ([`switched_off`]). It is offered no orders, has no address it can be
//! called at, reports into its bot's own chat and nowhere else, starts no
//! more AI runs a day than a bot may set, and searches the web with none of
//! its words: the trader typed none of them. A watch comes in paused, with
//! no order tools and no channel. The address of a page is text until the
//! trader, who reads it in the review, turns the automation on. **Its code
//! comes without an approval**, whatever the file says: it runs once the trader
//! has read it on the Automations page ([`crate::agent::routines::script`]).

use super::address::portable;
use super::fields::{items, Fields};
use super::mask::Masker;
use super::package::{Automation, Checked, PriceWatch, MAX_ROUTINES, MAX_WATCHES};
use crate::agent::also_send::SendTo;
use crate::agent::check_backs::times::checked_note;
use crate::agent::routines::checks::{self, Asked};
use crate::agent::routines::limits;
use crate::agent::routines::schedule::Said;
use crate::agent::routines::store::{Fields as Stored, Options, ReportPlace, ReportTo};
use crate::agent::routines::triggers::is_symbol;
use crate::agent::watches::level::{longest, Level};
use chrono::{DateTime, Utc};
use serde_json::{json, Map, Value};

/// The longest texts that are read; each has a stricter rule after that.
const NAME_CHARS: usize = 200;
const TASK_CHARS: usize = 20_000;
const CODE_CHARS: usize = 100_000;
const ADDRESS_CHARS: usize = 4_096;
const SYMBOL_CHARS: usize = 60;
const EXCHANGE_CHARS: usize = 20;

const NEEDS_ITS_PAGE: &str =
    "The address of the page it watches came without what follows its host: give it the whole one before you turn it on.";
/// The web's code is Python; a script of the desktop's has its chart with it.
const IS_PYTHON: &str =
    "its code is Python, which OpenAlgo Desktop cannot run. Make a new one with code in OpenScript.";
const READ_IT: &str =
    "It runs code. Read the code on the Automations page and approve it there: until then it does not run.";
const PLACES_ALONE: &str =
    "In the file it may place orders by itself. That never comes with a file, and this one offers you none: only you turn either on, on the Automations page.";
/// What a watch tells its bot where the file does not say.
const NO_NOTE: &str = "Check it.";

/// What could not come, in the trader's words.
pub fn left_out(name: &str, why: &str) -> String {
    let name = match name.trim() {
        "" => "without a name",
        name => name,
    };
    format!("The automation \"{}\" was left out: {}", name, why)
}

/// An automation from what a request of the page's would set, with all of it
/// off that could act or send.
pub fn switched_off(values: Map<String, Value>, now: DateTime<Utc>) -> Said<Automation> {
    let asked = Asked {
        values,
        words: None,
        to: None,
        read: None,
        page: None,
    };
    let (trigger, fields) = checks::made(&asked, now)?;
    let mut said = Vec::new();
    if fields.ai_runs_per_day > limits::USUAL {
        said.push(format!(
            "It had up to {} AI runs a day there and has {} here, until you set more.",
            fields.ai_runs_per_day,
            limits::USUAL
        ));
    }
    if fields.script.is_some() {
        said.push(READ_IT.into());
    }
    Ok(Automation {
        trigger,
        fields: Stored {
            search_words: String::new(),
            enabled: false,
            options: Options {
                web_search: fields.options.web_search,
                trading_enabled: false,
                may_trade: false,
                report_to: ReportTo::Named(ReportPlace::Main),
                to: SendTo::default(),
            },
            ai_runs_per_day: fields.ai_runs_per_day.min(limits::USUAL),
            ..fields
        },
        said,
    })
}

/// A bot's automations. Those that cannot come are named in `out`.
pub fn automations(
    raw: &Value,
    (at, masker): (&str, &Masker),
    now: DateTime<Utc>,
    out: &mut Vec<String>,
) -> Checked<Vec<Automation>> {
    let mut found = Vec::new();
    for (at, value) in items(Some(raw), &format!("{} automations", at), MAX_ROUTINES)? {
        let fields = Fields::of(value, at.as_str(), masker)?;
        let name = fields.text("name", "name", NAME_CHARS)?;
        match automation(&fields, &at, &name, now)? {
            Ok(automation) => found.push(automation),
            Err(why) => out.push(left_out(&name, &why)),
        }
    }
    Ok(found)
}

fn automation(
    fields: &Fields<'_>,
    at: &str,
    name: &str,
    now: DateTime<Utc>,
) -> Checked<Said<Automation>> {
    let mut values = Map::new();
    values.insert("name".into(), name.into());
    let task = fields.text("task", "task", TASK_CHARS)?;
    values.insert("task".into(), task.into());
    if let Some(code) = fields.optional("code", "code", CODE_CHARS)? {
        if fields.get("chart").is_none() {
            return Ok(Err(IS_PYTHON.into()));
        }
        values.insert("code".into(), code.into());
    }
    for field in [
        "trigger",
        "kind",
        "ai_runs_per_day",
        "schedule",
        "event",
        "chart",
        "time_limit",
    ] {
        // An empty set of fields is how the web says there is none.
        let set = fields.get(field);
        let set = set.filter(|value| value.as_object().is_none_or(|set| !set.is_empty()));
        if let Some(value) = set {
            values.insert(field.into(), fields.masker().json(value));
        }
    }
    let mut part_of_it = fields
        .flag("address_hidden", "address")?
        .unwrap_or_default();
    if let Some(check) = fields.get("check") {
        let (check, hidden) = page(check, at, fields.masker())?;
        part_of_it |= hidden;
        values.insert("check".into(), check);
    }
    let web_search = fields.flag("web_search", "web search")?.unwrap_or(true);
    values.insert("options".into(), json!({"web_search": web_search}));
    let alone = fields.flag("may_trade", "orders")?.unwrap_or_default();
    Ok(switched_off(values, now).map(|mut automation| {
        let said = [(part_of_it, NEEDS_ITS_PAGE), (alone, PLACES_ALONE)];
        let said = said.iter().filter(|(holds, _)| *holds);
        automation.said.extend(said.map(|(_, why)| why.to_string()));
        automation
    }))
}

/// What an automation looks at, and whether the address of its page lost a
/// key here. What is no page is refused with the automation.
fn page(check: &Value, at: &str, masker: &Masker) -> Checked<(Value, bool)> {
    let fields = Fields::of(check, format!("{} check", at), masker)?;
    if check["type"] == "code" {
        return Ok((json!({"type": "code"}), false));
    }
    let Some(address) = fields.raw_text("url", "address", ADDRESS_CHARS)? else {
        return Ok((masker.json(check), false));
    };
    let (address, hidden) = match masker.hides(address) {
        true => (portable(address, masker).url, true),
        false => (address.to_string(), false),
    };
    Ok((json!({"type": check["type"], "url": address}), hidden))
}

/// A bot's price watches that are not over; how many were is said in `out`.
pub fn watches(
    raw: &Value,
    (at, masker): (&str, &Masker),
    now: DateTime<Utc>,
    out: &mut Vec<String>,
) -> Checked<Vec<PriceWatch>> {
    let mut found = Vec::new();
    for (at, value) in items(Some(raw), &format!("{} price watches", at), MAX_WATCHES)? {
        found.push(watch(&Fields::of(value, at, masker)?, now)?);
    }
    let all = found.len();
    found.retain(|watch| watch.expires_at > now);
    match all - found.len() {
        0 => {}
        1 => out.push("1 price watch was over, so it was left out.".into()),
        over => out.push(format!(
            "{} price watches were over, so they were left out.",
            over
        )),
    }
    Ok(found)
}

fn watch(fields: &Fields<'_>, now: DateTime<Utc>) -> Checked<PriceWatch> {
    let above = match fields.get("condition").and_then(Value::as_str) {
        Some("above") => true,
        Some("below") => false,
        _ => return Err(fields.refused("condition", "is not above or below")),
    };
    let price = fields.get("level").and_then(Value::as_f64);
    let price = price
        .filter(|price| price.is_finite() && *price > 0.0)
        .ok_or_else(|| fields.refused("level", "is not a price above zero"))?;
    let named = |field: &str, most: usize| -> Checked<String> {
        let name = fields.required(field, field, most)?;
        match is_symbol(&name) {
            true => Ok(name),
            false => Err(fields.refused(field, "is not one of OpenAlgo's")),
        }
    };
    let note = fields.text("note", "note", TASK_CHARS)?;
    Ok(PriceWatch {
        symbol: named("symbol", SYMBOL_CHARS)?,
        exchange: named("exchange", EXCHANGE_CHARS)?,
        level: Level { above, price },
        note: match note.trim() {
            "" => NO_NOTE.to_string(),
            note => checked_note(note, NO_NOTE).map_err(|why| fields.broken(&why))?,
        },
        // No watch made here lasts longer.
        expires_at: fields.moment("expires_at", "end")?.min(longest(now)),
    })
}
