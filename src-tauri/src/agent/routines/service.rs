//! What the routes of the Automations page do (the web's
//! `blueprints/agent.py`). Each write is one transaction that reads the
//! automation, checks what the request sets, stores it, and then tells the
//! pages.

use super::checks::Asked;
use super::running::{self, trading_day, Begun, Claim};
use super::schedule::Said;
use super::seen::{self, Seen, NEXT_SHOWN};
use super::store::runs::{self, Source};
use super::store::{self, shown, Fields, ReportTo, Routine, Trigger, NOT_FOUND};
use super::{ahead, changes, checks, switches, told, webhooks};
use crate::agent::also_send::SendTo;
use crate::agent::bots;
use crate::agent::bots::store::Owner;
use crate::agent::conversations::store::get_conversation;
use crate::agent::events;
use crate::agent::reply::Refusal;
use crate::agent::transfer::store::is_from_file;
use crate::agent::unattended::line::Lane;
use crate::db::sqlite::write_transaction;
use crate::error::{AppError, Result};
use crate::state::AppState;
use chrono::{DateTime, Utc};
use rusqlite::Connection;
use serde_json::{json, Map, Value};
use std::sync::Arc;

type Answer = std::result::Result<Value, Refusal>;

/// Names every bot of the trader's where a bot is named.
const ALL_BOTS: &str = "all";

const PAUSED: &str =
    "This automation is paused, so nothing ran. Turn it on in OpenAlgo, Agent, Automations.";
const STILL_RUNNING: &str =
    "The run before is still answering: wait for it to finish, then run it again.";
const NO_BOT: &str = "That bot was deleted, so it takes no automation.";
const NOT_STARTED: &str = "Could not start the run. Try again.";
const HOLDS_A_FILES: &str =
    "This bot holds something that came from a file you imported, which may ask for orders, so its automations cannot trade on their own: each of its orders waits for you. An automation of a bot you made here can.";
const NO_ADDRESS: &str = "Only an automation started by its webhook has an address.";

/// A failure of the trader's request, as `what`; why it failed goes to the log.
fn failed(what: &'static str) -> impl Fn(AppError) -> Refusal {
    move |e| {
        tracing::error!("Automations: {}: {}", what, e);
        Refusal::new(500, what, None)
    }
}

fn not_found() -> Refusal {
    Refusal::new(404, NOT_FOUND, None)
}

fn conflict(why: &str) -> Refusal {
    Refusal::new(409, why, None)
}

fn success(data: Value) -> Answer {
    Ok(json!({"status": "success", "data": data}))
}

/// The bot a request names, or none for every one.
fn scope(bot: &str) -> std::result::Result<Option<Option<i64>>, Refusal> {
    if bot == ALL_BOTS {
        return Ok(None);
    }
    bots::of_ref(bot).map(Some)
}

/// The automations of a bot, or of every one, with what their cards show;
/// refused when the trader has no such bot.
fn of_scope(
    conn: &Connection,
    user: &str,
    scope: Option<Option<i64>>,
    now: DateTime<Utc>,
) -> Result<std::result::Result<Vec<Seen>, Refusal>> {
    let Some(bot) = scope else {
        return cards_of(conn, store::of_user(conn, user)?, now).map(Ok);
    };
    let owner = Owner {
        user: user.to_string(),
        bot,
    };
    if !bots::store::exists(conn, &owner)? {
        return Ok(Err(bots::service::not_found()));
    }
    cards_of(conn, store::of_bot(conn, &owner)?, now).map(Ok)
}

fn cards_of(conn: &Connection, found: Vec<Routine>, now: DateTime<Utc>) -> Result<Vec<Seen>> {
    found
        .into_iter()
        .map(|routine| seen::read(conn, routine, now))
        .collect()
}

/// `GET /agent/api/bots/{ref}/routines`: the automations of a bot, or of
/// every one for `all`, with the switches over them.
pub async fn list(app: &Arc<AppState>, user: &str, bot: &str) -> Answer {
    let (user, scope, now) = (user.to_string(), scope(bot)?, app.now());
    let read = app.blocking(move |ctx| {
        let conn = ctx.sqlite.conn()?;
        let found = match of_scope(&conn, &user, scope, now)? {
            Ok(found) => found,
            Err(refused) => return Ok(Err(refused)),
        };
        let over = switches::states(&conn, &user, scope)?;
        drop(conn);
        let cards: Vec<Value> = found.iter().map(|one| one.to_json(ctx, now)).collect();
        Ok(Ok(
            json!({"status": "success", "data": cards, "automations": over}),
        ))
    });
    read.await.map_err(failed(
        "Could not read the automations. Reload the page to try again.",
    ))?
}

/// Where an automation reports has to be a chat of its bot's own. One chosen
/// before stays, so its other fields can still be changed.
fn check_chat(
    tx: &Connection,
    owner: &Owner,
    chosen: ReportTo,
    before: Option<ReportTo>,
) -> Result<Said<()>> {
    let ReportTo::Chat(id) = chosen else {
        return Ok(Ok(()));
    };
    if before == Some(chosen) {
        return Ok(Ok(()));
    }
    let instead = "Choose main, results or one of this bot's chats.";
    let chat = get_conversation(tx, id, &owner.user)?;
    Ok(match chat {
        None => Err(format!(
            "You have no chat {} to report into. {}",
            id, instead
        )),
        Some(chat) if store::chats::is_of_a_run(tx, id)? || chat.surface != "chat" => Err(format!(
            "Chat {} is not one to report into. {}",
            id, instead
        )),
        Some(chat) if chat.begun_beside_chart() => Err(format!(
            "Chat {} is on the Charts page, where an automation's results are never written. {}",
            id, instead
        )),
        Some(chat) if chat.bot_id != owner.bot => {
            Err(format!("Chat {} belongs to another bot. {}", id, instead))
        }
        Some(_) => Ok(()),
    })
}

/// Why an automation of a bot does not get the switch to trade on its own:
/// what the bot holds from an imported file may be what asks for its orders,
/// so each of them would wait all the same.
fn holds_a_files(
    tx: &Connection,
    owner: &Owner,
    fields: &Fields,
    was_on: bool,
) -> Result<Said<()>> {
    let turned_on = fields.options.may_trade && !was_on;
    Ok(match turned_on && is_from_file(tx, owner)? {
        true => Err(HOLDS_A_FILES.into()),
        false => Ok(()),
    })
}

/// Make an automation for a bot, in the caller's transaction; or why not.
pub fn make(
    tx: &Connection,
    owner: &Owner,
    asked: &Asked,
    now: DateTime<Utc>,
) -> Result<Said<Routine>> {
    // The route looked for the bot before this transaction.
    if !bots::store::exists(tx, owner)? {
        return Ok(Err(NO_BOT.into()));
    }
    let (trigger, fields) = match checks::made(asked, now) {
        Ok(made) => made,
        Err(why) => return Ok(Err(why)),
    };
    if let Err(why) = check_chat(tx, owner, fields.options.report_to, None)? {
        return Ok(Err(why));
    }
    if let Err(why) = holds_a_files(tx, owner, &fields, false)? {
        return Ok(Err(why));
    }
    if store::count(tx, owner)? >= store::PER_BOT {
        return Ok(Err(format!(
            "A bot has at most {} automations.",
            store::PER_BOT
        )));
    }
    if fields.enabled || asked.page.is_some() {
        if let Err(why) = checks::has_read(&fields, None, asked) {
            return Ok(Err(why));
        }
    }
    let made = store::insert(tx, owner, trigger, fields, now)?;
    approved(tx, made, asked).map(Ok)
}

/// Keep that the trader has read the script of an automation that was just
/// written, where the request says so of this very script.
fn approved(tx: &Connection, mut routine: Routine, asked: &Asked) -> Result<Routine> {
    let script = routine.fields.script.as_ref();
    if let Some(script) = script.filter(|script| asked.approves(script)) {
        store::scripts::approve(tx, routine.id, script)?;
        routine.approved_code = Some(script.hash());
    }
    Ok(routine)
}

/// `POST /agent/api/bots/{ref}/routines` (201).
pub async fn create(
    app: &Arc<AppState>,
    user: &str,
    bot: &str,
    values: Map<String, Value>,
) -> Answer {
    let what = "Could not store the automation. Try again.";
    let now = app.now();
    let made = bots::service::of_bot(app, user, bot, what, move |ctx, conn, owner| {
        let asked = match Asked::on_page(ctx, values, &SendTo::default())? {
            Ok(asked) => asked,
            Err(why) => return Ok(Err(Refusal::bad_request(why))),
        };
        let tx = write_transaction(conn)?;
        let mut made = match make(&tx, owner, &asked, now)? {
            Ok(made) => made,
            Err(why) => return Ok(Err(Refusal::bad_request(why))),
        };
        let token = match made.trigger {
            Trigger::Webhook => Some(webhooks::give(&tx, &mut made, now)?),
            _ => None,
        };
        tx.commit()?;
        Ok(Ok((made, token)))
    });
    let (made, token) = made.await?;
    events::routines_changed(app);
    let mut answer = card(app, made, now).await?;
    if let Some(token) = token {
        answer["data"]["address"] = webhooks::address::full(app, &token).into();
    }
    Ok(answer)
}

/// `POST /agent/api/routines/{id}/address`: another address for one that a
/// call starts, shown this once. The one before it stops at once.
pub async fn replace_address(app: &Arc<AppState>, user: &str, id: i64) -> Answer {
    let (what, now) = ("Could not replace the address. Try again.", app.now());
    let token = on_one(app, user, id, what, move |_, tx, mut stored| {
        if stored.trigger != Trigger::Webhook {
            return Ok(Err(Refusal::bad_request(NO_ADDRESS)));
        }
        webhooks::give(tx, &mut stored, now).map(Ok)
    });
    success(json!({"address": webhooks::address::full(app, &token.await?)}))
}

/// An automation that was just written, as its card shows it.
async fn card(app: &Arc<AppState>, routine: Routine, now: DateTime<Utc>) -> Answer {
    let read = app.blocking(move |ctx| {
        let seen = seen::read(&*ctx.sqlite.conn()?, routine, now)?;
        Ok(seen.to_json(ctx, now))
    });
    success(
        read.await
            .map_err(failed("Could not read the automation. Reload the page."))?,
    )
}

/// Do one piece of work on an automation of the trader's, in one
/// transaction, and tell the pages.
async fn on_one<T: Send + 'static>(
    app: &Arc<AppState>,
    user: &str,
    id: i64,
    what: &'static str,
    work: impl FnOnce(&AppState, &Connection, Routine) -> Result<std::result::Result<T, Refusal>>
        + Send
        + 'static,
) -> std::result::Result<T, Refusal> {
    let user = user.to_string();
    let done = app.blocking(move |ctx| {
        let conn = ctx.sqlite.conn()?;
        let tx = write_transaction(&conn)?;
        let Some(routine) = store::get(&tx, id, &user)? else {
            return Ok(Err(not_found()));
        };
        let done = work(ctx, &tx, routine)?;
        if done.is_ok() {
            tx.commit()?;
        }
        Ok(done)
    });
    let done = done.await.map_err(failed(what))??;
    events::routines_changed(app);
    Ok(done)
}

/// Change an automation in the caller's transaction; or why not. `undoable`:
/// the page may take it back.
pub fn change(
    tx: &Connection,
    stored: Routine,
    asked: &Asked,
    undoable: bool,
    now: DateTime<Utc>,
) -> Result<Said<Routine>> {
    let fields = match checks::changed(&stored, asked, now) {
        Ok(fields) => fields,
        Err(why) => return Ok(Err(why)),
    };
    let before = Some(stored.fields.options.report_to);
    if let Err(why) = check_chat(tx, &stored.owner, fields.options.report_to, before)? {
        return Ok(Err(why));
    }
    let was_on = stored.fields.options.may_trade;
    if let Err(why) = holds_a_files(tx, &stored.owner, &fields, was_on)? {
        return Ok(Err(why));
    }
    let written = changes::apply(tx, stored, fields, undoable, now)?;
    approved(tx, written, asked).map(Ok)
}

/// `PATCH /agent/api/routines/{id}`: change the fields the body names.
pub async fn update(
    app: &Arc<AppState>,
    user: &str,
    id: i64,
    values: Map<String, Value>,
) -> Answer {
    let (what, now) = ("Could not change the automation. Try again.", app.now());
    let changed = on_one(app, user, id, what, move |ctx, tx, stored| {
        let asked = match Asked::on_page(ctx, values, &stored.fields.options.to)? {
            Ok(asked) => asked,
            Err(why) => return Ok(Err(Refusal::bad_request(why))),
        };
        Ok(change(tx, stored, &asked, true, now)?.map_err(Refusal::bad_request))
    });
    card(app, changed.await?, now).await
}

/// `POST /agent/api/routines/{id}/undo`: put back what the page's last
/// change replaced.
pub async fn undo(app: &Arc<AppState>, user: &str, id: i64) -> Answer {
    let (what, now) = ("Could not undo the change. Try again.", app.now());
    let undone = on_one(app, user, id, what, move |_, tx, stored| {
        Ok(changes::undo(tx, stored, now)?.map_err(conflict))
    });
    card(app, undone.await?, now).await
}

/// `DELETE /agent/api/routines/{id}`: with its runs. Their chats stay.
pub async fn delete(app: &Arc<AppState>, user: &str, id: i64) -> Answer {
    let (what, now) = ("Could not delete the automation. Try again.", app.now());
    on_one(app, user, id, what, move |_, tx, stored| {
        remove(tx, &stored, now)?;
        Ok(Ok(stored))
    })
    .await?;
    events::inbox_changed(app);
    Ok(json!({"status": "success"}))
}

/// Delete an automation in the caller's transaction, and settle what waits
/// about it.
pub fn remove(tx: &Connection, routine: &Routine, now: DateTime<Utc>) -> Result<()> {
    told::deleted(tx, routine.id, now)?;
    store::delete(tx, routine.id, &routine.owner.user)?;
    Ok(())
}

/// `GET /agent/api/routines/{id}/runs`: the newest first.
pub async fn history(app: &Arc<AppState>, user: &str, id: i64) -> Answer {
    let user = user.to_string();
    let read = app.blocking(move |ctx| {
        let conn = ctx.sqlite.conn()?;
        if store::get(&conn, id, &user)?.is_none() {
            return Ok(None);
        }
        runs::newest(&conn, id, runs::SHOWN).map(Some)
    });
    let found = read.await.map_err(failed("Could not read the runs."))?;
    let found = found.ok_or_else(not_found)?;
    success(found.iter().map(runs::Run::to_json).collect())
}

/// `POST /agent/api/routines/preview` `{schedule}`, in words or as fields:
/// how it reads and when it comes due, before it is saved.
pub async fn preview(app: &Arc<AppState>, values: Map<String, Value>) -> Answer {
    let now = app.now();
    let schedule = checks::schedule_of(values.get("schedule"), now);
    let schedule = schedule.map_err(Refusal::bad_request)?;
    let count = match usize::try_from(schedule.repeat) {
        Ok(runs) if runs > 0 => runs.min(NEXT_SHOWN),
        _ => NEXT_SHOWN,
    };
    let read = app.blocking(move |ctx| {
        let open = |day| trading_day(ctx, day);
        let next = schedule.upcoming(now, &open, count);
        Ok(json!({
            "schedule": schedule.to_json(),
            "described": schedule.describe(),
            "next": next.into_iter().map(|at| shown(Some(at))).collect::<Vec<_>>(),
            "runs_per_day": schedule.busiest_day(),
        }))
    });
    success(
        read.await
            .map_err(failed("Could not read the schedule. Try again."))?,
    )
}

/// `POST /agent/api/routines/texts` `{id, name, task}`, with `id` null for a
/// new one: what the trader reads in the dialog that lets it trade on its own,
/// and `refused`, why it cannot. One judgement: a save makes the same
/// ([`checks::reading`]).
pub async fn read_texts(app: &Arc<AppState>, user: &str, values: Map<String, Value>) -> Answer {
    let user = user.to_string();
    let read = app.blocking(move |ctx| {
        let stored = match values.get("id").filter(|id| !id.is_null()) {
            None => None,
            Some(id) => {
                let conn = ctx.sqlite.conn()?;
                let routine = id.as_i64().map(|id| store::get(&conn, id, &user));
                match routine.transpose()?.flatten() {
                    Some(routine) => Some(routine),
                    None => return Ok(Err(not_found())),
                }
            }
        };
        let asked = Asked {
            values,
            words: None,
            to: None,
            read: None,
            page: None,
        };
        Ok(checks::reading(stored.as_ref(), &asked).map_err(Refusal::bad_request))
    });
    let read = read
        .await
        .map_err(failed("Could not read the task. Try again."))??;
    success(json!({"name": read.name, "task": read.task, "refused": read.refused}))
}

/// `GET /agent/api/bots/{ref}/routines/calendar?start&days`.
pub async fn calendar(
    app: &Arc<AppState>,
    user: &str,
    bot: &str,
    start: Option<&str>,
    days: Option<&str>,
) -> Answer {
    let (user, scope, now) = (user.to_string(), scope(bot)?, app.now());
    let days = ahead::span(start, days, now).map_err(Refusal::bad_request)?;
    let read = app.blocking(move |ctx| {
        let conn = ctx.sqlite.conn()?;
        let found = match of_scope(&conn, &user, scope, now)? {
            Ok(found) => found,
            Err(refused) => return Ok(Err(refused)),
        };
        drop(conn);
        let open = |day| trading_day(ctx, day);
        let shown = found
            .iter()
            .flat_map(|one| ahead::calendar(&one.routine, one.used_today, days, now, &open));
        Ok(Ok(shown.collect::<Vec<_>>()))
    });
    let found = read.await.map_err(failed(
        "Could not read the automations. Reload the page to try again.",
    ))??;
    success(json!(found))
}

/// `GET /agent/api/bots/{ref}/automations`: the switches over them.
pub async fn read_switches(app: &Arc<AppState>, user: &str, bot: &str) -> Answer {
    let (user, scope) = (user.to_string(), scope(bot)?);
    let read = app.blocking(move |ctx| {
        let over = switches::states(&*ctx.sqlite.conn()?, &user, scope)?;
        let gone = over["on"].as_object().is_none_or(Map::is_empty);
        Ok((!gone).then_some(over))
    });
    let what = "Could not read the automation switches. Reload the page to try again.";
    let found = read.await.map_err(failed(what))?;
    success(found.ok_or_else(bots::service::not_found)?)
}

fn on_or_off(values: &Map<String, Value>, field: &str) -> std::result::Result<bool, Refusal> {
    values
        .get(field)
        .and_then(Value::as_bool)
        .ok_or_else(|| Refusal::bad_request(format!("{} must be true or false", field)))
}

/// One of the switches over automations has changed: the pages read them
/// again, and the prices that are watched are read again too.
fn switched(app: &AppState) {
    app.agent.watches().changed();
    events::routines_changed(app);
}

/// `PATCH /agent/api/bots/{ref}/automations` `{on}`.
pub async fn switch_bot(
    app: &Arc<AppState>,
    user: &str,
    bot: &str,
    values: &Map<String, Value>,
) -> Answer {
    let (on, now) = (on_or_off(values, "on")?, app.now());
    let what = "Could not change the automations. Try again.";
    bots::service::of_bot(app, user, bot, what, move |_, conn, owner| {
        let tx = write_transaction(conn)?;
        switches::set_bot(&tx, owner, on, now)?;
        tx.commit()?;
        Ok(Ok(()))
    })
    .await?;
    events::bots_changed(app);
    switched(app);
    success(json!({"on": on}))
}

/// `GET /agent/api/automations/pause`.
pub async fn read_pause(app: &Arc<AppState>) -> Answer {
    let read = app.blocking(|ctx| switches::all_paused(&*ctx.sqlite.conn()?));
    let paused = read
        .await
        .map_err(failed("Could not read Pause all. Try again."))?;
    success(json!({"paused": paused}))
}

/// `PUT /agent/api/automations/pause` `{paused}`.
pub async fn pause_all(app: &Arc<AppState>, values: &Map<String, Value>) -> Answer {
    let (paused, now) = (on_or_off(values, "paused")?, app.now());
    let written = app.blocking(move |ctx| {
        let conn = ctx.sqlite.conn()?;
        let tx = write_transaction(&conn)?;
        switches::set_all_paused(&tx, paused, now)?;
        tx.commit()?;
        Ok(())
    });
    written
        .await
        .map_err(failed("Could not change Pause all. Try again."))?;
    switched(app);
    success(json!({"paused": paused}))
}

/// Claim a run the trader asks for, or say why there is none.
fn claim_now(
    conn: &Connection,
    user: &str,
    id: i64,
    now: DateTime<Utc>,
) -> Result<std::result::Result<Claim, Refusal>> {
    let tx = write_transaction(conn)?;
    let Some(routine) = store::get(&tx, id, user)? else {
        return Ok(Err(not_found()));
    };
    if !switches::may_run(&tx, routine.owner.bot)? {
        return Ok(Err(conflict(PAUSED)));
    }
    if !routine.script_is_approved() {
        return Ok(Err(conflict(checks::READ_ITS_CODE)));
    }
    let Some(claimed) = running::claim(&tx, user, id, Source::Manual, now, now)? else {
        return Ok(Err(conflict(STILL_RUNNING)));
    };
    tx.commit()?;
    Ok(Ok(claimed))
}

/// Whose places a run of an automation takes.
async fn lane_of(app: &Arc<AppState>, user: &str, id: i64) -> std::result::Result<Lane, Refusal> {
    let user = user.to_string();
    let read = app.blocking(move |ctx| store::get(&*ctx.sqlite.conn()?, id, &user));
    let routine = read.await.map_err(failed(NOT_STARTED))?;
    Ok(routine.ok_or_else(not_found)?.fields.kind().lane())
}

/// `POST /agent/api/routines/{id}/run`: a run now, outside its schedule. It
/// goes ahead of those that wait, never past how many may answer at once,
/// and neither counts for the daily limit nor is held back by it.
pub async fn run_now(app: &Arc<AppState>, user: &str, id: i64) -> Answer {
    let now = app.now();
    running::close_broken(app, user, now)
        .await
        .map_err(failed(NOT_STARTED))?;
    let lane = lane_of(app, user, id).await?;
    let slot = app
        .agent
        .unattended()
        .line()
        .claim(lane, now)
        .map_err(|why| Refusal::new(429, why, Some(json!({"kind": "busy"}))))?;
    let owner = user.to_string();
    let claimed = app
        .blocking(move |ctx| claim_now(&*ctx.sqlite.conn()?, &owner, id, now))
        .await
        .map_err(failed(NOT_STARTED))??;
    let run = match claimed.begin(app, slot).await {
        Begun::Started(run) => run,
        Begun::Busy => return Err(conflict(NOT_STARTED)),
        Begun::Failed(why) => return Err(conflict(&why)),
    };
    let read = app.blocking(move |ctx| runs::get(&*ctx.sqlite.conn()?, run));
    let run = read.await.map_err(failed(NOT_STARTED))?;
    success(json!(run.as_ref().map(runs::Run::to_json)))
}
