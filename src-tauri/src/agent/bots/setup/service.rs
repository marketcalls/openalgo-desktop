//! Proposing what a new bot is to be, and what the trader makes of it.

use super::proposal::{shown, Answer, Chat, Draft, Part, Proposal};
use super::{refused, store, unfinished};
use crate::agent::bots::checks::{self, Known};
use crate::agent::bots::lasting::{legible, Asker};
use crate::agent::bots::service::{change, failed, known, not_found, Kept};
use crate::agent::bots::store::{self as bots, Owner};
use crate::agent::bots::Bot;
use crate::agent::chat::request::text_of;
use crate::agent::conversations::store::{
    get_conversation, insert_conversation, Conversation, NewConversation,
};
use crate::agent::events;
use crate::agent::reply::{Refusal, NOT_FOUND};
use crate::agent::routines;
use crate::agent::routines::schedule::Said;
use crate::agent::routines::triggers::described;
use crate::db::sqlite::write_transaction;
use crate::error::Result;
use crate::state::AppState;
use chrono::{DateTime, Utc};
use rusqlite::Connection;
use serde_json::{json, Map, Value};
use std::sync::Arc;

const NOT_HERE: &str = "You are not setting yourself up in this chat any more: you have instructions, and the trader changes them in your panel.";
const NOT_STORED: &str = "The proposal could not be read or stored. Try again.";
const NONE_HERE: &str = "This chat has no proposal for a bot.";
const REPLACED: &str = "The bot has made another proposal since. Use the newest card in this chat.";
const ALREADY: &str = "You have answered this part already. Change it in the bot's panel.";
const UNREADABLE: &str =
    "The text holds a character that cannot be seen. Type it again without that character.";
const NOT_IN_IT: &str = "That is no part of this proposal.";

/// Open the chat a new bot sets itself up in, titled by the job.
pub async fn open(
    app: &Arc<AppState>,
    user: &str,
    title: &str,
    bot: Option<i64>,
) -> Kept<Conversation> {
    let new = NewConversation {
        user: user.to_string(),
        title: Some(title.to_string()).filter(|t| !t.is_empty()),
        surface: "chat".into(),
        bot_id: bot,
    };
    let now = app.now();
    app.blocking(move |ctx| {
        let conn = ctx.sqlite.conn()?;
        let tx = write_transaction(&conn)?;
        let Some(bot) = bots::get(&tx, new.bot_id, &new.user)? else {
            return Ok(Err(not_found()));
        };
        if let Err(refused) = bot.refuse_archived().and_then(|()| super::may_start(&bot)) {
            return Ok(Err(refused));
        }
        let chat = insert_conversation(&tx, &new, now)?;
        store::open_for(&tx, chat.id)?;
        tx.commit()?;
        Ok(Ok(Conversation {
            setting_up: true,
            ..chat
        }))
    })
    .await
    .map_err(failed("Could not create the conversation"))?
}

/// Keep what the bot proposes, for the card the trader reads; or why not, for
/// the model.
pub async fn propose(
    app: &Arc<AppState>,
    asker: Asker,
    draft: Draft,
    chat: Chat,
) -> Said<Proposal> {
    let now = app.now();
    let made = app.blocking(move |ctx| {
        let known = known(ctx);
        let conn = ctx.sqlite.conn()?;
        let tx = write_transaction(&conn)?;
        let Some((id, bot)) = setting_up_in(&tx, &asker)? else {
            return Ok(Err(NOT_HERE.to_string()));
        };
        let mut proposal = match Proposal::of(&draft, &bot, &known.toolkits, chat, now) {
            Ok(proposal) => proposal,
            Err(why) => return Ok(Err(why)),
        };
        // As its save will check it, so that no card shows what cannot be saved.
        let values = fields_of(&proposal);
        let mut tried = bot.clone();
        if let Err(why) = checks::set(&tx, &mut tried, &values, &known)? {
            return Ok(Err(why));
        }
        proposal.reason = asker.why(&tx).map(|why| why.reason().to_string());
        store::keep(&tx, id, &proposal)?;
        tx.commit()?;
        Ok(Ok(proposal))
    });
    made.await.unwrap_or_else(|e| {
        tracing::error!("A new bot's proposal was not stored: {}", e);
        Err(NOT_STORED.into())
    })
}

/// The chat a bot sets itself up in, with the bot as it stands now; none once
/// it has instructions, and in every other chat.
fn setting_up_in(tx: &Connection, asker: &Asker) -> Result<Option<(i64, Bot)>> {
    let Some(id) = asker.conversation else {
        return Ok(None);
    };
    let chat = get_conversation(tx, id, &asker.owner.user)?;
    if !chat.is_some_and(|chat| chat.setting_up && chat.bot_id == asker.owner.bot) {
        return Ok(None);
    }
    let bot = bots::get(tx, asker.owner.bot, &asker.owner.user)?;
    Ok(bot.filter(unfinished).map(|bot| (id, bot)))
}

/// The fields of the bot a proposal sets, as the bot's panel would send them.
fn fields_of(proposal: &Proposal) -> Map<String, Value> {
    proposal
        .parts()
        .filter_map(|(part, value)| Some((part.field()?.to_string(), value.clone())))
        .collect()
}

/// `GET /agent/api/conversations/{id}/setup`: the chat's newest proposal and
/// what the trader has answered of it; null where there is none.
pub async fn newest(app: &Arc<AppState>, user: &str, conversation: i64) -> Kept<Value> {
    let user = user.to_string();
    let found = app
        .blocking(move |ctx| {
            let conn = ctx.sqlite.conn()?;
            if get_conversation(&conn, conversation, &user)?.is_none() {
                return Ok(None);
            }
            store::newest(&conn, conversation, &user).map(Some)
        })
        .await
        .map_err(failed("Could not read the bot's proposal"))?
        .ok_or_else(|| Refusal::new(404, NOT_FOUND, None))?;
    Ok(json!({"status": "success", "data": found.map(|(_, proposal)| proposal.to_json())}))
}

/// What the trader says to one part of a proposal.
struct Pressed {
    proposal: String,
    part: Part,
    /// The text or the choice on the card when they pressed Save; none when
    /// they left the part out.
    value: Option<Value>,
}

impl Pressed {
    fn read(body: &Map<String, Value>) -> Kept<Pressed> {
        let part = text_of(body, "part");
        let part = Part::parse(&part).ok_or_else(|| Refusal::bad_request(NOT_IN_IT))?;
        let value = match text_of(body, "action").as_str() {
            "save" => Some(body.get("value").cloned().unwrap_or(Value::Null)),
            "leave" => None,
            _ => return Err(Refusal::bad_request("action must be one of: save, leave")),
        };
        Ok(Pressed {
            proposal: text_of(body, "proposal"),
            part,
            value,
        })
    }
}

/// `POST /agent/api/conversations/{id}/setup`: save one part of the newest
/// proposal as it stands on the card, or leave it out.
///
/// SECURITY: a route of the signed-in trader's, which no tool reaches: what a
/// bot proposed is saved by their press alone.
pub async fn answer(
    app: &Arc<AppState>,
    user: &str,
    conversation: i64,
    body: &Map<String, Value>,
) -> Kept<Value> {
    let said = Pressed::read(body)?;
    let (user, now) = (user.to_string(), app.now());
    let part = said.part;
    let answered = app
        .blocking(move |ctx| {
            let known = known(ctx);
            let conn = ctx.sqlite.conn()?;
            let tx = write_transaction(&conn)?;
            let Some((bot, mut proposal)) = store::newest(&tx, conversation, &user)? else {
                return Ok(Err(Refusal::new(404, NONE_HERE, None)));
            };
            if let Err(refused) = is_open(&proposal, &said) {
                return Ok(Err(refused));
            }
            let owner = Owner {
                user,
                bot: Some(bot),
            };
            let answer = match &said.value {
                None => Answer::Left,
                Some(value) => match save(&tx, &known, &owner, &proposal, (part, value), now)? {
                    Ok(saved) => Answer::Saved(saved),
                    Err(refused) => return Ok(Err(refused)),
                },
            };
            proposal.answers.insert(part, answer);
            store::keep(&tx, conversation, &proposal)?;
            tx.commit()?;
            Ok(Ok(proposal))
        })
        .await
        .map_err(failed("Could not save this part. Try again."))??;
    match part {
        Part::Automation => events::routines_changed(app),
        _ => events::bots_changed(app),
    }
    Ok(json!({"status": "success", "data": answered.to_json()}))
}

/// Whether a part still waits for the trader, on the card they pressed.
fn is_open(proposal: &Proposal, said: &Pressed) -> Kept<()> {
    if proposal.id != said.proposal {
        return Err(refused(REPLACED));
    }
    if !proposal.has(said.part) {
        return Err(Refusal::bad_request(NOT_IN_IT));
    }
    if proposal.answers.contains_key(&said.part) {
        return Err(refused(ALREADY));
    }
    Ok(())
}

/// Save one part with the value on the card; what was saved.
fn save(
    tx: &Connection,
    known: &Known,
    owner: &Owner,
    proposal: &Proposal,
    (part, value): (Part, &Value),
    now: DateTime<Utc>,
) -> Result<Kept<Value>> {
    let Some(bot) = bots::get(tx, owner.bot, &owner.user)? else {
        return Ok(Err(not_found()));
    };
    if let Err(refused) = bot.refuse_archived() {
        return Ok(Err(refused));
    }
    let Some(field) = part.field() else {
        return save_automation(tx, owner, proposal, value, now);
    };
    if let Err(refused) = may_hold(&bot, &known.toolkits, part, value) {
        return Ok(Err(refused));
    }
    let values = Map::from_iter([(field.to_string(), value.clone())]);
    let changed = change(tx, known, &owner.user, owner.bot, &values, now)?;
    Ok(changed.map(|(_, after)| after.to_json()[field].clone()))
}

/// Whether the bot may be given this by its setup card.
fn may_hold(bot: &Bot, known: &[String], part: Part, value: &Value) -> Kept<()> {
    if part == Part::Tools {
        let tools = value.as_array().and_then(|tools| {
            let names = tools.iter().map(|t| t.as_str().map(str::to_string));
            names.collect::<Option<Vec<String>>>()
        });
        let tools = tools.ok_or_else(|| Refusal::bad_request("tools must be a list of names"))?;
        super::proposal::tools_within(&tools, bot, known).map_err(Refusal::bad_request)?;
        return Ok(());
    }
    let text = value.as_str().unwrap_or_default().trim().to_string();
    if text.is_empty() {
        return Err(Refusal::bad_request(
            "There is nothing to save: write something, or leave this part out.",
        ));
    }
    legible([&text]).map_err(|_| Refusal::bad_request(UNREADABLE))?;
    // The trader wrote these since, in the bot's panel.
    if part == Part::Instructions && !unfinished(bot) {
        return Err(refused(format!(
            "{} has instructions already. Change them in its panel.",
            bot.name
        )));
    }
    Ok(())
}

fn save_automation(
    tx: &Connection,
    owner: &Owner,
    proposal: &Proposal,
    value: &Value,
    now: DateTime<Utc>,
) -> Result<Kept<Value>> {
    let asked = match proposal.automation(value, now) {
        Ok(asked) => asked,
        Err(why) => return Ok(Err(Refusal::bad_request(why))),
    };
    let made = routines::service::make(tx, owner, &asked, now)?;
    Ok(made.map_err(Refusal::bad_request).map(|routine| {
        let mut saved = shown(&routine.fields, described(&routine));
        saved["routine"] = routine.id.into();
        saved
    }))
}
