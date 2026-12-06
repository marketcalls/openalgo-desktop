//! Reading a module file without following a link, hashing it through the
//! hash cache, and finding a credential in its bytes.
//!
//! **No link is ever followed.** A name is measured with
//! `symlink_metadata`; it is opened with `O_NOFOLLOW | O_NONBLOCK` on Linux
//! and macOS (so neither a link nor a FIFO swapped in since it was measured
//! is read), and on every platform the opened handle must still be the
//! regular file the name holds. At most one byte past the per-file limit is
//! read, and the handle is closed before the listing goes on.

use super::{Search, MAX_FILE_BYTES};
use crate::trading::chart_sync::canonical::sha256_hex;
use crate::trading::chart_sync::Caches;
use std::fs::{self, File, Metadata};
use std::io::Read;
use std::path::Path;
use std::time::Instant;

/// What the hash cache keys a file by: its path, size, modification time
/// and change time (creation time on Windows), so an edit moves the key.
pub(crate) type HashKey = (String, u64, i128, i128);

/// What the check cache holds for a file and a credential set: no
/// credential, or the position (in the set's sorted values) of the one
/// found first. Never a value or a kind.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Check {
    Clean,
    Holds(usize),
}

fn nanos(t: std::io::Result<std::time::SystemTime>) -> i128 {
    t.ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map_or(0, |d| d.as_nanos() as i128)
}

#[cfg(unix)]
fn changed_nanos(st: &Metadata) -> i128 {
    use std::os::unix::fs::MetadataExt;
    i128::from(st.ctime()) * 1_000_000_000 + i128::from(st.ctime_nsec())
}

#[cfg(not(unix))]
fn changed_nanos(st: &Metadata) -> i128 {
    nanos(st.created())
}

pub(super) fn hash_key(path: &Path, st: &Metadata) -> HashKey {
    (
        path.to_string_lossy().into_owned(),
        st.len(),
        nanos(st.modified()),
        changed_nanos(st),
    )
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
fn open_no_follow(path: &Path) -> std::io::Result<File> {
    use std::os::unix::fs::OpenOptionsExt;
    fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(path)
}

#[cfg(not(any(target_os = "linux", target_os = "macos")))]
fn open_no_follow(path: &Path) -> std::io::Result<File> {
    File::open(path)
}

/// Whether the opened handle and the name are the same regular file.
#[cfg(unix)]
fn same_file(opened: &Metadata, named: &Metadata) -> bool {
    use std::os::unix::fs::MetadataExt;
    opened.dev() == named.dev() && opened.ino() == named.ino()
}

#[cfg(not(unix))]
fn same_file(opened: &Metadata, named: &Metadata) -> bool {
    opened.len() == named.len() && nanos(opened.modified()) == nanos(named.modified())
}

/// At most one byte past the per-file limit, from a regular file. `None`
/// when the file vanished, became a link or something other than a
/// regular file, or could not be read (logged).
pub(super) fn read_bytes(path: &Path) -> Option<Vec<u8>> {
    let read = || -> std::io::Result<Option<Vec<u8>>> {
        let file = open_no_follow(path)?;
        let opened = file.metadata()?;
        if !opened.is_file() {
            return Ok(None);
        }
        // Where the open cannot refuse a link, the name must still be the
        // regular file that was opened.
        let named = fs::symlink_metadata(path)?;
        if named.file_type().is_symlink() || !same_file(&opened, &named) {
            return Ok(None);
        }
        let mut data = Vec::new();
        file.take(MAX_FILE_BYTES + 1).read_to_end(&mut data)?;
        Ok(Some(data))
    };
    match read() {
        Ok(data) => data,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
        Err(e) => {
            tracing::warn!("Could not read the chart module {}: {}", file_name(path), e);
            None
        }
    }
}

fn file_name(path: &Path) -> String {
    path.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default()
}

/// Drop the cached hash of `path` under its current size and times: bytes
/// read from it disagree with that hash. An edit normally moves the times
/// and so the key; on a filesystem that keeps times coarsely it may not,
/// and the listing would go on naming bytes no read can return.
pub(super) fn forget_hash(caches: &Caches, path: &Path) {
    if let Ok(st) = fs::symlink_metadata(path) {
        caches.module_hashes.invalidate(&hash_key(path, &st));
    }
}

/// `(sha256, bytes read, the bytes)` for the file `st` describes. The hash
/// and size are cached; the bytes come back only when this call read them.
/// A read whose length is not the measured size means the file changed in
/// between: its hash serves this listing and is not cached.
pub(super) fn hash_file(
    caches: &Caches,
    path: &Path,
    st: &Metadata,
) -> Option<(String, u64, Option<Vec<u8>>)> {
    let mut read = None;
    let size = st.len();
    let value = caches.module_hashes.get_or_load(
        hash_key(path, st),
        Instant::now(),
        || {
            let data = read_bytes(path)?;
            let hashed = (sha256_hex(&data), data.len() as u64);
            read = Some(data);
            Some(hashed)
        },
        |v| v.as_ref().is_some_and(|(_, n)| *n == size),
    )?;
    Some((value.0, value.1, read))
}

/// Where `needle` first occurs in `haystack`, starting before `before`.
fn find(haystack: &[u8], needle: &[u8], before: usize) -> Option<usize> {
    if needle.is_empty() || needle.len() > haystack.len() || before == 0 {
        return None;
    }
    let last = (haystack.len() - needle.len()).min(before - 1);
    (0..=last).find(|&at| haystack[at..].starts_with(needle))
}

/// The position in `patterns` of the one found earliest in `data`; on a
/// tie (one value a prefix of another) the earlier position wins.
pub(super) fn first_match(data: &[u8], patterns: &[&str]) -> Option<usize> {
    let mut best: Option<(usize, usize)> = None;
    for (position, pattern) in patterns.iter().enumerate() {
        let before = best.map_or(data.len() + 1, |(_, at)| at);
        if let Some(at) = find(data, pattern.as_bytes(), before) {
            best = Some((position, at));
        }
    }
    best.map(|(position, _)| position)
}

/// Which credential the file holds, through the check cache. `data` is the
/// file's bytes when this listing has just read them; otherwise the file is
/// read again, and an answer is given only for bytes that still hash to
/// `sha256` (`None`, never cached, when they do not).
pub(super) fn credential_check(
    caches: &Caches,
    sha256: &str,
    path: &Path,
    data: Option<Vec<u8>>,
    search: &Search,
) -> Option<Check> {
    if !search.any() {
        return Some(Check::Clean);
    }
    caches.module_checks.get_or_load(
        (sha256.to_string(), search.fingerprint.clone()),
        Instant::now(),
        || {
            let body = data.or_else(|| read_bytes(path))?;
            if body.len() as u64 > MAX_FILE_BYTES {
                return None;
            }
            if sha256_hex(&body) != sha256 {
                forget_hash(caches, path);
                return None;
            }
            Some(match first_match(&body, &search.texts) {
                Some(position) => Check::Holds(position),
                None => Check::Clean,
            })
        },
        Option::is_some,
    )
}

/// Whether `path`'s real path is `directory`'s own file `name`.
pub(super) fn inside(directory: &Path, name: &str, path: &Path) -> bool {
    fs::canonicalize(path).is_ok_and(|real| {
        real.parent() == Some(directory) && real.file_name().is_some_and(|n| n == name)
    })
}

/// The names in `directory` that `rule` accepts, sorted.
pub(super) fn names(directory: &Path, rule: fn(&str) -> bool) -> Vec<String> {
    let entries = match fs::read_dir(directory) {
        Ok(entries) => entries,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Vec::new(),
        Err(e) => {
            tracing::warn!(
                "Could not list the chart modules in {}: {}",
                file_name(directory),
                e
            );
            return Vec::new();
        }
    };
    let mut names: Vec<String> = entries
        .flatten()
        .filter_map(|e| e.file_name().into_string().ok())
        .filter(|n| rule(n))
        .collect();
    names.sort();
    names
}
