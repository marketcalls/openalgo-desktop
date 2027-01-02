//! What an upload is, read into a [`Package`] (the web's
//! `transfer/intake.py`).
//!
//! One file is an OpenAlgo agent zip, a zip of Agent Skills, one `SKILL.md`,
//! an older one-bot file, or another assistant's reply. Several files are a
//! chosen folder of Agent Skills, each with its path inside the folder.

use super::archive::{self, is_zip, Parts, MAX_ENTRIES, MAX_UPLOAD_BYTES};
use super::fields::{count, values_in};
use super::mask::Masker;
use super::package::{Checked, Kind, Package, Stop};
use super::{assistant, bot_file, reader, skill_packs};
use crate::agent::skills::loader::SKILL_FILE;
use chrono::{DateTime, Utc};
use serde::Deserialize;
use serde_json::Map;
use sha2::{Digest, Sha256};

const SKILLS_LABEL: &str = "Agent Skills";
/// What [`values_in`] counts for one file of a folder.
const VALUES_OF_A_PAGE: usize = 5;
const NOT_A_FOLDER: &str = "The folder could not be read. Choose it again.";

/// What the trader chose to import.
pub enum Upload {
    /// One file and its name.
    File(String, Vec<u8>),
    /// A folder, as the page sends it: the JSON of its files and their texts.
    Folder(Vec<u8>),
}

/// How a folder travels.
#[derive(Deserialize)]
struct Folder {
    files: Vec<Page>,
}

#[derive(Deserialize)]
struct Page {
    path: String,
    text: String,
}

fn digest(data: &[u8]) -> String {
    hex::encode(Sha256::digest(data))
}

/// Names a folder: each path and the digest of its file, in path order.
fn folder_digest(files: &[(String, Vec<u8>)]) -> String {
    let mut sorted: Vec<&(String, Vec<u8>)> = files.iter().collect();
    sorted.sort();
    let mut hashed = Sha256::new();
    for (path, raw) in sorted {
        hashed.update(path.as_bytes());
        hashed.update([0u8]);
        hashed.update(Sha256::digest(raw));
    }
    hex::encode(hashed.finalize())
}

fn files_of(body: &[u8]) -> Checked<Vec<(String, Vec<u8>)>> {
    // Counted before one of them is made.
    if values_in(body) > MAX_ENTRIES * VALUES_OF_A_PAGE + VALUES_OF_A_PAGE {
        return Err(Stop::refused(format!(
            "The folder holds more files than an import takes, which is {}.",
            count(MAX_ENTRIES)
        )));
    }
    let folder: Folder = serde_json::from_slice(body).map_err(|_| Stop::refused(NOT_A_FOLDER))?;
    let files = folder.files.into_iter();
    Ok(files
        .map(|page| (page.path, page.text.into_bytes()))
        .collect())
}

fn skills(found: Parts, sha256: String, masker: &Masker) -> Checked<Package> {
    Ok(Package {
        kind: Kind::Skills,
        label: SKILLS_LABEL.to_string(),
        sha256,
        bots: Vec::new(),
        packs: skill_packs::packs_in(found, masker)?,
        connectors: Vec::new(),
        settings: Map::new(),
        exported_at: None,
        openalgo_version: None,
        left_out: Vec::new(),
    })
}

fn file(name: &str, data: Vec<u8>, masker: &Masker, now: DateTime<Utc>) -> Checked<Package> {
    if data.len() as u64 > MAX_UPLOAD_BYTES {
        return Err(Stop::refused(format!(
            "An import is at most {} MB.",
            MAX_UPLOAD_BYTES >> 20
        )));
    }
    let sha256 = digest(&data);
    if is_zip(&data) {
        let manifest = archive::unpacked(&data, |path| path == reader::MANIFEST)?;
        return match manifest.is_empty() {
            true => skills(archive::unpacked(&data, |_| true)?, sha256, masker),
            false => reader::openalgo_file(&data, sha256, masker, now),
        };
    }
    let last = name.rsplit(['/', '\\']).next().unwrap_or(name);
    if last.eq_ignore_ascii_case(SKILL_FILE) {
        let found = Parts::from([(SKILL_FILE.to_string(), data)]);
        return skills(found, sha256, masker);
    }
    match bot_file::document(&data) {
        Some(document) => bot_file::bot_file(&document, sha256, masker),
        None => assistant::assistant_file(&data, sha256, masker, now),
    }
}

/// The upload, read and checked.
pub fn package_of(upload: Upload, masker: &Masker, now: DateTime<Utc>) -> Checked<Package> {
    let body = match upload {
        Upload::File(name, data) => return file(&name, data, masker, now),
        Upload::Folder(body) => body,
    };
    let files = files_of(&body)?;
    let sha256 = folder_digest(&files);
    skills(archive::folder(files.into_iter())?, sha256, masker)
}
