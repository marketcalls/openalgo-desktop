//! Which bot an app talks to (the web's `bot_choices`, `switch_bot` and
//! `new_chat` of `services/agent/chat_bridge.py`).

use super::store::{self, Pairing};
use crate::agent::bots;
use crate::agent::bots::store as all;
use crate::agent::events;
use crate::agent::leaving::masked;
use crate::db::sqlite::write_transaction;
use crate::error::Result as Stored;
use crate::state::AppState;
use std::sync::Arc;

/// What a button that picks a bot carries, before the bot (the web's
/// `BOT_PREFIX`).
const TALK_TO: &str = "agent:bot:";

/// The bot a button carrying `data` picks, as it names it; none for a button
/// of another kind.
pub(crate) fn picked(data: &str) -> Option<&str> {
    data.strip_prefix(TALK_TO)
}

/// A bot the trader can talk to from an app.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Choice {
    /// None is the built-in one.
    pub bot: Option<i64>,
    /// As it may leave OpenAlgo: a button shows it.
    pub name: String,
}

impl Choice {
    /// What the button that picks it carries.
    pub fn button(&self) -> String {
        let id = self.bot.map(|id| id.to_string());
        let named = id.unwrap_or_else(|| bots::BUILTIN_REF.into());
        format!("{TALK_TO}{named}")
    }
}

/// The bots the trader can switch to, the built-in one first; archived ones
/// are left out.
pub(super) async fn choices(app: &Arc<AppState>, user: &str) -> Stored<Vec<Choice>> {
    let user = user.to_string();
    app.blocking(move |c| {
        let conn = c.sqlite.conn()?;
        let mut found: Vec<_> = all::get(&conn, None, &user)?.into_iter().collect();
        found.extend(all::list(&conn, &user)?.into_iter().filter(|b| !b.archived));
        let choices = found.into_iter();
        Ok(choices
            .map(|b| Choice {
                bot: b.id,
                name: masked(c, &b.name),
            })
            .collect())
    })
    .await
}

/// Talk to `bot` from the next message on, in a new chat: its name, or none
/// when the trader has no such bot any more.
pub(super) async fn talk_to(
    app: &Arc<AppState>,
    pairing: &Pairing,
    bot: Option<i64>,
) -> Stored<Option<String>> {
    let (id, user) = (pairing.id, pairing.user.clone());
    let name = app.blocking(move |c| {
        let conn = c.sqlite.conn()?;
        // One transaction, so no app is pointed at a bot being deleted.
        let tx = write_transaction(&conn)?;
        let chosen = all::get(&tx, bot, &user)?.filter(|b| !b.archived);
        let Some(chosen) = chosen else {
            return Ok(None);
        };
        if !store::point(&tx, id, bot, None)? {
            return Ok(None);
        }
        tx.commit()?;
        Ok(Some(chosen.name))
    });
    let name = name.await?;
    if name.is_some() {
        events::channels_changed(app);
    }
    Ok(name)
}
