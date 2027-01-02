//! What a request sets on an automation (the web's `routines.checked`): each
//! field it names is checked and put in, the others stay as they are. A
//! refusal is a sentence for the trader.
//!
//! What a run does ([`Kind`]) and what starts it are set when an automation is
//! made, and stay. One made of code, and a check that is one, has a script
//! ([`super::script`]); a check that watches a page has its address
//! ([`super::pages`]).
//!
//! SECURITY: **a script** runs only once the trader has read it whole and said
//! yes ([`Asked::read`]). So one is never switched on before, and on the page a
//! script that is new or changed is not even stored without it.
//!
//! SECURITY: **trading on its own** ([`super::alone`]) is turned on by the
//! trader, on the Automations page, and by nobody else: only what came through
//! [`Asked::on_page`] may name it, with a word that the page's dialog was
//! answered. Whoever else changes what the automation does turns it off. Nobody
//! reads what such a one is about to do, so its texts have to read as they
//! look ([`reads_as_it_looks`]), and the dialog shows them as this file judges
//! them ([`reading`]).

use super::limits;
use super::pages::Check;
use super::schedule::{parsed, Said, Schedule};
use super::script::{Kind, Script};
use super::store::{Fields, Options, ReportPlace, ReportTo, Routine, Trigger};
use super::triggers::WaitsFor;
use crate::agent::also_send::SendTo;
use crate::agent::bots::memory::text::mask;
use crate::agent::reordering::{first, visible};
use crate::agent::tools::websearch::watched;
use crate::error::Result;
use crate::state::AppState;
use chrono::{DateTime, Utc};
use serde_json::{Map, Value};

/// The longest name and the longest task.
pub const NAME_CHARS: usize = 80;
pub const TASK_CHARS: usize = 2000;

pub const PASSED: &str = "Its time has passed. Edit it to pick a new time.";
const KINDS: &str = "kind is ai, code or check.";
const KIND_IS_SET: &str = "What an automation does is set when it is made: make a new one.";
const ONLY_A_CHECK: &str = "Only an automation that checks first has something to check.";
const NO_CODE: &str =
    "This automation is a task for its bot, so it has no code: make a new one for code.";
const PAGE_HAS_NO_CODE: &str =
    "This automation watches a page, so it has no code: make a new one for code.";
const ON_A_SCHEDULE: &str = "A check runs on a schedule: give it one.";
const CODE_PLACES_NONE: &str =
    "Code places no orders here. To trade with a script, deploy it from Charts.";
/// Why a script that is stored does not run.
pub const READ_ITS_CODE: &str =
    "Its code waits for you to read it: open the automation on the Automations page, read the code and approve it.";
const NEVER_ALONE: &str =
    "Only you let an automation trade on its own, with its switch on the Automations page.";
const ALONE_ON_A_SCHEDULE: &str =
    "Only an automation that runs its bot on a schedule may trade on its own.";
const ALONE_OFFERS: &str = "An automation trades on its own only when it may offer orders.";
const ALONE_UNCONFIRMED: &str =
    "Trading on its own is turned on with its switch, which says what it does first. Reload the page and try again.";

const CHANGED_MEANWHILE: &str =
    "This automation was changed after you opened it, so what you said yes to is not what it does now. Nothing was saved: open it again and read its task.";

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
    /// The script the trader has read whole and said yes to, as it was shown to
    /// them: by the page's dialog or on the card of a bot's request. Never what
    /// a bot itself sends.
    pub read: Option<Value>,
    /// What only the trader says, on the page; none where anyone else asks.
    pub page: Option<OnPage>,
}

/// What the page says of trading on its own.
#[derive(Debug, Clone, Default)]
pub struct OnPage {
    /// The switch; none where the request names no option at all.
    alone: Option<bool>,
    /// The dialog that says what the switch does was answered with yes.
    confirmed: bool,
    /// The `updated_at` of the automation whose task that dialog showed; none
    /// for one that is made with the switch on.
    saw: Option<String>,
}

impl OnPage {
    /// Options that do not name the switch turn it off, as on the web.
    fn read(values: &Map<String, Value>) -> Said<OnPage> {
        let options = values.get("options").and_then(Value::as_object);
        let alone = options.map(|options| match options.get("may_trade") {
            None | Some(Value::Null) => Ok(false),
            Some(raw) => switch(raw, "may_trade"),
        });
        Ok(OnPage {
            alone: alone.transpose()?,
            confirmed: values.get("confirms_trading_alone") == Some(&Value::Bool(true)),
            saw: values
                .get("as_of")
                .and_then(Value::as_str)
                .map(str::to_string),
        })
    }
}

impl Asked {
    /// What the page asks for. A channel has to be set up, unless it is in
    /// `stored`, and a page to watch needs something that reads one.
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
        let page = values
            .get("check")
            .is_some_and(|check| check["type"] == "url");
        if page {
            if let Some(why) = watched::no_reader(app) {
                return Ok(Err(why.into()));
            }
        }
        Ok(OnPage::read(&values).map(|page| Asked {
            read: values.get("confirm_script").cloned(),
            values,
            words: None,
            to,
            page: Some(page),
        }))
    }

    /// Whether the trader has read this script and said yes to it.
    pub fn approves(&self, script: &Script) -> bool {
        let read = self.read.as_ref();
        read.is_some_and(|shown| script.is_what_was_shown(shown))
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

/// Whether it trades on its own from now on.
fn put_alone(options: &mut Options, asked: &Asked, of: Made) -> Said<()> {
    let named = asked.values.get("options").and_then(|o| o.get("may_trade"));
    let Some(page) = &asked.page else {
        return match named {
            Some(Value::Bool(true)) => Err(NEVER_ALONE.into()),
            _ => Ok(()),
        };
    };
    if page.alone == Some(true) {
        if of.trigger != Trigger::Schedule || of.kind != Kind::Ai {
            return Err(ALONE_ON_A_SCHEDULE.into());
        }
        if !options.trading_enabled {
            return Err(ALONE_OFFERS.into());
        }
        if !options.may_trade && !page.confirmed {
            return Err(ALONE_UNCONFIRMED.into());
        }
    }
    options.may_trade = page.alone.unwrap_or(options.may_trade) && options.trading_enabled;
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

/// The kind a request names; none where it does not say.
fn kind_of(values: &Map<String, Value>) -> Said<Option<Kind>> {
    let named = values.get("kind").filter(|raw| !raw.is_null());
    let kind = named.map(|raw| raw.as_str().and_then(Kind::named).ok_or(KINDS));
    Ok(kind.transpose()?)
}

/// What is set of an automation when it is made, and stays.
#[derive(Debug, Clone, Copy)]
struct Made {
    trigger: Trigger,
    kind: Kind,
    /// Its check is a page, not a script.
    watches: bool,
}

impl Made {
    fn has_script(self) -> bool {
        self.kind == Kind::Code || (self.kind == Kind::Check && !self.watches)
    }
}

/// What its runs look at, and the script it is made of, where the request says
/// that: what its kind has, and nothing of another's.
fn put_looks(fields: &mut Fields, asked: &Asked, of: Made) -> Said<()> {
    let values = &asked.values;
    if let Some(raw) = values.get("check").filter(|raw| !raw.is_null()) {
        if of.kind != Kind::Check {
            return Err(ONLY_A_CHECK.into());
        }
        let check = Check::checked(raw, asked.words.as_deref())?;
        if (check == Check::Code) == of.watches {
            return Err(KIND_IS_SET.into());
        }
        fields.check = Some(check);
    }
    if !of.has_script() {
        return match Script::is_named(values) {
            true if of.watches => Err(PAGE_HAS_NO_CODE.into()),
            true => Err(NO_CODE.into()),
            false => Ok(()),
        };
    }
    fields.script = Some(Script::checked(values, fields.script.as_ref())?);
    Ok(())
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

/// Put the name and the task that are asked for into `fields`. The task of one
/// made of code says what the code does, and may be left empty.
fn put_texts(fields: &mut Fields, asked: &Asked, kind: Kind) -> Said<()> {
    let values = &asked.values;
    if values.contains_key("name") {
        let name = text(values.get("name"), "name", NAME_CHARS)?;
        fields.name = name.split_whitespace().collect::<Vec<_>>().join(" ");
    }
    if values.contains_key("task") {
        let raw = values.get("task");
        let said = raw.and_then(Value::as_str).unwrap_or_default();
        let task = match kind == Kind::Code && said.trim().is_empty() {
            true => String::new(),
            false => text(raw, "task", TASK_CHARS)?,
        };
        // SECURITY: a task a bot wrote, saved again as it was, is not what
        // the trader typed.
        if task != fields.task {
            fields.search_words = asked.words.as_ref().unwrap_or(&task).clone();
            fields.task = task;
        }
    }
    Ok(())
}

/// Refuse what holds a character nobody sees, for one that trades on its own:
/// the trader says yes to what they read, once, for every run.
fn reads_as_it_looks(fields: &Fields) -> Said<()> {
    for (what, text) in [("name", &fields.name), ("task", &fields.task)] {
        if let Some(place) = first(text) {
            return Err(format!(
                "The {} of this automation holds an invisible character ({}), so it may say something else than you read, and it cannot trade on its own. Delete that character, or type the {} again.",
                what, place, what
            ));
        }
    }
    match first(&fields.search_words) {
        None => Ok(()),
        Some(place) => Err(format!(
            "The words this automation may search the web with hold an invisible character ({}), so it cannot trade on its own. Write its task in other words: they then take the place of those.",
            place
        )),
    }
}

/// The texts of an automation as the trader reads them before it may trade on
/// its own.
#[derive(Debug)]
pub struct Reading {
    /// As they would be stored, each character nobody sees written out.
    pub name: String,
    pub task: String,
    /// Why it cannot trade on its own with them.
    pub refused: Option<String>,
}

/// The texts on the page, read as a save would read them. `stored` is the
/// automation they are of, unless it is a new one.
pub fn reading(stored: Option<&Routine>, asked: &Asked) -> Said<Reading> {
    let mut fields = stored.map_or_else(blank, |routine| routine.fields.clone());
    let kind = fields.kind();
    put_texts(&mut fields, asked, kind)?;
    Ok(Reading {
        name: visible(&fields.name),
        task: visible(&fields.task),
        refused: reads_as_it_looks(&fields).err(),
    })
}

/// Put what is asked for into `fields`.
fn put(fields: &mut Fields, asked: &Asked, of: Made, now: DateTime<Utc>) -> Said<()> {
    let values = &asked.values;
    put_texts(fields, asked, of.kind)?;
    put_trigger(fields, of.trigger, values, now)?;
    put_looks(fields, asked, of)?;
    if let Some(on) = values.get("enabled") {
        fields.enabled = switch(on, "enabled")?;
    }
    if let Some(options) = values.get("options") {
        set_options(&mut fields.options, options)?;
    }
    if of.kind == Kind::Code {
        if fields.options.trading_enabled {
            return Err(CODE_PLACES_NONE.into());
        }
        fields.options.web_search = false;
    }
    put_alone(&mut fields.options, asked, of)?;
    if let Some(to) = &asked.to {
        fields.options.to = to.clone();
    }
    if let Some(limit) = values.get("ai_runs_per_day") {
        fields.ai_runs_per_day = limits::checked(limit)?;
    }
    Ok(())
}

/// One of which nothing is said yet: it may search the web and offers no
/// orders.
fn blank() -> Fields {
    Fields {
        name: String::new(),
        task: String::new(),
        search_words: String::new(),
        schedule: None,
        event: None,
        check: None,
        script: None,
        enabled: true,
        options: Options {
            web_search: true,
            trading_enabled: false,
            may_trade: false,
            report_to: ReportTo::Named(ReportPlace::Main),
            to: SendTo::default(),
        },
        ai_runs_per_day: limits::USUAL,
    }
}

/// A new automation as it is asked for.
pub fn made(asked: &Asked, now: DateTime<Utc>) -> Said<(Trigger, Fields)> {
    let values = &asked.values;
    let trigger = trigger_of(values)?;
    let kind = kind_of(values)?.unwrap_or(Kind::Ai);
    let by_code = values
        .get("check")
        .is_some_and(|check| check["type"] == "code");
    let of = Made {
        trigger,
        kind,
        watches: kind == Kind::Check && !by_code,
    };
    if kind == Kind::Check && trigger != Trigger::Schedule {
        return Err(ON_A_SCHEDULE.into());
    }
    let mut fields = blank();
    put(&mut fields, asked, of, now)?;
    text(values.get("name"), "name", NAME_CHARS)?;
    if kind != Kind::Code {
        text(values.get("task"), "task", TASK_CHARS)?;
    }
    match trigger {
        Trigger::Schedule if fields.schedule.is_none() => {
            schedule_of(None, now)?;
        }
        Trigger::Event if fields.event.is_none() => {
            WaitsFor::checked(None)?;
        }
        _ => {}
    }
    if of.watches && fields.check.is_none() {
        Check::checked(&Value::Null, None)?;
    }
    if fields.options.may_trade {
        reads_as_it_looks(&fields)?;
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
        kind: stored.fields.kind(),
        watches: matches!(stored.fields.check, Some(Check::Url { .. })),
    };
    if kind_of(values)?.is_some_and(|kind| kind != of.kind) {
        return Err(KIND_IS_SET.into());
    }
    let mut fields = stored.fields.clone();
    put(&mut fields, asked, of, now)?;
    let turned_on = fields.enabled && !stored.fields.enabled;
    if turned_on && fields.schedule.as_ref().is_some_and(|s| s.has_passed(now)) {
        return Err(PASSED.into());
    }
    let another = fields.script != stored.fields.script;
    if turned_on || (another && asked.page.is_some()) {
        has_read(&fields, stored.approved_code.as_deref(), asked)?;
    }
    if !stored.fields.options.may_trade && fields.options.may_trade && !saw_it(stored, asked) {
        return Err(CHANGED_MEANWHILE.into());
    }
    if asked.page.is_none() && does_another(&stored.fields, &fields) {
        fields.options.may_trade = false;
    }
    // Only where the switch or a text is new: pausing one always works.
    if fields.options.may_trade && !(stored.fields.options.may_trade && same_texts(stored, &fields))
    {
        reads_as_it_looks(&fields)?;
    }
    Ok(fields)
}

/// Refuse what has a script the trader has not read: what they approved before
/// is `approved`, and what they say yes to now is in `asked`.
pub fn has_read(fields: &Fields, approved: Option<&str>, asked: &Asked) -> Said<()> {
    match &fields.script {
        Some(script) if approved != Some(script.hash().as_str()) && !asked.approves(script) => {
            Err(READ_ITS_CODE.into())
        }
        _ => Ok(()),
    }
}

fn same_texts(stored: &Routine, after: &Fields) -> bool {
    let texts = |of: &Fields| (of.name.clone(), of.task.clone(), of.search_words.clone());
    texts(&stored.fields) == texts(after)
}

/// Whether the dialog the trader said yes to showed the automation as it is
/// stored now. The page sends only what the trader changed on it, so a bot
/// that gave it another task meanwhile would else have its own let through.
fn saw_it(stored: &Routine, asked: &Asked) -> bool {
    let saw = asked.page.as_ref().and_then(|page| page.saw.as_deref());
    saw.is_some_and(|saw| stored.version() == saw)
}

/// Whether an automation does anything else than before. Its name, and
/// whether it is on, say nothing of what it does.
fn does_another(before: &Fields, after: &Fields) -> bool {
    let named_as_before = Fields {
        name: before.name.clone(),
        enabled: before.enabled,
        ..after.clone()
    };
    named_as_before != *before
}

/// What a test asks for, naming no alert channel.
#[cfg(test)]
pub fn asked(values: Value) -> Asked {
    Asked {
        values: values.as_object().cloned().unwrap_or_default(),
        words: None,
        to: None,
        read: None,
        page: None,
    }
}

/// The same, asked for on the page.
#[cfg(test)]
pub fn on_the_page(values: Value) -> Said<Asked> {
    let asked = asked(values);
    let page = Some(OnPage::read(&asked.values)?);
    let read = asked.values.get("confirm_script").cloned();
    Ok(Asked {
        page,
        read,
        ..asked
    })
}
