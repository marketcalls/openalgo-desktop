//! Writing an import: every row of a plan in one transaction, all of it or
//! none (the web's `transfer/importer.py`).
//!
//! SECURITY: what is written can do nothing on its own. A new bot never
//! trades and has no skill on, and asks before every save; a learned skill
//! starts off; an automation starts off, with no order tools, no address and
//! no channel, and a price watch starts paused; a connector starts off, with
//! no key and no test; an imported
//! call is a line of the journal and never a row of the audit trail, which
//! the limits on orders count; an imported chat counts as one that has read
//! text from outside. No automation of a bot the import writes to trades on its
//! own after it. A bot that got text of the file is marked for good
//! ([`store::mark_from_file`]), so what it keeps from then on waits for the
//! trader. An import starts no answer.

use super::choices::{Choices, Target};
use super::mask::Masker;
use super::package::{Chat, Checked, Package, Stop};
use super::plan::{planned, BotPlan, Here, Plan};
use super::store::{self, Ledger};
use crate::agent::also_send::SetWith;
use crate::agent::bots::learned_skills::store::{import_in, Earlier};
use crate::agent::bots::learned_skills::Rules;
use crate::agent::bots::memory::store::{self as memory, Actor, Change, Outcome};
use crate::agent::bots::store::{self as bots, Owner};
use crate::agent::bots::{self as bot, history};
use crate::agent::conversations::store::{
    insert_conversation, insert_message, NewConversation, NewMessage,
};
use crate::agent::routines::store::{self as routines, reports::from_file};
use crate::agent::settings::store::write_all_in;
use crate::agent::skills::store::add_in;
use crate::agent::watches::store::{self as watches, NewWatch};
use crate::db::sqlite::write_transaction;
use crate::error::AppError;
use crate::state::AppState;
use chrono::{DateTime, Utc};
use rusqlite::{Connection, Transaction};
use serde_json::{json, Map, Value};

const SUMMARY_CHARS: usize = 300;

/// How an import ended.
pub enum Done {
    /// What the trader reads after it, and whether a bot that trades in the
    /// sandbox was made.
    Imported { told: Value, sandbox: bool },
    /// The Agent is not as the review found it: the review as it is now.
    /// Nothing was written.
    Changed(Value),
}

/// Import `package` if what it comes to is still the `review` the trader
/// read.
pub fn run(
    app: &AppState,
    conn: &Connection,
    user: &str,
    masker: &Masker,
    (package, choices, review): (&Package, &Choices, &str),
) -> Checked<Done> {
    let tx = write_transaction(conn)?;
    let here = Here::read(app, &tx, user, masker, &package.sha256)?;
    let plan = planned(&tx, &here, package, choices)?;
    if let Some(why) = &plan.blocked {
        return Err(Stop::refused(why.clone()));
    }
    let now = plan.to_json(&here);
    if now["review"] != review {
        return Ok(Done::Changed(now));
    }
    let writer = Writer {
        tx: &tx,
        user,
        now: app.now(),
        summary: format!("Imported from {}", package.label)
            .chars()
            .take(SUMMARY_CHARS)
            .collect(),
    };
    let told = writer.write(&plan, &here)?;
    tx.commit()?;
    let sandbox = plan.bots.iter().any(|bot| {
        bot.target == Target::New && bot.written.as_ref().is_some_and(|made| made.sandbox)
    });
    Ok(Done::Imported { told, sandbox })
}

struct Writer<'a> {
    tx: &'a Transaction<'a>,
    user: &'a str,
    now: DateTime<Utc>,
    /// What each history says of it.
    summary: String,
}

impl Writer<'_> {
    fn write(&self, plan: &Plan<'_>, here: &Here<'_>) -> Checked<Value> {
        let settings = plan.settings();
        write_all_in(self.tx, &settings)?;
        for pack in plan.packs() {
            if !add_in(self.tx, pack, self.now)? {
                return Err(taken("an uploaded skill", &pack.name));
            }
        }
        for connector in plan.connectors() {
            connector.insert(self.tx, self.now)?;
        }
        let ledger = Ledger {
            user: self.user,
            sha256: &plan.package.sha256,
            kind: plan.package.kind.as_str(),
            label: &plan.package.label,
        };
        let transfer = store::open_ledger(self.tx, &ledger, self.now)?;
        let mut went = here.went();
        let mut totals = Map::new();
        let mut told = Vec::with_capacity(plan.bots.len());
        for bot in &plan.bots {
            let (id, watch_chat) = self.bot(bot, transfer)?;
            went.insert(bot.source.key.clone(), id.unwrap_or(0));
            let mut counts = Map::new();
            for (kind, added) in bot.added() {
                let total = totals.get(kind).and_then(Value::as_u64).unwrap_or(0);
                totals.insert(kind.into(), (total + added as u64).into());
                counts.insert(kind.into(), added.into());
            }
            told.push(json!({
                "key": bot.source.key,
                "bot_id": id,
                "name": bot.target_name,
                "new": bot.target == Target::New,
                "counts": counts,
                "watch_chat": watch_chat,
                "renamed": bot.renamed,
            }));
        }
        store::close_ledger(self.tx, transfer, &went, &Value::Object(totals))?;
        Ok(json!({
            "label": plan.package.label,
            "imported_on": here.today().to_string(),
            "bots": told,
            "packs": plan.packs().map(|pack| &pack.name).collect::<Vec<_>>(),
            "connectors": plan.connectors().iter().map(|c| &c.title).collect::<Vec<_>>(),
            "settings": settings.iter().map(|(key, _)| *key).collect::<Vec<_>>(),
            "notes": plan.said(),
        }))
    }

    /// One bot and all that comes with it; its id here, none for the
    /// built-in bot, and the chat its watches are in.
    fn bot(&self, plan: &BotPlan<'_>, transfer: i64) -> Checked<(Option<i64>, Option<i64>)> {
        let id = self.row(plan)?;
        let owner = Owner {
            user: self.user.to_string(),
            bot: id,
        };
        if plan.brings_text() {
            store::mark_from_file(self.tx, &owner, self.now)?;
        }
        if plan.written.is_some() || plan.brings_text() {
            // None of its automations trades on its own by what a file says.
            routines::asks_again(self.tx, &owner, self.now)?;
        }
        let change = Change {
            actor: Actor::Person,
            summary: self.summary.clone(),
            conversation_id: None,
        };
        if let Some(state) = &plan.memory {
            let outcome = memory::write_in(self.tx, &owner, state, &change, self.now)?;
            if !matches!(outcome, Outcome::Saved(_)) {
                // It was read in this transaction, so nothing came between.
                let what = format!(
                    "The memory of an imported bot was not stored: {:?}",
                    outcome
                );
                return Err(Stop::Failed(AppError::Internal(what)));
            }
        }
        for skill in &plan.skills {
            let source = skill.source;
            let history: Vec<Earlier<'_>> = source
                .history
                .iter()
                .map(|earlier| Earlier {
                    at: earlier.at,
                    actor: &earlier.actor,
                    summary: &earlier.summary,
                    before: earlier.before.as_deref(),
                    after: earlier.after.as_deref(),
                })
                .collect();
            let rules = Rules {
                description: source.description.clone(),
                body: source.body.clone(),
            };
            import_in(
                self.tx,
                &owner,
                &skill.name,
                &rules,
                &history,
                &change,
                self.now,
            )?;
        }
        for automation in &plan.automations.added {
            let fields = automation.fields.clone();
            routines::insert(self.tx, &owner, automation.trigger, fields, self.now)?;
        }
        let watch_chat = self.watches(plan, &owner)?;
        store::add_calls(self.tx, &owner, &plan.calls, transfer)?;
        for chat in &plan.chats {
            self.chat(chat, id)?;
        }
        Ok((id, watch_chat))
    }

    /// Its price watches, paused, in the bot's chat for reports, which then
    /// holds what a file says: each note is what the bot is told once the
    /// price is met. The chat; none where there are none.
    fn watches(&self, plan: &BotPlan<'_>, owner: &Owner) -> Checked<Option<i64>> {
        if plan.watches.added.is_empty() {
            return Ok(None);
        }
        let chat = routines::chats::main(self.tx, owner, self.now)?;
        for watch in &plan.watches.added {
            let new = NewWatch {
                user: &owner.user,
                bot: owner.bot,
                conversation: chat,
                symbol: &watch.symbol,
                exchange: &watch.exchange,
                target: &watches::Target::Price(watch.level),
                note: &watch.note,
                price: None,
                expires_at: watch.expires_at,
                set_with: &SetWith::default(),
                outside: true,
            };
            watches::add_paused(self.tx, &new, self.now)?;
        }
        Ok(Some(chat))
    }

    /// The bot itself: made, or given the job and the instructions the
    /// trader ticked, which its history keeps.
    fn row(&self, plan: &BotPlan<'_>) -> Checked<Option<i64>> {
        let Some(written) = plan.written.clone() else {
            return Ok(plan.before.as_ref().and_then(|bot| bot.id));
        };
        let Some(before) = &plan.before else {
            let made = bots::insert(self.tx, self.user, written, self.now)?;
            return Ok(made.id);
        };
        let after: bot::Bot = bots::save(self.tx, self.user, written, self.now)?;
        let told = history::changes(self.tx, before, &after);
        bots::record(self.tx, self.user, after.id, &told, self.now)?;
        Ok(after.id)
    }

    /// A chat as it was there, for reading and for a search.
    fn chat(&self, chat: &Chat, bot: Option<i64>) -> Checked<()> {
        let new = NewConversation {
            user: self.user.to_string(),
            title: chat.title.clone(),
            surface: "chat".to_string(),
            bot_id: bot,
        };
        let id = insert_conversation(self.tx, &new, chat.created_at)?.id;
        for message in &chat.messages {
            let report = message.report.as_deref();
            let report = report.map(|routine| json!([from_file(routine, message.created_at)]));
            let new = NewMessage {
                role: message.role,
                content: &message.content,
                tools: message.tools.as_ref(),
                notices: report.as_ref(),
                sent_mid_turn: false,
                origin: message.origin,
            };
            insert_message(self.tx, id, &new, message.created_at)?;
        }
        store::settle_chat(self.tx, id, chat.created_at)?;
        Ok(())
    }
}

/// A name the plan found free is taken: it was read in this transaction, so
/// this does not happen.
fn taken(what: &str, name: &str) -> Stop {
    Stop::Failed(AppError::Internal(format!(
        "The name of {} was taken while importing: {}",
        what, name
    )))
}
