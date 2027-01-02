//! The Inbox's table (migration `151_agent_inbox`; the web's `ag_inbox`).
//!
//! An item is `open` until it is `settled`, once: every write that settles
//! one names the state it must still be in. Whether an approval waits is the
//! run's own state (`ag_paused_run`), which the one claim of it changes; its
//! item follows that, and is listed only while the run waits. So an item
//! that was not settled in time offers nothing that is over.

use super::words::{approval_card, calls_in_words, one_line, subject_of, SUBJECT_CHARS};
use crate::agent::conversations::store::beside_chart::answered_on;
use crate::agent::conversations::store::{iso, stamp};
use crate::agent::run::PausedState;
use crate::agent::unattended::TurnOrigin;
use crate::error::Result;
use crate::messaging::channels::ChannelName;
use chrono::{DateTime, Utc};
use rusqlite::{params, Connection, OptionalExtension, Row};
use serde_json::{json, Value};

/// How many settled items are kept (the web's `INBOX_KEPT`).
const KEPT: i64 = 200;
/// How many open ones are listed (the web's `INBOX_LISTED`).
const LISTED: i64 = 100;

/// Migration `151_agent_inbox`. Ids are never given again: an answer on its
/// way to one item cannot meet another.
pub fn migrate(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS ag_inbox (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            user_id TEXT NOT NULL,
            bot_id INTEGER,
            conversation_id INTEGER,
            kind TEXT NOT NULL,
            origin TEXT NOT NULL,
            subject TEXT NOT NULL,
            text TEXT NOT NULL,
            link TEXT,
            state TEXT NOT NULL DEFAULT 'settled',
            card TEXT,
            run_id TEXT,
            request_id TEXT,
            routine_id INTEGER,
            expires_at TEXT,
            settled_at TEXT,
            settled_by TEXT,
            outcome TEXT,
            created_at TEXT NOT NULL
        );
        CREATE INDEX IF NOT EXISTS ix_ag_inbox_open ON ag_inbox (user_id, state, id);
        CREATE INDEX IF NOT EXISTS ix_ag_inbox_run ON ag_inbox (run_id);
        CREATE INDEX IF NOT EXISTS ix_ag_inbox_conversation ON ag_inbox (conversation_id);",
    )?;
    Ok(())
}

/// What an item asks of the trader (the web's `INBOX_KINDS`, without an
/// engine's and the skills offer, which the desktop does not have).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// A call waits for a decision.
    Approval,
    /// A bot asked something.
    Question,
    /// A connector an answer used wants a sign-in.
    SignIn,
    /// Something OpenAlgo was to start itself could not run.
    Failed,
    /// An alert channel stopped.
    Channel,
}

impl Kind {
    pub fn as_str(self) -> &'static str {
        match self {
            Kind::Approval => "approval",
            Kind::Question => "question",
            Kind::SignIn => "sign_in",
            Kind::Failed => "failed",
            Kind::Channel => "channel",
        }
    }
}

/// Who or what settled an item (the web's `INBOX_SETTLERS`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SettledBy {
    Trader,
    /// Nobody answered in time.
    Timeout,
    /// What it was asked under is gone.
    Withdrawn,
    /// What it was about is well again.
    Resolved,
    Dismissed,
}

impl SettledBy {
    fn as_str(self) -> &'static str {
        match self {
            SettledBy::Trader => "trader",
            SettledBy::Timeout => "timeout",
            SettledBy::Withdrawn => "turn_end",
            SettledBy::Resolved => "resolved",
            SettledBy::Dismissed => "dismissed",
        }
    }
}

/// An item to open.
#[derive(Debug, Clone)]
pub struct NewItem {
    pub user: String,
    /// Whose it is where no chat says so.
    pub bot_id: Option<i64>,
    pub conversation: Option<i64>,
    pub kind: Kind,
    /// Where it comes from: [`super::CHAT`], a
    /// [`TurnOrigin`](crate::agent::unattended::TurnOrigin), [`super::CHANNEL`].
    pub origin: &'static str,
    pub subject: String,
    pub text: String,
    /// What its alert says in place of `text`, where that was masked before
    /// the item opens. Not kept.
    pub alert: Option<String>,
    pub link: Option<String>,
    pub card: Option<Value>,
    pub run_id: Option<String>,
    /// What it is about, for an item there is one of at a time.
    pub request_id: Option<String>,
    pub routine_id: Option<i64>,
    pub expires_at: Option<String>,
    /// Channels that carry it to the trader themselves, so that no alert of it
    /// goes there. Not kept.
    pub carried_by: Vec<ChannelName>,
}

impl NewItem {
    /// An item with nothing but what it says.
    pub fn new(user: &str, kind: Kind, origin: &'static str, subject: &str, text: &str) -> Self {
        Self {
            user: user.to_string(),
            bot_id: None,
            conversation: None,
            kind,
            origin,
            subject: one_line(subject, SUBJECT_CHARS),
            text: text.to_string(),
            alert: None,
            link: None,
            card: None,
            run_id: None,
            request_id: None,
            routine_id: None,
            expires_at: None,
            carried_by: Vec::new(),
        }
    }
}

/// One item as it is kept.
#[derive(Debug, Clone)]
pub struct Item {
    pub id: i64,
    pub bot_id: Option<i64>,
    pub conversation: Option<i64>,
    pub kind: String,
    pub origin: String,
    pub subject: String,
    pub text: String,
    pub link: Option<String>,
    pub card: Value,
    pub run_id: Option<String>,
    pub request_id: Option<String>,
    pub routine_id: Option<i64>,
    pub open: bool,
    pub expires_at: Option<String>,
    pub settled_at: Option<String>,
    pub settled_by: Option<String>,
    pub outcome: Option<String>,
    pub created_at: String,
    /// The surface of its chat, and where that was begun.
    surface: Option<String>,
    opened_on: Option<String>,
    /// What an approval's run keeps, with its session.
    pub paused: Option<(PausedState, String)>,
}

/// Whether an item waits now (`?1`): an approval does while its run waits.
macro_rules! waits {
    () => {
        "i.state = 'open' AND (i.kind <> 'approval' OR (p.state = 'paused' AND p.expires_at > ?1))"
    };
}

/// The one reading of items, `?1` being now. An item's bot is its chat's,
/// while it has one.
macro_rules! items {
    ($($which:expr),+) => {
        concat!(
            "SELECT i.id,
                CASE WHEN i.conversation_id IS NULL THEN i.bot_id ELSE c.bot_id END,
                i.conversation_id, i.kind, i.origin, i.subject, i.text, i.link, i.card,
                i.run_id, i.request_id, i.routine_id, ",
            waits!(),
            ", i.expires_at, i.settled_at, i.settled_by, i.outcome, i.created_at, c.surface,
                CASE WHEN i.kind = 'approval' THEN p.pending END, p.session_id, c.opened_on
            FROM ag_inbox i
            LEFT JOIN ag_conversation c ON c.id = i.conversation_id
            LEFT JOIN ag_paused_run p ON p.run_id = i.run_id
            WHERE ",
            $($which),+
        )
    };
}

impl Item {
    fn from_row(r: &Row<'_>) -> rusqlite::Result<Item> {
        let card: Option<String> = r.get(8)?;
        let pending: Option<String> = r.get(19)?;
        let session: Option<String> = r.get(20)?;
        Ok(Item {
            id: r.get(0)?,
            bot_id: r.get(1)?,
            conversation: r.get(2)?,
            kind: r.get(3)?,
            origin: r.get(4)?,
            subject: r.get(5)?,
            text: r.get(6)?,
            link: r.get(7)?,
            card: card
                .and_then(|c| serde_json::from_str(&c).ok())
                .unwrap_or_else(|| json!({})),
            run_id: r.get(9)?,
            request_id: r.get(10)?,
            routine_id: r.get(11)?,
            open: r.get::<_, Option<bool>>(12)?.unwrap_or(false),
            expires_at: r.get(13)?,
            settled_at: r.get(14)?,
            settled_by: r.get(15)?,
            outcome: r.get(16)?,
            created_at: r.get(17)?,
            surface: r.get(18)?,
            opened_on: r.get(21)?,
            paused: pending
                .and_then(|p| serde_json::from_str(&p).ok())
                .map(|state| (state, session.unwrap_or_default())),
        })
    }

    pub fn is(&self, kind: Kind) -> bool {
        self.kind == kind.as_str()
    }

    /// Where its chat is answered: a spoken chat has no page of its own.
    fn answered_on(&self) -> Option<&str> {
        let surface = self.surface.as_deref()?;
        Some(match answered_on(surface, self.opened_on.as_deref()) {
            "voice" => "chat",
            page => page,
        })
    }

    /// The web's `inbox_item_to_dict`.
    pub fn to_json(&self) -> Value {
        let card = match &self.paused {
            Some((paused, session)) => approval_card(paused, session),
            None => self.card.clone(),
        };
        json!({
            "id": self.id,
            "bot_id": self.bot_id,
            "conversation_id": self.conversation,
            "kind": self.kind,
            "origin": self.origin,
            "subject": self.subject,
            "text": self.text,
            "link": self.link,
            "card": card,
            "run_id": self.run_id,
            "request_id": self.request_id,
            "routine_id": self.routine_id,
            "state": if self.open { "open" } else { "settled" },
            "expires_at": self.expires_at.as_deref().map(iso),
            "settled_at": self.settled_at.as_deref().map(iso),
            "settled_by": self.settled_by,
            "outcome": self.outcome,
            "created_at": iso(&self.created_at),
            "surface": self.answered_on(),
        })
    }
}

/// Open an item and drop the oldest settled ones past [`KEPT`]; its id, or
/// none when its chat was deleted meanwhile. In the caller's transaction.
pub fn open(tx: &Connection, item: &NewItem, now: DateTime<Utc>) -> Result<Option<i64>> {
    if let Some(chat) = item.conversation {
        let there = "SELECT EXISTS (SELECT 1 FROM ag_conversation WHERE id = ?1)";
        if !tx.query_row(there, [chat], |r| r.get::<_, bool>(0))? {
            return Ok(None);
        }
    }
    tx.execute(
        "INSERT INTO ag_inbox
            (user_id, bot_id, conversation_id, kind, origin, subject, text, link, state, card,
             run_id, request_id, routine_id, expires_at, created_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, 'open', ?9, ?10, ?11, ?12, ?13, ?14)",
        params![
            item.user,
            item.bot_id,
            item.conversation,
            item.kind.as_str(),
            item.origin,
            item.subject,
            item.text,
            item.link,
            item.card.as_ref().map(Value::to_string),
            item.run_id,
            item.request_id,
            item.routine_id,
            item.expires_at,
            stamp(now)
        ],
    )?;
    let id = tx.last_insert_rowid();
    tx.execute(
        "DELETE FROM ag_inbox WHERE user_id = ?1 AND state = 'settled' AND id <= COALESCE(
            (SELECT id FROM ag_inbox WHERE user_id = ?1 AND state = 'settled'
             ORDER BY id DESC LIMIT 1 OFFSET ?2), 0)",
        params![item.user, KEPT],
    )?;
    Ok(Some(id))
}

/// What a message that started an answer is about; the chat's title when the
/// message is gone, and empty with neither.
fn subject_in(tx: &Connection, chat: i64, question: Option<i64>) -> Result<String> {
    let asked: Option<String> = tx
        .query_row(
            "SELECT content FROM ag_message
             WHERE conversation_id = ?1 AND role = 'user'
             ORDER BY id = ?2 DESC, id DESC LIMIT 1",
            params![chat, question],
            |r| r.get(0),
        )
        .optional()?;
    let said = asked.map(|a| subject_of(&a)).filter(|s| !s.is_empty());
    if let Some(said) = said {
        return Ok(said);
    }
    let title: Option<Option<String>> = tx
        .query_row(
            "SELECT title FROM ag_conversation WHERE id = ?1",
            [chat],
            |r| r.get(0),
        )
        .optional()?;
    Ok(one_line(
        &title.flatten().unwrap_or_default(),
        SUBJECT_CHARS,
    ))
}

/// A question or an approval of a chat: whose it is and what it is about.
pub struct InChat<'a> {
    pub user: &'a str,
    pub chat: i64,
    pub origin: &'static str,
    /// The message its answer was asked with.
    pub question: Option<i64>,
}

impl InChat<'_> {
    fn item(&self, tx: &Connection, kind: Kind, or: &str, text: &str) -> Result<NewItem> {
        let subject = subject_in(tx, self.chat, self.question)?;
        let subject = if subject.is_empty() { or } else { &subject };
        Ok(NewItem {
            conversation: Some(self.chat),
            ..NewItem::new(self.user, kind, self.origin, subject, text)
        })
    }
}

/// The item of a run that has just paused, in the transaction that stores
/// the pause.
pub fn approval(
    tx: &Connection,
    of: &InChat<'_>,
    run_id: &str,
    paused: &PausedState,
    expires_at: String,
) -> Result<NewItem> {
    let text = calls_in_words(paused);
    Ok(NewItem {
        run_id: Some(run_id.to_string()),
        expires_at: Some(expires_at),
        ..of.item(tx, Kind::Approval, "A call waits on you", &text)?
    })
}

/// The item of a question a bot asked, in the transaction that stores the
/// answer that asks it.
pub fn question(
    tx: &Connection,
    of: &InChat<'_>,
    request_id: &str,
    first: &str,
    card: Value,
) -> Result<NewItem> {
    Ok(NewItem {
        request_id: Some(request_id.to_string()),
        card: Some(card),
        ..of.item(tx, Kind::Question, "A question for you", first)?
    })
}

/// The item of a connector that wants a sign-in.
pub fn sign_in(tx: &Connection, of: &InChat<'_>, link: &str) -> Result<NewItem> {
    let text = "A connector this run uses needs you to sign in. Open its page to sign in.";
    Ok(NewItem {
        link: Some(link.to_string()),
        card: Some(json!({"fix": link})),
        ..of.item(tx, Kind::SignIn, "A sign-in waits on you", text)?
    })
}

/// What waits on a trader now.
pub struct Listing {
    pub rows: Vec<Item>,
    /// How many wait, the ones past the list included.
    pub count: i64,
}

/// What waits on `user`, newest first.
pub fn waiting(conn: &Connection, user: &str, now: DateTime<Utc>) -> Result<Listing> {
    let at = stamp(now);
    let rows = conn
        .prepare(items!(
            waits!(),
            " AND i.user_id = ?2 ORDER BY i.id DESC LIMIT ?3"
        ))?
        .query_map(params![at, user, LISTED], Item::from_row)?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let count = conn.query_row(
        concat!(
            "SELECT COUNT(*) FROM ag_inbox i LEFT JOIN ag_paused_run p ON p.run_id = i.run_id
             WHERE ",
            waits!(),
            " AND i.user_id = ?2"
        ),
        params![at, user],
        |r| r.get(0),
    )?;
    Ok(Listing { rows, count })
}

/// What waits in one chat, oldest first (the web's `open_items_in`).
pub fn waiting_in(conn: &Connection, chat: i64, now: DateTime<Utc>) -> Result<Vec<Item>> {
    let rows = conn
        .prepare(items!(
            waits!(),
            " AND i.conversation_id = ?2 ORDER BY i.id"
        ))?
        .query_map(params![stamp(now), chat], Item::from_row)?
        .collect::<rusqlite::Result<_>>()?;
    Ok(rows)
}

/// One of `user`'s items, open or settled.
pub fn of_user(conn: &Connection, user: &str, id: i64, now: DateTime<Utc>) -> Result<Option<Item>> {
    let sql = items!("i.id = ?2 AND i.user_id = ?3");
    Ok(conn
        .query_row(sql, params![stamp(now), id, user], Item::from_row)
        .optional()?)
}

/// The approval `user` is asked for by a run that waits; none when it waits no
/// more.
pub fn approval_of(
    conn: &Connection,
    user: &str,
    run_id: &str,
    now: DateTime<Utc>,
) -> Result<Option<Item>> {
    let sql = items!(
        "i.user_id = ?2 AND i.run_id = ?3 AND i.kind = 'approval'
         ORDER BY i.id DESC LIMIT 1"
    );
    let found = conn
        .query_row(sql, params![stamp(now), user, run_id], Item::from_row)
        .optional()?;
    Ok(found.filter(|item| item.open))
}

/// The question `user` is asked under this name ([`NewItem::request_id`]), open
/// or not.
pub fn question_named(
    conn: &Connection,
    user: &str,
    name: &str,
    now: DateTime<Utc>,
) -> Result<Option<Item>> {
    let sql = items!(
        "i.user_id = ?2 AND i.request_id = ?3 AND i.kind = 'question'
         ORDER BY i.id DESC LIMIT 1"
    );
    Ok(conn
        .query_row(sql, params![stamp(now), user, name], Item::from_row)
        .optional()?)
}

/// How the item `id` ended, in the transaction that claims the run it is
/// about: none while it is open and that run's.
pub fn ended(conn: &Connection, id: i64, run_id: &str) -> Result<Option<Option<String>>> {
    let item: Option<(bool, Option<String>)> = conn
        .query_row(
            "SELECT state = 'open' AND run_id = ?2, outcome FROM ag_inbox WHERE id = ?1",
            params![id, run_id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?;
    Ok(match item {
        Some((true, _)) => None,
        Some((false, how)) => Some(how),
        None => Some(None),
    })
}

/// Which open items to settle: what is named must all match.
#[derive(Default)]
pub struct Which<'a> {
    id: Option<i64>,
    kind: Option<Kind>,
    run: Option<&'a str>,
    about: Option<&'a str>,
    link: Option<&'a str>,
    chat: Option<i64>,
    routine: Option<i64>,
}

impl<'a> Which<'a> {
    pub fn item(id: i64) -> Self {
        Self {
            id: Some(id),
            ..Self::default()
        }
    }

    pub fn approval_of(run: &'a str) -> Self {
        Self {
            kind: Some(Kind::Approval),
            run: Some(run),
            ..Self::default()
        }
    }

    /// What is about one thing ([`NewItem::request_id`]).
    pub fn about(kind: Kind, what: &'a str) -> Self {
        Self {
            kind: Some(kind),
            about: Some(what),
            ..Self::default()
        }
    }

    pub fn sign_ins_at(link: &'a str) -> Self {
        Self {
            kind: Some(Kind::SignIn),
            link: Some(link),
            ..Self::default()
        }
    }

    pub fn asked_in(chat: i64, kind: Kind) -> Self {
        Self {
            kind: Some(kind),
            chat: Some(chat),
            ..Self::default()
        }
    }

    /// What is about an automation; of one kind, or all of it.
    pub fn of_routine(routine: i64, kind: Option<Kind>) -> Self {
        Self {
            kind,
            routine: Some(routine),
            ..Self::default()
        }
    }
}

/// Settle what is open of `which`, once: true for whoever did.
pub fn settle(
    conn: &Connection,
    which: &Which<'_>,
    by: SettledBy,
    outcome: &str,
    now: DateTime<Utc>,
) -> Result<bool> {
    let settled = conn.execute(
        "UPDATE ag_inbox SET state = 'settled', settled_at = ?1, settled_by = ?2, outcome = ?3
         WHERE state = 'open'
           AND (?4 IS NULL OR id = ?4) AND (?5 IS NULL OR kind = ?5)
           AND (?6 IS NULL OR run_id = ?6) AND (?7 IS NULL OR request_id = ?7)
           AND (?8 IS NULL OR link = ?8) AND (?9 IS NULL OR conversation_id = ?9)
           AND (?10 IS NULL OR routine_id = ?10)",
        params![
            stamp(now),
            by.as_str(),
            outcome,
            which.id,
            which.kind.map(Kind::as_str),
            which.run,
            which.about,
            which.link,
            which.chat,
            which.routine
        ],
    )?;
    Ok(settled > 0)
}

/// Settle what the runs of an automation asked in their chats: questions and
/// sign-ins. What the trader's own message there led to is theirs.
pub fn settle_of_runs(
    conn: &Connection,
    routine: i64,
    outcome: &str,
    now: DateTime<Utc>,
) -> Result<bool> {
    let settled = conn.execute(
        "UPDATE ag_inbox SET state = 'settled', settled_at = ?1, settled_by = ?2, outcome = ?3
         WHERE state = 'open' AND origin = ?4 AND kind <> 'approval' AND conversation_id IN
             (SELECT conversation_id FROM ag_routine_run WHERE routine_id = ?5)",
        params![
            stamp(now),
            SettledBy::Resolved.as_str(),
            outcome,
            TurnOrigin::Routine.as_str(),
            routine
        ],
    )?;
    Ok(settled > 0)
}

/// Settle what a bot asked, before its chats are given to the built-in one,
/// which would read the answer as its own. An approval ends with its run.
pub fn settle_of_bot(
    conn: &Connection,
    bot: i64,
    user: &str,
    outcome: &str,
    now: DateTime<Utc>,
) -> Result<()> {
    conn.execute(
        "UPDATE ag_inbox SET state = 'settled', settled_at = ?1, settled_by = ?2, outcome = ?3
         WHERE state = 'open' AND user_id = ?4 AND kind <> 'approval'
           AND CASE WHEN conversation_id IS NULL THEN bot_id = ?5
               ELSE conversation_id IN (SELECT id FROM ag_conversation WHERE bot_id = ?5) END",
        params![stamp(now), SettledBy::Resolved.as_str(), outcome, user, bot],
    )?;
    Ok(())
}

/// Say how a run's newest approval ended, settled by now or not.
pub fn overrule(
    conn: &Connection,
    run_id: &str,
    by: SettledBy,
    outcome: &str,
    now: DateTime<Utc>,
) -> Result<()> {
    conn.execute(
        "UPDATE ag_inbox SET state = 'settled', settled_at = ?2, settled_by = ?3, outcome = ?4
         WHERE id = (SELECT MAX(id) FROM ag_inbox WHERE run_id = ?1 AND kind = 'approval')",
        params![run_id, stamp(now), by.as_str(), outcome],
    )?;
    Ok(())
}

/// Open an item again whose answer could not be carried out.
pub fn reopen(conn: &Connection, id: i64) -> Result<()> {
    conn.execute(
        "UPDATE ag_inbox SET state = 'open', settled_at = NULL, settled_by = NULL,
            outcome = NULL
         WHERE id = ?1",
        [id],
    )?;
    Ok(())
}

/// Open a run's newest approval again: its decisions named no call of it.
pub fn reopen_run(conn: &Connection, run_id: &str) -> Result<()> {
    let newest: Option<i64> = conn
        .query_row(
            "SELECT id FROM ag_inbox WHERE run_id = ?1 AND kind = 'approval'
             ORDER BY id DESC LIMIT 1",
            [run_id],
            |r| r.get(0),
        )
        .optional()?;
    newest.map_or(Ok(()), |id| reopen(conn, id))
}

/// How a run's approval ended, as the trader was told.
pub fn outcome_of(conn: &Connection, run_id: &str) -> Result<Option<String>> {
    let ended: Option<Option<String>> = conn
        .query_row(
            "SELECT outcome FROM ag_inbox WHERE run_id = ?1 AND kind = 'approval'
             ORDER BY id DESC LIMIT 1",
            [run_id],
            |r| r.get(0),
        )
        .optional()?;
    Ok(ended.flatten())
}

/// Bring the open item about one thing up to date; false when none is open.
pub fn refresh(conn: &Connection, item: &NewItem) -> Result<bool> {
    let fresh = conn.execute(
        "UPDATE ag_inbox SET subject = ?4, text = ?5, link = COALESCE(?6, link)
         WHERE id = (SELECT id FROM ag_inbox
            WHERE user_id = ?1 AND kind = ?2 AND request_id = ?3 AND state = 'open'
            ORDER BY id DESC LIMIT 1)",
        params![
            item.user,
            item.kind.as_str(),
            item.request_id,
            item.subject,
            item.text,
            item.link
        ],
    )?;
    Ok(fresh == 1)
}

/// Every item of a chat that is being deleted, with it.
pub fn forget_chat(tx: &Connection, chat: i64) -> Result<()> {
    tx.execute("DELETE FROM ag_inbox WHERE conversation_id = ?1", [chat])?;
    Ok(())
}

#[cfg(test)]
mod tests;
