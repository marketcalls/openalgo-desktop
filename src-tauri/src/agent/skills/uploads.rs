//! What is checked of a skill pack the trader uploads before it is kept
//! (the web's `services/agent/skills/uploads.py`): a `.zip` of the skill's
//! folder, or its `SKILL.md` alone.
//!
//! The format is the open Agent Skills one: a `SKILL.md` whose frontmatter
//! names the skill and says when to use it, with text pages beside it.
//!
//! **A pack is untrusted.** It is text only, and nothing in it is ever run.
//! Every limit is checked on what the archive declares before a byte is
//! unpacked, and again on what is read. No path leaves the skill's folder, no
//! link is followed, and no file is written to disk: the texts go into the
//! database. Keys are masked before that (`memory::text::mask`), since a skill
//! is sent to the model's provider whole. What a skill says is guidance, never
//! permission: a bot's tools, its trading switch and the trader's approval of
//! each order are decided elsewhere, and no field here reaches them.

use super::frontmatter::parse_skill_md;
use super::loader::{posix_parts, SKILL_FILE};
use super::registry::{is_name, is_shipped, MAX_NAME_CHARS};
use super::renamed::{named, renamed_from};
use crate::agent::bots::memory::text::{first_chars, mask, one_spaced};
use crate::agent::reordering;
use crate::agent::tools::numbers::grouped;
use crate::agent::tools::service::py_repr;
use crate::zip::{self, Entry};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;

pub const MAX_TOTAL_BYTES: usize = 1_000_000;
pub const MAX_FILES: usize = 50;
pub const MAX_FILE_BYTES: usize = 200_000;
pub const MAX_DESCRIPTION_CHARS: usize = 1024;
const ALLOWED_SUFFIXES: [&str; 4] = [".md", ".txt", ".json", ".oscript"];
const ZIP_MAGIC: &[u8] = b"PK\x03\x04";
/// Files a refusal names.
const PATHS_NAMED: usize = 10;
/// Characters of the pack's own text a refusal repeats.
const QUOTED_CHARS: usize = 100;

/// A skill's files, text by path.
pub type Files = BTreeMap<String, String>;

/// A checked skill pack, ready to store.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pack {
    pub name: String,
    pub description: String,
    pub files: Files,
    /// Of every path and text, in path order.
    pub sha256: String,
    /// Bytes of its texts.
    pub size: usize,
}

impl Pack {
    pub fn of(name: String, description: String, files: Files) -> Pack {
        let mut hashed = Sha256::new();
        for part in files.iter().flat_map(|(path, text)| [path, text]) {
            hashed.update(part.as_bytes());
            hashed.update([0u8]);
        }
        Pack {
            name,
            description,
            sha256: hex::encode(hashed.finalize()),
            size: files.values().map(String::len).sum(),
            files,
        }
    }
}

/// A pack that cannot be kept, in a sentence the trader can act on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Refused(pub String);

type Checked<T> = Result<T, Refused>;

fn refused<T>(why: impl Into<String>) -> Checked<T> {
    Err(Refused(why.into()))
}

/// The pack in an uploaded file, every rule checked on the text as uploaded
/// and again on the masked text that is kept. `replacing` names the uploaded
/// skill it replaces: a pack under the name that one was renamed from keeps
/// the new name.
pub fn checked_pack(file_name: &str, data: &[u8], replacing: Option<&str>) -> Checked<Pack> {
    let file_name = file_name.to_lowercase();
    let texts = if file_name.ends_with(".zip") || data.starts_with(ZIP_MAGIC) {
        rooted(unpacked(data)?)?
    } else if !file_name.ends_with(".md") {
        return refused(format!(
            "Upload a .zip of the skill folder, or its {}.",
            SKILL_FILE
        ));
    } else if data.len() > MAX_FILE_BYTES {
        return Err(file_too_large(SKILL_FILE));
    } else {
        Files::from([(SKILL_FILE.to_string(), text_of(SKILL_FILE, data)?)])
    };
    kept(texts, replacing, mask)
}

/// The pack made of files that are read already, such as a folder's, by every
/// rule an upload keeps. `masked` takes the keys out of a text.
pub fn checked_files(
    raw: BTreeMap<String, Vec<u8>>,
    masked: impl Fn(&str) -> String,
) -> Checked<Pack> {
    let declared = raw
        .iter()
        .map(|(path, data)| (path.as_str(), data.len() as u64));
    let paths = checked_paths(&declared.collect::<Vec<_>>())?;
    let mut texts = Files::new();
    for (path, data) in paths.into_iter().zip(raw.values()) {
        if data.len() > MAX_FILE_BYTES {
            return Err(file_too_large(&path));
        }
        let text = text_of(&path, data)?;
        texts.insert(path, text);
    }
    kept(texts, None, masked)
}

/// The texts as they are kept, the head of the pack checked on the text as it
/// came and again on the masked one.
fn kept(texts: Files, replacing: Option<&str>, masked: impl Fn(&str) -> String) -> Checked<Pack> {
    checked_head(&texts, replacing)?;
    let texts: Files = texts
        .into_iter()
        .map(|(path, text)| (path, masked(&text)))
        .collect();
    let (name, description) = checked_head(&texts, replacing)?;
    match replacing.filter(|new| renamed_from(new, &name) && is_shipped(&name)) {
        Some(new) => Ok(Pack::of(new.to_string(), description, named(texts, new)?)),
        None => Ok(Pack::of(name, description, texts)),
    }
}

/// A skill's files in one folder named after it, to download.
pub fn zipped(files: &Files, name: &str) -> std::io::Result<Vec<u8>> {
    let mut archive = zip::ZipWriter::new(Vec::new());
    for (path, text) in files {
        archive.add(&format!("{}/{}", name, path), text.as_bytes())?;
    }
    archive.finish()
}

/// What an archive made on a Mac adds beside the files.
fn is_packer_leftover(path: &str) -> bool {
    path.starts_with("__MACOSX/") || path.rsplit('/').next() == Some(".DS_Store")
}

/// The texts in a zip.
fn unpacked(data: &[u8]) -> Checked<Files> {
    let Ok(entries) = zip::entries(data) else {
        return refused("This file is not a zip archive OpenAlgo can open.");
    };
    let files: Vec<Entry<'_>> = entries
        .into_iter()
        .filter(|entry| !entry.is_folder() && !is_packer_leftover(&entry.name))
        .collect();
    let paths = checked_contents(&files)?;
    let mut texts = Files::new();
    let mut total = 0;
    for (entry, path) in files.iter().zip(paths) {
        if entry.size > MAX_FILE_BYTES as u64 {
            return Err(file_too_large(&path));
        }
        let raw = entry.read().map_err(|_| unreadable(&path))?;
        total += raw.len();
        if total > MAX_TOTAL_BYTES {
            return Err(too_large(total as u64));
        }
        let text = text_of(&path, &raw)?;
        if texts.contains_key(&path) {
            return refused(format!("The pack holds {} twice. Keep one copy.", path));
        }
        texts.insert(path, text);
    }
    Ok(texts)
}

/// The path of each file of an archive, once what it declares of them is
/// within every limit. Nothing has been unpacked yet.
fn checked_contents(files: &[Entry<'_>]) -> Checked<Vec<String>> {
    let links = files.iter().filter(|entry| entry.is_link());
    let links: Vec<String> = links.map(|entry| entry.name.clone()).collect();
    if !links.is_empty() {
        return Err(with_paths(
            "A skill holds no links",
            links,
            "Replace each link with the file itself.",
        ));
    }
    let declared = files.iter().map(|entry| (entry.name.as_str(), entry.size));
    checked_paths(&declared.collect::<Vec<_>>())
}

/// The path of each file, once their names, their number and their sizes are
/// within every limit.
fn checked_paths(files: &[(&str, u64)]) -> Checked<Vec<String>> {
    let paths = files
        .iter()
        .map(|(name, _)| checked_path(name))
        .collect::<Checked<Vec<String>>>()?;
    let is_text = |path: &&String| {
        let path = path.to_lowercase();
        ALLOWED_SUFFIXES.iter().any(|suffix| path.ends_with(suffix))
    };
    let others: Vec<String> = paths.iter().filter(|p| !is_text(p)).cloned().collect();
    if !others.is_empty() {
        return Err(with_paths(
            "A skill is text only, and nothing in it ever runs. These files are not allowed",
            others,
            &format!("Remove them; allowed are {}.", ALLOWED_SUFFIXES.join(", ")),
        ));
    }
    if files.len() > MAX_FILES {
        return refused(format!(
            "The pack holds {} files; a skill may hold at most {}.",
            files.len(),
            MAX_FILES
        ));
    }
    let declared = files
        .iter()
        .fold(0u64, |sum, (_, size)| sum.saturating_add(*size));
    if declared > MAX_TOTAL_BYTES as u64 {
        return Err(too_large(declared));
    }
    Ok(paths)
}

/// A path of the pack with forward slashes, or a refusal of one that could
/// leave its folder, or that reads as something it is not.
fn checked_path(raw: &str) -> Checked<String> {
    let text = raw.replace('\\', "/");
    let (absolute, parts) = posix_parts(&text);
    let outside = absolute
        || parts.is_empty()
        || text.contains(':')
        || parts.iter().any(|part| part.starts_with('.'));
    if outside {
        return refused(format!(
            "The pack holds a path that points outside it: {}. Pack the skill folder itself, with \
             relative paths only.",
            shown(raw)
        ));
    }
    let path = parts.join("/");
    if reordering::first(&path).is_some() || path.contains(['\n', '\t']) {
        return refused(format!(
            "The name of a file in the pack holds a character that cannot be seen: {}. Rename the \
             file.",
            shown(raw)
        ));
    }
    if mask(&path) != path {
        return refused(
            "The name of a file in the pack reads like a key or a password. Rename the file.",
        );
    }
    Ok(path)
}

/// The start of `text`, every character that goes unseen written out.
fn shown(text: &str) -> String {
    reordering::visible(first_chars(text, QUOTED_CHARS))
}

/// A file's text with `\n` line ends and no byte order mark.
fn text_of(path: &str, raw: &[u8]) -> Checked<String> {
    let Ok(text) = std::str::from_utf8(raw) else {
        return refused(format!(
            "{} is not UTF-8 text. Save it as UTF-8 and upload the skill again.",
            path
        ));
    };
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    Ok(text.replace("\r\n", "\n").replace('\r', "\n"))
}

/// The pack with its one top folder taken off, when its `SKILL.md` is in one.
fn rooted(texts: Files) -> Checked<Files> {
    if texts.contains_key(SKILL_FILE) {
        return Ok(texts);
    }
    let first = texts.keys().next().and_then(|path| path.split_once('/'));
    let top = first.map(|(top, _)| format!("{}/", top));
    let inside = |top: &String| {
        texts.contains_key(&format!("{}{}", top, SKILL_FILE))
            && texts.keys().all(|path| path.starts_with(top))
    };
    let Some(top) = top.filter(inside) else {
        return refused(format!(
            "The pack has no {0} at its top. Put {0} at the top of the zip, or in its one folder.",
            SKILL_FILE
        ));
    };
    Ok(texts
        .into_iter()
        .map(|(path, text)| (path[top.len()..].to_string(), text))
        .collect())
}

/// The name and the description a pack's `SKILL.md` gives.
fn checked_head(texts: &Files, replacing: Option<&str>) -> Checked<(String, String)> {
    let md = texts.get(SKILL_FILE).map_or("", String::as_str);
    let md = parse_skill_md(md).map_err(|e| {
        Refused(format!(
            "{} needs a frontmatter block with a name and a description: {}.",
            SKILL_FILE, e
        ))
    })?;
    let name = md.text("name").unwrap_or_default().trim();
    if name.is_empty() {
        return refused(format!("{} needs a name in its frontmatter.", SKILL_FILE));
    }
    if !is_name(name) {
        return refused(format!(
            "The name {} is not allowed: lowercase letters, digits and hyphens, at most {} \
             characters, such as option-plan.",
            py_repr(&Value::String(shown(name))),
            MAX_NAME_CHARS
        ));
    }
    if is_shipped(name) && !replacing.is_some_and(|new| renamed_from(new, name)) {
        return refused(format!(
            "{} is the name of a skill that comes with OpenAlgo. Give yours another name.",
            name
        ));
    }
    let description = one_spaced(md.text("description").unwrap_or_default());
    let length = description.chars().count();
    if length > MAX_DESCRIPTION_CHARS {
        return refused(format!(
            "The description is {} characters; at most {} are allowed.",
            grouped(&length.to_string()),
            grouped(&MAX_DESCRIPTION_CHARS.to_string())
        ));
    }
    if let Some(place) = reordering::first(&description) {
        let character = place.split(' ').next().unwrap_or_default();
        return refused(format!(
            "The description holds a character that cannot be seen ({}), so it may not say what it \
             seems to. Remove it.",
            character
        ));
    }
    Ok((name.to_string(), description))
}

fn with_paths(reason: &str, mut paths: Vec<String>, fix: &str) -> Refused {
    paths.sort();
    let named: Vec<String> = paths.iter().take(PATHS_NAMED).map(|p| shown(p)).collect();
    let more = match paths.len().saturating_sub(PATHS_NAMED) {
        0 => String::new(),
        more => format!(" and {} more", more),
    };
    Refused(format!("{}: {}{}. {}", reason, named.join(", "), more, fix))
}

fn unreadable(path: &str) -> Refused {
    Refused(format!(
        "{} cannot be read from the zip: it is damaged, encrypted or packed in a way OpenAlgo does \
         not read. Zip the skill folder again without a password.",
        path
    ))
}

fn too_large(size: u64) -> Refused {
    Refused(format!(
        "The skill unpacks to {} bytes; a skill may be at most {} bytes.",
        grouped(&size.to_string()),
        grouped(&MAX_TOTAL_BYTES.to_string())
    ))
}

fn file_too_large(path: &str) -> Refused {
    Refused(format!(
        "{} is larger than {} bytes, the most one file of a skill may be.",
        path,
        grouped(&MAX_FILE_BYTES.to_string())
    ))
}
