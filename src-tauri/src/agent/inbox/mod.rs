//! What waits on the trader: an approval, a bot's question, a connector's
//! sign-in, something OpenAlgo was to start itself and could not, an alert
//! channel that stopped (the web's `services/agent/inbox.py`).
//!
//! - [`store`] holds the items; [`words`] says what each is about;
//!   [`answering`] is what the trader does with one.
//! - **An item opens where the thing that waits is made**, in the same
//!   transaction: an approval with the pause of its run, a question with the
//!   answer that asks it. What is left to do once that is committed (the
//!   page's event, the alert) is an [`After`], handed to [`tell`].
//! - **It settles once**, by whatever ends it: an answer here or in the
//!   chat, the trader writing on, a time that ran out, a sign-out, another
//!   mode or account ([`ties`](crate::agent::unattended::ties)).
//! - **An approval is the run's**, and the item only shows it. Chat and
//!   Inbox give it through [`chat::resume`](crate::agent::chat::resume),
//!   whose one claim settles the item before the run goes on.
//! - **Only what nobody is there to see is sent out**: an item of an answer
//!   the trader asked for pings no channel.

pub mod answering;
pub mod store;
pub mod words;

use crate::agent::bots::store::bot_names;
use crate::agent::contract::frames::WireId;
use crate::agent::conversations::store as conversations;
use crate::agent::leaving;
use crate::agent::routines::{self, told::DELETED, Withheld};
use crate::agent::run::{Decisions, PausedState};
use crate::agent::unattended::StartedFor;
use crate::error::Result;
use crate::events::{Event, NeedsYou};
use crate::messaging::channels::ChannelName;
use crate::state::AppState;
use chrono::{DateTime, Utc};
use rusqlite::Connection;
use serde_json::{json, Value};
use store::{InChat, Kind, NewItem, SettledBy, Which};
use words::{one_line, PREVIEW_CHARS};

/// Where an item of an answer the trader asked for comes from.
pub const CHAT: &str = "chat";
/// Where the item of an alert channel comes from.
pub const CHANNEL: &str = "channel";

/// The trader wrote on past an approval.
pub const WROTE_PAST: &str = "You wrote in the chat instead, so it was not run.";
const ANSWERED_IN_CHAT: &str = "Answered in the chat.";
pub const RAN_OUT: &str = "It expired unanswered, so nothing was done.";
const ENDED: &str = "This was already answered, or it has ended.";
pub const SIGNED_IN: &str = "You signed in.";

/// What is left to do once items were opened or settled: after the commit,
/// with no connection held.
#[derive(Debug, Default)]
pub struct After {
    changed: bool,
    pings: Vec<NeedsYou>,
}

impl After {
    /// Something changed, and nobody has to be told outside the app.
    pub fn changed(changed: bool) -> Self {
        Self {
            changed,
            pings: Vec::new(),
        }
    }

    /// The alerts that are to go out.
    #[cfg(test)]
    pub fn alerts(&self) -> &[NeedsYou] {
        &self.pings
    }

    pub fn and(mut self, other: After) -> Self {
        self.changed |= other.changed;
        self.pings.extend(other.pings);
        self
    }
}

/// Tell the page, and the alert channels that carry "Needs you".
pub fn tell(app: &AppState, after: After) {
    if after.changed {
        crate::agent::events::inbox_changed(app);
    }
    for mut ping in after.pings {
        ping.subject = leaving::masked(app, &ping.subject);
        ping.text = leaving::masked(app, &ping.text);
        app.bus.publish(Event::AgentNeedsYou(ping));
    }
}

/// Open an item in the caller's transaction. Nothing opens in a chat that
/// was deleted meanwhile.
pub fn open(tx: &Connection, item: &NewItem, now: DateTime<Utc>) -> Result<After> {
    if store::open(tx, item, now)?.is_none() {
        return Ok(After::default());
    }
    let mut after = After::changed(true);
    // The logout of a channel has an alert of its own.
    if item.origin != CHAT && item.kind != Kind::Channel {
        after.pings.push(ping(tx, item)?);
    }
    Ok(after)
}

fn ping(tx: &Connection, item: &NewItem) -> Result<NeedsYou> {
    let bot = match item.conversation {
        Some(chat) => conversations::owner_of(tx, chat)?.and_then(|owner| owner.bot),
        None => item.bot_id,
    };
    Ok(NeedsYou {
        bot: bot_names(tx)?.remove(&bot).unwrap_or_default(),
        kind: item.kind.as_str(),
        origin: item.origin,
        subject: item.subject.clone(),
        text: item.alert.as_ref().unwrap_or(&item.text).clone(),
        skip: item.carried_by.clone(),
    })
}

/// The alert of an item that `channel` was to carry to the trader in its own
/// way and did not take. Every other channel has the one or the other already.
pub fn missed(conn: &Connection, item: &NewItem, channel: ChannelName) -> Result<After> {
    let mut ping = ping(conn, item)?;
    ping.skip = ChannelName::ALL
        .into_iter()
        .filter(|c| *c != channel)
        .collect();
    Ok(After {
        changed: false,
        pings: vec![ping],
    })
}

/// The item of something there is one of at a time
/// ([`NewItem::request_id`]): the open one brought up to date, or a new one.
/// The trader is pinged once per streak.
pub fn open_once(tx: &Connection, item: &NewItem, now: DateTime<Utc>) -> Result<After> {
    if store::refresh(tx, item)? {
        return Ok(After::changed(true));
    }
    open(tx, item, now)
}

fn origin_of(started_for: Option<StartedFor>) -> &'static str {
    started_for.map_or(CHAT, |s| s.origin.as_str())
}

/// Open what an answer leaves for the trader. What is given no more by now,
/// and `why`, leaves nothing that waits: its item is kept as settled, and
/// nobody is alerted (the web's `_open`, of an automation that was deleted).
fn leave(tx: &Connection, item: &NewItem, why: Option<&str>, now: DateTime<Utc>) -> Result<After> {
    let Some(why) = why else {
        return open(tx, item, now);
    };
    if let Some(id) = store::open(tx, item, now)? {
        store::settle(tx, &Which::item(id), SettledBy::Resolved, why, now)?;
    }
    Ok(After::changed(true))
}

fn question_id(id: &WireId) -> Option<i64> {
    match id {
        WireId::Number(id) => Some(*id),
        _ => None,
    }
}

/// A run has just paused: its approval, in the transaction that stores the
/// pause (the web's `approval_paused`).
pub fn approval_asked(
    tx: &Connection,
    paused: &conversations::PausedRow,
    state: &PausedState,
    now: DateTime<Utc>,
) -> Result<After> {
    let of = InChat {
        user: &paused.user_id,
        chat: paused.conversation_id,
        origin: origin_of(state.started_for),
        question: question_id(&state.user_message_id),
    };
    let item = store::approval(tx, &of, &paused.run_id, state, paused.expires_at.clone())?;
    let withheld = routines::withheld(tx, state, now)?;
    leave(tx, &item, withheld.map(Withheld::words), now)
}

/// What an answer that has ended leaves for the trader besides an approval.
#[derive(Debug, Default)]
pub struct Left {
    /// The `question` frames of its cards.
    pub questions: Vec<Value>,
    /// The page of a connector it wanted a sign-in to.
    pub sign_in: Option<String>,
}

/// Who asked the answer, and how: what answering its question goes on with.
#[derive(Debug, Clone)]
pub struct AskedBy {
    pub user: String,
    pub started_for: Option<StartedFor>,
    pub question: WireId,
    /// The switches it was asked with. An answer given in the Inbox may turn
    /// them off and never on.
    pub trading: bool,
    pub web_search: bool,
    pub surface: &'static str,
}

/// An answer has ended: its questions and the sign-in it wanted, in the
/// transaction that stores it (the web's `turn_ended`).
pub fn answer_left(
    tx: &Connection,
    chat: i64,
    by: &AskedBy,
    left: &Left,
    now: DateTime<Utc>,
) -> Result<After> {
    let of = InChat {
        user: &by.user,
        chat,
        origin: origin_of(by.started_for),
        question: question_id(&by.question),
    };
    let gone = routines::is_deleted(tx, by.started_for)?.then_some(DELETED);
    let mut after = After::default();
    for frame in &left.questions {
        let asked = frame["questions"].as_array().cloned().unwrap_or_default();
        let Some(first) = asked.first().and_then(|q| q["question"].as_str()) else {
            continue;
        };
        let mut text = one_line(first, PREVIEW_CHARS);
        if asked.len() > 1 {
            text.push_str(&format!(" (and {} more)", asked.len() - 1));
        }
        let card = json!({
            "questions": asked,
            "trading": by.trading,
            "web_search": by.web_search,
            "surface": by.surface,
            "question_id": by.question,
        });
        let about = frame["id"].as_str().unwrap_or_default();
        let item = store::question(tx, &of, about, &text, card)?;
        after = after.and(leave(tx, &item, gone, now)?);
    }
    // The trader who asked reads it in the answer.
    if let Some(link) = left.sign_in.as_deref().filter(|_| of.origin != CHAT) {
        let item = store::sign_in(tx, &of, link)?;
        after = after.and(leave(tx, &item, gone, now)?);
    }
    Ok(after)
}

/// What the trader wrote in a chat ends there.
#[derive(Debug, Default)]
pub struct WrotePast {
    /// The runs whose approval was passed by, which ends with nothing done.
    pub runs: Vec<String>,
    pub after: After,
}

/// The trader wrote in a chat: its questions are answered, and an approval
/// open in it is passed by, in the transaction that stores what they wrote
/// (the web's `trader_wrote`).
pub fn trader_wrote(tx: &Connection, chat: i64, now: DateTime<Utc>) -> Result<WrotePast> {
    let questions = Which::asked_in(chat, Kind::Question);
    let answered = store::settle(tx, &questions, SettledBy::Trader, ANSWERED_IN_CHAT, now)?;
    let approvals = Which::asked_in(chat, Kind::Approval);
    let past = store::settle(tx, &approvals, SettledBy::Dismissed, WROTE_PAST, now)?;
    Ok(WrotePast {
        runs: conversations::pass_by(tx, chat)?,
        after: After::changed(answered || past),
    })
}

/// How the trader decided, for whoever answers after them.
fn decided(decisions: &Decisions) -> String {
    let approved = decisions.values().filter(|yes| **yes).count();
    match (approved, decisions.len() - approved) {
        (_, 0) => "Approved.".into(),
        (0, _) => "Rejected.".into(),
        (yes, no) => format!("Answered: {} approved, {} rejected.", yes, no),
    }
}

/// The trader has decided on a run, in the transaction that claims it.
pub fn approval_given(
    conn: &Connection,
    run_id: &str,
    decisions: &Decisions,
    now: DateTime<Utc>,
) -> Result<After> {
    let approval = Which::approval_of(run_id);
    store::settle(conn, &approval, SettledBy::Trader, &decided(decisions), now).map(After::changed)
}

/// An approval ended with nothing done, whatever was decided on it: `by`
/// and `why`, in the trader's words.
pub fn approval_ended(
    conn: &Connection,
    run_id: &str,
    by: SettledBy,
    why: &str,
    now: DateTime<Utc>,
) -> Result<After> {
    store::overrule(conn, run_id, by, why, now)?;
    Ok(After::changed(true))
}

/// A connector was signed in to: what asked for it is settled. `link` is its
/// page.
pub fn connector_signed_in(app: &AppState, link: &str) -> Result<()> {
    let sign_ins = Which::sign_ins_at(link);
    let conn = app.sqlite.conn()?;
    let settled = store::settle(&conn, &sign_ins, SettledBy::Resolved, SIGNED_IN, app.now())?;
    drop(conn);
    tell(app, After::changed(settled));
    Ok(())
}

/// The name of an alert channel's item.
fn of_channel(channel: &str) -> String {
    format!("channel:{}", channel)
}

/// An alert channel stopped (the web's `channel_stopped`): one item until it
/// works again. `link` is the page that fixes it.
pub fn channel_stopped(
    app: &AppState,
    user: &str,
    channel: &str,
    subject: &str,
    text: &str,
    link: &str,
) -> Result<()> {
    let item = NewItem {
        link: Some(link.to_string()),
        card: Some(json!({"fix": link, "channel": channel})),
        request_id: Some(of_channel(channel)),
        ..NewItem::new(user, Kind::Channel, CHANNEL, subject, text)
    };
    let conn = app.sqlite.conn()?;
    let tx = crate::db::sqlite::write_transaction(&conn)?;
    let after = open_once(&tx, &item, app.now())?;
    tx.commit()?;
    drop(conn);
    tell(app, after);
    Ok(())
}

/// An alert channel works again, or was given up: `outcome` says which.
pub fn channel_back(app: &AppState, channel: &str, outcome: &str) -> Result<()> {
    let about = of_channel(channel);
    let stopped = Which::about(Kind::Channel, &about);
    let conn = app.sqlite.conn()?;
    let settled = store::settle(&conn, &stopped, SettledBy::Resolved, outcome, app.now())?;
    drop(conn);
    tell(app, After::changed(settled));
    Ok(())
}
