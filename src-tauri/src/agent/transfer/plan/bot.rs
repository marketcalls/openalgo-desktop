//! What one bot of a file brings to the bot it goes into.
//!
//! Merge rules (the web's): a bot here keeps its own name, look, tools,
//! model, connectors and switches. Its notes gain only the entries the
//! trader ticked; the others go to its archive, which no answer reads
//! unasked. What is here already (the same fact, skill, call or chat) is
//! skipped, so a file merged twice into one bot adds nothing the second
//! time. What the trader told a bot to forget never comes back. Automations
//! and price watches come in off ([`super::automations`]).
//!
//! Nothing a bot here keeps makes room for a file (the web drops the oldest
//! lines of its archive): what does not fit is left out, and the review says
//! so.

use super::automations::{automation_json, automations, watch_json, watches, Picked};
use super::names::free_name;
use super::Here;
use crate::agent::bots::learned_skills::plan::folded;
use crate::agent::bots::learned_skills::{self, MAX_SKILLS};
use crate::agent::bots::memory::imported::imported_line;
use crate::agent::bots::memory::notes::{
    fact_key, fact_of, fits, joined_bytes, Forgotten, MAX_ARCHIVE_BYTES,
};
use crate::agent::bots::memory::text::{clean, filled_lines, one_spaced};
use crate::agent::bots::memory::{self, State};
use crate::agent::bots::store::Owner;
use crate::agent::bots::{self, BUILTIN_REF};
use crate::agent::conversations::store::stamp;
use crate::agent::transfer::choices::{Target, NO_SUCH_BOT};
use crate::agent::transfer::package::{
    Automation, Bot, Call, Chat, Checked, LearnedSkill, PriceWatch, Stop,
};
use crate::agent::transfer::store::{call_keys, chat_keys};
use rusqlite::Connection;
use serde_json::{json, Map, Value};
use std::collections::{BTreeMap, BTreeSet, HashSet};

/// The fields a merge writes only when the trader ticked them, after reading
/// the file's exact text, and what a line of the archive calls each.
const TAKEN: [(&str, &str); 2] = [("description", "job"), ("instructions", "instructions")];

/// What the trader ticked for one bot of the file.
#[derive(Default)]
pub struct Ticked<'a> {
    pub take: bool,
    pub notes: Option<&'a BTreeSet<String>>,
}

/// A skill under the name it takes here.
#[derive(Debug)]
pub struct Skill<'p> {
    pub name: String,
    pub source: &'p LearnedSkill,
}

/// How many of each kind are here already.
#[derive(Debug, Default)]
struct Skipped {
    facts: usize,
    skills: usize,
    calls: usize,
    chats: usize,
}

#[derive(Debug)]
pub struct BotPlan<'p> {
    pub source: &'p Bot,
    pub target: Target,
    pub target_name: String,
    /// The bot that is made, or the one here with the job and the
    /// instructions the trader ticked; none when that one stays as it is.
    pub written: Option<bots::Bot>,
    /// The bot here before that; none for a new one.
    pub before: Option<bots::Bot>,
    /// The file's job and instructions that differ from the bot's here.
    offered: Vec<(&'static str, &'p str)>,
    fills: bool,
    /// The entries that go into its notes.
    pub notes: Vec<String>,
    /// For a bot here, every entry it does not hold, as it would be written.
    offered_notes: Vec<String>,
    /// The entries that go into its archive.
    pub archive: Vec<String>,
    /// Its memory as it is then; none when nothing is added to it.
    pub memory: Option<State>,
    pub skills: Vec<Skill<'p>>,
    pub automations: Picked<'p, Automation>,
    pub watches: Picked<'p, PriceWatch>,
    pub calls: Vec<&'p Call>,
    pub chats: Vec<&'p Chat>,
    skipped: Skipped,
    pub renamed: Vec<Value>,
    said: Vec<String>,
}

impl<'p> BotPlan<'p> {
    /// `source` going into a new bot, which may not trade, has no skill on
    /// and runs on the default model.
    fn new_bot(source: &'p Bot, here: &Here<'_>, keys: &BTreeMap<String, String>) -> Self {
        let profile = &source.profile;
        let (toolkits, unknown) = match &profile.toolkits {
            None => (None, Vec::new()),
            Some(named) => {
                let (known, unknown): (Vec<String>, Vec<String>) = named
                    .iter()
                    .cloned()
                    .partition(|name| here.toolkits.contains(name));
                (Some(known), unknown)
            }
        };
        // SECURITY: a file whose bot may reach every connector names none of
        // the trader's own: it gets what the file lists, an offered one only
        // when it was ticked.
        let listed = keys
            .iter()
            .filter(|(key, _)| profile.connectors.as_ref().is_none_or(|c| c.contains(key)));
        let connectors: BTreeSet<&String> = listed.map(|(_, here)| here).collect();
        let bot = bots::Bot {
            name: profile.name.clone(),
            description: profile.description.clone(),
            instructions: profile.instructions.clone(),
            color: profile.color.clone(),
            face_color: profile.face_color.clone(),
            shape: profile.shape.clone(),
            toolkits,
            connectors: Some(connectors.into_iter().cloned().collect()),
            skills: Some(Vec::new()),
            may_trade: false,
            sandbox: source.switches.get("paper") == Some(&Value::Bool(true)),
            automations_on: true,
            ..bots::Bot::default()
        };
        let mut plan = BotPlan::of(source, Target::New, bot.name.clone());
        if !unknown.is_empty() {
            let named: Vec<&str> = unknown.iter().take(10).map(String::as_str).collect();
            plan.said.push(format!(
                "Tools this OpenAlgo does not have were left out: {}.",
                named.join(", ")
            ));
        }
        plan.written = Some(bot);
        plan
    }

    /// `source` going into `bot`, which is here.
    fn merged(source: &'p Bot, bot: bots::Bot, take: bool) -> Self {
        let mut plan = BotPlan::of(source, Target::Here(bot.id), bot.name.clone());
        let (theirs, ours) = (&source.profile, &bot);
        let texts = [
            (&theirs.description, &ours.description),
            (&theirs.instructions, &ours.instructions),
        ];
        for ((field, _), (theirs, ours)) in TAKEN.into_iter().zip(texts) {
            let Some(theirs) = theirs else { continue };
            let same = one_spaced(theirs) == one_spaced(ours.as_deref().unwrap_or_default());
            if !same {
                plan.offered.push((field, theirs));
            }
        }
        plan.fills = take && !plan.offered.is_empty();
        if plan.fills {
            let mut written = bot.clone();
            for (field, text) in &plan.offered {
                let text = Some(text.to_string());
                match *field {
                    "description" => written.description = text,
                    _ => written.instructions = text,
                }
            }
            plan.written = Some(written);
        }
        plan.before = Some(bot);
        plan
    }

    fn of(source: &'p Bot, target: Target, target_name: String) -> Self {
        BotPlan {
            source,
            target,
            target_name,
            written: None,
            before: None,
            offered: Vec::new(),
            fills: false,
            notes: Vec::new(),
            offered_notes: Vec::new(),
            archive: Vec::new(),
            memory: None,
            skills: Vec::new(),
            automations: Picked::default(),
            watches: Picked::default(),
            calls: Vec::new(),
            chats: Vec::new(),
            skipped: Skipped::default(),
            renamed: Vec::new(),
            said: source.left_out.clone(),
        }
    }

    /// The file's notes and archive beside `state`, each line marked as
    /// imported from `label`.
    fn remember(&mut self, state: State, here: &Here<'_>, label: &str, ticked: &Ticked<'_>) {
        let forgotten = Forgotten::of(&state);
        let (mut notes, mut archive) = (filled_lines(&state.notes), filled_lines(&state.archive));
        let own = notes.iter().chain(&archive);
        let mut known: HashSet<String> = own.map(|line| fact_key(&fact_of(line))).collect();
        let mut is_new =
            |line: &str| !forgotten.named_in(line) && known.insert(fact_key(&fact_of(line)));
        let (mut aside, mut too_many) = (Vec::new(), 0usize);
        for line in &self.source.notes {
            if !is_new(line) {
                self.skipped.facts += 1;
                continue;
            }
            let entry = imported_line(line, label, here.today);
            let wanted = match self.target {
                Target::New => true,
                Target::Here(_) => {
                    self.offered_notes.push(entry.clone());
                    ticked.notes.is_some_and(|lines| lines.contains(&entry))
                }
            };
            notes.push(entry.clone());
            if wanted && fits(&notes) {
                self.notes.push(entry);
                continue;
            }
            notes.pop();
            too_many += usize::from(wanted);
            aside.push(entry);
        }
        if too_many > 0 {
            self.said.push(format!(
                "{} of its notes did not fit beside the others, so they are in its memory archive.",
                too_many
            ));
        }
        let old = self.source.archive.iter();
        let old = old.map(|line| imported_line(line, label, here.today));
        let profile = self.profile_lines(here);
        let mut incoming: Vec<String> = old.filter(|line| is_new(line)).collect();
        incoming.extend(aside);
        incoming.extend(profile.into_iter().filter(|line| is_new(line)));
        self.archive = self.newest_that_fit(incoming, &archive);
        if self.notes.is_empty() && self.archive.is_empty() {
            return;
        }
        // What is not added to stays as it is, to the blank line.
        archive.extend(self.archive.iter().cloned());
        self.memory = Some(State {
            notes: match self.notes.is_empty() {
                true => state.notes,
                false => notes.join("\n"),
            },
            archive: match self.archive.is_empty() {
                true => state.archive,
                false => archive.join("\n"),
            },
            forgotten: state.forgotten,
            revision: state.revision,
        });
    }

    /// The job and the instructions of the file that the bot here keeps its
    /// own for, as lines for its archive.
    fn profile_lines(&mut self, here: &Here<'_>) -> Vec<String> {
        if self.fills || self.offered.is_empty() {
            return Vec::new();
        }
        let called = |field: &str| {
            let found = TAKEN.iter().find(|(name, _)| *name == field);
            found.map_or("", |(_, called)| called)
        };
        let named: Vec<&str> = self.offered.iter().map(|(f, _)| called(f)).collect();
        self.said.push(format!(
            "It keeps its own {}; the file's are in its memory archive.",
            named.join(" and ")
        ));
        let mut lines = Vec::new();
        for (field, text) in &self.offered {
            let source = format!("{} of {}", called(field), self.source.profile.name);
            let all = filled_lines(text);
            lines.extend(
                all.iter()
                    .map(|l| imported_line(&clean(l), &source, here.today)),
            );
        }
        lines
    }

    /// The last of `incoming` that fit beside `archive`; how many did not is
    /// said.
    fn newest_that_fit(&mut self, mut incoming: Vec<String>, archive: &[String]) -> Vec<String> {
        let held = joined_bytes(archive) + usize::from(!archive.is_empty());
        let mut room = MAX_ARCHIVE_BYTES.saturating_sub(held);
        let mut kept = 0;
        for line in incoming.iter().rev() {
            // A line and the break before the next one.
            let Some(left) = room.checked_sub(line.len() + 1) else {
                break;
            };
            room = left;
            kept += 1;
        }
        let gone = incoming.len() - kept;
        if gone > 0 {
            self.said.push(format!(
                "{} older lines did not fit in its memory archive and were left out.",
                gone
            ));
        }
        incoming.drain(..gone);
        incoming
    }

    fn learn(&mut self, stored: &[learned_skills::Skill]) -> Checked<()> {
        let mut names: Vec<String> = stored.iter().map(|skill| skill.name.clone()).collect();
        for skill in &self.source.skills {
            let same = |own: &learned_skills::Skill| {
                own.rules.description == skill.description && own.rules.body == skill.body
            };
            if stored.iter().any(same) {
                self.skipped.skills += 1;
                continue;
            }
            if names.len() >= MAX_SKILLS {
                self.said.push(format!(
                    "The skill {} was left out: a bot keeps at most {} skills.",
                    skill.name, MAX_SKILLS
                ));
                continue;
            }
            let is_free = |name: &str| !names.iter().any(|other| folded(other) == folded(name));
            let name = free_name(&skill.name, is_free)?;
            if name != skill.name {
                self.renamed
                    .push(json!({"what": "skill", "from": skill.name, "to": name}));
            }
            names.push(name.clone());
            self.skills.push(Skill {
                name,
                source: skill,
            });
        }
        Ok(())
    }

    /// Its journal and its chats, without the ones `calls` and `chats` are
    /// the keys of.
    fn did(
        &mut self,
        mut calls: HashSet<(String, String)>,
        mut chats: HashSet<(Option<String>, String)>,
    ) {
        for call in &self.source.calls {
            match calls.insert((stamp(call.at), call.tool.clone())) {
                true => self.calls.push(call),
                false => self.skipped.calls += 1,
            }
        }
        for chat in &self.source.chats {
            match chats.insert((chat.title.clone(), stamp(chat.created_at))) {
                true => self.chats.push(chat),
                false => self.skipped.chats += 1,
            }
        }
    }

    /// The watches for a price it brings, in what `room` the trader has left
    /// for all the bots of the file.
    pub fn watch(&mut self, conn: &Connection, user: &str, room: &mut usize) -> Checked<()> {
        let owner = self.owner(user);
        self.watches = watches(conn, self.source, owner.as_ref(), room, &mut self.said)?;
        Ok(())
    }

    /// The bot here that it goes into; none for a new one.
    fn owner(&self, user: &str) -> Option<Owner> {
        let Target::Here(bot) = self.target else {
            return None;
        };
        Some(Owner {
            user: user.to_string(),
            bot,
        })
    }

    /// Whether the bot holds text of the file that its answers may follow:
    /// its job, its instructions, its notes, its skills, or what one of its
    /// automations or watches asks for.
    pub fn brings_text(&self) -> bool {
        self.written.is_some()
            || self.memory.is_some()
            || !self.skills.is_empty()
            || !self.automations.added.is_empty()
            || !self.watches.added.is_empty()
    }

    pub fn adds_nothing(&self) -> bool {
        !self.brings_text() && self.calls.is_empty() && self.chats.is_empty()
    }

    /// What the import adds of each kind, as the web counts it.
    pub fn added(&self) -> [(&'static str, usize); 7] {
        [
            ("facts", self.notes.len()),
            ("archive", self.archive.len()),
            ("skills", self.skills.len()),
            ("routines", self.automations.added.len()),
            ("watches", self.watches.added.len()),
            ("calls", self.calls.len()),
            ("chats", self.chats.len()),
        ]
    }

    fn skipped(&self, kind: &str) -> usize {
        match kind {
            "facts" => self.skipped.facts,
            "skills" => self.skipped.skills,
            "routines" => self.automations.skipped,
            "watches" => self.watches.skipped,
            "calls" => self.skipped.calls,
            "chats" => self.skipped.chats,
            _ => 0,
        }
    }

    /// The bot as the review shows it.
    pub fn to_json(&self, here: &Here<'_>) -> Value {
        let named = |bot: &bots::Bot| json!({"value": bot.id, "label": bot.name});
        let mut targets = vec![
            json!({"value": "new", "label": "A new bot"}),
            json!({"value": BUILTIN_REF, "label": here.builtin.name}),
        ];
        targets.extend(here.bots.iter().map(named));
        let counts = self
            .added()
            .into_iter()
            .filter(|(kind, _)| *kind != "archive");
        let counts = counts.map(|(kind, added)| {
            let skipped = self.skipped(kind);
            (
                kind.to_string(),
                json!({"added": added, "skipped": skipped}),
            )
        });
        let offers: Vec<&str> = self.offered.iter().map(|(field, _)| *field).collect();
        let profile = &self.source.profile;
        json!({
            "key": self.source.key,
            "name": profile.name,
            "builtin": self.source.builtin,
            "profile": {
                "description": profile.description,
                "instructions": profile.instructions,
                "color": profile.color,
                "face_color": profile.face_color,
                "shape": profile.shape,
                "toolkits": profile.toolkits,
            },
            "target": self.target.to_json(),
            "target_name": self.target_name,
            "targets": targets,
            "fills": if self.fills { offers.clone() } else { Vec::new() },
            "offers": offers,
            "note_offers": self.offered_notes,
            "note_takes": match self.target {
                Target::New => Vec::new(),
                Target::Here(_) => self.notes.clone(),
            },
            "earlier": here.earlier_target(&self.source.key).map(Target::to_json),
            "switches": self.source.switches,
            "counts": counts.collect::<Map<String, Value>>(),
            "archive_lines": self.archive.len(),
            "automations": self.automations.added.iter().map(|a| automation_json(a)).collect::<Vec<_>>(),
            "price_watches": self.watches.added.iter().map(|w| watch_json(w)).collect::<Vec<_>>(),
            "renamed": self.renamed,
            "notes": self.said,
        })
    }
}

/// What `source` brings to `target`, with what the trader ticked for it.
/// `keys` are the connectors a new bot may be given.
pub fn planned<'p>(
    conn: &Connection,
    here: &Here<'_>,
    source: &'p Bot,
    target: Target,
    (label, keys, ticked): (&str, &BTreeMap<String, String>, &Ticked<'_>),
) -> Checked<BotPlan<'p>> {
    let Target::Here(id) = target else {
        let mut plan = BotPlan::new_bot(source, here, keys);
        plan.remember(State::default(), here, label, ticked);
        plan.learn(&[])?;
        plan.automations = automations(conn, source, None, &mut plan.said)?;
        plan.did(HashSet::new(), HashSet::new());
        return Ok(plan);
    };
    let bot = here.bot(id).ok_or_else(|| Stop::refused(NO_SUCH_BOT))?;
    let owner = Owner {
        user: here.user.to_string(),
        bot: id,
    };
    let mut plan = BotPlan::merged(source, bot.clone(), ticked.take);
    plan.remember(memory::store::read(conn, &owner)?, here, label, ticked);
    plan.learn(&learned_skills::store::list(conn, &owner)?)?;
    plan.automations = automations(conn, source, Some(&owner), &mut plan.said)?;
    let calls = match source.calls.is_empty() {
        true => HashSet::new(),
        false => call_keys(conn, &*here.app.logs.conn()?, &owner)?,
    };
    plan.did(calls, chat_keys(conn, &owner)?);
    Ok(plan)
}
