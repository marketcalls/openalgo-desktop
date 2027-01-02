//! Writing an agent file: every bot, or one, with what each learned, as one
//! zip (the web's `transfer/exporter.py`).
//!
//! `manifest.json` stands first. Each bot has a folder named by its key in
//! the file (`builtin` or `bot-<n>`), never by its id here. The connectors
//! the trader added, the Agent's settings and the uploaded skills follow.
//!
//! SECURITY: nothing here reads a key. Keys, tokens and sign-ins stay in
//! their tables, a connector goes without the names of its tools, and every
//! text that is written is masked first ([`super::mask`]), a name as well as
//! a page.
//!
//! What the web does not do: the newest chats are kept when there are more
//! than a file takes (the web keeps the oldest and does not say so), and a
//! file an import would refuse for its size is not handed out.

mod automations;
mod bot;
mod documents;

use super::address::{portable, Address};
use super::archive;
use super::mask::Masker;
use super::package::{
    Checked, Stop, BUILTIN_KEY, FORMAT, MAX_BOTS, MAX_CHATS, MAX_MESSAGES, VERSION,
};
use super::settings_policy;
use super::store::chat_totals;
use crate::agent::bots::memory::service::today;
use crate::agent::bots::store::{self as bots, Owner};
use crate::agent::bots::{Bot, NOT_FOUND};
use crate::agent::conversations::store::{iso, stamp};
use crate::agent::mcp::modules;
use crate::agent::mcp::registry::Source;
use crate::agent::mcp::store::{self as connectors, Row};
use crate::agent::settings::Snapshot;
use crate::agent::skills::renamed::named;
use crate::agent::skills::store::{self as skills, Uploaded};
use crate::agent::skills::uploads::Files;
use crate::error::Result;
use crate::state::AppState;
use crate::zip::ZipWriter;
use bot::Learned;
use documents::{text, Connector, Connectors, Counts, Manifest, Settings};
use rusqlite::Connection;
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};

const TOO_LARGE: &str = "This would be a larger file than OpenAlgo can import again. Export without the chats, or export one bot at a time.";

/// What an export holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Scope {
    /// One bot, the built-in one for none; or every bot with the uploaded
    /// skills, the connectors and the settings.
    pub bot: Option<Option<i64>>,
    /// Its memory and its journal.
    pub memory: bool,
    pub chats: bool,
}

#[derive(Debug)]
pub struct Exported {
    pub file_name: String,
    pub data: Vec<u8>,
}

/// How many chats and messages the file may still hold.
struct Budget {
    chats: usize,
    messages: usize,
}

/// What the whole file shares.
struct Writer<'a> {
    app: &'a AppState,
    conn: &'a Connection,
    user: &'a str,
    masker: &'a Masker,
    /// A name in the file for each connector and each uploaded skill whose
    /// own name holds a key.
    renamed: BTreeMap<String, String>,
    counts: Counts,
    budget: Budget,
    /// The bots there are, for the journal of the built-in one.
    bots: Vec<i64>,
    /// The parts after the manifest, by their path, in the web's order.
    parts: Vec<(String, String)>,
}

/// The agent file for `scope`.
pub fn export(
    app: &AppState,
    conn: &Connection,
    user: &str,
    scope: Scope,
    masker: &Masker,
) -> Checked<Exported> {
    let all = bots::list(conn, user)?;
    let ids = all.iter().filter_map(|bot| bot.id).collect();
    let chosen = chosen(conn, user, all, scope)?;
    if scope.chats {
        let of = scope.bot.map(|bot| Owner {
            user: user.to_string(),
            bot,
        });
        let bytes = chat_totals(conn, user, of.as_ref())?.bytes;
        // Counted before one of them is read.
        if u64::try_from(bytes).unwrap_or(0) > archive::MAX_UNPACKED_BYTES {
            return Err(Stop::refused(TOO_LARGE));
        }
    }
    let (rows, packs) = (all_connectors(app)?, skills::list(conn)?);
    let mut writer = Writer {
        app,
        conn,
        user,
        masker,
        renamed: renamed(&rows, &packs, masker),
        counts: Counts::default(),
        budget: Budget {
            chats: MAX_CHATS,
            messages: MAX_MESSAGES,
        },
        bots: ids,
        parts: Vec::new(),
    };
    for (number, bot) in chosen.iter().enumerate() {
        let key = match bot.id {
            None => BUILTIN_KEY.to_string(),
            Some(_) => format!("bot-{}", number),
        };
        writer.bot(bot, &key, scope)?;
    }
    let one = scope.bot.and(chosen.first());
    writer.connectors(&rows, one)?;
    if scope.bot.is_none() {
        writer.settings()?;
    }
    writer.packs(&packs, one)?;
    writer.finish(scope, one)
}

/// The bots an export holds, the built-in one first.
fn chosen(conn: &Connection, user: &str, all: Vec<Bot>, scope: Scope) -> Checked<Vec<Bot>> {
    if let Some(Some(id)) = scope.bot {
        let found = all.into_iter().find(|bot| bot.id == Some(id));
        return match found {
            Some(bot) => Ok(vec![bot]),
            None => Err(Stop::refused(NOT_FOUND)),
        };
    }
    let mut chosen = Vec::from_iter(bots::get(conn, None, user)?);
    if scope.bot.is_none() {
        chosen.extend(all.into_iter().take(MAX_BOTS - 1));
    }
    Ok(chosen)
}

fn all_connectors(app: &AppState) -> Checked<Vec<Row>> {
    connectors::read(app).ok_or_else(|| {
        Stop::refused("The connectors could not be read, so nothing was exported. Try again.")
    })
}

/// What each name that holds a key is called in the file. A skill is renamed
/// as its `SKILL.md` can be, in lowercase words.
fn renamed(rows: &[Row], packs: &[Uploaded], masker: &Masker) -> BTreeMap<String, String> {
    let numbered = |names: Vec<&String>, word: &str| -> Vec<(String, String)> {
        let held = names.into_iter().filter(|name| masker.hides(name));
        held.enumerate()
            .map(|(i, name)| (name.clone(), format!("redacted-{}-{}", word, i + 1)))
            .collect()
    };
    let connectors = numbered(rows.iter().map(|row| &row.key).collect(), "connector");
    let skills = numbered(packs.iter().map(|pack| &pack.name).collect(), "skill");
    connectors.into_iter().chain(skills).collect()
}

impl Writer<'_> {
    fn add(&mut self, path: String, text: String) {
        self.parts.push((path, text));
    }

    /// `name` as the file calls it.
    fn named(&self, name: &str) -> String {
        match self.renamed.get(name) {
            Some(other) => other.clone(),
            None => self.masker.text(name),
        }
    }

    /// The bot's folder.
    fn bot(&mut self, bot: &Bot, key: &str, scope: Scope) -> Checked<()> {
        let owner = Owner {
            user: self.user.to_string(),
            bot: bot.id,
        };
        let learned = Learned {
            app: self.app,
            conn: self.conn,
            owner: &owner,
            bots: &self.bots,
            masker: self.masker,
        };
        let skills = learned.skills()?;
        let (automations, watches) = (learned.automations()?, learned.watches()?);
        self.counts.bots += 1;
        self.counts.skills += skills.len();
        self.counts.routines += automations.len();
        self.counts.watches += watches.len();
        let mut parts = vec![
            (
                "bot",
                text(&bot::document(
                    bot,
                    key,
                    |name| self.named(name),
                    self.masker,
                ))?,
            ),
            ("skills", text(&skills)?),
            ("routines", text(&automations)?),
            ("watches", text(&watches)?),
        ];
        if scope.memory {
            let memory = learned.memory(today(self.app))?;
            let journal = learned.journal()?;
            self.counts.facts += memory.notes.len();
            self.counts.calls += journal.calls.len();
            parts.push(("memory", text(&memory)?));
            parts.push(("journal", text(&journal)?));
        }
        if scope.chats {
            let chats = learned.chats(&mut self.budget)?;
            self.counts.chats += chats.len();
            self.counts.messages += chats.iter().map(|chat| chat.messages.len()).sum::<usize>();
            parts.push(("chats", text(&chats)?));
        }
        for (name, text) in parts {
            self.add(format!("bots/{}/{}.json", key, name), text);
        }
        Ok(())
    }

    /// The connectors: for one bot the ones it may reach.
    fn connectors(&mut self, rows: &[Row], one: Option<&Bot>) -> Result<()> {
        let reaches = |row: &&Row| match one {
            None => true,
            Some(bot) => match &bot.connectors {
                Some(allowed) => allowed.contains(&row.key),
                None => row.enabled,
            },
        };
        let connectors = rows.iter().filter(reaches).map(|row| self.connector(row));
        let list = Connectors {
            connectors: connectors.collect(),
        };
        self.add("connectors.json".into(), text(&list)?);
        Ok(())
    }

    fn connector(&self, row: &Row) -> Connector {
        let address = match row.source {
            Source::Custom => portable(&row.url, self.masker),
            Source::Builtin => Address::default(),
        };
        let header_names = row.header_names.iter();
        let own = row.permissions.own.iter();
        Connector {
            key: self.named(&row.key),
            source: row.source.as_str(),
            module_slug: modules::server(&row.key).map(|(module, _)| module.slug.as_str()),
            title: self.masker.text(&row.title),
            url: address.url,
            address_hidden: address.hidden,
            description: self.masker.text(&row.description),
            use_for: self.masker.text(&row.use_for),
            header_names: header_names.map(|name| self.masker.text(name)).collect(),
            auth_method: row.auth_method.map(|method| method.as_str()),
            tool_permissions: own
                .map(|(tool, may)| (self.masker.text(tool), may.as_str()))
                .collect(),
            default_permission: row.permissions.default.as_str(),
            enabled: row.enabled,
        }
    }

    fn settings(&mut self) -> Result<()> {
        let settings = settings_policy::exported(&Snapshot::read(self.app), self.masker);
        self.add("settings.json".into(), text(&Settings { settings })?);
        Ok(())
    }

    /// The uploaded skills: for one bot the ones it has on.
    fn packs(&mut self, packs: &[Uploaded], one: Option<&Bot>) -> Checked<()> {
        let on: Option<BTreeSet<&String>> = one.map(|bot| bot.skills.iter().flatten().collect());
        for pack in packs {
            if on.as_ref().is_some_and(|on| !on.contains(&pack.name)) {
                continue;
            }
            let name = self.named(&pack.name);
            self.counts.uploaded += 1;
            for (path, text) in self.pages(pack, &name)? {
                self.add(format!("skills/{}/{}", name, path), text);
            }
        }
        Ok(())
    }

    /// The texts of a skill, which says `name` is its own.
    fn pages(&self, pack: &Uploaded, name: &str) -> Checked<Files> {
        let files = pack.files.clone();
        let files = match name == pack.name {
            true => files,
            false => named(files, name).map_err(|why| Stop::Refused(why.0))?,
        };
        Ok(files
            .into_iter()
            .enumerate()
            .map(|(i, (path, text))| {
                let path = match self.masker.hides(&path) {
                    true => format!("page-{}.md", i + 1),
                    false => path,
                };
                (path, self.masker.page(&text))
            })
            .collect())
    }

    fn finish(self, scope: Scope, one: Option<&Bot>) -> Checked<Exported> {
        let manifest = Manifest {
            format: FORMAT,
            version: VERSION,
            openalgo_version: env!("CARGO_PKG_VERSION"),
            exported_at: iso(&stamp(self.app.now())),
            scope: if scope.bot.is_none() { "all" } else { "bot" },
            chats: scope.chats,
            counts: self.counts,
        };
        let mut zip = ZipWriter::new(Vec::new());
        let too_large = |_| Stop::refused(TOO_LARGE);
        zip.add("manifest.json", text(&manifest)?.as_bytes())
            .map_err(too_large)?;
        for (path, text) in &self.parts {
            zip.add(path, text.as_bytes()).map_err(too_large)?;
        }
        let data = zip.finish().map_err(too_large)?;
        if !archive::fits(&data) {
            return Err(Stop::refused(TOO_LARGE));
        }
        let day = today(self.app);
        let file_name = match one {
            None => format!("openalgo-agent-{}.zip", day),
            Some(bot) => format!(
                "openalgo-bot-{}-{}.zip",
                slug(&self.masker.text(&bot.name)),
                day
            ),
        };
        Ok(Exported { file_name, data })
    }
}

/// A bot's name in a file's name: lowercase words joined by hyphens.
fn slug(name: &str) -> String {
    let lower = name.to_lowercase();
    let words: Vec<&str> = lower
        .split(|c: char| !(c.is_ascii_lowercase() || c.is_ascii_digit()))
        .filter(|word| !word.is_empty())
        .collect();
    let joined = words.join("-");
    let cut = joined.get(..40).unwrap_or(&joined).trim_matches('-');
    match cut {
        "" => "bot".into(),
        cut => cut.into(),
    }
}

/// What an export of everything would hold, counted before it is made, with
/// the chats of `bot` when one is asked about. `forgotten_in_skills` and
/// `forgotten_in_automations` count the learned skills and the automations, of
/// that bot or of all, that go whole although they name something forgotten.
pub fn summary(
    app: &AppState,
    conn: &Connection,
    user: &str,
    bot: Option<Option<i64>>,
) -> Checked<Value> {
    let custom = all_connectors(app)?;
    let custom = custom.iter().filter(|row| row.source == Source::Custom);
    let mut found = json!({
        "bots": bots::count(conn, user)? + 1,
        "uploaded": skills::names(conn)?.len(),
        "connectors": custom.count(),
        "chats": chat_totals(conn, user, None)?.to_json(),
    });
    if let Some(bot) = bot {
        let owner = Owner {
            user: user.to_string(),
            bot,
        };
        if !bots::exists(conn, &owner)? {
            return Err(Stop::refused(NOT_FOUND));
        }
        found["bot_chats"] = chat_totals(conn, user, Some(&owner))?.to_json();
    }
    let asked = match bot {
        Some(bot) => vec![bot],
        None => {
            let own = bots::list(conn, user)?.into_iter().map(|bot| bot.id);
            std::iter::once(None).chain(own).collect()
        }
    };
    let (mut in_skills, mut in_automations) = (0, 0);
    for bot in asked {
        let user = user.to_string();
        let owner = Owner { user, bot };
        in_skills += bot::skills_naming_forgotten(conn, &owner)?;
        in_automations += automations::naming_forgotten(conn, &owner)?;
    }
    found["forgotten_in_skills"] = in_skills.into();
    found["forgotten_in_automations"] = in_automations.into();
    Ok(found)
}
