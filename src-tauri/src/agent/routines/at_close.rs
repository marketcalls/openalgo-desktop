//! What of the automations an update's restart or a quit leaves undone, for
//! the two warnings (`services::update::activity`, `services::lifecycle`).

use super::{ahead, limits, running, store, switches};
use crate::error::Result;
use crate::state::AppState;
use chrono::Duration;
use rusqlite::Connection;

/// How far ahead a restart looks: about as long as it takes, with the
/// sign-in after it.
const SOON: Duration = Duration::minutes(10);

/// The automations a restart now would interrupt or make miss a time.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Close {
    /// Runs being started or answering. One that waits for the trader's
    /// approval is kept over a restart, and is none.
    pub running: u32,
    /// Called runs that wait for their turn, and automations with a time
    /// within [`SOON`].
    pub due: u32,
}

/// See [`Close`]. Nothing runs and nothing is due while nobody is signed in.
pub fn close_to_now(app: &AppState) -> Result<Close> {
    let Some((_, user)) = crate::session::of_the_app(app) else {
        return Ok(Close::default());
    };
    let (conn, now) = (app.sqlite.conn()?, app.now());
    let open = store::runs::open(&conn, &user)?;
    let running = open.iter().filter(|r| !r.waits && !r.unanswered).count();
    let waiting = store::calls::waiting(&conn, &user, 0)?.len();
    let mut on = Vec::new();
    for routine in store::scheduled(&conn, &user)? {
        if switches::may_run(&conn, routine.owner.bot)? {
            let used = limits::used_today(&conn, routine.id, now)?;
            on.push((routine, used));
        }
    }
    // The market calendar is read with a connection of its own.
    drop(conn);
    let open = |day| running::trading_day(app, day);
    let comes_due = |(routine, used): &(store::Routine, i64)| {
        let next = ahead::next_runs(routine, *used, 1, now, &open);
        next.first().is_some_and(|at| *at <= now + SOON)
    };
    let due = waiting + on.iter().filter(|one| comes_due(one)).count();
    Ok(Close {
        running: u32::try_from(running).unwrap_or(u32::MAX),
        due: u32::try_from(due).unwrap_or(u32::MAX),
    })
}

/// The names of the automations that are on, for the question at quit.
pub fn that_are_on(conn: &Connection) -> Result<Vec<String>> {
    let mut names = Vec::new();
    for (name, bot) in store::that_are_on(conn)? {
        if switches::may_run(conn, bot)? {
            names.push(name);
        }
    }
    Ok(names)
}

#[cfg(test)]
mod tests;
