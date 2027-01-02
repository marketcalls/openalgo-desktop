//! What a call about automations is shown as: to the trader on its card, and
//! to the bot in its answer.

use super::{Action, By, Done, Request, Told, NOTHING};
use crate::agent::bots::store::{self as bots, Owner};
use crate::agent::contract::tool::Card;
use crate::agent::conversations::store::get_conversation;
use crate::agent::reordering::visible;
use crate::agent::routines::ahead;
use crate::agent::routines::alone;
use crate::agent::routines::openings::ist_label;
use crate::agent::routines::pages::{address, Check};
use crate::agent::routines::reports::places;
use crate::agent::routines::running::trading_day;
use crate::agent::routines::script::{Kind, Script};
use crate::agent::routines::store::{self, ReportPlace, ReportTo, Routine, Trigger};
use crate::agent::routines::triggers::described as when;
use crate::agent::transfer::store::is_from_file;
use crate::error::Result;
use crate::state::AppState;
use chrono::{DateTime, Utc};
use rusqlite::Connection;
use serde_json::{json, Map, Value};
use std::collections::BTreeMap;

/// How many next runs the bot is told.
const NEXT_TOLD: usize = 3;
/// What of a card with code the audit trail keeps ([`on_record`]).
const ON_RECORD: [&str; 5] = ["action", "routine", "kind", "chart", "time_limit"];
const OTHERS_NOTE: &str =
    "Another bot's routine can be paused, resumed or deleted from here, never changed.";

/// What the bot is told of a change that took the switch off (the web's
/// words, the page under its name here).
const NO_LONGER_ALONE: &str =
    " It no longer trades on its own: the trader turns that back on in the Automations page.";
/// And the trader.
const ASKS_AGAIN: &str =
    " It no longer trades on its own: turn that on again on the Automations page, if you want it.";

pub(super) fn busiest_day(routine: &Routine) -> usize {
    let schedule = routine.fields.schedule.as_ref();
    schedule.map_or(0, |schedule| schedule.busiest_day())
}

/// The address of the page it watches, whole.
fn page(routine: &Routine) -> Option<&str> {
    match routine.fields.check.as_ref()? {
        Check::Url { url } => Some(url),
        Check::Code => None,
    }
}

/// The chat an automation reports into, where that is not its bot's own.
fn reports_into(tx: &Connection, routine: &Routine) -> Result<Option<String>> {
    Ok(match places::now_to(tx, routine)? {
        ReportTo::Named(ReportPlace::Main) => None,
        ReportTo::Named(ReportPlace::Results) => Some("Its results chat".into()),
        ReportTo::Chat(chat) => {
            let title = get_conversation(tx, chat, &routine.owner.user)?.and_then(|c| c.title);
            Some(match title {
                Some(title) => format!("The chat \"{}\"", visible(&title)),
                None => format!("Chat #{}", chat),
            })
        }
    })
}

/// What a card shows of an automation that a change can change.
fn changeable(tx: &Connection, routine: &Routine) -> Result<Map<String, Value>> {
    let mut args = Map::new();
    args.insert("name".into(), json!(visible(&routine.fields.name)));
    args.insert("when".into(), json!(when(routine)));
    args.insert("task".into(), json!(visible(&routine.fields.task)));
    let limit = routine.fields.ai_runs_per_day;
    args.insert("ai_runs_per_day".into(), json!(limit));
    if let Some(chat) = reports_into(tx, routine)? {
        args.insert("reports_into".into(), json!(chat));
    }
    Ok(args)
}

/// What a card shows of a script: all of it.
fn of_script(script: &Script) -> Map<String, Value> {
    let mut args = Map::new();
    args.insert("code".into(), json!(script.code));
    args.insert("chart".into(), json!(script.chart));
    args.insert("time_limit".into(), json!(script.seconds()));
    args
}

/// What the trader's card shows of a call: the automation as it is stored
/// once they approve, and what of it changes.
pub(super) fn card(tx: &Connection, by: &By, request: &Request, done: &Done) -> Result<Card> {
    let Some(routine) = done.about() else {
        return Ok(unread(request.routine));
    };
    let fields = &routine.fields;
    let names = bot_names(tx, by.user())?;
    let mut args = changeable(tx, routine)?;
    let number = done.before.as_ref().map_or(0, |before| before.id);
    args.insert("action".into(), json!(request.action.as_str()));
    args.insert("routine".into(), json!(number));
    args.insert("bot".into(), json!(names.get(&routine.owner.bot)));
    args.insert(
        "offers_orders".into(),
        json!(fields.options.trading_enabled),
    );
    // Only where it does: what the trader approves here turns it off, unless
    // it is only resumed.
    if alone::is_on(routine) {
        args.insert("trades_alone".into(), json!(true));
    }
    args.insert("web_search".into(), json!(fields.options.web_search));
    // The trader reads the whole address before they approve it.
    if let Some(page) = page(routine) {
        args.insert("watches".into(), json!(visible(page)));
    }
    // No call changes these: a task a bot gives it is answered there too.
    let channels = fields.options.to.labels();
    if !channels.is_empty() {
        args.insert("also_sends_to".into(), json!(channels));
    }
    if fields.kind() != Kind::Ai {
        args.insert("kind".into(), json!(fields.kind().as_str()));
    }
    if let (Action::Code, Some(script)) = (request.action, &fields.script) {
        args.extend(of_script(script));
        args.insert("paused".into(), json!(!fields.enabled));
        let now = done.before.as_ref().and_then(|b| b.fields.script.as_ref());
        if let Some(now) = now {
            args.insert("before".into(), Value::Object(of_script(now)));
        }
    }
    if let (Action::Change, Some(before)) = (request.action, &done.before) {
        args.insert("before".into(), Value::Object(changeable(tx, before)?));
    }
    Ok(Card {
        args,
        unshown: Vec::new(),
    })
}

/// What the audit trail keeps of the trader's answer to a card with code: what
/// runs, on which chart, and the code as its hash. Not its name or its task,
/// which go with the automation.
pub(super) fn on_record(request: &Request, done: &Done, card: &Card) -> Option<Map<String, Value>> {
    let script = done.about()?.fields.script.as_ref()?;
    if request.action != Action::Code {
        return None;
    }
    let mut kept = card.args.clone();
    kept.retain(|field, _| ON_RECORD.contains(&field.as_str()));
    kept.insert("code".into(), json!(format!("sha256 {}", script.hash())));
    Some(kept)
}

/// The card of a call about an automation that is not there, or not theirs.
pub fn unread(number: i64) -> Card {
    let mut args = Map::new();
    args.insert("routine".into(), json!(number));
    Card {
        args,
        unshown: vec!["routine".into()],
    }
}

/// What the bot and the chat are told of a change. Reads the market calendar,
/// so no connection may be held.
pub(super) fn told(
    app: &AppState,
    action: Action,
    done: &Done,
    used_today: i64,
    now: DateTime<Utc>,
) -> Told {
    let Some(routine) = done.about() else {
        return Told {
            reply: NOTHING.into(),
            notice: None,
        };
    };
    let name = visible(&routine.fields.name);
    if action == Action::Delete {
        return Told {
            reply: format!("Deleted routine #{}.", routine.id),
            notice: Some(format!("Deleted the automation {}.", name)),
        };
    }
    let open = |day| trading_day(app, day);
    let next = ahead::next_runs(routine, used_today, NEXT_TOLD, now, &open);
    let next: Vec<String> = next.into_iter().map(ist_label).collect();
    let (line, often) = (line(routine), often(routine));
    let ahead = match next.is_empty() {
        true if routine.trigger != Trigger::Schedule => String::new(),
        true => " It has no time ahead.".to_string(),
        false => format!(" Next: {}.", next.join(", ")),
    };
    let (reply, did) = match action {
        Action::Create => (
            format!(
                "Made {}.{}{} The trader can change it on the Automations page.",
                line, ahead, often
            ),
            "Made",
        ),
        Action::Code if done.before.is_none() => (
            format!("Made {}.{} Its code places no orders.", line, ahead),
            "Made",
        ),
        Action::Code => (
            format!(
                "Saved the code of {}.{} Its name, its task and when it runs stay as they were.",
                line, ahead
            ),
            "Saved the code of",
        ),
        Action::Pause => (format!("Now {}.", line), "Paused"),
        Action::Resume => (format!("Now {}.{}{}", line, ahead, often), "Resumed"),
        _ => (format!("Now {}.{}{}", line, ahead, often), "Changed"),
    };
    let was_alone = done.before.as_ref().is_some_and(alone::is_on);
    let (reply, asks) = match was_alone && !alone::is_on(routine) {
        true => (format!("{}{}", reply, NO_LONGER_ALONE), ASKS_AGAIN),
        false => (reply, ""),
    };
    Told {
        reply,
        notice: Some(format!(
            "{} the automation {}: {}.{}",
            did,
            name,
            when(routine),
            asks
        )),
    }
}

/// How often it runs the AI, where its schedule asks for more than its limit.
fn often(routine: &Routine) -> String {
    let (times, limit) = (busiest_day(routine), routine.fields.ai_runs_per_day);
    // One that looks first asks the bot only for what is new, or never.
    if routine.fields.kind() != Kind::Ai || i64::try_from(times).unwrap_or(i64::MAX) <= limit {
        return String::new();
    }
    format!(
        " It comes due up to {} times a day and starts at most {} AI runs a day, so the rest of each day's runs are skipped.",
        times, limit
    )
}

/// An automation in one line for the bot.
///
/// SECURITY: this goes to the model's provider. An address the trader typed on
/// the page may hold a key, which stays here ([`address::told`]).
fn line(routine: &Routine) -> String {
    let state = if routine.fields.enabled {
        "on"
    } else {
        "paused"
    };
    let offers = match (
        alone::is_on(routine),
        routine.fields.options.trading_enabled,
    ) {
        (true, _) => ", trades on its own",
        (_, true) => ", may offer orders",
        _ => "",
    };
    let watches = match (page(routine), routine.fields.kind()) {
        (Some(page), _) => format!(
            ", asks you only when {} changed",
            address::told(page).address
        ),
        (None, Kind::Check) => ", asks you only when its code raises an alert".into(),
        (None, Kind::Code) => ", runs code and asks you nothing".into(),
        (None, Kind::Ai) => String::new(),
    };
    let unread = match routine.script_is_approved() {
        true => "",
        false => ", does not run until the trader has read its code on the Automations page",
    };
    format!(
        "#{} {} ({}{}): {}{}{}",
        routine.id,
        visible(&routine.fields.name),
        state,
        offers,
        when(routine),
        watches,
        unread
    )
}

/// What each bot of the trader's is called; the built-in one under none.
pub(super) fn bot_names(conn: &Connection, user: &str) -> Result<BTreeMap<Option<i64>, String>> {
    let builtin = bots::get(conn, None, user)?;
    let all = builtin.into_iter().chain(bots::list(conn, user)?);
    Ok(all.map(|bot| (bot.id, bot.name)).collect())
}

/// Whether what the bot is told of a call names an automation of a bot that
/// holds what came from a file: its name, its task and its bot's name may be
/// the file's. A list tells of them all.
pub(super) fn names_a_files(conn: &Connection, by: &By, request: &Request) -> Result<bool> {
    let told = match request.action {
        Action::List => store::of_user(conn, by.user())?,
        _ => store::get(conn, request.routine, by.user())?
            .into_iter()
            .collect(),
    };
    let bots: BTreeMap<Option<i64>, Owner> = told
        .into_iter()
        .map(|one| (one.owner.bot, one.owner))
        .collect();
    for owner in bots.values() {
        if is_from_file(conn, owner)? {
            return Ok(true);
        }
    }
    Ok(false)
}

/// Every automation of the trader's, those of the chat's bot first.
pub(super) fn list(conn: &Connection, by: &By) -> Result<String> {
    let found = store::of_user(conn, by.user())?;
    if found.is_empty() {
        return Ok("The trader has no routines.".into());
    }
    let (names, here) = (bot_names(conn, by.user())?, by.asker.owner.bot);
    let mut by_bot: BTreeMap<(bool, Option<i64>), Vec<String>> = BTreeMap::new();
    for routine in &found {
        let of = routine.owner.bot;
        by_bot
            .entry((of != here, of))
            .or_default()
            .push(line(routine));
    }
    let others = by_bot.keys().any(|(other, _)| *other);
    let mut lines = Vec::new();
    for ((other, of), listed) in by_bot {
        let name = names.get(&of).map_or("A removed bot", String::as_str);
        lines.push(match other {
            true => format!("{}'s:", name),
            false => format!("{} (this chat's bot):", name),
        });
        lines.extend(listed);
    }
    if others {
        lines.push(OTHERS_NOTE.into());
    }
    Ok(lines.join("\n"))
}
