//! What an import would add, merge and skip, worked out before anything is
//! written (the web's `transfer/plan.py`).
//!
//! The review shows a [`Plan`]; the import works out the same plan again in
//! its own transaction and writes it, when it is still the one the trader
//! read ([`Plan::digest`]). When the Agent changed in between, nothing is
//! written and the trader sees the new review.
//!
//! SECURITY: nothing of a file reaches a bot here (its prompt, its tools, its
//! connectors or its switches) unless the trader saw that exact item on the
//! review and ticked it. Every bot of a file goes into a new bot, which never
//! trades, unless the trader chose a bot here for it: not by a name, not by
//! an earlier import of the same file.

mod automations;
mod bot;
mod connectors;
mod names;
mod packs;

pub use bot::{BotPlan, Skill};

use super::choices::{Choices, Target, NO_SUCH_BOT};
use super::mask::Masker;
use super::package::{Checked, Package, Stop};
use super::settings_policy::{self, SettingChoice};
use super::store::{earlier, Went};
use crate::agent::bots::memory::service::today;
use crate::agent::bots::service::MAX_BOTS;
use crate::agent::bots::{self, choices as toolkits};
use crate::agent::mcp::store as mcp;
use crate::agent::settings::{store as settings, Snapshot};
use crate::agent::skills::store as skills;
use crate::agent::skills::uploads::Pack;
use crate::state::AppState;
use bot::Ticked;
use chrono::NaiveDate;
use connectors::Connectors;
use packs::Packs;
use rusqlite::Connection;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::borrow::Cow;
use std::collections::BTreeSet;

/// What the Agent holds now, read once for a plan.
pub struct Here<'a> {
    pub app: &'a AppState,
    pub user: &'a str,
    pub masker: &'a Masker,
    today: NaiveDate,
    bots: Vec<bots::Bot>,
    builtin: bots::Bot,
    toolkits: Vec<String>,
    /// Where an earlier import of the same file put its bots.
    earlier: Option<Went>,
}

impl<'a> Here<'a> {
    /// The Agent of `user` as `conn` finds it, for the file named `sha256`.
    pub fn read(
        app: &'a AppState,
        conn: &Connection,
        user: &'a str,
        masker: &'a Masker,
        sha256: &str,
    ) -> Checked<Here<'a>> {
        let builtin = bots::store::get(conn, None, user)?;
        Ok(Here {
            app,
            user,
            masker,
            today: today(app),
            bots: bots::store::list(conn, user)?,
            builtin: builtin.ok_or_else(|| Stop::refused(NO_SUCH_BOT))?,
            toolkits: toolkits(app.agent.toolkits())
                .map(|group| group.key.to_string())
                .collect(),
            earlier: earlier(conn, user, sha256)?,
        })
    }

    fn bot(&self, id: Option<i64>) -> Option<&bots::Bot> {
        match id {
            None => Some(&self.builtin),
            id => self.bots.iter().find(|bot| bot.id == id),
        }
    }

    pub fn today(&self) -> NaiveDate {
        self.today
    }

    /// Where earlier imports of this file put its bots.
    pub fn went(&self) -> Went {
        self.earlier.clone().unwrap_or_default()
    }

    /// The bot an earlier import of this file put the one under `key` into,
    /// while it is still here. The review offers it and never chooses it.
    fn earlier_target(&self, key: &str) -> Option<Target> {
        let id = match *self.earlier.as_ref()?.get(key)? {
            0 => None,
            id => Some(id),
        };
        self.bot(id).map(|bot| Target::Here(bot.id))
    }
}

/// A whole import.
pub struct Plan<'p> {
    pub package: &'p Package,
    pub bots: Vec<BotPlan<'p>>,
    packs: Packs<'p>,
    connectors: Connectors,
    settings: Vec<SettingChoice>,
    /// Whether the settings that may be applied are.
    apply_settings: bool,
    said: Vec<String>,
    /// Why these choices cannot be imported as they stand. The review still
    /// shows them, so the trader can choose again.
    pub blocked: Option<String>,
}

/// Where each bot of the file goes: where the trader chose, else a new bot.
fn targets(package: &Package, choices: &Choices, here: &Here<'_>) -> Checked<Vec<Target>> {
    let targets = package.bots.iter().map(|bot| {
        let target = choices.bots.get(&bot.key).copied().unwrap_or(Target::New);
        match target {
            Target::Here(id) if here.bot(id).is_none() => Err(Stop::refused(NO_SUCH_BOT)),
            target => Ok(target),
        }
    });
    targets.collect()
}

fn blocked(targets: &[Target], here: &Here<'_>) -> Option<String> {
    let merged: Vec<&Target> = targets.iter().filter(|t| **t != Target::New).collect();
    if merged.iter().collect::<BTreeSet<_>>().len() != merged.len() {
        return Some(
            "Two bots of the file go into the same bot. Choose another for one.".to_string(),
        );
    }
    let added = (targets.len() - merged.len()) as i64;
    let have = here.bots.len() as i64;
    (added > 0 && have + added > MAX_BOTS).then(|| {
        format!(
            "You have {} bots and OpenAlgo keeps at most {}. Merge some of the file's bots into yours, or delete bots you no longer use.",
            have, MAX_BOTS
        )
    })
}

/// The whole import of `package` with the trader's `choices`.
pub fn planned<'p>(
    conn: &Connection,
    here: &Here<'_>,
    package: &'p Package,
    choices: &Choices,
) -> Checked<Plan<'p>> {
    let targets = targets(package, choices, here)?;
    let mut said = package.left_out.clone();
    let rows = mcp::rows(conn)?;
    let connectors = connectors::planned(
        &package.connectors,
        &rows,
        &choices.connectors,
        here,
        &mut said,
    );
    let packs = packs::planned(&package.packs, &skills::list(conn)?)?;
    let snapshot = Snapshot::from_rows(&settings::read_all(conn)?, &here.app.data_dir);
    let blocked = blocked(&targets, here);
    let bots = package.bots.iter().zip(targets).map(|(bot, target)| {
        let ticked = Ticked {
            take: choices.take.get(&bot.key) == Some(&true),
            notes: choices.notes.get(&bot.key),
        };
        let shared = (package.label.as_str(), &connectors.keys, &ticked);
        bot::planned(conn, here, bot, target, shared)
    });
    let mut bots: Vec<BotPlan<'p>> = bots.collect::<Checked<_>>()?;
    let mut room = automations::room_for_watches(conn, here.user)?;
    for bot in &mut bots {
        bot.watch(conn, here.user, &mut room)?;
    }
    Ok(Plan {
        package,
        bots,
        packs,
        connectors,
        settings: settings_policy::choices(&package.settings, &snapshot),
        apply_settings: choices.settings,
        said,
        blocked,
    })
}

impl Plan<'_> {
    /// The uploaded skills that are added, each under the name it takes.
    pub fn packs(&self) -> impl Iterator<Item = &Pack> {
        self.packs.added.iter().map(Cow::as_ref)
    }

    pub fn connectors(&self) -> &[crate::agent::mcp::imported::Imported] {
        &self.connectors.added
    }

    /// The settings that are applied, each with the text that is stored.
    pub fn settings(&self) -> Vec<(&'static str, String)> {
        let chosen = self.settings.iter().filter(|_| self.apply_settings);
        chosen
            .filter_map(|choice| Some((choice.key, choice.stored.clone()?)))
            .collect()
    }

    /// What could not come, each in a sentence.
    pub fn said(&self) -> &[String] {
        &self.said
    }

    fn adds_nothing(&self) -> bool {
        self.packs.added.is_empty()
            && self.connectors.added.is_empty()
            && self.settings().is_empty()
            && self.bots.iter().all(BotPlan::adds_nothing)
    }

    /// The review the trader reads before the import.
    pub fn to_json(&self, here: &Here<'_>) -> Value {
        let settings = self.settings.iter().map(|choice| {
            json!({
                "key": choice.key,
                "value": choice.shown,
                "here": choice.here,
                "offered": choice.stored.is_some(),
                "reason": choice.reason,
            })
        });
        let bots = self.bots.iter().map(|bot| bot.to_json(here));
        let mut review = json!({
            "kind": self.package.kind.as_str(),
            "label": self.package.label,
            "exported_at": self.package.exported_at,
            "openalgo_version": self.package.openalgo_version,
            "imported_before": here.earlier.is_some(),
            "bots": bots.collect::<Vec<_>>(),
            "packs": self.packs.to_json(),
            "connectors": self.connectors.to_json(),
            "settings": settings.collect::<Vec<_>>(),
            "notes": self.said,
            "nothing_new": self.adds_nothing(),
            "blocked": self.blocked,
        });
        review["review"] = self.digest(&review).into();
        review
    }

    /// Names this review and everything the import would write for it: the
    /// trader's approval is for that alone.
    fn digest(&self, review: &Value) -> String {
        let mut hashed = Sha256::new();
        let mut add = |text: &str| {
            hashed.update((text.len() as u64).to_le_bytes());
            hashed.update(text.as_bytes());
        };
        add(&self.package.sha256);
        add(&review.to_string());
        for (key, text) in self.settings() {
            add(key);
            add(&text);
        }
        for connector in &self.connectors.added {
            add(&connector.key);
            add(&connector.url);
        }
        for bot in &self.bots {
            let lent = bot.written.as_ref().and_then(|bot| bot.connectors.as_ref());
            add(&json!(lent).to_string());
            bot.archive.iter().for_each(|line| add(line));
            bot.skills.iter().for_each(|skill| add(&skill.name));
            // Whole, its time too: the review has that in words.
            for automation in &bot.automations.added {
                add(&json!(automation.fields).to_string());
            }
            for watch in &bot.watches.added {
                add(&format!("{:?}", watch));
            }
            for call in &bot.calls {
                add(&format!("{} {}", call.at, call.tool));
            }
            for chat in &bot.chats {
                add(&format!("{} {:?}", chat.created_at, chat.title));
            }
        }
        hex::encode(hashed.finalize())
    }
}
