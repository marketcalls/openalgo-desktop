//! What a request sets on an automation (the web's `routines.checked`): each
//! field it names is checked and put in, the others stay as they are. A
//! refusal is a sentence for the trader.
//!
//! The desktop has no automation that runs code and none that places orders
//! on its own, so a request for either is refused. Of the web's checks it has
//! the one that watches a page ([`super::pages`]).

use super::limits;
use super::pages::Check;
use super::schedule::{parsed, Said, Schedule};
use super::store::{Fields, Options, ReportPlace, ReportTo, Routine, Trigger};
use super::triggers::WaitsFor;
use crate::agent::also_send::SendTo;
use crate::agent::bots::memory::text::mask;
use crate::agent::tools::websearch::watched;
use crate::error::Result;
use crate::state::AppState;
use chrono::{DateTime, Utc};
use serde_json::{Map, Value};

/// The longest name and the longest task.
pub const NAME_CHARS: usize = 80;
pub const TASK_CHARS: usize = 2000;

pub const PASSED: &str = "Its time has passed. Edit it to pick a new time.";
pub(super) const NO_CODE: &str = "An automation here is a task for a bot: it cannot run code.";
const WATCHES_IS_SET: &str =
    "Whether an automation watches a page is set when it is made: make a new one.";
const NO_PAGE: &str = "Only an automation that watches a page has the address of one.";
const ON_A_SCHEDULE: &str = "A page is watched on a schedule: give it one.";
const NEVER_ALONE: &str =
    "An automation cannot place orders on its own: each one waits for your approval.";

/// What a request sets on an automation, and who says so.
#[derive(Debug, Clone)]
pub struct Asked {
    pub values: Map<String, Value>,
    /// What the trader typed, where a bot asks. None on the page, where the
    /// task is what they typed.
    pub words: Option<String>,
    /// The alert channels its reports also go to from now on, where the
    /// request names them.
    pub to: Option<SendTo>,
}

impl Asked {
    /// What the page asks for. A channel has to be set up, unless it is in
    /// `stored`, and a page to watch needs a provider that reads one.
    pub fn on_page(
        app: &AppState,
        values: Map<String, Value>,
        stored: &SendTo,
    ) -> Result<Said<Asked>> {
        let named = values.get("options").and_then(|o| o.get("send_to"));
        let to = match named {
            None => None,
            Some(named) => match SendTo::chosen(app, named, stored)? {
                Ok(to) => Some(to),
                Err(why) => return Ok(Err(why)),
            },
        };
        if is_set(&values, "check") {
            if let Some(why) = watched::no_reader(app) {
                return Ok(Err(why.into()));
            }
        }
        Ok(Ok(Asked {
            values,
            words: None,
            to,
        }))
    }
}

/// Whether a request says something of a field.
pub fn is_set(values: &Map<String, Value>, field: &str) -> bool {
    values.get(field).is_some_and(|raw| !raw.is_null())
}

/// A text a request has to give.
fn text(raw: Option<&Value>, field: &str, limit: usize) -> Said<String> {
    let text = raw.and_then(Value::as_str).unwrap_or_default().trim();
    if text.is_empty() {
        return Err(format!("An automation needs a {}.", field));
    }
    if text.chars().count() > limit {
        return Err(format!(
            "An automation's {} is at most {} characters.",
            field, limit
        ));
    }
    // A key in it would reach the model with every run.
    Ok(mask(text))
}

fn switch(raw: &Value, field: &str) -> Said<bool> {
    raw.as_bool()
        .ok_or_else(|| format!("{} is true or false.", field))
}

/// A schedule from what was sent, in words or as its fields, with a time
/// ahead.
pub fn schedule_of(raw: Option<&Value>, now: DateTime<Utc>) -> Said<Schedule> {
    let raw = raw.filter(|raw| !raw.is_null());
    let schedule = parsed(raw.ok_or("An automation needs a schedule.")?, now)?;
    if schedule.has_passed(now) {
        return Err("That time has passed: choose one ahead.".into());
    }
    if !schedule.has_dates() {
        return Err("That schedule never comes due: check its days and months.".into());
    }
    Ok(schedule)
}

fn report_to(raw: &Value) -> Said<ReportTo> {
    match raw {
        Value::String(place) if place == "main" => Ok(ReportTo::Named(ReportPlace::Main)),
        Value::String(place) if place == "results" => Ok(ReportTo::Named(ReportPlace::Results)),
        raw => match raw.as_i64() {
            Some(chat) if chat > 0 => Ok(ReportTo::Chat(chat)),
            _ => Err("report_to is main, results or a chat's id.".into()),
        },
    }
}

fn set_options(options: &mut Options, raw: &Value) -> Said<()> {
    let Some(raw) = raw.as_object() else {
        return Ok(());
    };
    if raw.get("may_trade").is_some_and(|alone| *alone == true) {
        return Err(NEVER_ALONE.into());
    }
    if let Some(web) = raw.get("web_search") {
        options.web_search = switch(web, "web_search")?;
    }
    if let Some(trading) = raw.get("trading_enabled") {
        options.trading_enabled = switch(trading, "trading_enabled")?;
    }
    if let Some(chat) = raw.get("report_to") {
        options.report_to = report_to(chat)?;
    }
    Ok(())
}

/// What starts an automation: a schedule where the request names nothing.
fn trigger_of(values: &Map<String, Value>) -> Said<Trigger> {
    match values.get("trigger") {
        None | Some(Value::Null) => Ok(Trigger::Schedule),
        Some(raw) => raw
            .as_str()
            .and_then(Trigger::named)
            .ok_or_else(|| "trigger is schedule, event or webhook.".into()),
    }
}

/// Whether a request is for one that watches a page; none where it does not
/// say. One that runs code is refused.
fn watches(values: &Map<String, Value>) -> Said<Option<bool>> {
    let kind = match values.get("kind") {
        None | Some(Value::Null) => None,
        Some(raw) => match raw.as_str() {
            Some("ai") => Some(false),
            Some("check") => Some(true),
            _ => return Err(NO_CODE.into()),
        },
    };
    if is_set(values, "code") {
        return Err(NO_CODE.into());
    }
    Ok(kind)
}

/// What is set of an automation when it is made, and stays.
#[derive(Debug, Clone, Copy)]
struct Made {
    trigger: Trigger,
    watches: bool,
}

/// When it runs, where the request says that: what its kind of trigger needs,
/// and nothing of another's.
fn put_trigger(
    fields: &mut Fields,
    trigger: Trigger,
    values: &Map<String, Value>,
    now: DateTime<Utc>,
) -> Said<()> {
    if trigger != Trigger::Event && is_set(values, "event") {
        return Err("Only an automation started by an event waits for one.".into());
    }
    if trigger != Trigger::Schedule && is_set(values, "schedule") {
        return Err("Only an automation started by time has a schedule.".into());
    }
    match trigger {
        Trigger::Schedule if values.contains_key("schedule") => {
            fields.schedule = Some(schedule_of(values.get("schedule"), now)?);
        }
        Trigger::Event if values.contains_key("event") => {
            fields.event = Some(WaitsFor::checked(values.get("event"))?);
        }
        _ => {}
    }
    Ok(())
}

/// Put what is asked for into `fields`.
fn put(fields: &mut Fields, asked: &Asked, of: Made, now: DateTime<Utc>) -> Said<()> {
    let values = &asked.values;
    if values.contains_key("name") {
        let name = text(values.get("name"), "name", NAME_CHARS)?;
        fields.name = name.split_whitespace().collect::<Vec<_>>().join(" ");
    }
    if values.contains_key("task") {
        let task = text(values.get("task"), "task", TASK_CHARS)?;
        // SECURITY: a task a bot wrote, saved again as it was, is not what
        // the trader typed.
        if task != fields.task {
            fields.search_words = asked.words.as_ref().unwrap_or(&task).clone();
            fields.task = task;
        }
    }
    put_trigger(fields, of.trigger, values, now)?;
    if let Some(check) = values.get("check").filter(|raw| !raw.is_null()) {
        if !of.watches {
            return Err(NO_PAGE.into());
        }
        fields.check = Some(Check::checked(check, asked.words.as_deref())?);
    }
    if let Some(on) = values.get("enabled") {
        fields.enabled = switch(on, "enabled")?;
    }
    if let Some(options) = values.get("options") {
        set_options(&mut fields.options, options)?;
    }
    if let Some(to) = &asked.to {
        fields.options.to = to.clone();
    }
    if let Some(limit) = values.get("ai_runs_per_day") {
        fields.ai_runs_per_day = limits::checked(limit)?;
    }
    Ok(())
}

/// A new automation as it is asked for. It may search the web and offers no
/// orders unless the request says otherwise.
pub fn made(asked: &Asked, now: DateTime<Utc>) -> Said<(Trigger, Fields)> {
    let values = &asked.values;
    let trigger = trigger_of(values)?;
    let watches = watches(values)?.unwrap_or(false);
    if watches && trigger != Trigger::Schedule {
        return Err(ON_A_SCHEDULE.into());
    }
    let mut fields = Fields {
        name: String::new(),
        task: String::new(),
        search_words: String::new(),
        schedule: None,
        event: None,
        check: None,
        enabled: true,
        options: Options {
            web_search: true,
            trading_enabled: false,
            report_to: ReportTo::Named(ReportPlace::Main),
            to: SendTo::default(),
        },
        ai_runs_per_day: limits::USUAL,
    };
    put(&mut fields, asked, Made { trigger, watches }, now)?;
    text(values.get("name"), "name", NAME_CHARS)?;
    text(values.get("task"), "task", TASK_CHARS)?;
    match trigger {
        Trigger::Schedule if fields.schedule.is_none() => {
            schedule_of(None, now)?;
        }
        Trigger::Event if fields.event.is_none() => {
            WaitsFor::checked(None)?;
        }
        _ => {}
    }
    if watches && fields.check.is_none() {
        Check::checked(&Value::Null, None)?;
    }
    Ok((trigger, fields))
}

/// An automation's fields with what a request changes of them.
pub fn changed(stored: &Routine, asked: &Asked, now: DateTime<Utc>) -> Said<Fields> {
    let values = &asked.values;
    if values.contains_key("trigger") && trigger_of(values)? != stored.trigger {
        return Err("What starts an automation is set when it is made: make a new one.".into());
    }
    let of = Made {
        trigger: stored.trigger,
        watches: stored.fields.check.is_some(),
    };
    if watches(values)?.is_some_and(|watches| watches != of.watches) {
        return Err(WATCHES_IS_SET.into());
    }
    let mut fields = stored.fields.clone();
    put(&mut fields, asked, of, now)?;
    let turned_on = fields.enabled && !stored.fields.enabled;
    if turned_on && fields.schedule.as_ref().is_some_and(|s| s.has_passed(now)) {
        return Err(PASSED.into());
    }
    Ok(fields)
}

/// What a test asks for, naming no alert channel.
#[cfg(test)]
pub fn asked(values: Value) -> Asked {
    Asked {
        values: values.as_object().cloned().unwrap_or_default(),
        words: None,
        to: None,
    }
}
