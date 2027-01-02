//! What a bot's Skills settings show and change (the web's
//! `services/agent/skills/switches.py`): each skill, whether it is on for the
//! bot and what it costs a message while it is; and the skills the trader
//! uploads.
//!
//! The cost is the skill's lines in the SKILLS section. The first skill on
//! also brings the section's lead and the two skill tools, shown once as the
//! page's base cost.

use super::loader::{uploaded_skill, LoadedSkill};
use super::prompt::{entry, PREAMBLE};
use super::run::UPLOADED_ON;
use super::uploads::{checked_pack, zipped, Pack};
use super::{registry, renamed, shipped, store};
use crate::agent::bots::service::{failed, not_found as no_bot};
use crate::agent::bots::{self, of_ref, Bot};
use crate::agent::contract::tool::{Surface, Surfaces};
use crate::agent::events;
use crate::agent::reply::Refusal;
use crate::agent::tools::skills::schemas;
use crate::error::Result;
use crate::state::AppState;
use rusqlite::Connection;
use serde_json::{json, Map, Value};
use std::sync::Arc;

/// Characters of a prompt counted as one token.
const CHARS_PER_TOKEN: usize = 4;

const NOT_READABLE: &str =
    "OpenAlgo could not read this skill, so it cannot be turned on until it is fixed.";
const NOT_FOUND: &str = "No uploaded skill has this name";

type Answer<T> = std::result::Result<T, Refusal>;

/// A file the trader can put right.
fn refused(why: impl Into<String>) -> Refusal {
    Refusal::new(400, why, Some(json!({"kind": "input"})))
}

fn not_found() -> Refusal {
    Refusal::new(404, NOT_FOUND, None)
}

/// About how many tokens `text` costs a message.
fn tokens(text: &str) -> usize {
    text.chars().count().div_ceil(CHARS_PER_TOKEN)
}

/// Every skill a bot may turn on now.
pub fn known_names(conn: &Connection) -> Result<Vec<String>> {
    let mut names = store::names(conn)?;
    names.extend(registry::SKILLS.iter().map(|spec| spec.name.to_string()));
    Ok(names)
}

/// The surfaces a skill is offered on, by name.
fn names_of(surfaces: Surfaces) -> Vec<&'static str> {
    [Surface::Chart, Surface::Chat, Surface::Voice]
        .into_iter()
        .filter(|s| surfaces.contains(*s))
        .map(|s| s.as_str())
        .collect()
}

/// One skill's row on the page.
fn row(
    bot: &Bot,
    (name, title): (&str, &str),
    skill: Option<&LoadedSkill>,
    (source, surfaces, toolkits): (&str, Surfaces, &[&str]),
) -> Map<String, Value> {
    let on = bot.skills.iter().flatten().any(|n| n == name);
    let row = json!({
        "name": name,
        "title": title,
        "description": skill.map_or(NOT_READABLE, |s| s.description.as_str()),
        "on": on,
        "tokens": skill.map_or(0, |s| tokens(&entry(s))),
        "readable": skill.is_some(),
        "source": source,
        "surfaces": names_of(surfaces),
        "toolkits": toolkits,
    });
    row.as_object().cloned().unwrap_or_default()
}

/// Every skill for a bot's Skills settings, the ones that ship first.
fn listing(conn: &Connection, bot: &Bot) -> Result<Value> {
    let mut rows: Vec<Map<String, Value>> = shipped()
        .iter()
        .map(|(spec, skill)| {
            let skill = skill.map(|s| &**s);
            row(
                bot,
                (spec.name, spec.title),
                skill,
                ("builtin", spec.surfaces, spec.toolkits),
            )
        })
        .collect();
    for stored in store::list(conn)? {
        let kept = stored.to_json();
        let name = stored.name.as_str();
        let skill = uploaded_skill(name, &stored.description, stored.files).ok();
        let mut row = row(
            bot,
            (name, name),
            skill.as_ref(),
            ("uploaded", UPLOADED_ON, &[]),
        );
        for field in ["revision", "uploaded_at", "size", "sha256", "paths"] {
            row.insert(field.into(), kept[field].clone());
        }
        rows.push(row);
    }
    let on = rows.iter().filter(|row| row["on"] == true);
    let on: u64 = on.filter_map(|row| row["tokens"].as_u64()).sum();
    let base = tokens(PREAMBLE) as u64 + tokens(&schemas()) as u64;
    Ok(json!({
        "skills": rows,
        "base_tokens": base,
        "tokens_on": if on > 0 { on + base } else { 0 },
    }))
}

/// `GET /agent/api/bots/{ref}/skills-on`.
pub async fn of_bot(app: &Arc<AppState>, user: &str, bot: &str) -> Answer<Value> {
    let (id, user) = (of_ref(bot)?, user.to_string());
    let listed = app
        .blocking(move |ctx| {
            let conn = ctx.sqlite.conn()?;
            let bot = bots::store::get(&conn, id, &user)?;
            bot.map(|bot| listing(&conn, &bot)).transpose()
        })
        .await
        .map_err(failed("Could not read the skills"))?
        .ok_or_else(no_bot)?;
    Ok(json!({"status": "success", "data": listed}))
}

/// `PUT /agent/api/bots/{ref}/skills-on`: turn on the skills the body names
/// for a bot, and every other one off. One write of the bot like any other,
/// with its history.
pub async fn turn_on(
    app: &Arc<AppState>,
    user: &str,
    bot: &str,
    body: &Map<String, Value>,
) -> Answer<Value> {
    let Some(names) = body.get("skills") else {
        return Err(Refusal::bad_request(
            "skills is required: the names to turn on",
        ));
    };
    let chosen = Map::from_iter([("skills".to_string(), names.clone())]);
    bots::service::update(app, user, bot, chosen).await?;
    of_bot(app, user, bot).await
}

/// The stored skill as an answer, with whether its text changed.
fn stored(conn: &Connection, name: &str, changed: bool) -> Result<Answer<Value>> {
    let Some(skill) = store::get(conn, name)? else {
        return Ok(Err(not_found()));
    };
    let mut told = skill.to_json();
    told["changed"] = changed.into();
    Ok(Ok(told))
}

/// `POST /agent/api/skills/uploaded`: keep a new skill, off for every bot.
pub async fn add(app: &Arc<AppState>, file_name: String, data: Vec<u8>) -> Answer<Value> {
    let now = app.now();
    let told = app
        .blocking(move |ctx| {
            let pack = match checked_pack(&file_name, &data, None) {
                Ok(pack) => pack,
                Err(why) => return Ok(Err(refused(why.0))),
            };
            let conn = ctx.sqlite.conn()?;
            if !store::add(&conn, &pack, now)? {
                return Ok(Err(refused(format!(
                    "A skill named {} is already uploaded. Replace it from its row, or give this one another name.",
                    pack.name
                ))));
            }
            stored(&conn, &pack.name, true)
        })
        .await
        .map_err(failed("Could not save the skill. Try again."))??;
    events::bots_changed(app);
    Ok(json!({"status": "success", "data": told}))
}

/// `PUT /agent/api/skills/uploaded/{name}`: a new version of a skill, which
/// stays on where it is on.
pub async fn replace(
    app: &Arc<AppState>,
    name: String,
    file_name: String,
    data: Vec<u8>,
) -> Answer<Value> {
    let now = app.now();
    let told = app
        .blocking(move |ctx| {
            let pack = match checked_pack(&file_name, &data, Some(&name)) {
                Ok(pack) => pack,
                Err(why) => return Ok(Err(refused(why.0))),
            };
            if pack.name != name {
                return Ok(Err(refused(another_skill(&pack, &name))));
            }
            let conn = ctx.sqlite.conn()?;
            match store::replace(&conn, &pack, now)? {
                Some(changed) => stored(&conn, &pack.name, changed),
                None => Ok(Err(refused(format!(
                    "No uploaded skill is named {}. Upload it as new.",
                    name
                )))),
            }
        })
        .await
        .map_err(failed("Could not save the skill. Try again."))??;
    events::bots_changed(app);
    Ok(json!({"status": "success", "data": told}))
}

fn another_skill(pack: &Pack, name: &str) -> String {
    format!(
        "This pack is the skill {0}, not {1}. Replace {1} with a pack named {1}, or upload it as a new skill.",
        pack.name, name
    )
}

/// `GET /agent/api/skills/uploaded/{name}`: a skill with its texts.
pub async fn uploaded(app: &Arc<AppState>, name: String) -> Answer<Value> {
    let skill = read(app, name).await?;
    let mut told = skill.to_json();
    told["files"] = json!(skill.files);
    Ok(json!({"status": "success", "data": told}))
}

/// `GET /agent/api/skills/uploaded/{name}/download`: a skill as a `.zip`,
/// with the name to save it under.
pub async fn download(app: &Arc<AppState>, name: String) -> Answer<(String, Vec<u8>)> {
    let skill = read(app, name).await?;
    app.blocking(move |_| {
        let file = format!("{}.zip", skill.name);
        Ok((file, zipped(&skill.files, &skill.name)?))
    })
    .await
    .map_err(failed("Could not read the skill"))
}

async fn read(app: &Arc<AppState>, name: String) -> Answer<store::Uploaded> {
    app.blocking(move |ctx| store::get(&*ctx.sqlite.conn()?, &name))
        .await
        .map_err(failed("Could not read the skill"))?
        .ok_or_else(not_found)
}

/// `DELETE /agent/api/skills/uploaded/{name}`: gone, and off for every bot.
pub async fn delete(app: &Arc<AppState>, name: String) -> Answer<Value> {
    let now = app.now();
    let gone = app
        .blocking(move |ctx| store::delete(&*ctx.sqlite.conn()?, &name, now))
        .await
        .map_err(failed("Could not delete the skill"))?;
    if !gone {
        return Err(not_found());
    }
    events::bots_changed(app);
    Ok(json!({"status": "success"}))
}

/// At start: an uploaded skill gives up a name that a shipped one now has.
pub fn settle_names(app: &AppState) -> Result<()> {
    renamed::settle(&*app.sqlite.conn()?, app.now()).map(drop)
}
