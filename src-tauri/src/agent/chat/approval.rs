//! Giving an approval (`POST /agent/api/chat/confirm`): what the paused run
//! was asked, the one claim of it, and the decisions in the trail.
//!
//! An approval resumes its run once ([`claim`]), and only under what it was
//! asked under ([`crate::agent::unattended::ties`]).

use super::build::internal;
use super::{paused_state, Caller, Refusal};
use crate::agent::contract::approval::{Decision, DecisionScope};
use crate::agent::contract::tool::ToolCtx;
use crate::agent::conversations::store::{self, Claim};
use crate::agent::run::PausedState;
use crate::agent::unattended::ties;
use crate::state::AppState;
use genai::chat::ChatMessage;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::Arc;

/// What a paused run was asked.
#[derive(Default)]
pub struct AskedOfRun {
    /// Its question, and what the trader sent into its answer.
    pub words: String,
    /// The run options its question recorded.
    pub options: Value,
}

/// What a paused run was asked (the resume rebuilds the run from it); empty
/// when that cannot be read, which gives the web tools no words to send. One
/// OpenAlgo started goes on with the trader's words it was started with.
pub async fn words_of_run(
    app: &Arc<AppState>,
    conversation: i64,
    run_id: &str,
    user: &str,
) -> AskedOfRun {
    let (run, user) = (run_id.to_string(), user.to_string());
    let (rows, kept) = app
        .blocking(move |ctx| {
            let conn = ctx.sqlite.conn()?;
            let paused = store::paused_of(&conn, &run, &user)?;
            Ok((
                store::words_of_run(&conn, conversation, &run)?,
                paused.and_then(|(pending, _)| paused_state(&pending)?.words),
            ))
        })
        .await
        .unwrap_or_else(|e| {
            tracing::error!(
                "The question of a paused Agent run could not be read: {}",
                e
            );
            Default::default()
        });
    AskedOfRun {
        words: kept.unwrap_or_else(|| {
            let typed = rows.iter().filter(|m| m.typed());
            typed
                .map(|m| m.content.as_str())
                .collect::<Vec<_>>()
                .join("\n\n")
        }),
        options: rows
            .into_iter()
            .next()
            .map(|m| m.notices)
            .unwrap_or_default(),
    }
}

/// The answer when a resume finds the approval gone.
pub const EXPIRED: &str = "This approval has expired, so nothing was placed. Ask again.";
pub const ALREADY_ANSWERED: &str =
    "This approval was already answered, so nothing more was placed.";
pub const NOTHING_WAITING: &str = "Nothing is waiting for your approval on this answer.";

pub(super) fn approval_expired() -> Refusal {
    Refusal::new(409, EXPIRED, Some(json!({"kind": "expired"})))
}

pub(super) fn nothing_waiting() -> Refusal {
    Refusal::new(409, NOTHING_WAITING, Some(json!({"kind": "input"})))
}

/// Claim the paused run for this resume (one approval resumes it once)
/// and load its messages. One that holds no longer under what it was asked
/// under ends instead: that is read once the claim is made, so a switch of
/// the mode or the account is either seen here or comes after the yes.
pub async fn claim(
    app: &Arc<AppState>,
    run_id: &str,
    user: &str,
    conversation_id: i64,
) -> Result<(PausedState, Vec<ChatMessage>), Refusal> {
    let (run, user, now) = (run_id.to_string(), user.to_string(), app.now());
    let (claim, messages) = app
        .blocking(move |ctx| {
            let conn = ctx.sqlite.conn()?;
            let claim = match store::claim_paused(&conn, &run, &user, now)? {
                // Another conversation's run: not this resume's to take.
                Claim::Claimed(row) if row.conversation_id != conversation_id => {
                    store::unclaim_paused(&conn, &run)?;
                    Claim::NotFound
                }
                other => other,
            };
            let messages = match &claim {
                Claim::Claimed(_) => store::run_messages(&conn, &run)?,
                _ => None,
            };
            Ok((claim, messages))
        })
        .await
        .map_err(|e| internal("Agent approval claim", e))?;
    match claim {
        Claim::Claimed(row) => {
            let state = paused_state(&row.pending).ok_or_else(nothing_waiting)?;
            let broken = ties::end_if_broken(app, &row.run_id, &state)
                .await
                .map_err(|e| internal("Agent approval check", e))?;
            if let Some(broken) = broken {
                return Err(Refusal::new(
                    409,
                    broken.words(),
                    Some(json!({"kind": "expired"})),
                ));
            }
            let messages = messages
                .and_then(|m| serde_json::from_str::<Vec<ChatMessage>>(&m).ok())
                .unwrap_or_default();
            Ok((state, messages))
        }
        Claim::NotFound => Err(nothing_waiting()),
        Claim::Expired => Err(approval_expired()),
        Claim::AlreadyAnswered => Err(Refusal::new(
            409,
            ALREADY_ANSWERED,
            Some(json!({"kind": "input"})),
        )),
    }
}

/// Hand the decisions to the approval hook before the run resumes, so an
/// approval is in the trail even if the resumed run then fails.
pub async fn record_decisions(
    app: &Arc<AppState>,
    caller: &Caller,
    ctx: &ToolCtx,
    paused: &PausedState,
    decisions: &HashMap<String, bool>,
    names: &HashMap<String, String>,
    note: Option<&str>,
) {
    let list: Vec<Decision> = decisions
        .iter()
        .map(|(id, approved)| {
            let call = paused
                .calls
                .iter()
                .find(|c| &c.call.call_id == id || &c.requirement.id == id);
            Decision {
                tool_call_id: id.clone(),
                tool_name: call
                    .map(|c| c.requirement.tool_name.clone())
                    .or_else(|| names.get(id).cloned())
                    .unwrap_or_else(|| "pending_tool".into()),
                // What a bot keeps is told in its own history, which goes
                // with the bot; the trail is kept (`bots::lasting`).
                args: call
                    .filter(|c| c.mark.is_none())
                    .map(|c| c.requirement.args.clone())
                    .unwrap_or_default(),
                approved: *approved,
            }
        })
        .collect();
    let scope = DecisionScope {
        conversation_id: ctx.conversation_id,
        run_id: ctx.run_id.clone(),
        actor: caller.user.clone(),
        note: note.map(str::to_string),
    };
    app.agent.approvals().decided(app, &scope, &list).await;
}
