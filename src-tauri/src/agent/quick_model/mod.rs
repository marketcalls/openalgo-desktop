//! The quick model (the web's `services/agent/quick_model.py`, openalgo#2596,
//! #2609 and #2611): while the trader has it switched on, a short question
//! with nothing to act on is answered by a faster and cheaper model of the
//! provider the chat already uses, and the summary of a long chat is written
//! by it.
//!
//! - It is another model the trader added themselves: of the same provider at
//!   the same address, switched on, its last test passed ([`route`]).
//! - **It cannot order.** An answer it gives is built without the order tools
//!   and without any other tool that always asks for an approval first
//!   (`chat::build::run_parts`), and takes no messages in: what is sent
//!   meanwhile is a question of its own, with a model of its own. A message
//!   that could lead to an order is never given to it, but nothing depends on
//!   that reading.
//! - **It remembers for its bot**, as on the web: "I prefer answers in two
//!   lines" is a short message, and an answer that could not keep it would only
//!   say so. It has the bot's notes and skills in its prompt and the tools that change
//!   them, which ask the trader where they ask in any answer of the chat
//!   (`bots::lasting`). The approval goes on with the quick model that asked
//!   ([`resolved`]), still without an order tool.
//! - The chat keeps the model the trader chose. When the quick one cannot be
//!   used, the chosen one answers (the web refuses the message).

pub mod route;

use crate::agent::contract::model::ResolvedModel;
use crate::agent::models::store::{self, ModelRow};
use crate::agent::prompts::PromptSection;
use crate::agent::settings::{schema, Snapshot};
use crate::error::Result;
use crate::state::AppState;
use rusqlite::{params, Connection};
use std::sync::Arc;

/// Characters of a summary's request counted as one token, fewer than
/// English text has (the web's `CHARS_PER_TOKEN`).
const CHARS_PER_TOKEN: usize = 3;

/// What a question's model is told while it has no order tools for this
/// answer alone, so it does not say that Trading is off.
pub const TOLD: &str = "- This message is answered by a quick model that has no order tools, even where the operator has Trading on. If they want an order placed, ask them to send it as one, for example: Buy 10 SBIN at market.";

/// [`TOLD`] in the quick model's prompt. It goes with no message: a message is
/// sent again with the chat's later questions, which the chosen model answers.
pub fn section() -> PromptSection {
    PromptSection {
        pinned: true,
        ..PromptSection::new("quick_model", "THIS MESSAGE", TOLD, 16)
    }
}

/// What the chat's last answer says about the next message (the web's
/// `Signals`).
#[derive(Debug, PartialEq)]
struct LastAnswer {
    used_tools: bool,
    /// How much of a model's context the chat fills; none when the answer
    /// does not say.
    tokens: Option<u64>,
}

/// The quick model for a question asked in `conversation`, or none to keep
/// `chosen`.
pub async fn for_question(
    app: &Arc<AppState>,
    chosen: &ResolvedModel,
    conversation: i64,
    message: &str,
    files: usize,
) -> Option<ResolvedModel> {
    if !route::is_simple(message, files, false) {
        return None;
    }
    let chosen = chosen.id;
    let (quick, last) = read(app, move |c| {
        let Some(quick) = quick_row(c, chosen)? else {
            return Ok(None);
        };
        Ok(Some((quick, last_answer(c, conversation)?)))
    })
    .await?;
    let Some(last) = last else {
        return resolved(app, quick).await;
    };
    if !route::is_simple(message, files, last.used_tools) {
        return None;
    }
    let tokens = last.tokens?;
    resolved(app, quick)
        .await
        .filter(|m| route::fits(tokens, m.context_window))
}

/// The quick model for a summary whose request has `chars` characters, or
/// none to keep `chosen`.
pub async fn for_summary(
    app: &Arc<AppState>,
    chosen: &ResolvedModel,
    chars: usize,
) -> Option<ResolvedModel> {
    let chosen = chosen.id;
    let quick = read(app, move |c| quick_row(c, chosen)).await?;
    let tokens = chars.div_ceil(CHARS_PER_TOKEN) as u64;
    resolved(app, quick)
        .await
        .filter(|m| route::fits(tokens, m.context_window))
}

/// Read what the choice needs; nothing while the setting is off. A read that
/// fails keeps the chosen model.
async fn read<T: Send + 'static>(
    app: &Arc<AppState>,
    work: impl FnOnce(&Connection) -> Result<Option<T>> + Send + 'static,
) -> Option<T> {
    app.blocking(move |c| {
        if !Snapshot::read(c).flag(schema::QUICK_MODEL) {
            return Ok(None);
        }
        work(&*c.sqlite.conn()?)
    })
    .await
    .unwrap_or_else(|e| {
        tracing::error!("The Agent's quick model could not be chosen: {}", e);
        None
    })
}

/// The quick model `id` as a request uses it. One that cannot be used (its key
/// is gone, say) is logged, and the chosen model answers.
pub async fn resolved(app: &Arc<AppState>, id: i64) -> Option<ResolvedModel> {
    app.agent
        .resolver()
        .resolve(app, Some(id))
        .await
        .inspect_err(|e| tracing::warn!("The Agent's quick model cannot be used: {}", e.message()))
        .ok()
}

/// The quick one of the models the trader added for `chosen`'s provider and
/// address (the web's `_rows_like`).
fn quick_row(conn: &Connection, chosen: i64) -> Result<Option<i64>> {
    let rows = store::list(conn, true)?;
    let Some(chosen) = rows.iter().find(|r| r.id == chosen) else {
        return Ok(None);
    };
    let serves = |r: &&ModelRow| {
        r.provider_kind == chosen.provider_kind
            && r.base_url == chosen.base_url
            && r.last_test_ok == Some(true)
            && route::is_quick_of(&r.model_name, &chosen.model_name)
    };
    Ok(rows.iter().find(serves).map(|r| r.id))
}

/// The chat's last answer, or none before its first. A message sent into an
/// answer splits it into several rows, so all after the question before it
/// count: the web reads the newest row alone, which may say of an answer that
/// used tools that it used none.
fn last_answer(conn: &Connection, conversation: i64) -> Result<Option<LastAnswer>> {
    let mut st = conn.prepare(
        "WITH answer AS (
             SELECT id, tools, notices FROM ag_message
             WHERE conversation_id = ?1 AND role = 'assistant' AND id > COALESCE((
                 SELECT MAX(id) FROM ag_message
                 WHERE conversation_id = ?1 AND role = 'user' AND sent_mid_turn = 0
                   AND id < (SELECT MAX(id) FROM ag_message
                             WHERE conversation_id = ?1 AND role = 'assistant')), 0))
         SELECT json_array_length(COALESCE(a.tools, '[]')) > 0,
                json_extract(n.value, '$.context_tokens'),
                json_extract(n.value, '$.input_tokens'),
                json_extract(n.value, '$.output_tokens')
         FROM answer a
         LEFT JOIN json_each(COALESCE(a.notices, '[]')) n
           ON json_extract(n.value, '$.type') = 'usage'
         ORDER BY a.id",
    )?;
    let rows = st.query_map(params![conversation], |r| {
        let tokens = |i: usize| -> rusqlite::Result<u64> {
            let n = r.get::<_, Option<i64>>(i)?.unwrap_or(0);
            Ok(u64::try_from(n).unwrap_or(0))
        };
        // Sized by what the whole answer used, never less than its last
        // call, when it does not say what that one read.
        let used = match tokens(1)? {
            0 => tokens(2)? + tokens(3)?,
            last_call => last_call,
        };
        Ok(LastAnswer {
            used_tools: r.get(0)?,
            tokens: (used > 0).then_some(used),
        })
    })?;
    let mut whole: Option<LastAnswer> = None;
    for row in rows {
        let row = row?;
        let before = whole.take();
        whole = Some(LastAnswer {
            used_tools: row.used_tools || before.as_ref().is_some_and(|b| b.used_tools),
            tokens: row.tokens.or(before.and_then(|b| b.tokens)),
        });
    }
    Ok(whole)
}
