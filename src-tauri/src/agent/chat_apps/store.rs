//! `ag_channel` (migration `168_agent_chat_apps`): the chat apps the trader
//! talks to their bots from, column for column as the web's, and two of the
//! desktop's own.
//!
//! - One row for each app, and an account in an app (`external_id`) is in one
//!   row only. Its messages count only from `chat_id`, the private chat it was
//!   paired in, and only `through` the bot, or the linking of a phone, it was
//!   paired with (the desktop's own, as `switched`; see `through`).
//! - `bot_id` (none is the built-in bot) and `conversation_id` say where its
//!   next message goes. `trading` is off until the trader turns it on;
//!   `enabled` off keeps the pairing and answers nothing.
//! - Ids are never given twice, and `switched` counts each time the app was
//!   paused, its trading turned off or its bot deleted. Both together
//!   ([`Pairing::tie`]) tell one pairing in one state from any other, so what
//!   was sent to the app before is not taken from it after.

use crate::agent::conversations::store::{iso, stamp};
use crate::db::sqlite::write_transaction;
use crate::error::Result;
use crate::messaging::channels::ChannelName;
use chrono::{DateTime, Utc};
use rusqlite::{params, Connection, OptionalExtension, Row};
use serde_json::{json, Value};

/// The longest name of an account that is kept.
const LABEL_CHARS: usize = 120;

/// Migration `168_agent_chat_apps`.
pub fn migrate(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS ag_channel (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            user_id TEXT NOT NULL,
            kind TEXT NOT NULL,
            external_id TEXT NOT NULL,
            chat_id TEXT NOT NULL,
            through TEXT NOT NULL,
            label TEXT NOT NULL DEFAULT '',
            bot_id INTEGER,
            conversation_id INTEGER
                REFERENCES ag_conversation (id) ON DELETE SET NULL,
            trading INTEGER NOT NULL DEFAULT 0,
            enabled INTEGER NOT NULL DEFAULT 1,
            switched INTEGER NOT NULL DEFAULT 0,
            created_at TEXT NOT NULL,
            UNIQUE (user_id, kind),
            UNIQUE (kind, external_id)
        );",
    )?;
    Ok(())
}

/// An account in a chat app, and the private chat it writes in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Account {
    pub app: ChannelName,
    /// Who it is there: the web's `external_id`.
    pub id: String,
    pub chat: String,
    /// The bot of the app, or the linking of the phone, it writes through.
    pub through: String,
    /// How the settings page names it.
    pub label: String,
    /// The Discord server channel it wrote this in, where others read along;
    /// none in its own chat. What came from there is answered there, and says
    /// and decides less ([`Account::is_private`]).
    pub reply_to: Option<String>,
}

impl Account {
    /// Whether `other` is the same one, in the same chat with the same bot.
    pub(super) fn is(&self, other: &Account) -> bool {
        fn whose(a: &Account) -> (ChannelName, [&str; 3]) {
            (a.app, [&a.id, &a.chat, &a.through])
        }
        whose(self) == whose(other)
    }

    /// Whether it wrote in its own chat with the bot.
    ///
    /// SECURITY: an order is approved, a report answered and a bot allowed to
    /// trade only from there.
    pub(crate) fn is_private(&self) -> bool {
        self.reply_to.is_none()
    }

    /// As a message that waits in a chat keeps it, with the web's names.
    pub(crate) fn to_json(&self) -> Value {
        json!({
            "kind": self.app.name(),
            "external_id": self.id,
            "chat_id": self.chat,
            "through": self.through,
            "reply_to": self.reply_to,
        })
    }

    pub(crate) fn from_json(kept: &Value) -> Option<Account> {
        let field = |name: &str| kept.get(name)?.as_str();
        let reply_to = match kept.get("reply_to") {
            None | Some(Value::Null) => None,
            Some(channel) => Some(channel.as_str()?.to_string()),
        };
        Some(Account {
            app: ChannelName::parse(field("kind")?)?,
            id: field("external_id")?.into(),
            chat: field("chat_id")?.into(),
            through: field("through")?.into(),
            label: String::new(),
            reply_to,
        })
    }
}

/// One pairing in one state ([`Pairing::tie`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Tie {
    pairing: i64,
    switched: i64,
}

/// A paired account.
#[derive(Debug, Clone, PartialEq)]
pub struct Pairing {
    pub id: i64,
    pub user: String,
    pub account: Account,
    /// The bot it talks to; none is the built-in one.
    pub bot: Option<i64>,
    /// The chat its next message goes to; none opens a new one.
    pub conversation: Option<i64>,
    /// Whether its answers may offer orders, and it may approve them.
    pub trading: bool,
    /// Whether it is answered; off is paused.
    pub enabled: bool,
    switched: i64,
    created_at: String,
}

const COLUMNS: &str = "id, user_id, kind, external_id, chat_id, label, bot_id, conversation_id,
    trading, enabled, switched, created_at, through";

fn from_row(r: &Row<'_>) -> rusqlite::Result<Pairing> {
    let kind: String = r.get(2)?;
    let app = ChannelName::parse(&kind).ok_or(rusqlite::Error::InvalidQuery)?;
    Ok(Pairing {
        id: r.get(0)?,
        user: r.get(1)?,
        account: Account {
            app,
            id: r.get(3)?,
            chat: r.get(4)?,
            through: r.get(12)?,
            label: r.get(5)?,
            reply_to: None,
        },
        bot: r.get(6)?,
        conversation: r.get(7)?,
        trading: r.get(8)?,
        enabled: r.get(9)?,
        switched: r.get(10)?,
        created_at: r.get(11)?,
    })
}

impl Pairing {
    /// What ties to this pairing as it is now: another one, or the same once
    /// it was paused, its trading turned off or its bot deleted, has another.
    pub fn tie(&self) -> Tie {
        Tie {
            pairing: self.id,
            switched: self.switched,
        }
    }

    /// The web's `channel_to_dict`.
    pub fn to_json(&self) -> Value {
        json!({
            "kind": self.account.app.name(),
            "label": self.account.label,
            "bot_id": self.bot,
            "conversation_id": self.conversation,
            "trading": self.trading,
            "enabled": self.enabled,
            "created_at": iso(&self.created_at),
        })
    }
}

/// Pair an account with the trader, in place of whatever either side was
/// paired with. Trading is off, whatever it was before.
pub fn pair(
    conn: &Connection,
    user: &str,
    account: &Account,
    now: DateTime<Utc>,
) -> Result<Pairing> {
    let tx = write_transaction(conn)?;
    let app = account.app.name();
    tx.execute(
        "DELETE FROM ag_channel WHERE kind = ?1 AND (user_id = ?2 OR external_id = ?3)",
        params![app, user, account.id],
    )?;
    let label: String = account.label.chars().take(LABEL_CHARS).collect();
    let sql = format!(
        "INSERT INTO ag_channel (user_id, kind, external_id, chat_id, label, created_at, through)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7) RETURNING {COLUMNS}"
    );
    let made = tx.query_row(
        &sql,
        params![
            user,
            app,
            account.id,
            account.chat,
            label,
            stamp(now),
            account.through
        ],
        from_row,
    )?;
    tx.commit()?;
    Ok(made)
}

/// The trader's pairings, by app.
pub fn of_user(conn: &Connection, user: &str) -> Result<Vec<Pairing>> {
    let sql = format!("SELECT {COLUMNS} FROM ag_channel WHERE user_id = ?1 ORDER BY kind");
    let mut rows = conn.prepare(&sql)?;
    let pairings = rows
        .query_map([user], from_row)?
        .collect::<rusqlite::Result<_>>()?;
    Ok(pairings)
}

/// The trader's pairing in one app.
pub fn in_app(conn: &Connection, user: &str, app: ChannelName) -> Result<Option<Pairing>> {
    let sql = format!("SELECT {COLUMNS} FROM ag_channel WHERE user_id = ?1 AND kind = ?2");
    let found = conn.query_row(&sql, params![user, app.name()], from_row);
    Ok(found.optional()?)
}

/// The pairing of an account, in the chat and with the bot it was paired in;
/// none for anybody else and for any other chat of theirs. Whether that bot is
/// still the one in use is [`here`](super::pairing::here)'s to say.
pub fn of_account(conn: &Connection, account: &Account) -> Result<Option<Pairing>> {
    let sql = format!(
        "SELECT {COLUMNS} FROM ag_channel WHERE kind = ?1 AND external_id = ?2 AND chat_id = ?3
             AND through = ?4"
    );
    let of = params![
        account.app.name(),
        account.id,
        account.chat,
        account.through
    ];
    let found = conn.query_row(&sql, of, from_row);
    Ok(found.optional()?)
}

/// The private chat an account was paired in with the bot `through`; none when
/// it is not paired with that.
pub fn chat_of(
    conn: &Connection,
    app: ChannelName,
    id: &str,
    through: &str,
) -> Result<Option<String>> {
    let found = conn.query_row(
        "SELECT chat_id FROM ag_channel WHERE kind = ?1 AND external_id = ?2 AND through = ?3",
        params![app.name(), id, through],
        |r| r.get(0),
    );
    Ok(found.optional()?)
}

/// Send the pairing's next message to `conversation` of `bot`; none opens a
/// new chat with it. False when it is not paired any more.
pub fn point(
    conn: &Connection,
    pairing: i64,
    bot: Option<i64>,
    conversation: Option<i64>,
) -> Result<bool> {
    let changed = conn.execute(
        "UPDATE ag_channel SET bot_id = ?2, conversation_id = ?3 WHERE id = ?1",
        params![pairing, bot, conversation],
    )?;
    Ok(changed == 1)
}

/// End the trader's pairing in an app; whether there was one.
pub fn unpair(conn: &Connection, user: &str, app: ChannelName) -> Result<bool> {
    let removed = conn.execute(
        "DELETE FROM ag_channel WHERE user_id = ?1 AND kind = ?2",
        params![user, app.name()],
    )?;
    Ok(removed == 1)
}

/// End the pairing of an account, from the chat it was paired in.
pub fn unpair_account(conn: &Connection, account: &Account) -> Result<bool> {
    let removed = conn.execute(
        "DELETE FROM ag_channel WHERE kind = ?1 AND external_id = ?2 AND chat_id = ?3
             AND through = ?4",
        params![
            account.app.name(),
            account.id,
            account.chat,
            account.through
        ],
    )?;
    Ok(removed == 1)
}

/// What the trader switches of a pairing; none is left as it is.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Switches {
    pub trading: Option<bool>,
    pub enabled: Option<bool>,
}

/// Switch a pairing; whether there is one. What is turned off ends what was
/// sent to the app under it.
pub fn switch(conn: &Connection, user: &str, app: ChannelName, to: Switches) -> Result<bool> {
    let changed = conn.execute(
        "UPDATE ag_channel
         SET switched = switched + ((trading AND NOT COALESCE(?3, trading))
                 OR (enabled AND NOT COALESCE(?4, enabled))),
             trading = COALESCE(?3, trading),
             enabled = COALESCE(?4, enabled)
         WHERE user_id = ?1 AND kind = ?2",
        params![user, app.name(), to.trading, to.enabled],
    )?;
    Ok(changed == 1)
}

/// A bot is being deleted: an app that talks to it goes on with the built-in
/// one in a new chat, in the transaction that deletes the bot.
///
/// SECURITY: without trading. The bot it was turned on for may have been one
/// that trades in the sandbox only, and the built-in one trades where the
/// account does. (The web leaves it on.)
pub fn bot_deleted(tx: &Connection, bot: i64, user: &str) -> Result<()> {
    tx.execute(
        "UPDATE ag_channel
         SET bot_id = NULL, conversation_id = NULL, trading = 0, switched = switched + 1
         WHERE bot_id = ?1 AND user_id = ?2",
        params![bot, user],
    )?;
    Ok(())
}

/// A password change, a fresh start or an account reset: nobody is paired any
/// more, so a phone somebody else paired before it is a stranger after it. Run
/// inside the caller's transaction. (The web has only the first, and keeps the
/// pairings there.)
pub fn wipe(tx: &Connection) -> Result<()> {
    tx.execute("DELETE FROM ag_channel", [])?;
    Ok(())
}

#[cfg(test)]
mod tests;
