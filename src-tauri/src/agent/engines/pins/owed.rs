//! What an engine is owed: the outcome of a call it asked an approval for. It
//! is read from OpenAlgo's own record of the run, whatever became of the
//! engine in between: the trader's yes or No, an approval that ran out, a Stop,
//! a quit.

use crate::agent::conversations::store::stamp;
use crate::agent::run::calls::PendingCall;
use crate::agent::run::turn::NOT_KNOWN;
use crate::agent::run::PausedState;
use crate::error::Result;
use chrono::{DateTime, Utc};
use genai::chat::ChatMessage;
use rusqlite::{params, Connection, OptionalExtension};
use std::collections::HashMap;

/// The engine has asked for an approval in this run and not heard of it.
pub fn owe(conn: &Connection, chat: i64, run: &str, now: DateTime<Utc>) -> Result<()> {
    conn.execute(
        "UPDATE ag_engine_session SET owed_run = ?2, updated_at = ?3 WHERE conversation_id = ?1",
        params![chat, run, stamp(now)],
    )?;
    Ok(())
}

/// The engine has answered a message that told it what became of `run`.
pub fn told(conn: &Connection, chat: i64, run: &str, now: DateTime<Utc>) -> Result<()> {
    conn.execute(
        "UPDATE ag_engine_session SET owed_run = NULL, updated_at = ?3
         WHERE conversation_id = ?1 AND owed_run = ?2",
        params![chat, run, stamp(now)],
    )?;
    Ok(())
}

/// What became of one call the engine asked an approval for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Outcome {
    pub tool: String,
    pub text: String,
}

const NOT_APPROVED: &str = "The trader did not approve this. Nothing was done.";

/// What became of the calls that waited in `run`, from the run's own record.
/// An approval that could not even be stored was never given.
pub fn owed(conn: &Connection, run: &str) -> Result<Vec<Outcome>> {
    let sql = "SELECT p.pending, p.state, r.messages FROM ag_paused_run p
               JOIN ag_run r ON r.run_id = p.run_id WHERE p.run_id = ?1";
    let read = |r: &rusqlite::Row<'_>| Ok((r.get(0)?, r.get(1)?, r.get(2)?));
    let found: Option<(String, String, String)> = conn.query_row(sql, [run], read).optional()?;
    let Some((pending, state, messages)) = found else {
        return Ok(vec![Outcome {
            tool: "What you asked for".into(),
            text: NOT_APPROVED.into(),
        }]);
    };
    let Ok(paused) = serde_json::from_str::<PausedState>(&pending) else {
        tracing::error!("What an approval was asked for cannot be read");
        return Ok(vec![Outcome {
            tool: "What you asked for".into(),
            text: NOT_KNOWN.into(),
        }]);
    };
    let messages: Vec<ChatMessage> = serde_json::from_str(&messages).unwrap_or_default();
    // An approval that was taken up is carried out at once; what has no
    // answer then was cut off.
    let begun = state == "resuming" || state == "done";
    let missing = match begun {
        true => NOT_KNOWN,
        false => NOT_APPROVED,
    };
    Ok(outcomes(&paused.calls, &messages, missing))
}

/// What the run's messages say became of `calls`; `missing` of one they do not
/// answer.
pub fn outcomes(calls: &[PendingCall], messages: &[ChatMessage], missing: &str) -> Vec<Outcome> {
    let answers: HashMap<String, String> = messages
        .iter()
        .flat_map(|m| m.content.tool_responses())
        .map(|answer| (answer.call_id.clone(), answer.content.clone()))
        .collect();
    let of = |call: &PendingCall| Outcome {
        tool: call.call.fn_name.clone(),
        text: match answers.get(&call.call.call_id) {
            Some(text) => text.clone(),
            None => missing.into(),
        },
    };
    calls.iter().map(of).collect()
}
