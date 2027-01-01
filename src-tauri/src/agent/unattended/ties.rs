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
//!   whoever signs in next, for its ten minutes.
//!
//! [`end_if_broken`] asks it of an approval that is being given, so nothing
//! depends on a sweep having run; [`settle`] ends the rest, so a page does
//! not offer what cannot be given.

use super::store;
use crate::agent::chat::paused_state;
use crate::agent::run::PausedState;
use crate::error::Result;
use crate::state::AppState;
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
}

impl Broken {
    /// What the trader is told.
    pub fn words(self) -> &'static str {
        match self {
            Broken::Session => "You signed out, or OpenAlgo restarted, after this was asked, so nothing was done. Ask the bot again.",
            Broken::Mode => "OpenAlgo was switched between live and analyzer mode after this was asked, so nothing was done. Ask the bot again.",
            Broken::Account => "Another broker account was connected after this was asked, so nothing was done. Ask the bot again.",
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

fn account_now(app: &AppState) -> Option<String> {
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

/// End the approval this resume has claimed when it holds no longer.
pub async fn end_if_broken(
    app: &Arc<AppState>,
    run_id: &str,
    paused: &PausedState,
) -> Result<Option<Broken>> {
    let Some(asked) = paused.asked_under.clone() else {
        return Ok(None);
    };
    let run = run_id.to_string();
    let broken = app
        .blocking(move |ctx| {
            let broken = asked.broken(&Holds::now(ctx));
            if broken.is_some() {
                store::expire(&*ctx.sqlite.conn()?, &run, "resuming")?;
            }
            Ok(broken)
        })
        .await?;
    if broken.is_some() {
        never_given(app, run_id).await;
    }
    Ok(broken)
}

/// Nobody approves this run any more, by hand or by voice, and the order
/// trail says so.
async fn never_given(app: &Arc<AppState>, run_id: &str) {
    app.agent.voice().windows.forget(run_id);
    app.agent.approvals().abandoned(app, run_id).await;
}

/// End every approval that holds no longer. Each ends once, whoever finds it.
pub async fn settle(app: &Arc<AppState>) {
    let ended = app
        .blocking(|ctx| {
            let now = Holds::now(ctx);
            let conn = ctx.sqlite.conn()?;
            let mut ended = Vec::new();
            for (run, pending) in store::paused(&conn)? {
                let asked = paused_state(&pending).and_then(|state| state.asked_under);
                let broken = asked.and_then(|asked| asked.broken(&now));
                if broken.is_some() && store::expire(&conn, &run, "paused")? {
                    ended.push(run);
                }
            }
            Ok(ended)
        })
        .await;
    match ended {
        Ok(ended) => {
            for run in ended {
                never_given(app, &run).await;
            }
        }
        Err(e) => tracing::warn!("Agent approvals could not be settled: {}", e),
    }
}
