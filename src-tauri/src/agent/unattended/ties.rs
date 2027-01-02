//! What an approval was asked under, and when it no longer holds.
//!
//! An order card is about the account and the mode it was asked in. Each
//! paused run keeps what those were ([`AskedUnder`], in
//! [`PausedState`]), and the approval ends,
//! with nothing placed, when one of them is another:
//!
//! - **the mode**: Live and analyzer mode were switched;
//! - **the account**: another broker, or another account of it, is connected.
//!   A broker that is logged out and in again is the same account;
//! - **the app's own session**, for an answer OpenAlgo started itself: no
//!   browser session asked for it, so it is tied to
//!   [`crate::session::of_the_app`], which ends with the last signed-in
//!   browser (a sign-out, a lock, a password change, a fresh start, an
//!   account reset, the daily boundary) and with the process (a restart).
//!   What the trader asked for themselves keeps its rule: its card stays for
//!   whoever signs in next, for its ten minutes;
//! - **the automation**, for the answer of its run: once it is deleted, nothing
//!   its run asked for is given.
//!
//! [`end_if_broken`] asks it of an approval that is being given, so nothing
//! depends on a sweep having run; [`settle`] ends the rest, and those whose
//! time is over, so a page does not offer what cannot be given.

use super::store::{self, Waiting};
use crate::agent::chat::paused_state;
use crate::agent::conversations::store::stamp;
use crate::agent::inbox::store::SettledBy;
use crate::agent::inbox::{self, After, WrotePast};
use crate::agent::routines;
use crate::agent::run::PausedState;
use crate::db::sqlite::write_transaction;
use crate::error::Result;
use crate::state::AppState;
use chrono::{DateTime, Utc};
use rusqlite::Connection;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::sync::Arc;

/// What an approval was asked under.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AskedUnder {
    /// The app's own session, where no trader asked.
    #[serde(default)]
    session: Option<String>,
    analyzer: bool,
    /// None while no broker was connected.
    #[serde(default)]
    account: Option<String>,
}

/// Why an approval holds no longer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Broken {
    Session,
    Mode,
    Account,
    /// The automation whose run asked was deleted.
    Automation,
}

impl Broken {
    /// What the trader is told.
    pub fn words(self) -> &'static str {
        match self {
            Broken::Session => "You signed out, or OpenAlgo restarted, after this was asked, so nothing was done. Ask the bot again.",
            Broken::Mode => "OpenAlgo was switched between live and analyzer mode after this was asked, so nothing was done. Ask the bot again.",
            Broken::Account => "Another broker account was connected after this was asked, so nothing was done. Ask the bot again.",
            Broken::Automation => "The automation that asked this was deleted, so nothing was done.",
        }
    }
}

/// `text`, told apart from any other and not readable: neither a session nor
/// an account id is stored.
fn mark(text: &str) -> String {
    hex::encode(Sha256::digest(text.as_bytes()))
}

/// What holds now.
struct Holds {
    session: Option<String>,
    /// None when it cannot be read: nothing goes live on a guess.
    analyzer: Option<bool>,
    account: Option<String>,
}

impl Holds {
    fn now(app: &AppState) -> Self {
        Self {
            session: session_now(app),
            analyzer: app.sqlite.get_analyze_mode().ok(),
            account: account_now(app),
        }
    }
}

fn session_now(app: &AppState) -> Option<String> {
    crate::session::of_the_app(app).map(|(own, _)| mark(&own))
}

/// The broker account that is connected, told apart from any other and not
/// readable; none while no broker is.
pub fn account_now(app: &AppState) -> Option<String> {
    let session = app.get_broker_session()?;
    Some(mark(&format!("{}\n{}", session.broker_id, session.user_id)))
}

impl AskedUnder {
    /// What a run is asked under that is built now, in `analyzer` mode or
    /// not. `unattended`: OpenAlgo started it.
    pub fn now(app: &AppState, analyzer: bool, unattended: bool) -> Self {
        Self {
            // With no session left it is tied to one that never comes.
            session: unattended.then(|| session_now(app).unwrap_or_default()),
            analyzer,
            account: account_now(app),
        }
    }

    /// Whether it was asked in analyzer mode.
    pub fn analyzer(&self) -> bool {
        self.analyzer
    }

    /// Whether all of it is known and holds now: for an order nobody
    /// approves ([`crate::agent::routines::alone`]). The trader who presses
    /// Approve sees the page they are on, so there a broker that is away is no
    /// other account; here what cannot be told is no yes.
    pub fn holds_whole(&self, app: &AppState) -> bool {
        let now = Holds::now(app);
        let signed_in = self.session.as_ref().is_some_and(|own| !own.is_empty());
        let account = self.account.is_some() && now.account.is_some();
        signed_in && account && self.broken(&now).is_none()
    }

    fn broken(&self, now: &Holds) -> Option<Broken> {
        if self.session.is_some() && self.session != now.session {
            return Some(Broken::Session);
        }
        if now.analyzer != Some(self.analyzer) {
            return Some(Broken::Mode);
        }
        let (asked, now) = (self.account.as_ref()?, now.account.as_ref()?);
        (asked != now).then_some(Broken::Account)
    }
}

/// Why the approval of `paused` holds no longer.
fn broken(conn: &Connection, paused: &PausedState, now: &Holds) -> Result<Option<Broken>> {
    if routines::is_deleted(conn, paused.started_for)? {
        return Ok(Some(Broken::Automation));
    }
    let asked = paused.asked_under.as_ref();
    Ok(asked.and_then(|asked| asked.broken(now)))
}

/// End the approval this resume has claimed when it holds no longer.
pub async fn end_if_broken(
    app: &Arc<AppState>,
    run_id: &str,
    paused: &PausedState,
) -> Result<Option<Broken>> {
    let (run, paused) = (run_id.to_string(), paused.clone());
    let ended = app
        .blocking(move |ctx| {
            let holds = Holds::now(ctx);
            let Some(broken) = broken(&*ctx.sqlite.conn()?, &paused, &holds)? else {
                return Ok(None);
            };
            let end = End {
                run,
                by: SettledBy::Withdrawn,
                why: broken.words(),
            };
            let after = end_all(ctx, &[end], "resuming")?.1;
            Ok(Some((broken, after)))
        })
        .await?;
    let Some((broken, after)) = ended else {
        return Ok(None);
    };
    never_given(app, run_id).await;
    inbox::tell(app, after);
    Ok(Some(broken))
}

/// The trader wrote on in a chat: what that ended, told and in the trail.
pub async fn passed_by(app: &Arc<AppState>, past: WrotePast) {
    for run in &past.runs {
        never_given(app, run).await;
    }
    inbox::tell(app, past.after);
}

/// Nobody approves this run any more, by hand or by voice, and the order
/// trail says so.
async fn never_given(app: &Arc<AppState>, run_id: &str) {
    app.agent.voice().windows.forget(run_id);
    app.agent.approvals().abandoned(app, run_id).await;
}

/// An approval to end, and what its item says.
struct End {
    run: String,
    by: SettledBy,
    why: &'static str,
}

/// End approvals that are in `state`, each with its item, in one transaction:
/// the runs this did end, and what is left to tell.
fn end_all(app: &AppState, ends: &[End], state: &str) -> Result<(Vec<String>, After)> {
    let (now, conn) = (app.now(), app.sqlite.conn()?);
    let tx = write_transaction(&conn)?;
    let (mut runs, mut after) = (Vec::new(), After::default());
    for end in ends {
        if store::expire(&tx, &end.run, state)? {
            after = after.and(inbox::approval_ended(&tx, &end.run, end.by, end.why, now)?);
            runs.push(end.run.clone());
        }
    }
    tx.commit()?;
    Ok((runs, after))
}

/// Why an approval that waits has to end now: its time is over, or what it
/// was asked under is another.
fn over(
    conn: &Connection,
    waits: &Waiting,
    holds: &Holds,
    now: DateTime<Utc>,
) -> Result<Option<(SettledBy, &'static str)>> {
    if waits.expires_at <= stamp(now) {
        return Ok(Some((SettledBy::Timeout, inbox::RAN_OUT)));
    }
    let Some(paused) = paused_state(&waits.pending) else {
        return Ok(None);
    };
    let broken = broken(conn, &paused, holds)?;
    Ok(broken.map(|broken| (SettledBy::Withdrawn, broken.words())))
}

/// End every approval that holds no longer. Each ends once, whoever finds it.
pub async fn settle(app: &Arc<AppState>) {
    let ended = app
        .blocking(|ctx| {
            let waiting = store::paused(&*ctx.sqlite.conn()?)?;
            if waiting.is_empty() {
                return Ok(Default::default());
            }
            let (holds, now) = (Holds::now(ctx), ctx.now());
            let mut ends = Vec::new();
            {
                let conn = ctx.sqlite.conn()?;
                for w in waiting {
                    if let Some((by, why)) = over(&conn, &w, &holds, now)? {
                        let run = w.run_id;
                        ends.push(End { run, by, why });
                    }
                }
            }
            if ends.is_empty() {
                return Ok(Default::default());
            }
            end_all(ctx, &ends, "paused")
        })
        .await;
    match ended {
        Ok((runs, after)) => {
            for run in runs {
                never_given(app, &run).await;
            }
            inbox::tell(app, after);
        }
        Err(e) => tracing::warn!("Agent approvals could not be settled: {}", e),
    }
}
