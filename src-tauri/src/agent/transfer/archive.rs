//! Reading an uploaded zip, or the files of a chosen folder, within fixed
//! limits (the web's `transfer/archive.py`).
//!
//! SECURITY: every limit is checked on what the zip declares before a byte is
//! unpacked, and again while reading: `crate::zip` never reads an entry past
//! the size it declares. A path that could leave the archive (absolute, a
//! drive, `..`, a link) refuses the whole file, because such a file was made
//! to do harm. Only the parts the caller asks for are read at all, and no
//! file is ever written to disk.

use super::fields::count;
use super::package::{Checked, Stop};
use crate::agent::reordering::visible;
use crate::agent::skills::loader::posix_parts;
use crate::zip::{self, Entry};
use std::collections::BTreeMap;

const MIB: u64 = 1 << 20;
pub const MAX_UPLOAD_BYTES: u64 = 32 * MIB;
pub const MAX_ENTRIES: usize = 2_000;
pub const MAX_UNPACKED_BYTES: u64 = 96 * MIB;
pub const MAX_ENTRY_BYTES: u64 = 48 * MIB;
/// How much larger than its packed size an entry may unpack to, for one past
/// [`RATIO_FROM_BYTES`]. Chats and skills pack to about a fifth of their size.
const MAX_RATIO: u64 = 100;
const RATIO_FROM_BYTES: u64 = MIB;
const MAGIC: &[u8] = b"PK\x03\x04";
/// Characters of a path a refusal repeats.
const PATH_CHARS: usize = 120;

const DAMAGED: &str = "The zip is damaged, encrypted or packed in a way OpenAlgo does not read. Make it again from the original, without a password.";

/// The parts of a file by their path in it.
pub type Parts = BTreeMap<String, Vec<u8>>;

pub fn is_zip(data: &[u8]) -> bool {
    data.starts_with(MAGIC)
}

fn shown(path: &str) -> String {
    visible(&path.chars().take(PATH_CHARS).collect::<String>())
}

/// `raw` as a path inside the archive, or the refusal of one that could
/// point outside it.
fn checked_path(raw: &str) -> Checked<String> {
    let text = raw.replace('\\', "/");
    let (absolute, parts) = posix_parts(&text);
    if absolute || parts.is_empty() || text.contains([':', '\0']) || parts.contains(&"..") {
        return Err(Stop::refused(format!(
            "The file holds a path that points outside it ({}), so nothing in it was imported. Use a file OpenAlgo or the assistant made.",
            shown(raw)
        )));
    }
    Ok(parts.join("/"))
}

/// What a packer adds beside the files, never a part of them.
fn is_leftover(path: &str) -> bool {
    let name = path.rsplit('/').next().unwrap_or(path);
    path.starts_with("__MACOSX/") || [".DS_Store", "Thumbs.db", "desktop.ini"].contains(&name)
}

fn size(bytes: u64) -> String {
    count(usize::try_from(bytes).unwrap_or(usize::MAX))
}

fn too_large(unpacked: u64) -> Stop {
    Stop::refused(format!(
        "The file unpacks to {} bytes; an import may unpack to at most {} bytes. Export again without the chats, or one bot at a time.",
        size(unpacked),
        size(MAX_UNPACKED_BYTES)
    ))
}

/// What one entry declares, before it is read.
fn checked_entry(entry: &Entry<'_>) -> Checked<()> {
    if entry.is_link() {
        return Err(Stop::refused(format!(
            "The file holds a link ({}), which is not allowed.",
            shown(&entry.name)
        )));
    }
    if entry.size > MAX_ENTRY_BYTES {
        return Err(Stop::refused(format!(
            "{} unpacks to {} bytes; one part of an import may be at most {} bytes.",
            shown(&entry.name),
            size(entry.size),
            size(MAX_ENTRY_BYTES)
        )));
    }
    let packed = entry.packed_size().max(1);
    if entry.size > RATIO_FROM_BYTES && entry.size > packed.saturating_mul(MAX_RATIO) {
        return Err(Stop::refused(format!(
            "{} unpacks to more than {} times its packed size, as a file made to fill a disk does. Nothing was imported.",
            shown(&entry.name),
            MAX_RATIO
        )));
    }
    Ok(())
}

/// The files of the zip with their paths, every limit checked on what it
/// declares. Nothing has been unpacked yet.
fn listed(data: &[u8]) -> Checked<Vec<(String, Entry<'_>)>> {
    if data.len() as u64 > MAX_UPLOAD_BYTES {
        return Err(Stop::refused(format!(
            "The file is {} bytes; an import is at most {} bytes.",
            count(data.len()),
            size(MAX_UPLOAD_BYTES)
        )));
    }
    let found = zip::entries(data).map_err(|_| Stop::refused(DAMAGED))?;
    let files = found
        .into_iter()
        .filter(|entry| !entry.is_folder() && !is_leftover(&entry.name.replace('\\', "/")))
        .map(|entry| Ok((checked_path(&entry.name)?, entry)))
        .collect::<Checked<Vec<_>>>()?;
    if files.len() > MAX_ENTRIES {
        return Err(Stop::refused(format!(
            "The file holds {} parts; an import holds at most {}.",
            count(files.len()),
            count(MAX_ENTRIES)
        )));
    }
    let declared = files
        .iter()
        .fold(0u64, |sum, (_, entry)| sum.saturating_add(entry.size));
    if declared > MAX_UNPACKED_BYTES {
        return Err(too_large(declared));
    }
    files
        .iter()
        .try_for_each(|(_, entry)| checked_entry(entry))?;
    Ok(files)
}

/// Whether an import takes the zip, as far as its size goes: what an export
/// checks of its own file.
pub fn fits(data: &[u8]) -> bool {
    listed(data).is_ok()
}

/// The parts of a zip whose path `wanted` accepts. Every path is checked,
/// read or not.
pub fn unpacked(data: &[u8], wanted: impl Fn(&str) -> bool) -> Checked<Parts> {
    let mut found = Parts::new();
    let mut total = 0u64;
    for (path, entry) in listed(data)? {
        if !wanted(&path) {
            continue;
        }
        if found.contains_key(&path) {
            return Err(Stop::refused(format!(
                "The file holds {} twice, so it was not imported.",
                shown(&path)
            )));
        }
        let raw = entry.read().map_err(|_| Stop::refused(DAMAGED))?;
        total = total.saturating_add(raw.len() as u64);
        if total > MAX_UNPACKED_BYTES {
            return Err(too_large(total));
        }
        found.insert(path, raw);
    }
    Ok(found)
}

/// The files of a chosen folder by their paths in it.
pub fn folder(files: impl Iterator<Item = (String, Vec<u8>)>) -> Checked<Parts> {
    let mut kept = Parts::new();
    for (path, raw) in files.filter(|(path, _)| !is_leftover(path)) {
        kept.insert(checked_path(&path)?, raw);
    }
    if kept.len() > MAX_ENTRIES {
        return Err(Stop::refused(format!(
            "The folder holds {} files; an import holds at most {}.",
            count(kept.len()),
            count(MAX_ENTRIES)
        )));
    }
    let total = kept
        .values()
        .fold(0u64, |sum, raw| sum.saturating_add(raw.len() as u64));
    if total > MAX_UPLOAD_BYTES {
        return Err(Stop::refused(format!(
            "The folder holds {} bytes; an import is at most {} bytes.",
            size(total),
            size(MAX_UPLOAD_BYTES)
        )));
    }
    Ok(kept)
}
