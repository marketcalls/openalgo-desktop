//! An automation that trades on its own: **the one way an order of the
//! Agent's is placed with nobody asked** (the web's `routine_trading.py`).
//!
//! The trader turns it on for one automation, on the Automations page, after a
//! dialog that says what it does ([`super::checks`]). Nothing else does: no
//! tool, no import, no chat app and no setup card; a change of the task, the
//! schedule, the bot's model, its tools or its connectors by anyone but the
//! page turns it off.
//!
//! **Which run** ([`Alone::of_a_run`]): one its own schedule started, at most
//! [`ON_TIME`] late. A webhook's or an event's run, one that watches a page,
//! Run now, a late run, a check-back and every answer after a card ask as they
//! always did, because only the claim of such a run makes an [`Allowance`]
//! and no resumed run has one.
//!
//! **Which calls** ([`crate::agent::run`]'s `unasked`): the order tools alone,
//! each with all its arguments, at most [`CALLS_PER_RUN`] in the run. Anything
//! else that needs an approval waits, with every call beside it.
//!
//! **Each approval reads everything again** ([`Allowance::approve`]), and the
//! order reads it once more right before it is sent ([`Allowance::stopped`]):
//! the automation is there, unchanged, on and has its switch; its bot is there
//! and may trade; the account's trading switch is on and the kill switch off;
//! Pause all is off; analyzer mode, the broker account and the sign-in are the
//! ones the run began with. What cannot be read counts as a no. The first no
//! ends the allowance for the rest of the run ([`Stop`]): its orders wait on a
//! card, which says why.
//!
//! **A decision grows old.** A computer that slept in the middle of a run, or a
//! model that hung, would go on with what it saw hours ago. So each of these
//! readings also asks the clock on the wall: [`LASTS`] after the run was due
//! its allowance is over, and a clock that was set back to before that time is
//! a no as well. An order is sent within [`CHECKED_FOR`] of its approval, or
//! it is refused: the risk guard read its price in between.
//!
//! **Written down or not sent** ([`Allowance::begins`]): the order is on its
//! run's row before it is sent. Nobody was asked, so that record is part of
//! the permission, and an order that cannot be written there is not sent.
//!
//! **Stricter than the web: text from outside ends it.** Once the run has read
//! a web page, a search result, a connector's answer, a file or an event's
//! text, or where its bot holds what came from an imported file, that text may
//! be what asks for the order.
//!
//! Such a run has none of its bot's skills ([`BotScope::no_skills`]): what one
//! says is not what the trader agreed to.
//!
//! An order that nobody approved is refused where its checks could not be made
//! (`tools::orders`), which an approved one is not. One whose answer is lost
//! ends the run ([`LOST`]): it is never tried again.
//!
//! [`BotScope::no_skills`]: crate::agent::contract::tool::BotScope::no_skills

use super::store::orders::{self, Became, OrderCall};
use super::store::runs::{self, Source};
use super::store::{self, Routine, Trigger};
use super::switches;
use crate::agent::bots::lasting::Asker;
use crate::agent::bots::store as bots;
use crate::agent::contract::tool::ToolCtx;
use crate::agent::safety::{approval, limits};
use crate::agent::unattended::ties::AskedUnder;
use crate::db::sqlite::write_transaction;
use crate::error::Result;
use crate::state::AppState;
use chrono::{DateTime, Duration, Utc};
use parking_lot::Mutex;
use rusqlite::Connection;
use serde_json::{Map, Value};

/// The order calls one run may make on its own (the web's `CALLS_PER_RUN`).
pub const CALLS_PER_RUN: usize = 10;
/// How late a run may start and still trade on its own (the web's `ON_TIME`).
pub const ON_TIME: Duration = Duration::minutes(5);
/// How long after its time a run may place orders on its own (the web has no
/// such end).
pub const LASTS: Duration = Duration::minutes(15);
/// How long after its approval an order may be sent. Its checks take a minute
/// at most, so a longer time was one in which the computer slept.
pub const CHECKED_FOR: Duration = Duration::minutes(2);

/// What a run ends with when an order of it had no answer.
pub const LOST: &str = "An order this automation placed on its own had no answer, so it is not known whether your broker has it. OpenAlgo did not try it again and ended this run. Check the order book and your positions.";

/// What a strategy of an automation's own orders is called, before its number.
const STRATEGY: &str = "OpenAlgo Automation ";

/// The strategy the orders an automation places on its own are tagged with, so
/// the order book, the logs and the alerts name it. The model cannot set it.
pub fn strategy_of(routine: i64) -> String {
    format!("{}{}", STRATEGY, routine)
}

/// The number of the automation an order of this strategy was placed by, with
/// nobody asked; none for any other.
pub fn placed_by(strategy: &str) -> Option<i64> {
    strategy.strip_prefix(STRATEGY)?.parse().ok()
}

/// What an order alert says of an order of this strategy.
pub fn alert_line(strategy: &str) -> Option<String> {
    let number = placed_by(strategy)?;
    Some(format!(
        "Placed by automation #{} on its own: nobody was asked.",
        number
    ))
}

/// Whether an automation's scheduled runs trade on their own.
pub fn is_on(routine: &Routine) -> bool {
    let options = &routine.fields.options;
    options.may_trade
        && options.trading_enabled
        && routine.trigger == Trigger::Schedule
        && routine.fields.check.is_none()
}

/// A run that may trade on its own, as it was claimed.
#[derive(Debug, Clone, PartialEq)]
pub struct Alone {
    /// Its row.
    run: i64,
    routine: i64,
    /// The bot it runs with.
    bot: Option<i64>,
    /// The time it was due.
    due: DateTime<Utc>,
    /// When the automation was changed last. A change while the run goes on
    /// ends it, whatever was changed: the run has the task it began with.
    as_of: DateTime<Utc>,
}

impl Alone {
    /// What a run of an automation that was `due` and is started `now` by
    /// `source` may do on its own; none for one that asks.
    pub fn of_a_run(
        routine: &Routine,
        run: i64,
        source: Source,
        (due, now): (DateTime<Utc>, DateTime<Utc>),
    ) -> Option<Alone> {
        let late = now - due;
        let on_time = late >= Duration::zero() && late <= ON_TIME;
        (is_on(routine) && source == Source::Schedule && on_time).then_some(Alone {
            run,
            routine: routine.id,
            bot: routine.owner.bot,
            due,
            as_of: routine.updated_at,
        })
    }

    /// Why what the run decides is too old to go on at `now`.
    fn too_old(&self, now: DateTime<Utc>) -> Option<Stop> {
        let since = now - self.due;
        if since < Duration::zero() {
            return Some(Stop::ClockSetBack);
        }
        (since > LASTS).then_some(Stop::TookLong)
    }
}

/// Why a run does not trade on its own any more.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stop {
    /// It has made its calls, or this step asks for more than are left.
    Spent,
    /// Its time is more than [`LASTS`] ago.
    TookLong,
    /// The clock says that its time is still to come.
    ClockSetBack,
    /// The automation was deleted, paused, changed, or its switch turned off.
    Changed,
    /// Its bot was deleted or archived, or may not trade.
    Bot,
    /// Pause all, or its bot's automations are off.
    Paused,
    /// Trading is off for the account, or the kill switch is on.
    TradingOff,
    /// Analyzer mode, the broker account or the sign-in is another, or cannot
    /// be told.
    Moved,
    /// The run has read text from outside, or its bot holds an imported file's.
    OutsideText,
    /// The trader wrote into the run.
    Followed,
    /// One of these could not be read, or the approval or the order not be
    /// written down.
    Unread,
}

impl Stop {
    /// As the card of the order that waits tells the trader.
    pub fn reason(self) -> &'static str {
        match self {
            Stop::Spent => "This automation trades on its own, but a run makes at most 10 order calls by itself, so you are asked about the rest.",
            Stop::TookLong => "This run took more than 15 minutes, so you are asked.",
            Stop::ClockSetBack => "The clock of this computer was set back while this automation ran, so you are asked.",
            Stop::Changed => "This automation was paused or changed while it ran, so you are asked.",
            Stop::Bot => "The bot of this automation may not trade now, so you are asked.",
            Stop::Paused => "Automations were paused while this one ran, so you are asked.",
            Stop::TradingOff => "Trading by bots was switched off while this automation ran, so you are asked.",
            Stop::Moved => "The mode, the broker account or your sign-in changed while this automation ran, or could not be told, so you are asked.",
            Stop::OutsideText => "This automation trades on its own, but this run has read text from outside OpenAlgo, which may have asked for this order, so you are asked.",
            Stop::Followed => "You wrote into this run, so you are asked about its orders from here on.",
            Stop::Unread => "OpenAlgo could not check whether this automation may still trade on its own, or could not write its order down, so you are asked.",
        }
    }

    /// As the model is told of an order that was stopped right before it was
    /// sent.
    pub fn not_sent(self) -> &'static str {
        match self {
            Stop::Changed | Stop::Paused => "This routine was paused or changed just before the order was sent, so nothing was sent.",
            Stop::Bot | Stop::TradingOff => "Trading was switched off just before the order was sent, so nothing was sent.",
            Stop::TookLong => "More than 15 minutes have passed since this routine's time and the market has moved on, so nothing was sent.",
            Stop::ClockSetBack => "The computer's clock was set back while this routine ran, so nothing was sent.",
            Stop::Moved => "The mode, the broker account or the sign-in changed just before the order was sent, so nothing was sent.",
            _ => "Whether this routine may still trade on its own could not be checked just before the order was sent, so nothing was sent.",
        }
    }
}

#[derive(Debug)]
struct State {
    left: usize,
    stopped: Option<Stop>,
    /// When the last call was let through.
    approved_at: Option<DateTime<Utc>>,
    /// Where the call that is under way stands in the run's row, and it.
    under_way: Option<(usize, OrderCall)>,
    /// An order had no answer.
    lost: bool,
}

/// The approvals one run may still give itself. Made with the run and held by
/// it alone.
#[derive(Debug)]
pub struct Allowance {
    of: Alone,
    /// The mode, the account and the sign-in the run began with.
    under: AskedUnder,
    state: Mutex<State>,
}

/// What is read again at each approval.
struct Asks {
    user: String,
    /// The bot of the chat, and what it has read.
    asker: Asker,
}

impl Allowance {
    pub fn new(of: Alone, under: AskedUnder) -> Allowance {
        Allowance {
            of,
            under,
            state: Mutex::new(State {
                left: CALLS_PER_RUN,
                stopped: None,
                approved_at: None,
                under_way: None,
                lost: false,
            }),
        }
    }

    /// The automation's number.
    pub fn routine(&self) -> i64 {
        self.of.routine
    }

    /// Whether all of `calls` fit into what is left. None is spent where they
    /// do not (the web's `Allowance.take`).
    pub fn has_room(&self, calls: usize) -> std::result::Result<(), Stop> {
        let state = self.state.lock();
        match state.stopped {
            Some(stop) => Err(stop),
            None if calls == 0 || calls > state.left => Err(Stop::Spent),
            None => Ok(()),
        }
    }

    /// End it: every order from here on asks the trader.
    pub fn end(&self, why: Stop) {
        self.state.lock().stopped.get_or_insert(why);
    }

    /// Let one order call through, or say why the trader is asked. `shown` is
    /// what its card would have shown; the approval is in the audit trail
    /// before the call runs, and one that cannot be written there is none.
    pub async fn approve(
        &self,
        ctx: &ToolCtx,
        call_id: &str,
        tool: &str,
        shown: &Map<String, Value>,
    ) -> std::result::Result<(), Stop> {
        if let Some(stop) = self.stopped(ctx).await {
            return Err(stop);
        }
        {
            let mut state = self.state.lock();
            if let Some(stop) = state.stopped {
                return Err(stop);
            }
            state.left = state.left.checked_sub(1).ok_or(Stop::Spent)?;
            state.approved_at = Some(ctx.app.now());
        }
        if approval::by_automation(ctx, self.of.routine, call_id, tool, shown).await {
            return Ok(());
        }
        self.end(Stop::Unread);
        Err(Stop::Unread)
    }

    /// Why the run may not trade on its own any more, read now; none while it
    /// may. The first answer holds for the rest of the run.
    pub async fn stopped(&self, ctx: &ToolCtx) -> Option<Stop> {
        if let Some(stop) = self.state.lock().stopped {
            return Some(stop);
        }
        let asks = Asks {
            user: ctx.user_id.clone(),
            asker: Asker::of(ctx, None),
        };
        let (of, under) = (self.of.clone(), self.under.clone());
        let read = ctx.app.blocking(move |app| stops(app, &of, &under, &asks));
        let stop = read.await.unwrap_or_else(|e| {
            tracing::error!(
                "Whether automation {} may still trade on its own could not be read: {}",
                self.of.routine,
                e
            );
            Some(Stop::Unread)
        });
        if let Some(stop) = stop {
            self.end(stop);
        }
        stop
    }

    /// When the call that runs now was let through: the duplicate window
    /// counts to it.
    pub fn approved_at(&self) -> Option<DateTime<Utc>> {
        self.state.lock().approved_at
    }

    /// An order had no answer, or none yet: the run ends.
    pub fn is_lost(&self) -> bool {
        let state = self.state.lock();
        state.lost || state.under_way.is_some()
    }

    /// Whether the approval of the call that runs now is too old for what was
    /// checked since to still hold.
    pub fn checked_long_ago(&self, now: DateTime<Utc>) -> bool {
        let fresh = |at: DateTime<Utc>| now >= at && now - at <= CHECKED_FOR;
        !self.approved_at().is_some_and(fresh)
    }

    /// A call begins. It is on the run's row before it can be sent, as one
    /// that had no answer; where it cannot be written there, the allowance
    /// ends and the call may not be sent.
    pub async fn begins(
        &self,
        ctx: &ToolCtx,
        tool: &str,
        args: &Map<String, Value>,
    ) -> std::result::Result<(), Stop> {
        let call = OrderCall::about_to(tool, args, ctx.analyzer_mode);
        let (run, row) = (self.of.run, call.clone());
        let kept = ctx.app.blocking(move |app| {
            let conn = app.sqlite.conn()?;
            let tx = write_transaction(&conn)?;
            let place = orders::begins(&tx, run, &row)?;
            tx.commit()?;
            Ok(place)
        });
        let place = match kept.await {
            Ok(Some(place)) => place,
            Ok(None) => {
                tracing::error!("Run {} has no row with room for its order", run);
                self.end(Stop::Unread);
                return Err(Stop::Unread);
            }
            Err(e) => {
                tracing::error!("An order of run {} is not on its row: {}", run, e);
                self.end(Stop::Unread);
                return Err(Stop::Unread);
            }
        };
        self.state.lock().under_way = Some((place, call));
        Ok(())
    }

    /// What became of a call: of the one that began, or of one that was
    /// refused before it did.
    pub async fn came(
        &self,
        ctx: &ToolCtx,
        (tool, args): (&str, &Map<String, Value>),
        became: Became,
        order: Option<String>,
        message: Option<&str>,
    ) {
        let began = {
            let mut state = self.state.lock();
            state.lost |= became == Became::Unknown;
            state.under_way.take()
        };
        let (place, call) = match began {
            Some((place, call)) => (Some(place), call),
            None => (None, OrderCall::about_to(tool, args, ctx.analyzer_mode)),
        };
        let (run, call) = (self.of.run, call.came(became, order, message));
        let kept = ctx.app.blocking(move |app| {
            let conn = app.sqlite.conn()?;
            let tx = write_transaction(&conn)?;
            match place {
                Some(place) => orders::ended(&tx, run, place, &call)?,
                None => orders::begins(&tx, run, &call).map(|_| ())?,
            }
            tx.commit()?;
            Ok(())
        });
        if let Err(e) = kept.await {
            tracing::error!("What became of an order of run {} is not kept: {}", run, e);
        }
    }
}

/// Why a run may not trade on its own, by what is stored now.
fn stops(app: &AppState, of: &Alone, under: &AskedUnder, asks: &Asks) -> Result<Option<Stop>> {
    if let Some(stop) = of.too_old(app.now()) {
        return Ok(Some(stop));
    }
    // These take a connection of their own.
    let limits = limits::read(app);
    if !limits.trading_enabled || limits.kill_switch_engaged {
        return Ok(Some(Stop::TradingOff));
    }
    match limits.kill_switch_path.try_exists() {
        Ok(false) => {}
        Ok(true) => return Ok(Some(Stop::TradingOff)),
        Err(e) => {
            tracing::error!("The Agent kill switch file could not be checked: {}", e);
            return Ok(Some(Stop::Unread));
        }
    }
    if !under.holds_whole(app) {
        return Ok(Some(Stop::Moved));
    }
    let conn = app.sqlite.conn()?;
    if !goes_on(&conn, of, &asks.user)? {
        return Ok(Some(Stop::Changed));
    }
    let bot = bots::get(&conn, of.bot, &asks.user)?;
    if of.bot != asks.asker.owner.bot || !bot.is_some_and(|bot| bot.may_trade && !bot.archived) {
        return Ok(Some(Stop::Bot));
    }
    if !switches::may_run(&conn, of.bot)? {
        return Ok(Some(Stop::Paused));
    }
    Ok(asks.asker.read_outside(&conn).map(|_| Stop::OutsideText))
}

/// Whether the automation is there, has its switch, and is as the run found
/// it; and the run is its, started by its schedule and not over. The clock
/// turns a one-time automation off as its run begins, and one that stops after
/// so many runs with its last: that is no pause of the trader's.
fn goes_on(conn: &Connection, of: &Alone, user: &str) -> Result<bool> {
    let Some(now) = store::get(conn, of.routine, user)? else {
        return Ok(false);
    };
    let schedule = now.fields.schedule.as_ref();
    let used_up = schedule.is_some_and(|s| s.is_once()) || now.runs_left == Some(0);
    let on = now.fields.enabled || used_up;
    if !on || !is_on(&now) || now.updated_at != of.as_of {
        return Ok(false);
    }
    Ok(runs::get(conn, of.run)?.is_some_and(|run| {
        run.routine == of.routine
            && run.source == Source::Schedule.as_str()
            && run.finished_at.is_none()
    }))
}

#[cfg(test)]
mod tests;
