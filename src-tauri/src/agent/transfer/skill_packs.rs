//! Agent Skills in an import, found by their `SKILL.md` and checked as an
//! upload is (the web's `transfer/skill_packs.py`).
//!
//! A folder or a zip holds one skill or many. Each `SKILL.md` makes the
//! folder it stands in one skill, and a file belongs to the nearest such
//! folder above it.

use super::archive::Parts;
use super::mask::Masker;
use super::package::{Checked, Stop, MAX_PACKS};
use crate::agent::skills::loader::SKILL_FILE;
use crate::agent::skills::renamed::named;
use crate::agent::skills::uploads::{checked_files, Pack};
use std::collections::{BTreeMap, BTreeSet};

/// The folder a path stands in, `""` for the top.
fn folder_of(path: &str) -> &str {
    path.rsplit_once('/').map_or("", |(folder, _)| folder)
}

/// The path inside the folder `root`; none for one outside it.
fn inside<'a>(path: &'a str, root: &str) -> Option<&'a str> {
    match root {
        "" => Some(path),
        root => path.strip_prefix(root)?.strip_prefix('/'),
    }
}

/// The pages of one skill of an OpenAlgo file, in a folder named after it.
pub fn pages_of(name: &str, pages: Parts) -> Parts {
    let pages = pages.into_iter();
    pages
        .map(|(page, raw)| (format!("{}/{}", name, page), raw))
        .collect()
}

/// One skill, checked as an upload is; `folder` names it in a refusal.
pub fn pack_of(files: Parts, folder: &str, masker: &Masker) -> Checked<Pack> {
    if files.keys().any(|path| masker.hides(path)) {
        return Err(Stop::refused(
            "The name of a file in a skill reads like a key or a password. Rename the file.",
        ));
    }
    checked_files(files, |text| masker.text(text)).map_err(|why| {
        let folder = match folder {
            "" => "the top folder",
            folder => folder,
        };
        Stop::refused(format!("The skill in {}: {}", folder, why.0))
    })
}

/// Every skill in `files`, by the `SKILL.md` each holds.
pub fn packs_in(files: Parts, masker: &Masker) -> Checked<Vec<Pack>> {
    let heads = files
        .keys()
        .filter(|path| path.rsplit('/').next() == Some(SKILL_FILE));
    let roots: BTreeSet<String> = heads.map(|path| folder_of(path).to_string()).collect();
    if roots.is_empty() {
        return Err(Stop::refused(format!(
            "There is no {} in it. Choose a skill folder, or a zip of one or more.",
            SKILL_FILE
        )));
    }
    if roots.len() > MAX_PACKS {
        return Err(Stop::refused(format!(
            "It holds {} skills; an import holds at most {}.",
            roots.len(),
            MAX_PACKS
        )));
    }
    let mut grouped: BTreeMap<&String, Parts> = BTreeMap::new();
    for (path, raw) in files {
        // The nearest folder above it is the longest of those that hold it.
        let holds = roots.iter().filter(|root| inside(&path, root).is_some());
        let Some(root) = holds.max_by_key(|root| root.len()) else {
            continue;
        };
        let page = inside(&path, root).unwrap_or(&path).to_string();
        grouped.entry(root).or_default().insert(page, raw);
    }
    let packs = grouped
        .into_iter()
        .map(|(root, pages)| pack_of(pages, root, masker));
    let packs = packs.collect::<Checked<Vec<Pack>>>()?;
    no_twins(&packs)?;
    Ok(packs)
}

/// Refuse two skills of one name.
pub fn no_twins(packs: &[Pack]) -> Checked<()> {
    let mut seen = BTreeSet::new();
    match packs.iter().find(|pack| !seen.insert(&pack.name)) {
        Some(twin) => Err(Stop::refused(format!(
            "Two skills in it are named {}. Keep one of each.",
            twin.name
        ))),
        None => Ok(()),
    }
}

/// `pack` under `name`, which its `SKILL.md` then says too.
pub fn renamed(pack: &Pack, name: &str) -> Checked<Pack> {
    let files = named(pack.files.clone(), name).map_err(|why| Stop::Refused(why.0))?;
    Ok(Pack::of(name.to_string(), pack.description.clone(), files))
}
