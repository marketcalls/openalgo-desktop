//! An `openalgo.agent` zip read into a [`Package`] (the web's
//! `transfer/reader.py`).
//!
//! Every field is read with its exact type and its limit, and checked by the
//! rule the same thing made here keeps. A broken field refuses the whole
//! file, in a sentence that names it.
//!
//! SECURITY: what a file says about trading (a bot's trading switch, its
//! sandbox) is read only as data for the review. Nothing here returns a value
//! that lets anything trade, run or call out.

use super::archive::{self, Parts};
use super::fields::{self, longer_than, no_credentials, refused, Fields, MAX_VALUES};
use super::mask::Masker;
use super::package::{
    Bot, Call, Chat, Checked, Connector, Kind, LearnedSkill, Message, Package, Profile,
    SkillChange, Stop, BUILTIN_KEY, FORMAT, MAX_ARCHIVE_LINES, MAX_BOTS, MAX_CALLS, MAX_CHATS,
    MAX_CONNECTORS, MAX_HISTORY, MAX_MESSAGES, MAX_MESSAGE_CHARS, MAX_PACKS, MAX_ROUTINES,
    MAX_SETTINGS, MAX_WATCHES, VERSION,
};
use super::skill_packs::{no_twins, packs_in, pages_of};
use crate::agent::bots::checks::described;
use crate::agent::bots::learned_skills::plan::{checked, folded};
use crate::agent::bots::learned_skills::{Rules, MAX_SKILLS};
use crate::agent::bots::memory::notes::MAX_ENTRY_CHARS;
use crate::agent::bots::memory::text::{filled_lines, first_chars, one_spaced};
use crate::agent::bots::memory::MAX_LINES;
use crate::agent::bots::BUILTIN_NAME;
use crate::agent::skills::registry::MAX_NAME_CHARS;
use crate::agent::skills::uploads::Pack;
use crate::agent::unattended::TurnOrigin;
use serde_json::{Map, Value};
use std::collections::BTreeMap;

/// What one line of a memory holds: an entry, with its day and its source.
pub const LINE_CHARS: usize = MAX_ENTRY_CHARS + 400;
/// What a skill's history keeps of it before or after a change.
pub const VERSION_CHARS: usize = 20_000;
pub const TOOL_CHARS: usize = 120;
pub const ORDER_IDS: usize = 20;
pub const CHAT_TITLE_CHARS: usize = 300;
/// The longest text of a bot's profile; its own rules are stricter.
const PROFILE_CHARS: usize = 6_000;

pub const MANIFEST: &str = "manifest.json";
const CONNECTORS: &str = "connectors.json";
const SETTINGS: &str = "settings.json";
/// Fields whose own fields are names from elsewhere: a step's arguments, a
/// connector's tools.
const NAMES_FROM_ELSEWHERE: [&str; 2] = ["tools", "tool_permissions"];
/// The ways a call ends that a file tells of.
const OUTCOMES: [&str; 5] = ["done", "failed", "blocked", "approved", "declined"];
const ACTORS: [&str; 3] = ["bot", "person", "undo"];

/// Reads one file: what its values may still come to, and how its chats.
struct Reader<'a> {
    masker: &'a Masker,
    values: usize,
    chats: usize,
    messages: usize,
}

/// A bot's key and the name of the document, of a path `bots/<key>/<name>.json`.
fn bot_part(path: &str) -> Option<(&str, &str)> {
    let (key, name) = path.strip_prefix("bots/")?.split_once('/')?;
    let number = key.strip_prefix("bot-");
    let numbered =
        number.is_some_and(|n| matches!(n.len(), 1..=3) && n.bytes().all(|b| b.is_ascii_digit()));
    let name = name.strip_suffix(".json")?;
    let known = [
        "bot", "memory", "skills", "journal", "routines", "watches", "chats",
    ];
    ((numbered || key == BUILTIN_KEY) && known.contains(&name)).then_some((key, name))
}

/// The skill and the page of a path `skills/<name>/<page>`.
fn pack_part(path: &str) -> Option<(&str, &str)> {
    path.strip_prefix("skills/")?.split_once('/')
}

fn is_wanted(path: &str) -> bool {
    [MANIFEST, CONNECTORS, SETTINGS].contains(&path)
        || bot_part(path).is_some()
        || pack_part(path).is_some()
}

/// An `openalgo.agent` zip, read and checked.
pub fn openalgo_file(data: &[u8], sha256: String, masker: &Masker) -> Checked<Package> {
    let mut parts = archive::unpacked(data, is_wanted)?;
    let mut reader = Reader {
        masker,
        values: MAX_VALUES,
        chats: MAX_CHATS,
        messages: MAX_MESSAGES,
    };
    let manifest = parts.remove(MANIFEST).ok_or_else(|| {
        Stop::refused("This zip is not an OpenAlgo agent file: it has no manifest.")
    })?;
    let manifest = reader.json(&manifest, "manifest")?;
    checked_manifest(&manifest)?;
    let connectors = match parts.remove(CONNECTORS) {
        Some(raw) => reader.connectors(&raw)?,
        None => Vec::new(),
    };
    let settings = match parts.remove(SETTINGS) {
        Some(raw) => reader.settings(&raw)?,
        None => Map::new(),
    };
    let bots = reader.bots(&mut parts)?;
    let short = |name: &str| {
        let text = manifest[name].as_str()?;
        Some(text.to_string()).filter(|text| text.len() <= 40)
    };
    Ok(Package {
        kind: Kind::OpenAlgo,
        label: label(&manifest, &bots),
        sha256,
        packs: packs(parts, masker)?,
        connectors,
        settings,
        exported_at: short("exported_at"),
        openalgo_version: short("openalgo_version"),
        left_out: Vec::new(),
        bots,
    })
}

fn checked_manifest(manifest: &Value) -> Checked<()> {
    if manifest["format"] != FORMAT {
        return Err(Stop::refused(
            "This zip is not an OpenAlgo agent file: it has no OpenAlgo manifest.",
        ));
    }
    match manifest["version"].as_i64() {
        Some(VERSION) => Ok(()),
        Some(newer) if newer > VERSION => Err(Stop::refused(
            "This file was made by a newer OpenAlgo. Update OpenAlgo, then import it again.",
        )),
        _ => Err(Stop::refused(
            "The file's version is not a whole number, so nothing was imported.",
        )),
    }
}

/// What the review calls the file.
fn label(manifest: &Value, bots: &[Bot]) -> String {
    if let (Some("bot"), [one]) = (manifest["scope"].as_str(), bots) {
        return one.profile.name.clone();
    }
    let day = manifest["exported_at"].as_str().and_then(|at| at.get(..10));
    match day.filter(|day| day.parse::<chrono::NaiveDate>().is_ok()) {
        Some(day) => format!("OpenAlgo export of {}", day),
        None => "OpenAlgo export".to_string(),
    }
}

/// The uploaded skills: each folder of `skills/` one of them.
fn packs(parts: Parts, masker: &Masker) -> Checked<Vec<Pack>> {
    let mut grouped: BTreeMap<String, Parts> = BTreeMap::new();
    for (path, raw) in parts {
        if let Some((name, page)) = pack_part(&path) {
            let pages = grouped.entry(name.to_string()).or_default();
            pages.insert(page.to_string(), raw);
        }
    }
    if grouped.len() > MAX_PACKS {
        return Err(Stop::refused(format!(
            "The file holds {} uploaded skills; at most {} come in.",
            grouped.len(),
            MAX_PACKS
        )));
    }
    let mut packs = Vec::new();
    for (name, pages) in grouped {
        packs.extend(packs_in(pages_of(&name, pages), masker)?);
    }
    no_twins(&packs)?;
    Ok(packs)
}

impl Reader<'_> {
    fn json(&mut self, raw: &[u8], at: &str) -> Checked<Value> {
        let value = fields::json(raw, at, &mut self.values)?;
        no_credentials(&value, &NAMES_FROM_ELSEWHERE)?;
        Ok(value)
    }

    fn bots(&mut self, parts: &mut Parts) -> Checked<Vec<Bot>> {
        let mut grouped: BTreeMap<String, BTreeMap<String, Vec<u8>>> = BTreeMap::new();
        let paths: Vec<String> = parts.keys().cloned().collect();
        for path in paths {
            let Some((key, name)) = bot_part(&path) else {
                continue;
            };
            let raw = parts.remove(&path).unwrap_or_default();
            let documents = grouped.entry(key.to_string()).or_default();
            documents.insert(name.to_string(), raw);
        }
        if grouped.len() > MAX_BOTS {
            return Err(Stop::refused(format!(
                "The file holds {} bots; an import holds at most {}.",
                grouped.len(),
                MAX_BOTS
            )));
        }
        if let Some((key, _)) = grouped.iter().find(|(_, d)| !d.contains_key("bot")) {
            return Err(refused(key, "has no profile"));
        }
        let mut ordered: Vec<_> = grouped.into_iter().collect();
        ordered.sort_by_key(|(key, _)| (key != BUILTIN_KEY, key.len(), key.clone()));
        ordered
            .into_iter()
            .map(|(key, documents)| self.bot(&key, documents))
            .collect()
    }

    /// One bot; each document is let go once it is read.
    fn bot(&mut self, key: &str, mut documents: BTreeMap<String, Vec<u8>>) -> Checked<Bot> {
        let builtin = key == BUILTIN_KEY;
        let at = match builtin {
            true => "the built-in bot".to_string(),
            false => format!("bot {}", key),
        };
        let mut document = |name: &str| -> Checked<Value> {
            match documents.remove(name) {
                Some(raw) => self.json(&raw, &format!("bots/{}/{}.json", key, name)),
                None => Ok(Value::Null),
            }
        };
        let (head, memory) = (document("bot")?, document("memory")?);
        let (skills, journal) = (document("skills")?, document("journal")?);
        let (routines, watches) = (document("routines")?, document("watches")?);
        let chats = document("chats")?;
        let masker = self.masker;
        let head = Fields::of(&head, format!("{} profile", at), masker)?;
        if head.flag("builtin", "built-in flag")?.unwrap_or_default() != builtin {
            return Err(refused(
                &at,
                "is marked as the built-in bot in one place and not in another",
            ));
        }
        let memory = Fields::of_optional(Some(&memory), format!("{} memory", at), masker)?;
        Ok(Bot {
            key: key.to_string(),
            builtin,
            profile: profile(head.get("profile"), &at, builtin, masker)?,
            switches: switches(head.get("switches"), &at, masker)?,
            notes: lines(&memory, "notes", MAX_LINES)?,
            archive: lines(&memory, "archive", MAX_ARCHIVE_LINES)?,
            skills: learned(&skills, &at, masker)?,
            calls: calls(&journal, &at, masker)?,
            chats: self.chats(&chats, &at)?,
            left_out: automations(&routines, &watches, &at, masker)?,
        })
    }

    /// The chats of one bot, counted with those of the others.
    fn chats(&mut self, raw: &Value, at: &str) -> Checked<Vec<Chat>> {
        let listed = fields::items(Some(raw), &format!("{} chats", at), self.chats)?;
        self.chats -= listed.len();
        let mut found = Vec::with_capacity(listed.len());
        for (at, value) in listed {
            let chat = Fields::of(value, at, self.masker)?;
            let messages = chat.items("messages", "messages", self.messages)?;
            self.messages -= messages.len();
            let messages = messages
                .into_iter()
                .filter_map(|(at, value)| message(at, value, self.masker).transpose());
            found.push(Chat {
                title: chat.optional("title", "title", CHAT_TITLE_CHARS)?,
                created_at: chat.moment("created_at", "time")?,
                messages: messages.collect::<Checked<_>>()?,
            });
        }
        Ok(found)
    }

    fn connectors(&mut self, raw: &[u8]) -> Checked<Vec<Connector>> {
        let value = self.json(raw, "connector list")?;
        let list = Fields::of_optional(Some(&value), "connector", self.masker)?;
        let listed = list.items("connectors", "list", MAX_CONNECTORS)?;
        let mut found: Vec<Connector> = Vec::with_capacity(listed.len());
        for (at, value) in listed {
            let next = connector(&Fields::of(value, at, self.masker)?)?;
            // The trader ticks one by its key.
            if found.iter().any(|other| other.key == next.key) {
                let what = format!("holds two connectors with the key {}", next.key);
                return Err(refused("connector list", &what));
            }
            found.push(next);
        }
        Ok(found)
    }

    /// The settings as data: what each may do here is asked when the plan is
    /// made ([`super::settings_policy`]).
    fn settings(&mut self, raw: &[u8]) -> Checked<Map<String, Value>> {
        let value = self.json(raw, "settings")?;
        let settings = match &value["settings"] {
            Value::Null => return Ok(Map::new()),
            Value::Object(settings) if value.is_object() => settings,
            _ => return Err(refused("settings", "are not a set of named fields")),
        };
        if settings.len() > MAX_SETTINGS {
            let what = format!("hold more than {} values", MAX_SETTINGS);
            return Err(refused("settings", &what));
        }
        match self.masker.json(&value["settings"]) {
            Value::Object(settings) => Ok(settings),
            _ => Ok(Map::new()),
        }
    }
}

fn profile(raw: Option<&Value>, at: &str, builtin: bool, masker: &Masker) -> Checked<Profile> {
    let fields = Fields::of(
        raw.unwrap_or(&Value::Null),
        format!("{} profile", at),
        masker,
    )?;
    let mut named = Map::new();
    for name in [
        "name",
        "description",
        "instructions",
        "color",
        "face_color",
        "shape",
    ] {
        let text = fields.optional(name, name, PROFILE_CHARS)?;
        named.insert(name.to_string(), text.map_or(Value::Null, Value::String));
    }
    if builtin {
        let name = one_spaced(named["name"].as_str().unwrap_or_default());
        let name = first_chars(&name, 80).trim().to_string();
        let name = Some(name).filter(|n| !n.is_empty());
        named.insert(
            "name".into(),
            name.unwrap_or_else(|| BUILTIN_NAME.to_string()).into(),
        );
    }
    let bot = described(&named).map_err(|why| fields.broken(&why))?;
    Ok(Profile {
        name: bot.name,
        description: bot.description,
        instructions: bot.instructions,
        color: bot.color,
        face_color: bot.face_color,
        shape: bot.shape,
        toolkits: fields.names("toolkits", "toolkits", 100)?,
        connectors: fields.names("connectors", "connectors", 100)?,
    })
}

/// A bot's switches as the file has them: data for the review.
fn switches(raw: Option<&Value>, at: &str, masker: &Masker) -> Checked<Map<String, Value>> {
    let fields = Fields::of_optional(raw, format!("{} switches", at), masker)?;
    let mut found = Map::new();
    for name in ["may_trade", "paper", "automations_on", "archived"] {
        let flag = fields.flag(name, name)?;
        found.insert(name.to_string(), flag.map_or(Value::Null, Value::Bool));
    }
    let skills = fields.names("skills", "skills", 200)?.unwrap_or_default();
    found.insert("skills".into(), skills.into());
    Ok(found)
}

/// Lines of a memory, each of them one.
fn lines(memory: &Fields<'_>, name: &str, most: usize) -> Checked<Vec<String>> {
    let mut found = Vec::new();
    for (at, value) in memory.items(name, name, most)? {
        let Value::String(text) = value else {
            return Err(refused(&at, "is not text"));
        };
        if text.contains(['\n', '\r']) {
            return Err(refused(&at, "holds more than one line"));
        }
        if longer_than(text, LINE_CHARS) {
            let what = format!("is longer than {} characters", fields::count(LINE_CHARS));
            return Err(refused(&at, &what));
        }
        found.extend(filled_lines(&memory.taken(text)));
    }
    Ok(found)
}

/// The learned skills, by the rules one made here keeps.
fn learned(raw: &Value, at: &str, masker: &Masker) -> Checked<Vec<LearnedSkill>> {
    let at = format!("{} skills", at);
    let mut kept: Vec<LearnedSkill> = Vec::new();
    for (here, value) in fields::items(Some(raw), &at, MAX_SKILLS)? {
        let skill = skill(&Fields::of(value, here, masker)?)?;
        if kept.iter().any(|o| folded(&o.name) == folded(&skill.name)) {
            let what = format!("hold two skills named like {}", skill.name);
            return Err(refused(&at, &what));
        }
        kept.push(skill);
    }
    Ok(kept)
}

fn skill(fields: &Fields<'_>) -> Checked<LearnedSkill> {
    let (name, rules) = checked(
        &fields.text("name", "name", MAX_NAME_CHARS)?,
        &fields.text("description", "description", 2_000)?,
        &fields.text("body", "rules", 20_000)?,
    )
    .map_err(|why| fields.broken(&why.0))?;
    let history = fields.items("history", "history", MAX_HISTORY)?;
    let history = history
        .into_iter()
        .map(|(at, value)| change(&Fields::of(value, at, fields.masker())?));
    Ok(LearnedSkill {
        name,
        description: rules.description,
        body: rules.body,
        history: history.collect::<Checked<_>>()?,
    })
}

fn change(fields: &Fields<'_>) -> Checked<SkillChange> {
    let actor = fields.get("actor").and_then(Value::as_str);
    let actor = actor
        .filter(|actor| ACTORS.contains(actor))
        .ok_or_else(|| fields.refused("actor", "is not the bot, the trader or an undo"))?;
    Ok(SkillChange {
        at: fields.moment("at", "time")?,
        actor: actor.to_string(),
        summary: fields.text("summary", "summary", 1_000)?,
        before: version(fields, "before")?,
        after: version(fields, "after")?,
    })
}

/// A skill before or after a change: its rules as JSON text, and nothing
/// else of what that text holds.
fn version(fields: &Fields<'_>, name: &str) -> Checked<Option<String>> {
    let Some(text) = fields.raw_text(name, name, VERSION_CHARS)? else {
        return Ok(None);
    };
    let wrong = || fields.refused(name, "is not a skill");
    let rules: Rules = serde_json::from_str(text).map_err(|_| wrong())?;
    let rules = Rules {
        description: fields.taken(&rules.description),
        body: fields.taken(&rules.body),
    };
    serde_json::to_string(&rules).map(Some).map_err(|_| wrong())
}

fn calls(raw: &Value, at: &str, masker: &Masker) -> Checked<Vec<Call>> {
    let journal = Fields::of_optional(Some(raw), format!("{} journal", at), masker)?;
    let listed = journal.items("calls", "calls", MAX_CALLS)?;
    listed
        .into_iter()
        .map(|(at, value)| call(&Fields::of(value, at, masker)?))
        .collect()
}

fn call(fields: &Fields<'_>) -> Checked<Call> {
    let outcome = fields.get("outcome").and_then(Value::as_str);
    let outcome = outcome
        .filter(|outcome| OUTCOMES.contains(outcome))
        .ok_or_else(|| fields.refused("outcome", "is not one a journal shows"))?;
    Ok(Call {
        at: fields.moment("at", "time")?,
        tool: one_spaced(&fields.required("tool", "tool", TOOL_CHARS)?),
        line: one_spaced(&fields.text("line", "line", 2_000)?),
        outcome: outcome.to_string(),
        sandbox: fields.flag("paper", "sandbox")?,
        order_ids: fields
            .names("order_ids", "orders", ORDER_IDS)?
            .unwrap_or_default(),
        chat: fields.optional("chat", "chat", CHAT_TITLE_CHARS)?,
    })
}

/// A message of the trader's or the bot's; none for any other.
fn message(at: String, value: &Value, masker: &Masker) -> Checked<Option<Message>> {
    let fields = Fields::of(value, at, masker)?;
    let role = match fields.get("role").and_then(Value::as_str) {
        Some("user") => "user",
        Some("assistant") => "assistant",
        _ => return Ok(None),
    };
    let tools = match fields.get("tools") {
        None => None,
        Some(steps @ Value::Array(_)) => Some(masker.json(&crate::agent::redact::redact(steps))),
        Some(_) => return Err(fields.refused("tools", "is not a list")),
    };
    Ok(Some(Message {
        role,
        content: fields.text("content", "text", MAX_MESSAGE_CHARS)?,
        origin: TurnOrigin::of_file(fields.get("origin").filter(|_| role == "user")),
        report: match role {
            "assistant" => fields.optional("report", "report", CHAT_TITLE_CHARS)?,
            _ => None,
        },
        created_at: fields.moment("created_at", "time")?,
        tools,
    }))
}

fn connector(fields: &Fields<'_>) -> Checked<Connector> {
    let custom = match fields.get("source").and_then(Value::as_str) {
        Some("custom") => true,
        Some("builtin" | "module") => false,
        _ => return Err(fields.refused("source", "is not one OpenAlgo knows")),
    };
    let headers = fields.names("header_names", "headers", 20)?;
    let method = fields.get("auth_method").and_then(Value::as_str);
    Ok(Connector {
        key: fields.required("key", "key", 64)?,
        custom,
        module_slug: fields.optional("module_slug", "module", 64)?,
        title: one_spaced(&fields.text("title", "title", 200)?),
        url: fields.text("url", "address", 2_048)?,
        description: one_spaced(&fields.text("description", "description", 1_000)?),
        use_for: one_spaced(&fields.text("use_for", "note", 1_000)?),
        signs_in: !headers.unwrap_or_default().is_empty()
            || method.is_some_and(|method| method != "none"),
        address_hidden: fields
            .flag("address_hidden", "address")?
            .unwrap_or_default(),
    })
}

/// A bot's routines and its watches: looked through and left out, as this
/// version has neither. When it has, this is where they are read.
fn automations(
    routines: &Value,
    watches: &Value,
    at: &str,
    masker: &Masker,
) -> Checked<Vec<String>> {
    let named = |raw: &Value, what: &str, most: usize| -> Checked<usize> {
        let listed = fields::items(Some(raw), &format!("{} {}", at, what), most)?;
        for (at, value) in &listed {
            Fields::of(value, at.as_str(), masker)?;
        }
        Ok(listed.len())
    };
    let left_out = |n: usize, one: &str, many: &str| {
        let what = match n {
            0 => return None,
            1 => format!("1 {} was", one),
            n => format!("{} {} were", n, many),
        };
        Some(format!("{} left out: this version of OpenAlgo Desktop cannot take automations yet. Keep the file, and import it again when it can.", what))
    };
    let routines = named(routines, "routines", MAX_ROUTINES)?;
    let watches = named(watches, "watches", MAX_WATCHES)?;
    Ok(left_out(routines, "routine", "routines")
        .into_iter()
        .chain(left_out(watches, "price watch", "price watches"))
        .collect())
}
