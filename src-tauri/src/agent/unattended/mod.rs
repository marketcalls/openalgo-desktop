//! Answers OpenAlgo starts itself, in a chat with no page and nobody asking
//! (the web's `services/agent/unattended.py`, `run_queue.py` and `clock.py`):
//! a bot coming back to a chat at a time it set, a price or an order that did
//! what it waited for.
//!
//! - [`start`] starts one; [`line`] is where they wait for each other, and
//!   [`clock`] looks for what has come due. [`ties`] says what an approval
//!   was asked under, and when it no longer holds.
//! - **Adding a kind of work** is a [`Source`] and one line in [`SOURCES`].
//!
//! What holds for every answer started here:
//!
//! - **It is nobody's words.** Its message is stored with its [`TurnOrigin`]
//!   and told apart from the trader's by everything that looks for what they
//!   said ([`typed`](crate::agent::conversations::store::Message::typed)): the web tools and the connectors take their
//!   words from the last message the trader typed, noticing reads none of it,
//!   and nothing is kept for good without a card
//!   ([`Asker::why`](crate::agent::bots::lasting::Asker::why)).
//! - **Every order waits for the trader**, as in an answer they asked for: it
//!   is the same run ([`crate::agent::run`]), with the same tools, guard,
//!   kill switch and limits. Nothing here approves anything, and no answer
//!   starts in a chat past an approval or a question that waits in it. The
//!   one exception comes with its [`Opening`]: a scheduled run of an
//!   automation the trader lets trade on its own
//!   ([`crate::agent::routines::alone`]).
//! - **It runs while somebody is signed in and never otherwise.** It is
//!   started in the app's own session ([`crate::session::of_the_app`]), which
//!   ends with the last signed-in browser: at a sign-out, a lock, a password
//!   change, a fresh start, an account reset and the daily boundary. The
//!   registry then stops it as it stops a browser's answer, and none begins.
//! - **It takes none of the trader's slots**: it holds its own
//!   ([`line::MAX_AI_TURNS`]), so six chats can always answer.

pub mod clock;
pub mod line;
pub mod store;
#[cfg(test)]
mod tests;
pub mod ties;

use crate::agent::chat::{self, Caller, Refusal};
use crate::agent::check_backs::source::CHECK_BACKS;
use crate::agent::routines::alone::Alone;
use crate::agent::usage::ledger::Source as UsedBy;
use crate::agent::watches::expiry::WATCHES;
use crate::error::Result;
use crate::state::AppState;
use async_trait::async_trait;
use chrono::{DateTime, Utc};
use line::{Slot, Work};
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use std::sync::Arc;

/// What starts an answer where the trader did not (the web's
/// `agent_db.MESSAGE_ORIGINS`, without its code runs, which the desktop does
/// not have).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TurnOrigin {
    /// A time a bot set for itself.
    CheckBack,
    /// A price or an order it watched.
    Watch,
    /// A routine of the trader's.
    Routine,
}

impl TurnOrigin {
    /// As it is stored and sent.
    pub fn as_str(self) -> &'static str {
        match self {
            TurnOrigin::CheckBack => "check_back",
            TurnOrigin::Watch => "watch",
            TurnOrigin::Routine => "routine",
        }
    }

    /// What a file says started an answer; none where it says nothing, which
    /// makes the message the trader's own. SECURITY: a word this version does
    /// not know (the web's code runs, or a kind that comes later) is still
    /// nobody's words, so it counts as a routine's.
    pub fn of_file(said: Option<&Value>) -> Option<TurnOrigin> {
        let said = said.filter(|said| !said.is_null())?;
        let known = [TurnOrigin::CheckBack, TurnOrigin::Watch];
        let known = known.into_iter().find(|origin| said == origin.as_str());
        Some(known.unwrap_or(TurnOrigin::Routine))
    }

    /// Who used what the answer cost (the web's `ORIGIN_SOURCES`).
    pub fn used_by(self) -> UsedBy {
        match self {
            TurnOrigin::CheckBack | TurnOrigin::Watch | TurnOrigin::Routine => UsedBy::Routine,
        }
    }
}

/// What an answer was started for. It stays with the run through its
/// approvals, so what ends an hour later is still known for what it is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct StartedFor {
    pub origin: TurnOrigin,
    /// The row of its [`Source`] it was started for.
    pub row: i64,
}

/// An answer to start.
#[derive(Debug, Clone)]
pub struct Opening {
    /// Whose chat it is.
    pub user: String,
    pub conversation: i64,
    pub started_for: StartedFor,
    /// What the bot reads, and the chat shows as OpenAlgo's.
    pub message: String,
    /// Whether it is offered the order tools. Only what the trader had on in
    /// the chat it was set in may be passed here.
    pub trading: bool,
    pub web_search: bool,
    /// What the trader typed when they set it, where its searches are to be
    /// built from that and not from their last message in the chat.
    pub search_words: Option<String>,
    /// [`Opening::message`] holds text from outside OpenAlgo: a webhook's
    /// body, what changed on a page, a broker's own words. The chat has read
    /// it from then on
    /// ([`has_read_outside`](crate::agent::bots::lasting::has_read_outside)),
    /// so what the trader asks there later is not taken for the only voice
    /// in it.
    pub carries_outside: bool,
    /// It may place orders with nobody asked: only a run its own schedule
    /// started on time, of an automation with that switch.
    pub alone: Option<Alone>,
}

/// How asking for an answer went.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TurnStart {
    /// It runs, and holds its slot until it ends.
    Started { run_id: String },
    /// Worth asking again soon: the chat answers, waits for the trader (an
    /// approval, a question), or nobody is signed in any more.
    Busy,
    /// It did not start; why, in words the trader reads.
    Refused(String),
}

impl Opening {
    fn body(&self) -> Map<String, Value> {
        let body = json!({
            "message": self.message,
            "conversation_id": self.conversation,
            "surface": "chat",
            "web_search": self.web_search,
            "trading_enabled": self.trading,
        });
        body.as_object().cloned().unwrap_or_default()
    }
}

/// Start an answer in `slot`, which it holds until it ends; a start that is
/// refused gives the slot back. The answer is a task of the app's, as every
/// answer is.
pub async fn start(app: &Arc<AppState>, opening: &Opening, slot: Slot) -> TurnStart {
    let caller = crate::session::of_the_app(app).map(|(session, user)| Caller {
        user,
        session,
        app: None,
    });
    let Some(caller) = caller.filter(|c| c.user == opening.user) else {
        return TurnStart::Busy;
    };
    match chat::start_unattended(app, &caller, &opening.body(), opening, slot).await {
        Ok(run_id) => TurnStart::Started { run_id },
        Err(refused) => not_started(opening, &refused),
    }
}

fn not_started(opening: &Opening, refused: &Refusal) -> TurnStart {
    // 401: whoever was signed in left while it was being built.
    if refused.status == 401 || chat::is_still_answering(refused) {
        return TurnStart::Busy;
    }
    tracing::warn!(
        "An answer OpenAlgo was to start in conversation {} did not ({})",
        opening.conversation,
        refused.status
    );
    TurnStart::Refused(refused.message().to_string())
}

/// How an answer ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Ended {
    /// The bot said what it had to say.
    Answered,
    /// A call in it waits for the trader. What they decide starts the run
    /// again, and [`Source::ended`] hears of that end too.
    Waits,
    /// It was stopped: by the trader, a sign-out, a quit.
    Stopped,
    /// It broke off; why, as the chat says it.
    Failed(String),
}

/// An answer OpenAlgo started that has ended.
#[derive(Debug, Clone)]
pub struct TurnEnd {
    pub started_for: StartedFor,
    pub user: String,
    pub conversation: i64,
    pub run_id: String,
    pub ended: Ended,
    /// What the bot said, as the chat keeps it; empty when it said nothing.
    pub answer: String,
    /// The tables of what it drew ([`tables_drawn`]), for where the answer is
    /// told as text: its report, and the channels it is also sent to.
    ///
    /// [`tables_drawn`]: crate::agent::data::drawn::tables_drawn
    pub tables: Vec<String>,
}

/// One kind of work OpenAlgo starts itself.
#[async_trait]
pub trait Source: Send + Sync {
    /// Names it in the keys of its work ([`Work::key`]).
    fn name(&self) -> &'static str;

    /// What of `user`'s has come due by `now`, at most [`line::DUE_AT_ONCE`]
    /// and the earliest first. Read again on every look of the clock: what is
    /// not started stays due, so the database is the queue.
    async fn due(&self, app: &Arc<AppState>, user: &str, now: DateTime<Utc>) -> Result<Vec<Work>>;

    /// An answer OpenAlgo started has ended, whichever source started it. It
    /// is in its chat; the chat is not free yet, so this waits for no
    /// network.
    ///
    /// It may come before [`start`] has returned, and it does not come at all
    /// when the app or the answer's task dies. So a source writes the run's
    /// id only to a row that is still claimed, and in [`Source::due`] asks
    /// for every row it has running or waiting whether that holds
    /// ([`standing`]).
    async fn ended(&self, _app: &Arc<AppState>, _end: &TurnEnd) {}
}

/// What a run OpenAlgo started is doing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Standing {
    /// It answers. [`Source::ended`] has not been told.
    Runs,
    /// A call in it waits for the trader.
    Waits,
    /// It neither runs nor waits, and never will again. A row that is not
    /// closed by now was never told: its answer broke off with the app, or
    /// its approval was never given.
    Over,
}

/// What became of a run. Close a row with what it was when it was read
/// (`WHERE status = ..`): the run may have been told of as over meanwhile.
pub async fn standing(app: &Arc<AppState>, run_id: &str) -> Result<Standing> {
    let runs = app.agent.runs();
    if runs.is_live(run_id) {
        return Ok(Standing::Runs);
    }
    let run = run_id.to_string();
    let state = app
        .blocking(move |ctx| store::state_of(&*ctx.sqlite.conn()?, &run))
        .await?;
    Ok(match state.as_deref() {
        Some("paused") => Standing::Waits,
        // Given since the first look at it, which began to run before that.
        _ if runs.is_live(run_id) => Standing::Runs,
        _ => Standing::Over,
    })
}

/// Every kind of work OpenAlgo starts itself, one line each.
pub static SOURCES: &[&dyn Source] = &[
    &WATCHES,
    &CHECK_BACKS,
    &crate::agent::routines::running::Scheduled,
    &crate::agent::routines::calls::Called,
];

/// Tell every source that an answer has ended.
pub async fn ended(app: &Arc<AppState>, end: &TurnEnd) {
    tracing::info!(
        "The {} answer in conversation {} ended ({})",
        end.started_for.origin.as_str(),
        end.conversation,
        match end.ended {
            Ended::Answered => "answered",
            Ended::Waits => "waits for the trader",
            Ended::Stopped => "stopped",
            Ended::Failed(_) => "failed",
        }
    );
    for source in app.agent.unattended().sources() {
        source.ended(app, end).await;
    }
}
