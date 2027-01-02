//! Giving an approval (`POST /agent/api/chat/confirm`): what the paused run
//! was asked, the one claim of it, and the decisions in the trail.
//!
//! An approval resumes its run once ([`claim`]), and only under what it was
//! asked under ([`crate::agent::unattended::ties`]).

use super::build::internal;
use super::{paused_state, Caller, Refusal};
use crate::agent::chat_apps::card::{self, position};
use crate::agent::chat_apps::pairing;
use crate::agent::chat_apps::store::{Account, Tie};
use crate::agent::contract::approval::{Decision, DecisionScope};
use crate::agent::contract::tool::{Surface, ToolCtx};
use crate::agent::conversations::store::{self, Claim};
use crate::agent::inbox::{self, After};
use crate::agent::run::{Decisions, PausedState};
use crate::agent::safety::previews;
use crate::agent::unattended::ties;
use crate::db::sqlite::write_transaction;
use crate::state::AppState;
use genai::chat::ChatMessage;
use rusqlite::Connection;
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
    /// The surface it was asked on; empty when that is not known.
    pub surface: String,
}

impl AskedOfRun {
    /// Where the run goes on once it is approved on `here`. Beside the chart
    /// only what was asked there: a chat begun there is open on the Agent
    /// page too, and an approval gives a run no tools it was not asked with.
    pub fn goes_on(&self, here: Surface) -> Surface {
        let elsewhere = !self.surface.is_empty() && self.surface != Surface::Chart.as_str();
        match here {
            Surface::Chart if elsewhere => Surface::Chat,
            here => here,
        }
    }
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
    let (rows, paused) = app
        .blocking(move |ctx| {
            let conn = ctx.sqlite.conn()?;
            let paused = store::paused_of(&conn, &run, &user)?;
            Ok((
                store::words_of_run(&conn, conversation, &run)?,
                paused.and_then(|(pending, _)| paused_state(&pending)),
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
    let (surface, kept) = paused.map(|p| (p.surface, p.words)).unwrap_or_default();
    AskedOfRun {
        surface,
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

fn expired(why: &str) -> Refusal {
    Refusal::new(409, why, Some(json!({"kind": "expired"})))
}

pub(super) fn approval_expired() -> Refusal {
    expired(EXPIRED)
}

/// An approval that is over, and how, where its item says so.
fn answered_before(how: Option<String>) -> Refusal {
    let more = json!({"kind": "input", "outcome": how});
    Refusal::new(409, ALREADY_ANSWERED, Some(more))
}

/// One nobody can give any more: its time ran out, unless it ended sooner.
fn not_given(how: Option<String>) -> Refusal {
    match how.filter(|how| how != inbox::RAN_OUT) {
        Some(why) => expired(&why),
        None => approval_expired(),
    }
}

pub(super) fn nothing_waiting() -> Refusal {
    Refusal::new(409, NOTHING_WAITING, Some(json!({"kind": "input"})))
}

/// What a claim found.
enum Found {
    /// This resume holds the run: what it keeps, and its messages. Its item
    /// is settled.
    Held(Box<PausedState>, Option<String>, After),
    Refused(Refusal),
}

/// Take the paused run, or say why not, in one transaction: what is refused
/// here leaves it as it was.
fn take(ctx: &AppState, key: &ApprovalOf, decisions: &Decisions) -> crate::error::Result<Found> {
    let conn = ctx.sqlite.conn()?;
    let tx = write_transaction(&conn)?;
    let row = match store::claim_paused(&tx, &key.run_id, &key.user, ctx.now())? {
        // Another conversation's run: not this resume's to take.
        Claim::Claimed(row) if row.conversation_id != key.conversation_id => {
            return Ok(Found::Refused(nothing_waiting()))
        }
        Claim::Claimed(row) => row,
        Claim::NotFound => return Ok(Found::Refused(nothing_waiting())),
        over => {
            let how = inbox::store::outcome_of(&tx, &key.run_id)?;
            tx.commit()?;
            return Ok(Found::Refused(match over {
                Claim::Expired => not_given(how),
                _ => answered_before(how),
            }));
        }
    };
    let Some(state) = paused_state(&row.pending) else {
        return Ok(Found::Refused(nothing_waiting()));
    };
    if let Some(only) = &key.only {
        if let Some(why) = only.refused(ctx, &tx, &key.run_id, (&state, decisions))? {
            return Ok(Found::Refused(why));
        }
    }
    let missing = missing_of_approved(&state, decisions);
    if !missing.is_empty() {
        let why = inbox::answering::lacks_words(&missing);
        return Ok(Found::Refused(Refusal::new(
            409,
            why,
            Some(json!({"kind": "input"})),
        )));
    }
    if let Some(saw) = key.saw(decisions) {
        previews::record(&tx, &key.user, &key.run_id, &saw.order, saw.held, ctx.now())?;
    }
    let messages = store::run_messages(&tx, &key.run_id)?;
    let after = inbox::approval_given(&tx, &key.run_id, decisions, ctx.now())?;
    tx.commit()?;
    Ok(Found::Held(Box::new(state), messages, after))
}

/// What the calls the trader approves lack. The card does not offer to
/// approve one that lacks something, and nobody else can.
fn missing_of_approved<'a>(state: &'a PausedState, decisions: &Decisions) -> Vec<&'a str> {
    let approved = |id: &String| decisions.get(id).copied().unwrap_or(false);
    state
        .calls
        .iter()
        .filter(|c| approved(&c.call.call_id) || approved(&c.requirement.id))
        .flat_map(|c| c.requirement.missing.iter().map(String::as_str))
        .collect()
}

/// What an approval is told that was `refused` because its chat answers: how
/// it ended, when it is the approval's own run that goes on by now.
pub async fn busy_or_over(app: &Arc<AppState>, run_id: &str, refused: Refusal) -> Refusal {
    if !super::is_still_answering(&refused) {
        return refused;
    }
    let run = run_id.to_string();
    let how = app
        .blocking(move |ctx| inbox::store::outcome_of(&*ctx.sqlite.conn()?, &run))
        .await;
    match how {
        Ok(Some(how)) => answered_before(Some(how)),
        _ => refused,
    }
}

/// Which approval is being given, and by whom.
#[derive(Clone)]
pub struct ApprovalOf {
    pub run_id: String,
    pub user: String,
    pub conversation_id: i64,
    /// Where it was not given in its chat.
    pub only: Option<Only>,
}

impl ApprovalOf {
    /// The position an order that is approved from a chat app was shown to
    /// start from.
    ///
    /// SECURITY: it is recorded with the claim, over what a page showed
    /// meanwhile, so the tool sends nothing from any other position; a record
    /// that cannot be written undoes the claim.
    fn saw(&self, decisions: &Decisions) -> Option<&position::Saw> {
        let sent = self.only.as_ref()?.pressed.as_ref()?;
        sent.saw.as_ref().filter(|_| approves(decisions))
    }
}

fn approves(decisions: &Decisions) -> bool {
    decisions.values().any(|yes| *yes)
}

/// A request as it was sent to a chat app.
#[derive(Clone)]
pub struct SentTo {
    pub account: Account,
    /// The account's pairing when it was sent.
    pub tie: Tie,
    /// The position its order was shown to start from, where that decides it.
    pub saw: Option<position::Saw>,
}

/// What an approval that was not given in its chat is for. A run that goes on
/// and asks again keeps its id, so the run alone does not say which request
/// was read.
#[derive(Clone)]
pub struct Only {
    /// The item of the Inbox that was answered.
    pub item: i64,
    /// The request in a chat app that was pressed.
    pub pressed: Option<SentTo>,
}

/// What a press is told whose pairing has changed since the request was sent.
pub const SENT_BEFORE: &str = "This request was sent before the chat app was changed in OpenAlgo, so it is not answered here. Answer it in OpenAlgo.";

/// What a press is told that would approve anything but one order.
pub const ONLY_THERE: &str = "This request can only be approved in OpenAlgo.";

impl Only {
    /// Why it cannot be given, in the transaction that claims its run.
    ///
    /// SECURITY: read with the claim, so a press either comes before the
    /// trader unpairs the app, pauses it, turns its trading off or connects
    /// another bot or phone, or does nothing. And it approves one exact order,
    /// whatever else a run can wait for, and one sized from the position held
    /// only where that was shown.
    fn refused(
        &self,
        ctx: &AppState,
        tx: &Connection,
        run_id: &str,
        (state, decisions): (&PausedState, &Decisions),
    ) -> crate::error::Result<Option<Refusal>> {
        if let Some(sent) = &self.pressed {
            let pairing = pairing::here(ctx, tx, &sent.account)?;
            if pairing.map(|p| p.tie()) != Some(sent.tie) {
                return Ok(Some(expired(SENT_BEFORE)));
            }
            let sized = sent.saw.is_some() || !position::is_sized_from_it(state);
            if approves(decisions) && !(card::is_one_order(state) && sized) {
                return Ok(Some(expired(ONLY_THERE)));
            }
        }
        Ok(inbox::store::ended(tx, self.item, run_id)?.map(answered_before))
    }
}

/// Claim the paused run for this resume (one approval resumes it once)
/// and load its messages; its item is settled with the claim. One that holds
/// no longer under what it was asked under ends instead: that is read once
/// the claim is made, so a switch of the mode or the account is either seen
/// here or comes after the yes.
pub async fn claim(
    app: &Arc<AppState>,
    key: ApprovalOf,
    decisions: &Decisions,
) -> Result<(PausedState, Vec<ChatMessage>), Refusal> {
    let (of, decided) = (key.clone(), decisions.clone());
    let found = app
        .blocking(move |ctx| take(ctx, &of, &decided))
        .await
        .map_err(|e| internal("Agent approval claim", e))?;
    let (state, messages) = match found {
        Found::Held(state, messages, after) => {
            inbox::tell(app, after);
            (*state, messages)
        }
        Found::Refused(why) => return Err(why),
    };
    let broken = ties::end_if_broken(app, &key.run_id, &state)
        .await
        .map_err(|e| internal("Agent approval check", e))?;
    if let Some(broken) = broken {
        return Err(expired(broken.words()));
    }
    let messages = messages
        .and_then(|m| serde_json::from_str::<Vec<ChatMessage>>(&m).ok())
        .unwrap_or_default();
    Ok((state, messages))
}

/// Hand the decisions to the approval hook before the run resumes, so an
/// approval is in the trail even if the resumed run then fails.
pub async fn record_decisions(
    app: &Arc<AppState>,
    caller: &Caller,
    ctx: &ToolCtx,
    paused: &PausedState,
    decisions: &Decisions,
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
                    .and_then(|c| match c.mark {
                        None => Some(c.requirement.args.clone()),
                        Some(_) => c.on_record.clone(),
                    })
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
