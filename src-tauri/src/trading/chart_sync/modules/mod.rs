//! The trader's chart modules listed by content hash, and one served by its
//! hash (web `services/chart_sync_modules.py`).
//!
//! A reader of the chart setup also needs the code behind it: the custom
//! JavaScript indicators in `<data dir>/indicators/*.js` and the OpenScript
//! sources in `<data dir>/openscript/*.oscript`. It downloads each by the
//! SHA-256 of its bytes. This module computes that listing (the manifest)
//! from the files on disk; nothing about a module is stored.
//!
//! - **Names** are the custom indicator and OpenScript routes' own rules
//!   (`trading::names`); a compiled program never matches, so it is never
//!   listed.
//! - **Links**: none is followed (`files.rs`). A link, or a name whose real
//!   path is not that folder's own file, is skipped `outside_folder`.
//! - **Limits**: 64 files per kind, 256 KiB per file, 4 MiB in all, in name
//!   order, indicators first: past the per-file limit `too_large`, past the
//!   count or the total `too_many`. A skipped file never uses up the
//!   allowance of the files after it.
//! - **Credentials**: each file's bytes are searched for every credential
//!   the desktop holds; a file holding one is skipped `contains_credential`
//!   with the kind found first, never listed, never served. A file whose
//!   *name* holds one is left out entirely (its name would carry the value).
//!   The answer is cached by the file's hash and a fingerprint of the whole
//!   set (first 16 hex of the SHA-256 of the sorted values joined by NUL),
//!   holding a position, never a value or a kind.
//! - **Serving** ([`module_reply`]): bytes only when the current listing
//!   names the hash, the file read once still hashes to it, and those bytes,
//!   searched again as they leave, hold no credential. Every miss is a JSON
//!   404; none is ever counted toward the monitor's 404 ban (the route marks
//!   them, design review M1).
//! - **Devices** ([`Manifest::for_device`], [`device_module_reply`]): no
//!   custom JavaScript indicator reaches a device in this release (web
//!   OpenAlgo 2.0.3.7 with app 0.2.0: a phone would need a worker the app
//!   does not ship). A device's listing names none, and asking for one by
//!   its hash is a JSON 404 that says why, never its bytes. OpenScript
//!   sources are served to devices as plain text.

mod files;

pub(crate) use files::{Check, HashKey};

use super::canonical::sha256_hex;
use super::credentials::{Held, Kind};
use super::service::Reply;
use super::tree::{canonical, text};
use super::Caches;
use crate::state::AppState;
use crate::trading::names::{is_indicator_name, is_script_name};
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};

pub(crate) const MAX_FILES_PER_KIND: usize = 64;
pub(crate) const MAX_FILE_BYTES: u64 = 256 * 1024;
pub(crate) const MAX_TOTAL_BYTES: u64 = 4 * 1024 * 1024;

/// The prefix the chart registers an OpenScript study under
/// (`src/lib/trading/openscriptFiles.ts:idForScript`).
const OPENSCRIPT_ID_PREFIX: &str = "openscript:";

pub(crate) const CHANGED_MESSAGE: &str =
    "This indicator changed on OpenAlgo. Open the chart again to fetch it.";
pub(crate) const NOT_ON_OPENALGO_MESSAGE: &str = "This indicator is not on OpenAlgo.";
/// The reason a device's listing gives each custom JavaScript indicator.
pub(crate) const NOT_ON_DEVICES: &str = "not_on_devices";
/// The web's sentence names the web; this one names this app.
pub(crate) const NOT_ON_DEVICES_MESSAGE: &str = concat!(
    "Custom JavaScript indicators are not sent to devices yet. They run in ",
    crate::product_name!(),
    "."
);

const MODULE_CACHE_CONTROL: &str = "private, max-age=31536000, immutable";

/// The two kinds of module, in listing order.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ModuleKind {
    Indicator,
    OpenScript,
}

impl ModuleKind {
    fn as_str(self) -> &'static str {
        match self {
            ModuleKind::Indicator => "indicator",
            ModuleKind::OpenScript => "openscript",
        }
    }

    fn content_type(self) -> &'static str {
        match self {
            ModuleKind::Indicator => "text/javascript; charset=utf-8",
            ModuleKind::OpenScript => "text/plain; charset=utf-8",
        }
    }

    fn rule(self) -> fn(&str) -> bool {
        match self {
            ModuleKind::Indicator => is_indicator_name,
            ModuleKind::OpenScript => is_script_name,
        }
    }

    fn folder(self, ctx: &AppState) -> PathBuf {
        match self {
            ModuleKind::Indicator => ctx.trading.indicators_dir.clone(),
            ModuleKind::OpenScript => ctx.trading.scripts.dir().to_path_buf(),
        }
    }
}

/// One listed module.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ModuleEntry {
    pub(crate) kind: ModuleKind,
    pub(crate) file: String,
    pub(crate) sha256: String,
    pub(crate) bytes: u64,
}

/// A module left out, with why (and, for a credential, its kind).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Skipped {
    pub(crate) kind: ModuleKind,
    pub(crate) file: String,
    pub(crate) reason: &'static str,
    pub(crate) credential: Option<Kind>,
}

/// What a reader may download, computed from the folders on each call.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(crate) struct Manifest {
    pub(crate) indicators: Vec<ModuleEntry>,
    pub(crate) openscript: Vec<ModuleEntry>,
    pub(crate) skipped: Vec<Skipped>,
    /// SHA-256 of the sorted `[kind, file, sha256]` rows, a skipped file
    /// giving `skipped:<reason>[:<kind>]` for its hash, so it changes
    /// whenever [`Manifest::to_json`] would.
    pub(crate) digest: String,
}

impl Manifest {
    /// The manifest as the state reply carries it (`modules`).
    pub(crate) fn to_json(&self) -> Value {
        let indicators: Vec<Value> = self
            .indicators
            .iter()
            .map(|e| json!({"file": e.file, "sha256": e.sha256, "bytes": e.bytes}))
            .collect();
        let openscript: Vec<Value> = self
            .openscript
            .iter()
            .map(|e| {
                let id = format!(
                    "{}{}",
                    OPENSCRIPT_ID_PREFIX,
                    e.file.trim_end_matches(".oscript")
                );
                json!({"file": e.file, "id": id, "sha256": e.sha256, "bytes": e.bytes})
            })
            .collect();
        let skipped: Vec<Value> = self
            .skipped
            .iter()
            .map(|s| match s.credential {
                Some(kind) => {
                    json!({"file": s.file, "reason": s.reason, "credential": kind.as_str()})
                }
                None => json!({"file": s.file, "reason": s.reason}),
            })
            .collect();
        json!({"indicators": indicators, "openscript": openscript, "skipped": skipped})
    }

    /// The manifest a device reads, and its digest (web `device_manifest`):
    /// `indicators` empty, each listed indicator moved to `skipped` as
    /// `not_on_devices` beside the listing's own skips (kept as they are),
    /// sorted by file; OpenScript as listed. The digest is the SHA-256 of
    /// this view's canonical text, so it moves whenever what a device reads
    /// does, and editing an indicator file leaves a device's ETag alone.
    pub(crate) fn for_device(&self) -> (Value, String) {
        let full = self.to_json();
        let mut skipped: Vec<Value> = full["skipped"].as_array().cloned().unwrap_or_default();
        skipped.extend(
            self.indicators
                .iter()
                .map(|e| json!({"file": e.file, "reason": NOT_ON_DEVICES})),
        );
        skipped.sort_by(|a, b| a["file"].as_str().cmp(&b["file"].as_str()));
        let view = json!({
            "indicators": [],
            "openscript": full["openscript"].clone(),
            "skipped": skipped,
        });
        let digest = sha256_hex(canonical(&view));
        (view, digest)
    }
}

/// The credentials one listing searches for: values deduplicated and
/// sorted (so the order they come in changes neither the fingerprint nor
/// which kind a match names), each under the first kind it was held as.
/// No `Debug`: it holds the values.
pub(crate) struct Search<'a> {
    texts: Vec<&'a str>,
    kinds: Vec<Kind>,
    fingerprint: String,
}

impl<'a> Search<'a> {
    pub(crate) fn of(held: &'a Held) -> Self {
        let mut kind_of: BTreeMap<&str, Kind> = BTreeMap::new();
        for (kind, value) in held.pairs() {
            // A NUL would make the fingerprint's join ambiguous.
            if value.is_empty() || value.contains('\0') {
                continue;
            }
            let entry = kind_of.entry(value).or_insert(kind);
            *entry = (*entry).min(kind);
        }
        let texts: Vec<&str> = kind_of.keys().copied().collect();
        let kinds = kind_of.values().copied().collect();
        let fingerprint = sha256_hex(texts.join("\0"))[..16].to_string();
        Search {
            texts,
            kinds,
            fingerprint,
        }
    }

    fn any(&self) -> bool {
        !self.texts.is_empty()
    }

    fn in_name(&self, name: &str) -> bool {
        self.texts.iter().any(|t| name.contains(t))
    }
}

/// The folder's resolved path, or `None` when it does not exist yet.
fn resolved(folder: &Path) -> Option<PathBuf> {
    std::fs::canonicalize(folder).ok()
}

/// A listing being built: what is listed, skipped and withheld, and the
/// bytes taken so far.
#[derive(Default)]
struct Listing {
    manifest: Manifest,
    /// Hashes of left-out files whose bytes are known: a download naming
    /// one is "not on OpenAlgo", not "changed".
    withheld: HashSet<String>,
    total: u64,
    unnamed: usize,
}

impl Listing {
    fn skip(
        &mut self,
        kind: ModuleKind,
        file: &str,
        reason: &'static str,
        credential: Option<Kind>,
    ) {
        self.manifest.skipped.push(Skipped {
            kind,
            file: file.to_string(),
            reason,
            credential,
        });
    }

    fn listed(&self, kind: ModuleKind) -> usize {
        match kind {
            ModuleKind::Indicator => self.manifest.indicators.len(),
            ModuleKind::OpenScript => self.manifest.openscript.len(),
        }
    }

    /// One file of a folder, listed, skipped or passed over.
    fn consider(
        &mut self,
        caches: &Caches,
        search: &Search,
        kind: ModuleKind,
        dir: &Path,
        name: &str,
    ) {
        let path = dir.join(name);
        let st = match std::fs::symlink_metadata(&path) {
            Ok(st) => st,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return,
            Err(e) => return tracing::warn!("Could not read the chart module {}: {}", name, e),
        };
        if st.file_type().is_symlink() {
            return self.skip(kind, name, "outside_folder", None);
        }
        if !st.is_file() {
            return;
        }
        if !files::inside(dir, name, &path) {
            return self.skip(kind, name, "outside_folder", None);
        }
        if st.len() > MAX_FILE_BYTES {
            return self.skip(kind, name, "too_large", None);
        }
        if self.listed(kind) >= MAX_FILES_PER_KIND || self.total + st.len() > MAX_TOTAL_BYTES {
            self.skip(kind, name, "too_many", None);
            if let Some(Some((sha, _))) = caches
                .module_hashes
                .get(&files::hash_key(&path, &st), std::time::Instant::now())
            {
                self.withheld.insert(sha);
            }
            return;
        }
        let Some((sha256, size, data)) = files::hash_file(caches, &path, &st) else {
            return;
        };
        if size > MAX_FILE_BYTES {
            return self.skip(kind, name, "too_large", None);
        }
        if self.total + size > MAX_TOTAL_BYTES {
            self.skip(kind, name, "too_many", None);
            self.withheld.insert(sha256);
            return;
        }
        match files::credential_check(caches, &sha256, &path, data, search) {
            None => tracing::info!(
                "Chart module {} changed while it was listed; it is listed next time",
                name
            ),
            Some(Check::Holds(at)) => {
                self.skip(kind, name, "contains_credential", Some(search.kinds[at]));
                self.withheld.insert(sha256);
            }
            Some(Check::Clean) => {
                let entry = ModuleEntry {
                    kind,
                    file: name.to_string(),
                    sha256,
                    bytes: size,
                };
                match kind {
                    ModuleKind::Indicator => self.manifest.indicators.push(entry),
                    ModuleKind::OpenScript => self.manifest.openscript.push(entry),
                }
                self.total += size;
            }
        }
    }

    fn finish(mut self) -> (Manifest, HashSet<String>) {
        if self.unnamed > 0 {
            tracing::warn!(
                "{} chart module file name(s) hold one of the saved keys or tokens, so those \
                 files are not listed for devices. Rename them.",
                self.unnamed
            );
        }
        let m = &self.manifest;
        let mut rows: Vec<[String; 3]> = m
            .indicators
            .iter()
            .chain(&m.openscript)
            .map(|e| [e.kind.as_str().into(), e.file.clone(), e.sha256.clone()])
            .collect();
        rows.extend(m.skipped.iter().map(|s| {
            let credential = s
                .credential
                .map(|k| format!(":{}", k.as_str()))
                .unwrap_or_default();
            [
                s.kind.as_str().into(),
                s.file.clone(),
                format!("skipped:{}{}", s.reason, credential),
            ]
        }));
        rows.sort();
        self.manifest.digest = sha256_hex(canonical(&rows));
        (self.manifest, self.withheld)
    }
}

/// The manifest, and the hashes of left-out files whose bytes are known.
fn build(ctx: &AppState, search: &Search) -> (Manifest, HashSet<String>) {
    let caches = &ctx.trading.chart_sync;
    let mut listing = Listing::default();
    for kind in [ModuleKind::Indicator, ModuleKind::OpenScript] {
        let Some(dir) = resolved(&kind.folder(ctx)) else {
            continue;
        };
        for name in files::names(&dir, kind.rule()) {
            // Before anything logs or lists the name: it would carry the value.
            if search.any() && search.in_name(&name) {
                listing.unnamed += 1;
                continue;
            }
            listing.consider(caches, search, kind, &dir, &name);
        }
    }
    listing.finish()
}

/// The modules a reader of this computer's charts may download, from the
/// folders now. `held` is every credential the desktop holds.
pub(crate) fn manifest(ctx: &AppState, held: &Held) -> Manifest {
    build(ctx, &Search::of(held)).0
}

fn is_sha256(value: &str) -> bool {
    value.len() == 64
        && value
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

/// Why a module's bytes were not served.
enum Miss {
    /// The JSON 404 with this sentence.
    Said(&'static str),
    /// A device asked for a custom JavaScript indicator.
    NotOnDevices,
}

/// The listed module a reader asks for by hash. A device may have the
/// OpenScript sources only: a hash an OpenScript file has is served as
/// OpenScript even when an indicator has the same bytes, and an
/// indicator's hash is refused by name, from the one listing that is
/// served from, so an indicator written meanwhile is never sent either.
fn find<'m>(
    listing: &'m Manifest,
    sha256: &str,
    device: bool,
) -> Result<Option<&'m ModuleEntry>, Miss> {
    let named = |entries: &'m [ModuleEntry]| entries.iter().find(|e| e.sha256 == sha256);
    if !device {
        return Ok(named(&listing.indicators).or_else(|| named(&listing.openscript)));
    }
    match named(&listing.openscript) {
        Some(entry) => Ok(Some(entry)),
        None if named(&listing.indicators).is_some() => Err(Miss::NotOnDevices),
        None => Ok(None),
    }
}

/// A module's bytes and content type, or why not.
fn serve(
    ctx: &AppState,
    sha256: &str,
    held: &Held,
    device: bool,
) -> Result<(Vec<u8>, ModuleKind), Miss> {
    let search = Search::of(held);
    let (listing, withheld) = build(ctx, &search);
    let Some(entry) = find(&listing, sha256, device)? else {
        return Err(Miss::Said(if withheld.contains(sha256) {
            NOT_ON_OPENALGO_MESSAGE
        } else {
            CHANGED_MESSAGE
        }));
    };
    let path = resolved(&entry.kind.folder(ctx))
        .unwrap_or_default()
        .join(&entry.file);
    let caches = &ctx.trading.chart_sync;
    let data = files::read_bytes(&path).filter(|d| d.len() as u64 <= MAX_FILE_BYTES);
    let Some(data) = data else {
        return Err(Miss::Said(CHANGED_MESSAGE));
    };
    if sha256_hex(&data) != sha256 {
        files::forget_hash(caches, &path);
        return Err(Miss::Said(CHANGED_MESSAGE));
    }
    // These are the bytes that leave, so they are searched here, whatever
    // the check cache answered for the listing.
    if search.any() && files::first_match(&data, &search.texts).is_some() {
        caches
            .module_checks
            .invalidate(&(sha256.to_string(), search.fingerprint.clone()));
        tracing::warn!(
            "The chart module {} holds one of the saved keys or tokens, so it was not sent.",
            entry.file
        );
        return Err(Miss::Said(NOT_ON_OPENALGO_MESSAGE));
    }
    Ok((data, entry.kind))
}

/// A 404 of the module route with this body: JSON, never stored.
fn not_found(body: String) -> Reply {
    Reply {
        status: 404,
        headers: vec![
            ("Content-Type", "application/json".into()),
            ("Cache-Control", "no-store".into()),
            ("X-Content-Type-Options", "nosniff".into()),
        ],
        body: body.into_bytes(),
    }
}

/// A 404 in the module route's shape (the web's `json.dumps` text).
fn error_reply(message: &str) -> Reply {
    not_found(format!(
        "{{\"status\": \"error\", \"message\": {}}}",
        text(message)
    ))
}

/// A device asking for a custom JavaScript indicator: the 404 that says
/// why (web `_not_on_devices`, through `jsonify`: sorted keys).
fn not_on_devices() -> Reply {
    not_found(canonical(&json!({
        "status": "error",
        "message": NOT_ON_DEVICES_MESSAGE,
        "reason": NOT_ON_DEVICES,
    })))
}

/// The reply to a request for a module by its content hash: 200 with its
/// bytes, typed by kind and cached for a year (the hash names the bytes),
/// or a JSON 404 "not on OpenAlgo" (a malformed hash, a file the listing
/// leaves out, bytes found to hold a credential as they were about to
/// leave) or "changed on OpenAlgo" (a hash the listing does not name, a
/// file edited since).
pub(crate) fn module_reply(ctx: &AppState, sha256: &str, held: &Held) -> Reply {
    reply_for(ctx, sha256, held, false)
}

/// [`module_reply`] for a device: an OpenScript source's bytes as plain
/// text, and for a custom JavaScript indicator's hash the 404
/// `not_on_devices` (web `_device_module`).
pub(crate) fn device_module_reply(ctx: &AppState, sha256: &str, held: &Held) -> Reply {
    reply_for(ctx, sha256, held, true)
}

fn reply_for(ctx: &AppState, sha256: &str, held: &Held, device: bool) -> Reply {
    if !is_sha256(sha256) {
        return error_reply(NOT_ON_OPENALGO_MESSAGE);
    }
    match serve(ctx, sha256, held, device) {
        Err(Miss::Said(message)) => error_reply(message),
        Err(Miss::NotOnDevices) => not_on_devices(),
        Ok((data, kind)) => Reply {
            status: 200,
            headers: vec![
                ("Content-Type", kind.content_type().into()),
                ("Cache-Control", MODULE_CACHE_CONTROL.into()),
                ("ETag", format!("\"{}\"", sha256)),
                ("X-Content-Type-Options", "nosniff".into()),
            ],
            body: data,
        },
    }
}

#[cfg(test)]
mod tests;
