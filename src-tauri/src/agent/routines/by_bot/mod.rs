//! What a bot does with automations when the trader asks it to in a chat (the
//! web's `services/agent/tools/routines.py`).
//!
//! SECURITY: **a bot gives itself nothing more.** An automation it makes is
//! offered no order tools, and searches the web only where its chat does; no
//! call turns either on. **A call waits for the trader when it leads to
//! something the bot could not have made by itself in this chat** ([`Done::why`]):
//! an automation that may offer orders, one that searches the web where the
//! chat does not, one whose reports leave OpenAlgo, one that watches a page
//! where the chat does not go on the web, one with more AI runs a day than a
//! bot may set. Any change of such a one waits, its name too (the run reads
//! it), and so does its resume. So does one that would run more often, or more
//! times a day, than the trader set, and every delete; a pause gives nothing
//! and waits for nobody. In a chat that has read text from outside every call waits
//! ([`lasting`]). Another bot's automations are listed, paused, resumed and
//! deleted from here, never made or changed. In an answer OpenAlgo started
//! itself nothing of this happens at all.
//!
//! The trader is shown a card that the call itself drew: it is carried out
//! and taken back ([`question`]), so the card is what is stored and not what
//! the model says of it, with what stands now beside it. A pause or a resume
//! sets nothing else, so a card that says "resume" is a resume. The card's
//! mark names the change whole, and [`carry_out`] lets through no other.
//!
//! What came in with a file is turned on by the trader alone, whichever bot's
//! chat asks, and a chat that was told its name has read a file's words.
//!
//! SECURITY: **code is saved by a card alone** ([`Action::Code`]), which shows
//! the whole script, its chart, when it runs and for how long. The yes to that
//! card is the trader's yes to that script ([`checks::Asked::read`]): without
//! it nothing of the call stays. Code a bot could change any other way would
//! be code nobody read.

mod shown;

#[cfg(test)]
mod tests;

pub use shown::unread;

use super::checks::{self, Asked};
use super::pages::Check;
use super::schedule::Said;
use super::script::Script;
use super::store::{self, Routine};
use super::{limits, service};
use crate::agent::bots::lasting::{self, legible, Asker};
use crate::agent::bots::memory::text::mask as masked;
use crate::agent::contract::tool::{Asked as Question, Card, ToolCtx};
use crate::agent::events;
use crate::agent::tools::websearch::watched;
use crate::agent::transfer::store::is_from_file;
use crate::db::sqlite::write_transaction;
use crate::error::Result;
use crate::state::AppState;
use chrono::{DateTime, Utc};
use rusqlite::Connection;
use serde_json::{json, Map, Value};
use shown::{bot_names, busiest_day};
use std::sync::Arc;

/// The toolkit.
pub const TOOLKIT: &str = "routines";

/// What a call may set. What an automation is allowed is not among them.
const MAY_SET: [&str; 7] = [
    "name",
    "task",
    "schedule",
    "event",
    "ai_runs_per_day",
    "kind",
    "check",
];
/// What only [`Action::Code`] may set, and all it sets of an automation that
/// is there.
const OF_CODE: [&str; 3] = ["code", "chart", "time_limit"];

/// How much of what the trader typed is kept for a run's web searches.
const SEARCH_WORDS_CHARS: usize = 4000;

const ONLY_WHEN_ASKED: &str = "Routines change only when the trader asks in a chat.";
const NOT_STORED: &str = "The routines could not be read or stored. Try again.";
const NOTHING: &str = "Nothing to change: give a name, a task, a schedule or an event.";
const PAGE_IS_SET: &str = "A routine's page is set when it is made: make a new routine.";
const ONLY_THAT: &str =
    "A pause or a resume changes nothing else. Do that first, then change it in a call of its own.";
const ONE_TRIGGER: &str = "Give a schedule or an event, not both.";
const ASK_FIRST: &str = "The trader approves this first. Make the call again and they are asked.";
const MOVED_ON: &str = "What the trader approved has changed since, so nothing was changed. Make the call again: they are asked about it as it is now.";

/// Why the trader is asked about a call, as its card tells them.
const DELETES: &str = "OpenAlgo always asks before an automation is deleted.";
const SAVES_CODE: &str = "OpenAlgo always asks before an automation's code is saved.";
const MAY_OFFER: &str = "It may offer you orders, so OpenAlgo asks first.";
const RUNS_AGAIN: &str = "The bot asks you before it resumes this.";
const SEARCHES: &str = "It may search the web, and this chat may not, so OpenAlgo asks first.";
const SENDS: &str = "Its reports also leave OpenAlgo, so OpenAlgo asks first.";
const READS: &str =
    "It reads a web page, and this chat may not go on the web, so OpenAlgo asks first.";
const FROM_FILE: &str =
    "Its bot holds what came from a file you imported, so OpenAlgo asks before this is turned on.";
const MORE: &str =
    "It would run more often, or more times a day, than you set or than a bot may set without you.";

/// What a call does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    List,
    Create,
    Change,
    Pause,
    Resume,
    Delete,
    /// Save a script: for an automation that is there, or for a new one.
    Code,
}

impl Action {
    /// Those `routine_manage` takes, as it is told of one it does not know.
    pub const NAMES: &str = "list, create, change, pause, resume";

    pub fn parse(name: &str) -> Option<Action> {
        Some(match name {
            "list" => Action::List,
            "create" => Action::Create,
            "change" => Action::Change,
            "pause" => Action::Pause,
            "resume" => Action::Resume,
            _ => return None,
        })
    }

    fn as_str(self) -> &'static str {
        match self {
            Action::List => "list",
            Action::Create => "create",
            Action::Change => "change",
            Action::Pause => "pause",
            Action::Resume => "resume",
            Action::Delete => "delete",
            Action::Code => "code",
        }
    }

    /// What was not done, where it was refused.
    fn refused(self) -> &'static str {
        match self {
            Action::List => "Not read.",
            Action::Create => "Not made.",
            Action::Delete => "Not deleted.",
            Action::Code => "Not saved.",
            _ => "Not changed.",
        }
    }
}

/// What a call asks for.
#[derive(Debug, Clone)]
pub struct Request {
    pub action: Action,
    /// Its number; 0 for none.
    pub routine: i64,
    /// The fields it sets, as [`checks`] reads them.
    pub values: Map<String, Value>,
    /// It came by the tool whose every call the trader approves.
    pub by_card: bool,
}

/// Who calls, and with what.
#[derive(Debug, Clone)]
pub struct By {
    asker: Asker,
    /// What the trader typed in the chat, and nothing a model wrote.
    typed: String,
    web_search: bool,
}

/// What the bot reads of a call, and what the chat shows of one that changed
/// something.
pub struct Told {
    pub reply: String,
    pub notice: Option<String>,
}

/// What the trader typed in the chat of a run, and nothing a model wrote: the
/// words an automation's web searches may be built from.
pub fn typed_in(ctx: &ToolCtx) -> String {
    let typed = [ctx.operator_message.text(), ctx.operator_history.clone()];
    let typed: Vec<&str> = typed
        .iter()
        .map(|said| said.trim())
        .filter(|said| !said.is_empty())
        .collect();
    let typed = masked(&typed.join("\n"));
    typed.chars().take(SEARCH_WORDS_CHARS).collect()
}

impl By {
    /// None in an answer OpenAlgo started itself: nobody there asked for it.
    pub fn of(ctx: &ToolCtx, approved: Option<&str>) -> Said<By> {
        if ctx.unattended.is_some() {
            return Err(ONLY_WHEN_ASKED.into());
        }
        Ok(By {
            asker: Asker::of(ctx, approved),
            typed: typed_in(ctx),
            web_search: ctx.caps.web_search_enabled,
        })
    }

    fn user(&self) -> &str {
        &self.asker.owner.user
    }
}

/// What a call came to: the automation before it and after it.
struct Done {
    before: Option<Routine>,
    after: Option<Routine>,
}

impl Done {
    /// The automation the call was about.
    fn about(&self) -> Option<&Routine> {
        self.after.as_ref().or(self.before.as_ref())
    }

    /// [`Done::why`], and for one that is turned on from another bot's chat:
    /// what came in with a file is turned on by the trader alone. That bot's
    /// own chats ask anyway.
    fn waits(&self, tx: &Connection, by: &By, request: &Request) -> Result<Option<&'static str>> {
        let why = self.why(by, request);
        let resumed = self
            .after
            .as_ref()
            .filter(|_| request.action == Action::Resume);
        Ok(match resumed {
            Some(routine) if why.is_none() && is_from_file(tx, &routine.owner)? => Some(FROM_FILE),
            _ => why,
        })
    }

    /// Why the change itself waits for the trader, whatever the chat has read:
    /// it leads to what the bot could not have made by itself in this chat, or
    /// to more runs than the trader set.
    fn why(&self, by: &By, request: &Request) -> Option<&'static str> {
        match request.action {
            Action::Delete => return Some(DELETES),
            Action::Code => return Some(SAVES_CODE),
            Action::Pause => return None,
            _ => {}
        }
        let after = self.after.as_ref()?;
        let offers = after.fields.options.trading_enabled;
        if request.by_card {
            return Some(if offers { MAY_OFFER } else { RUNS_AGAIN });
        }
        if self.before.as_ref() == Some(after) {
            return None;
        }
        if offers {
            return Some(MAY_OFFER);
        }
        if after.fields.options.web_search && !by.web_search {
            return Some(SEARCHES);
        }
        if !after.fields.options.to.is_empty() {
            return Some(SENDS);
        }
        let watches = matches!(after.fields.check, Some(Check::Url { .. }));
        if watches && !by.web_search {
            return Some(READS);
        }
        let (limit, times) = match &self.before {
            Some(before) => (before.fields.ai_runs_per_day, busiest_day(before)),
            // Its limit does not hold the reads of a page, which use up the
            // web calls of the trader's day.
            None if watches => (limits::USUAL, usize::try_from(limits::USUAL).unwrap_or(0)),
            None => (limits::USUAL, usize::MAX),
        };
        let more = after.fields.ai_runs_per_day > limit.min(limits::USUAL);
        (more || busiest_day(after) > times).then_some(MORE)
    }
}

/// What a call sets, its schedule in the form it is stored in. That is read at
/// `at`: "in 30 minutes" is so many after the trader was asked, not after they
/// approved.
fn fixed(request: &Request, at: DateTime<Utc>) -> Said<Map<String, Value>> {
    let mut values = request.values.clone();
    let (code, here) = (request.action == Action::Code, request.routine > 0);
    values.retain(|field, _| {
        let of_code = code && OF_CODE.contains(&field.as_str());
        of_code || (MAY_SET.contains(&field.as_str()) && !(code && here))
    });
    if let Some(words) = values.get("schedule").filter(|words| !words.is_null()) {
        let schedule = checks::schedule_of(Some(words), at)?;
        values.insert("schedule".into(), schedule.to_json());
    }
    Ok(values)
}

/// The automation a call names, where the bot may do that to it.
fn named(tx: &Connection, by: &By, request: &Request) -> Result<Said<Routine>> {
    let found = match request.routine {
        number if number > 0 => store::get(tx, number, by.user())?,
        _ => None,
    };
    let number = request.routine;
    let Some(routine) = found else {
        return Ok(Err(format!(
            "No routine #{} of yours. List them first.",
            number
        )));
    };
    let offers = routine.fields.options.trading_enabled;
    let resumes = request.action == Action::Resume;
    if routine.owner.bot != by.asker.owner.bot && request.action != Action::Delete {
        let whose = bot_names(tx, by.user())?.remove(&routine.owner.bot);
        let whose = whose.unwrap_or_else(|| "another bot".into());
        if resumes && offers {
            return Ok(Err(format!(
                "Routine #{} is {}'s and may offer orders, so only the trader resumes it: on the Automations page, or in a chat with {}.",
                number, whose, whose
            )));
        }
        if !matches!(request.action, Action::Pause | Action::Resume) {
            return Ok(Err(format!(
                "Routine #{} is {}'s: from this chat it can only be paused, resumed or deleted. Change it on the Automations page or in a chat with {}.",
                number, whose, whose
            )));
        }
    }
    if resumes && offers && !request.by_card {
        return Ok(Err(format!(
            "Routine #{} may offer orders, so the trader approves its resume: call routine_resume with its number, or they resume it on the Automations page.",
            number
        )));
    }
    Ok(Ok(routine))
}

/// Do what a call asks for, in the caller's transaction; or why not. `at` is
/// when its words about time were said.
fn apply(
    tx: &Connection,
    by: &By,
    request: &Request,
    at: DateTime<Utc>,
    now: DateTime<Utc>,
) -> Result<Said<Done>> {
    let mut values = match fixed(request, at) {
        Ok(values) => values,
        Err(why) => return Ok(Err(why)),
    };
    let code = request.action == Action::Code;
    if request.action == Action::Create || (code && request.routine <= 0) {
        let read = match script_of(&values, None, code) {
            Ok(read) => read,
            Err(why) => return Ok(Err(why)),
        };
        return make(tx, by, (values, read), now);
    }
    let before = match named(tx, by, request)? {
        Ok(before) => before,
        Err(why) => return Ok(Err(why)),
    };
    if request.action == Action::Delete {
        service::remove(tx, &before, now)?;
        return Ok(Ok(Done {
            before: Some(before),
            after: None,
        }));
    }
    if matches!(request.action, Action::Pause | Action::Resume) && !values.is_empty() {
        return Ok(Err(ONLY_THAT.into()));
    }
    match request.action {
        Action::Pause => values.insert("enabled".into(), json!(false)),
        Action::Resume => values.insert("enabled".into(), json!(true)),
        _ => None,
    };
    if values.contains_key("check") {
        return Ok(Err(PAGE_IS_SET.into()));
    }
    if values.is_empty() {
        return Ok(Err(NOTHING.into()));
    }
    if let Err(why) = readable(&values) {
        return Ok(Err(why));
    }
    let stored = before.fields.script.as_ref();
    let read = match script_of(&values, stored, code && stored.is_some()) {
        Ok(read) => read,
        Err(why) => return Ok(Err(why)),
    };
    let asked = by.asked(values, read);
    let after = service::change(tx, before.clone(), &asked, false, now)?;
    Ok(after.map(|after| Done {
        before: Some(before),
        after: Some(after),
    }))
}

/// The script a call that saves code leaves, as its card shows it to the
/// trader, who says yes to it there; none for any other call (`saves`).
///
/// SECURITY: this is no yes yet. [`Done::why`] has every such call wait, and
/// what it wrote is taken back unless the trader approved its very card.
fn script_of(
    values: &Map<String, Value>,
    stored: Option<&Script>,
    saves: bool,
) -> Said<Option<Value>> {
    match saves {
        true => Ok(Some(Script::checked(values, stored)?.shown())),
        false => Ok(None),
    }
}

/// Whether the trader can read all a bot wrote.
fn readable(values: &Map<String, Value>) -> Said<()> {
    let written = ["name", "task"].map(|field| values.get(field).and_then(Value::as_str));
    let written: Vec<String> = written.into_iter().flatten().map(str::to_string).collect();
    legible(&written).map_err(|refused| refused.0)
}

fn make(
    tx: &Connection,
    by: &By,
    (mut values, read): (Map<String, Value>, Option<Value>),
    now: DateTime<Utc>,
) -> Result<Said<Done>> {
    if values.contains_key("schedule") && values.contains_key("event") {
        return Ok(Err(ONE_TRIGGER.into()));
    }
    let trigger = if values.contains_key("event") {
        "event"
    } else {
        "schedule"
    };
    values.insert("trigger".into(), json!(trigger));
    values.insert(
        "options".into(),
        json!({"web_search": by.web_search, "trading_enabled": false}),
    );
    if let Err(why) = readable(&values) {
        return Ok(Err(why));
    }
    let made = service::make(tx, &by.asker.owner, &by.asked(values, read), now)?;
    Ok(made.map(|after| Done {
        before: None,
        after: Some(after),
    }))
}

impl By {
    fn asked(&self, values: Map<String, Value>, read: Option<Value>) -> Asked {
        Asked {
            values,
            words: Some(self.typed.clone()),
            to: None,
            read,
            page: None,
        }
    }
}

/// Names one card, and when it was made ([`fixed`]).
fn mark(card: &Card, at: DateTime<Utc>) -> String {
    format!("{} {}", at.to_rfc3339(), lasting::mark(&card.args))
}

/// When the card with this mark was made.
fn made_at(mark: &str) -> Option<DateTime<Utc>> {
    let (at, _) = mark.split_once(' ')?;
    let at = DateTime::parse_from_rfc3339(at).ok()?;
    Some(at.with_timezone(&Utc))
}

/// Why a call comes to nothing whatever it says: it is for a page to watch,
/// and nothing here reads one. Reads the settings and the keys, so no
/// connection may be held.
fn no_reader(app: &AppState, request: &Request) -> Option<&'static str> {
    if !request.values.contains_key("check") {
        return None;
    }
    watched::no_reader(app)
}

/// What the trader is asked before a call; none for one that is made as it
/// comes, changes nothing or is refused (the call itself says why). The call
/// is carried out and taken back, so the card is what it comes to.
pub async fn question(app: &Arc<AppState>, by: By, request: Request) -> Option<Question> {
    if request.action == Action::List {
        return None;
    }
    let asked = app.blocking(move |ctx| {
        if no_reader(ctx, &request).is_some() {
            return Ok(None);
        }
        let conn = ctx.sqlite.conn()?;
        let tx = write_transaction(&conn)?;
        let (now, outside) = (ctx.now(), by.asker.why(&tx));
        let Ok(done) = apply(&tx, &by, &request, now, now)? else {
            return Ok(None);
        };
        let waits = done.waits(&tx, &by, &request)?;
        let Some(reason) = outside.map(|why| why.reason()).or(waits) else {
            return Ok(None);
        };
        let card = shown::card(&tx, &by, &request, &done)?;
        tx.rollback()?;
        let mark = mark(&card, now);
        let on_record = shown::on_record(&request, &done, &card);
        Ok(Some(Question {
            card,
            mark,
            reason,
            on_record,
        }))
    });
    asked.await.unwrap_or_else(|e| {
        // Nothing to show, and nothing is stored: the call asks for the
        // approval itself.
        tracing::error!("A change to an automation could not be read: {}", e);
        None
    })
}

/// What a call came to, before the bot is told of it.
enum Came {
    Listed(String),
    /// With the AI runs its automation has had today.
    Changed(Box<Done>, i64),
}

/// Do what a call asks for in the caller's transaction, or say why not. One
/// that waits for the trader is done with their approval of exactly this
/// change, and with no other.
fn decided(tx: &Connection, by: &By, request: &Request, now: DateTime<Utc>) -> Result<Said<Came>> {
    if request.action == Action::List {
        return Ok(Ok(Came::Listed(shown::list(tx, by)?)));
    }
    let approved = by.asker.approved.as_deref();
    let at = approved.and_then(made_at).unwrap_or(now);
    let asks = by.asker.why(tx).is_some();
    let done = match apply(tx, by, request, at, now)? {
        Ok(done) => done,
        Err(why) => return Ok(Err(why)),
    };
    match approved {
        Some(approved) if approved != mark(&shown::card(tx, by, request, &done)?, at) => {
            return Ok(Err(MOVED_ON.into()))
        }
        None if asks || done.waits(tx, by, request)?.is_some() => return Ok(Err(ASK_FIRST.into())),
        _ => {}
    }
    let used_today = match &done.after {
        Some(after) => limits::used_today(tx, after.id, now)?,
        None => 0,
    };
    Ok(Ok(Came::Changed(Box::new(done), used_today)))
}

/// Carry a call out, or say why not ([`decided`]).
///
/// SECURITY: what the bot is told of an automation names it, when it runs and
/// its bot, in a refusal as well. Those may be the words of a file the trader
/// imported, so the chat that is told them has read text from outside. This is
/// the one place an answer leaves by.
pub async fn carry_out(app: &Arc<AppState>, by: By, request: Request) -> Said<Told> {
    let action = request.action;
    let done = app.blocking(move |ctx| {
        if let Some(why) = no_reader(ctx, &request) {
            return Ok(Err(why.into()));
        }
        let (conn, now) = (ctx.sqlite.conn()?, ctx.now());
        let tx = write_transaction(&conn)?;
        // Before the change, as one that is deleted tells it no more.
        let a_files = shown::names_a_files(&tx, &by, &request)?;
        let chat = by.asker.conversation.filter(|_| a_files);
        let remember = |conn: &Connection| match chat {
            Some(chat) => lasting::remember_outside(conn, chat),
            None => Ok(()),
        };
        let came = decided(&tx, &by, &request, now)?;
        // A refusal takes its change back, and not what the chat has read.
        if came.is_ok() {
            remember(&tx)?;
            tx.commit()?;
        } else {
            tx.rollback()?;
            remember(&conn)?;
        }
        drop(conn);
        Ok(came.map(|came| match came {
            Came::Listed(reply) => Told {
                reply,
                notice: None,
            },
            Came::Changed(done, used_today) => shown::told(ctx, action, &done, used_today, now),
        }))
    });
    let done = done.await.unwrap_or_else(|e| {
        tracing::error!("An automation a bot was asked for was not stored: {}", e);
        Err(NOT_STORED.into())
    });
    if done.is_ok() && action != Action::List {
        events::routines_changed(app);
        if action == Action::Delete {
            events::inbox_changed(app);
        }
    }
    done.map_err(|why| format!("{} {}", action.refused(), why))
}
