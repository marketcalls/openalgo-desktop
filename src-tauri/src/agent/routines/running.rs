//! Running automations: what has come due, and one run from its claim to its
//! end (the web's `services/agent/routines.py`).
//!
//! [`Scheduled`] is the clock's source ([`crate::agent::unattended`]). For
//! each automation that is on it finds the newest scheduled time that has no
//! run yet; the earlier ones are passed over, so one that came due many times
//! while OpenAlgo was closed runs once, late. A time more than [`LATE_LIMIT`]
//! late is recorded as missed, one behind a run that still answers or past
//! the daily limit as skipped, and after three runs in a row that could not
//! start the next one waits.
//!
//! **A time runs at most once.** The row of its run is written before
//! anything starts, in one transaction with the switches and the automation
//! as it is then ([`claim`]); a time has one row, so of two that reach for it
//! one gets it. A run that could not start yet gives its row back.
//!
//! **A run whose answer died is found.** Each look asks of every open run
//! whether it answers or waits, and closes one that does neither
//! ([`close_broken`]).
//!
//! What an event or a call started comes here with its row
//! ([`super::calls`]), and goes the same way from there.

use super::alone::Alone;
use super::pages::reading::Kept;
use super::pages::{self as watched, Check};
use super::schedule::TradingDay;
use super::script::run as scripts;
use super::store::runs::{self, NewRun, OpenRun, Source as By, Status};
use super::store::{self, calls, chats, orders, pages, Fields, Routine, Trigger};
use super::{limits, openings, reports, switches, told};
use crate::agent::also_send::deliver::{deliver, Outgoing};
use crate::agent::conversations::store::delete_in;
use crate::agent::events;
use crate::agent::inbox::{self, After};
use crate::agent::unattended::line::{Job, Key, Slot, Work};
use crate::agent::unattended::{
    self, standing, Ended, Opening, Source, Standing, StartedFor, TurnEnd, TurnOrigin, TurnStart,
};
use crate::db::sqlite::write_transaction;
use crate::error::Result;
use crate::services::market_calendar_service::read_session_window;
use crate::session::of_the_app;
use crate::state::AppState;
use async_trait::async_trait;
use chrono::{DateTime, Duration, NaiveDate, Utc};
use rusqlite::Connection;
use std::sync::Arc;

/// A time found later than this after it came is missed.
pub const LATE_LIMIT: Duration = Duration::hours(12);
/// Runs in a row that could not start before the next one is put off.
const FAILURES_BEFORE_SPACING: i64 = 3;
const FIRST_SPACING: Duration = Duration::hours(1);
const LATER_SPACING: Duration = Duration::hours(4);
/// The longest an answer takes to begin, after the longest a script may run
/// ([`super::script`]); a run that has not by then never will.
const BEGINS_WITHIN: Duration = Duration::minutes(7);

pub const BUSY: &str = "Skipped: the run before it was still answering.";
const INTERRUPTED: &str = "OpenAlgo stopped while starting this run.";
const BROKE_OFF: &str = "It broke off: OpenAlgo was closed while it answered.";
const UNANSWERED: &str = "It waited for your approval, which was not given, so nothing was done.";
const UNANSWERED_AFTER: &str =
    "It waited for your approval, which was not given, so nothing more was done after the orders it placed on its own.";
pub(super) const UNREAD: &str =
    "Skipped: you have not approved its code. Open it on the Automations page, read the code and approve it.";
const CHAT_DELETED: &str = "Its chat was deleted before it ended.";
const STOPPED: &str = "It was stopped.";

/// The exchange whose trading days count.
const EXCHANGE: &str = "NSE";

/// Whether NSE trades on a day, by the market calendar. A calendar that
/// cannot be read counts as open: a run on a holiday costs little, and a
/// missing one may cost a day's trading.
pub fn trading_day(app: &AppState, day: NaiveDate) -> bool {
    read_session_window(app, day, EXCHANGE).map_or_else(
        |e| {
            tracing::error!("Could not read the market calendar for {}: {}", day, e);
            true
        },
        |window| window.is_some(),
    )
}

/// The automations of the trader's that have a schedule.
pub struct Scheduled;

/// Names a scheduled run's place in the line.
pub fn key(routine: i64) -> Key {
    Key {
        source: "routine",
        row: routine,
    }
}

#[async_trait]
impl Source for Scheduled {
    fn name(&self) -> &'static str {
        "routine"
    }

    async fn due(&self, app: &Arc<AppState>, user: &str, now: DateTime<Utc>) -> Result<Vec<Work>> {
        close_broken(app, user, now).await?;
        // A report that could not be written is held, and holds up no run.
        if let Err(e) = reports::flush(app, user).await {
            tracing::error!("The reports of automations could not be written: {}", e);
        }
        let user = user.to_string();
        let found = app.blocking(move |ctx| find_due(ctx, &user, now)).await?;
        found.told.tell(app);
        Ok(found.work)
    }

    async fn ended(&self, app: &Arc<AppState>, end: &TurnEnd) {
        if end.started_for.origin != TurnOrigin::Routine {
            return;
        }
        let (end, now) = (end.clone(), app.now());
        let closed = app.blocking(move |ctx| close(&*ctx.sqlite.conn()?, &end, now));
        match closed.await {
            Ok(Some(closed)) => {
                events::routines_changed(app);
                if let Some(report) = closed.report {
                    deliver(app, report).await;
                }
            }
            Ok(None) => {}
            Err(e) => tracing::error!("How an automation's run ended was not kept: {}", e),
        }
    }
}

/// What is left to tell once rows were written.
#[derive(Default)]
pub(super) struct Told {
    pub(super) rows: bool,
    pub(super) inbox: After,
}

impl Told {
    pub(super) fn tell(self, app: &AppState) {
        if self.rows {
            events::routines_changed(app);
        }
        inbox::tell(app, self.inbox);
    }
}

#[derive(Default)]
struct Found {
    work: Vec<Work>,
    told: Told,
}

/// An automation and what the clock reads beside it.
struct Looked {
    routine: Routine,
    last: Option<DateTime<Utc>>,
    running: bool,
    used: i64,
}

fn looked(conn: &Connection, user: &str, now: DateTime<Utc>) -> Result<Vec<Looked>> {
    let mut found = Vec::new();
    for routine in store::scheduled(conn, user)? {
        if !switches::may_run(conn, routine.owner.bot)? {
            continue;
        }
        found.push(Looked {
            last: runs::last_scheduled(conn, routine.id)?,
            running: runs::is_running(conn, routine.id)?,
            used: limits::used_today(conn, routine.id, now)?,
            routine,
        });
    }
    Ok(found)
}

/// What becomes of an automation's newest time.
#[derive(Debug, PartialEq, Eq)]
enum Fate {
    /// Nothing is due, or not yet.
    Nothing,
    Starts(DateTime<Utc>),
    /// It does not run.
    PassedBy(DateTime<Utc>, Why),
}

/// Why a time does not run.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Why {
    /// It is found too late.
    Missed,
    /// The run before it still answers.
    Running,
    /// The daily limit is reached.
    Limit(i64),
    /// The trader has not approved its script as it is now.
    Unread,
    /// It waited too long on the line.
    Line(String),
}

impl Why {
    fn status(&self) -> Status {
        match self {
            Why::Missed => Status::Missed,
            _ => Status::Skipped,
        }
    }

    /// What the row of a time that was due then says.
    fn words(&self, due: DateTime<Utc>) -> String {
        match self {
            Why::Missed => format!(
                "Missed: OpenAlgo was closed, or you were signed out, at {}.",
                openings::ist_label(due)
            ),
            Why::Running => BUSY.into(),
            Why::Limit(runs) => limits::reason(*runs),
            Why::Unread => UNREAD.into(),
            Why::Line(why) => why.clone(),
        }
    }
}

fn spaced_until(routine: &Routine) -> Option<DateTime<Utc>> {
    let gap = match routine.failures {
        FAILURES_BEFORE_SPACING => FIRST_SPACING,
        n if n > FAILURES_BEFORE_SPACING => LATER_SPACING,
        _ => return None,
    };
    Some(routine.failed_at? + gap)
}

fn fate(of: &Looked, now: DateTime<Utc>, trading_day: TradingDay<'_>) -> Fate {
    let routine = &of.routine;
    let Some(schedule) = &routine.fields.schedule else {
        return Fate::Nothing;
    };
    let since = [of.last, routine.due_from].into_iter().flatten();
    let since = since.fold(routine.created_at, Ord::max);
    let Some(due) = schedule.latest_due(now, since, trading_day) else {
        return Fate::Nothing;
    };
    if spaced_until(routine).is_some_and(|until| now < until) {
        return Fate::Nothing;
    }
    let limit = routine.fields.ai_runs_per_day;
    if now - due > LATE_LIMIT {
        Fate::PassedBy(due, Why::Missed)
    } else if of.running {
        Fate::PassedBy(due, Why::Running)
    } else if !routine.script_is_approved() {
        Fate::PassedBy(due, Why::Unread)
    } else if of.used >= limit {
        Fate::PassedBy(due, Why::Limit(limit))
    } else {
        Fate::Starts(due)
    }
}

/// Every automation whose time has come, as work for the line; the times
/// that do not run are recorded.
fn find_due(ctx: &AppState, user: &str, now: DateTime<Utc>) -> Result<Found> {
    let looked = looked(&*ctx.sqlite.conn()?, user, now)?;
    // The calendar has a cache and a connection of its own.
    let open = |day| trading_day(ctx, day);
    let mut found = Found::default();
    for of in looked {
        match fate(&of, now, &open) {
            Fate::Nothing => {}
            Fate::Starts(due) => found.work.push(Work {
                key: key(of.routine.id),
                lane: of.routine.fields.kind().lane(),
                due,
                held: false,
                newer_due_replaces: true,
                job: Arc::new(DueTime {
                    routine: of.routine.id,
                    user: user.to_string(),
                    due,
                }),
            }),
            Fate::PassedBy(due, why) => {
                let conn = ctx.sqlite.conn()?;
                let told = pass_by(&conn, user, of.routine.id, due, &why, now)?;
                found.told.rows = true;
                found.told.inbox = found.told.inbox.and(told);
            }
        }
    }
    Ok(found)
}

/// Whether a time still goes by for `why`, by the automation as it is in this
/// transaction: it was found before, and the trader may have paused or
/// changed it, or raised its limit, since.
fn still_passes(
    tx: &Connection,
    routine: &Routine,
    due: DateTime<Utc>,
    why: &Why,
    now: DateTime<Utc>,
) -> Result<bool> {
    if !routine.fields.enabled
        || !still_due(routine, due)
        || !switches::may_run(tx, routine.owner.bot)?
    {
        return Ok(false);
    }
    Ok(match why {
        Why::Missed | Why::Line(_) => true,
        Why::Running => runs::is_running(tx, routine.id)?,
        Why::Unread => !routine.script_is_approved(),
        Why::Limit(limit) => {
            *limit == routine.fields.ai_runs_per_day
                && limits::used_today(tx, routine.id, now)? >= *limit
        }
    })
}

/// Record a time that will not run, and turn a one-time automation off with
/// it.
fn pass_by(
    conn: &Connection,
    user: &str,
    id: i64,
    due: DateTime<Utc>,
    why: &Why,
    now: DateTime<Utc>,
) -> Result<After> {
    let tx = write_transaction(conn)?;
    let Some(routine) = store::get(&tx, id, user)? else {
        return Ok(After::default());
    };
    if !still_passes(&tx, &routine, due, why, now)? {
        return Ok(After::default());
    }
    let words = why.words(due);
    let time = NewRun {
        routine: routine.id,
        user: &routine.owner.user,
        scheduled_for: due,
        source: By::Schedule,
        status: why.status(),
        outcome: Some(&words),
    };
    let noted = match why {
        Why::Missed => runs::claim(&tx, &time, now)?.is_some(),
        _ => runs::skip(&tx, &time, now)?,
    };
    if !noted {
        return Ok(After::default());
    }
    finish(&tx, &routine)?;
    let told = match why {
        Why::Limit(_) => limits::tell_once(&tx, &routine, now)?,
        Why::Unread => told::code_is_unread(&tx, &routine, now)?,
        _ => After::default(),
    };
    tx.commit()?;
    Ok(told)
}

/// One scheduled time.
struct DueTime {
    routine: i64,
    user: String,
    due: DateTime<Utc>,
}

#[async_trait]
impl Job for DueTime {
    async fn start(&self, app: &Arc<AppState>, slot: Slot) -> bool {
        let (id, user, due, now) = (self.routine, self.user.clone(), self.due, app.now());
        let claimed = app
            .blocking(move |ctx| {
                let conn = ctx.sqlite.conn()?;
                let tx = write_transaction(&conn)?;
                let claimed = claim(&tx, &user, id, By::Schedule, due, now)?;
                tx.commit()?;
                Ok(claimed)
            })
            .await;
        match claimed {
            Ok(Some(run)) => matches!(run.begin(app, slot).await, Begun::Started(_)),
            Ok(None) => false,
            Err(e) => {
                tracing::error!("A run of automation {} could not be claimed: {}", id, e);
                false
            }
        }
    }

    async fn skip(&self, app: &Arc<AppState>, due: DateTime<Utc>, why: &str) {
        let (id, user, why, now) = (self.routine, self.user.clone(), why.to_string(), app.now());
        let noted = app.blocking(move |ctx| {
            let conn = ctx.sqlite.conn()?;
            pass_by(&conn, &user, id, due, &Why::Line(why), now)
        });
        match noted.await {
            Ok(inbox) => Told { rows: true, inbox }.tell(app),
            Err(e) => tracing::error!("A time of automation {} was not recorded: {}", id, e),
        }
    }
}

/// A run with its row and its chat, about to start.
pub struct Claimed {
    pub(super) run: i64,
    pub(super) routine: Routine,
    pub(super) chat: i64,
    pub(super) source: By,
    pub(super) message: String,
    /// Whether it is offered the order tools.
    pub(super) trading: bool,
    /// It places its orders with nobody asked.
    pub(super) alone: Option<Alone>,
    /// Its message quotes somebody outside OpenAlgo.
    pub(super) carries_outside: bool,
    /// What its message tells of: kept once the answer has begun, so that
    /// what could not start is found again.
    pub(super) keeps: Option<Keeps>,
}

/// What the run after this one compares with.
#[derive(Debug, Clone)]
pub(super) enum Keeps {
    /// What the page with this address says now.
    Page(String, Kept),
    /// The newest bar its script has looked at.
    Bar(i64),
}

impl Keeps {
    fn keep(&self, tx: &Connection, routine: i64) -> Result<()> {
        match self {
            Keeps::Page(url, page) => pages::keep(tx, routine, url, page),
            Keeps::Bar(bar) => store::scripts::saw(tx, routine, *bar),
        }
    }
}

/// A run that looks at something first, and asks its bot after that or asks
/// nobody. It has its row, and no chat yet.
#[derive(Debug, Clone)]
pub(super) struct Taken {
    pub(super) run: i64,
    pub(super) routine: i64,
    pub(super) user: String,
    pub(super) source: By,
    /// The time it is for.
    pub(super) at: DateTime<Utc>,
}

impl Taken {
    /// The automation of this run as it is in this transaction, while the run
    /// still goes on: it is to run, and looks at the `same` as before. Any
    /// other run is given back.
    pub(super) fn still(
        &self,
        app: &AppState,
        tx: &Connection,
        same: impl FnOnce(&Fields) -> bool,
        now: DateTime<Utc>,
    ) -> Result<Option<Routine>> {
        let open = runs::get(tx, self.run)?;
        if open.is_none_or(|run| run.status != Status::Starting.as_str()) {
            return Ok(None);
        }
        let Some(routine) = store::get(tx, self.routine, &self.user)? else {
            return Ok(None);
        };
        let here = of_the_app(app).is_some_and(|(_, user)| user == self.user);
        let goes_on =
            here && same(&routine.fields) && may_start(tx, &routine, self.source, self.at, now)?;
        if !goes_on {
            give_back(tx, self.run, self.source)?;
        }
        Ok(goes_on.then_some(routine))
    }
}

/// Give back a run that could not start yet: its time is due again, and one
/// that was called waits again.
pub(super) fn give_back(tx: &Connection, run: i64, source: By) -> Result<()> {
    match source {
        By::Schedule | By::Manual => runs::give_back(tx, run),
        By::Event | By::Webhook => calls::wait_again(tx, run),
    }
}

/// What a run that has its row does first.
pub enum Claim {
    /// It asks the bot.
    Asks(Box<Claimed>),
    /// It reads the page it watches.
    Reads(watched::Look),
    /// It runs its script.
    Runs(scripts::Look),
}

impl Claim {
    /// What a run that looks at something first begins with, in the
    /// transaction that wrote its row; none for one that asks its bot at once.
    pub(super) fn of_a_look(
        tx: &Connection,
        routine: &Routine,
        of: Taken,
    ) -> Result<Option<Claim>> {
        let run = of.run;
        let claim = match (&routine.fields.check, &routine.fields.script) {
            (Some(Check::Url { url }), _) => Claim::Reads(watched::Look {
                url: url.clone(),
                of,
            }),
            (_, Some(script)) => Claim::Runs(scripts::Look {
                script: script.clone(),
                of,
            }),
            _ => return Ok(None),
        };
        pages::reads_first(tx, run)?;
        Ok(Some(claim))
    }

    /// Begin it in `slot`. A page is read, and a script runs, beside the
    /// clock, which waits for neither; its run has begun then, and ends by
    /// itself.
    pub async fn begin(self, app: &Arc<AppState>, slot: Slot) -> Begun {
        let ctx = app.clone();
        let row = match self {
            Claim::Asks(run) => return start(app, *run, slot).await,
            Claim::Reads(look) => {
                let row = look.of.run;
                app.spawn(async move { look.take(&ctx, slot).await });
                row
            }
            Claim::Runs(look) => {
                let row = look.of.run;
                app.spawn(async move { look.take(&ctx, slot).await });
                row
            }
        };
        events::routines_changed(app);
        Begun::Started(row)
    }
}

/// Whether a run for `at` may start, by the automation as it is in this
/// transaction. What the trader starts is held back by their switches alone,
/// and by a script they have not approved.
pub(super) fn may_start(
    tx: &Connection,
    routine: &Routine,
    source: By,
    at: DateTime<Utc>,
    now: DateTime<Utc>,
) -> Result<bool> {
    let wanted = source == By::Manual
        || (routine.fields.enabled
            && still_due(routine, at)
            && limits::used_today(tx, routine.id, now)? < routine.fields.ai_runs_per_day);
    Ok(wanted && routine.script_is_approved() && switches::may_run(tx, routine.owner.bot)?)
}

/// Claim a run of an automation in the caller's transaction, one that asks
/// the bot with a chat of its own; none when it is not to run any more: its
/// time is taken, a run of it answers, or the trader has turned something off
/// since it was found.
pub fn claim(
    tx: &Connection,
    user: &str,
    id: i64,
    source: By,
    at: DateTime<Utc>,
    now: DateTime<Utc>,
) -> Result<Option<Claim>> {
    let Some(routine) = store::get(tx, id, user)? else {
        return Ok(None);
    };
    if !may_start(tx, &routine, source, at, now)? || runs::is_running(tx, id)? {
        return Ok(None);
    }
    let row = NewRun {
        routine: id,
        user,
        scheduled_for: at,
        source,
        status: Status::Starting,
        outcome: None,
    };
    let Some(run) = runs::claim(tx, &row, now)? else {
        return Ok(None);
    };
    let taken = Taken {
        run,
        routine: id,
        user: user.to_string(),
        source,
        at,
    };
    if let Some(look) = Claim::of_a_look(tx, &routine, taken)? {
        return Ok(Some(look));
    }
    let chat = chats::open_for_run(tx, &routine, at, now)?;
    runs::answers_in(tx, run, chat)?;
    // Run now of one that waits for something else is a test: what it waits
    // for has not happened, so it has no order to offer.
    let trial = source == By::Manual && routine.trigger != Trigger::Schedule;
    Ok(Some(Claim::Asks(Box::new(Claimed {
        run,
        chat,
        source,
        message: match trial {
            true => openings::of_a_trial(&routine),
            false => openings::of_a_time(&routine, source, at, now),
        },
        trading: routine.fields.options.trading_enabled && !trial,
        alone: Alone::of_a_run(&routine, run, source, (at, now)),
        carries_outside: false,
        keeps: None,
        routine,
    }))))
}

/// Whether a time that was found due still is: no change since has put it
/// behind the automation.
pub(super) fn still_due(routine: &Routine, at: DateTime<Utc>) -> bool {
    routine.due_from.is_none_or(|from| at > from)
}

/// How starting a run went.
#[derive(Debug, PartialEq, Eq)]
pub enum Begun {
    /// It answers, as this row.
    Started(i64),
    /// Nobody is signed in any more.
    Busy,
    /// Why it did not, for the trader.
    Failed(String),
}

/// Start the answer of a claimed run in `slot`, and record how that went.
pub async fn start(app: &Arc<AppState>, run: Claimed, slot: Slot) -> Begun {
    let options = &run.routine.fields.options;
    let opening = Opening {
        user: run.routine.owner.user.clone(),
        conversation: run.chat,
        started_for: StartedFor {
            origin: TurnOrigin::Routine,
            row: run.run,
        },
        message: run.message.clone(),
        trading: run.trading,
        web_search: options.web_search,
        search_words: Some(run.routine.fields.search_words.clone()),
        carries_outside: run.carries_outside,
        alone: run.alone.clone(),
    };
    let (row, at) = (run.run, app.now());
    let asked = unattended::start(app, &opening, slot).await;
    let begun = match &asked {
        TurnStart::Started { .. } => Begun::Started(row),
        TurnStart::Busy => Begun::Busy,
        TurnStart::Refused(why) => Begun::Failed(why.clone()),
    };
    let settled = app.blocking(move |ctx| settle(&*ctx.sqlite.conn()?, &run, &asked, at));
    match settled.await {
        Ok(inbox) => Told { rows: true, inbox }.tell(app),
        // The next look finds the row and closes it.
        Err(e) => tracing::error!("How a run of an automation began was not kept: {}", e),
    }
    begun
}

/// Record how asking for a run's answer went.
pub(super) fn settle(
    conn: &Connection,
    run: &Claimed,
    asked: &TurnStart,
    now: DateTime<Utc>,
) -> Result<After> {
    let (tx, id) = (write_transaction(conn)?, run.routine.id);
    let told = match asked {
        TurnStart::Started { run_id } => {
            runs::started(&tx, run.run, run_id, now)?;
            calls::forget_said(&tx, run.run)?;
            if let Some(keeps) = &run.keeps {
                keeps.keep(&tx, id)?;
            }
            recovered(&tx, &run.routine, run.source, now)?
        }
        TurnStart::Busy => {
            give_back(&tx, run.run, run.source)?;
            delete_in(&tx, run.chat)?;
            After::default()
        }
        TurnStart::Refused(why) => {
            delete_in(&tx, run.chat)?;
            fail(&tx, run.run, &run.routine, run.source, why, now)?
        }
    };
    tx.commit()?;
    Ok(told)
}

/// A run of an automation has run: what could not before is over, and a time
/// of its schedule is used up.
pub(super) fn recovered(
    tx: &Connection,
    routine: &Routine,
    source: By,
    now: DateTime<Utc>,
) -> Result<After> {
    store::recovered(tx, routine.id)?;
    if let (By::Schedule, Some(ran)) = (source, &routine.fields.schedule) {
        store::spend_run(tx, routine.id, ran)?;
        store::finish_once(tx, routine.id, ran)?;
    }
    told::runs_again(tx, routine.id, now)
}

/// A one-time automation is done once its time was taken.
fn finish(tx: &Connection, routine: &Routine) -> Result<()> {
    match &routine.fields.schedule {
        Some(schedule) => store::finish_once(tx, routine.id, schedule),
        None => Ok(()),
    }
}

/// Record that a run could not start, and tell the trader.
pub(super) fn fail(
    tx: &Connection,
    run: i64,
    routine: &Routine,
    source: By,
    why: &str,
    now: DateTime<Utc>,
) -> Result<After> {
    if !runs::failed(tx, run, why, now)? {
        return Ok(After::default());
    }
    calls::forget_said(tx, run)?;
    if source == By::Schedule {
        finish(tx, routine)?;
    }
    let failures = store::failed(tx, routine.id, now)?;
    // A script that fails once often finds its bars the next time.
    if routine.fields.script.is_some() && failures < FAILURES_BEFORE_SPACING {
        return Ok(After::default());
    }
    told::could_not_run(tx, routine, why, failures, now)
}

/// A run's row says something new.
#[derive(Default)]
struct Closed {
    /// Its report, on its way to the channels the automation also sends to.
    report: Option<Outgoing>,
}

/// A run's answer has ended, or waits for the trader; none when its row says
/// so already.
fn close(conn: &Connection, end: &TurnEnd, now: DateTime<Utc>) -> Result<Option<Closed>> {
    let tx = write_transaction(conn)?;
    let row = end.started_for.row;
    let outcome = match &end.ended {
        // The run goes on with what they decide.
        Ended::Waits => {
            runs::started(&tx, row, &end.run_id, now)?;
            tx.commit()?;
            return Ok(Some(Closed::default()));
        }
        Ended::Answered => None,
        Ended::Stopped => Some(STOPPED.to_string()),
        Ended::Failed(why) => Some(format!("It broke off: {}", why)),
    };
    let closed = runs::ended(&tx, row, &end.run_id, outcome.as_deref(), now)?;
    let report = if closed {
        reports::of_run(&tx, end, now)?
    } else {
        None
    };
    tx.commit()?;
    Ok(closed.then_some(Closed { report }))
}

/// Close every run whose answer neither runs nor waits: it was never told of
/// its end, because its answer died with the app or its approval was not
/// given.
pub async fn close_broken(app: &Arc<AppState>, user: &str, now: DateTime<Utc>) -> Result<()> {
    let owner = user.to_string();
    let open = app
        .blocking(move |ctx| runs::open(&*ctx.sqlite.conn()?, &owner))
        .await?;
    let mut broken = Vec::new();
    for run in open.into_iter().filter(|run| !run.waits) {
        let over = match &run.run_id {
            Some(answer) => standing(app, answer).await? == Standing::Over,
            None => now - run.created_at > BEGINS_WITHIN,
        };
        if over {
            broken.push(run);
        }
    }
    if broken.is_empty() {
        return Ok(());
    }
    let user = user.to_string();
    let (inbox, reports) = app
        .blocking(move |ctx| close_all(&*ctx.sqlite.conn()?, &user, &broken, now))
        .await?;
    Told { rows: true, inbox }.tell(app);
    for report in reports {
        deliver(app, report).await;
    }
    Ok(())
}

fn close_all(
    conn: &Connection,
    user: &str,
    broken: &[OpenRun],
    now: DateTime<Utc>,
) -> Result<(After, Vec<Outgoing>)> {
    let tx = write_transaction(conn)?;
    let (mut told, mut out) = (After::default(), Vec::new());
    for run in broken {
        if let Some(answer) = &run.run_id {
            let why = match (run.chat, run.unanswered) {
                (None, _) => CHAT_DELETED,
                (_, true) if orders::of(&tx, run.id)?.is_empty() => UNANSWERED,
                (_, true) => UNANSWERED_AFTER,
                (_, false) => BROKE_OFF,
            };
            if runs::ended(&tx, run.id, answer, Some(why), now)? {
                out.extend(reports::of_broken(&tx, (run.id, user), now)?);
            }
            continue;
        }
        let Some(routine) = store::get(&tx, run.routine, user)? else {
            continue;
        };
        // It was read before this transaction, and may have begun since.
        let source = match runs::get(&tx, run.id)? {
            Some(row) if row.status != Status::Starting.as_str() => continue,
            row => row.and_then(|row| By::named(&row.source)),
        };
        if let Some(chat) = run.chat {
            chats::drop_empty(&tx, chat)?;
        }
        let source = source.unwrap_or(By::Manual);
        told = told.and(fail(&tx, run.id, &routine, source, INTERRUPTED, now)?);
    }
    tx.commit()?;
    Ok((told, out))
}

#[cfg(test)]
mod tests;
