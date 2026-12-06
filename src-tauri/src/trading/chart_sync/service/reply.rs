//! The state reply (web `chart_sync_service.state_reply`): the panes on
//! screen and their drawings within the reader's budget, a
//! content-addressed ETag, a 304 read from metadata alone, rows stored
//! under an older secrets rule scrubbed again before anything is computed
//! from them, every assembled reply searched for every credential before it
//! leaves, and gzip once per ETag.
//!
//! The reply is joined from the stored canonical texts, which are never
//! parsed on the way out, so the bytes a device reads are the bytes the
//! save stored. Each attempt reads its view in one read-only snapshot.

use super::super::canonical::{accepts_gzip, etag_matches, sha256_hex};
use super::super::document::{
    pane_instruments, scrub, scrub_ids, workspace_fingerprint, PaneInstrument,
};
use super::super::store::{self, EntryMeta, Head, HeadRescrub, MetaQuery, RescrubWrite};
use super::super::tree::{canonical, parse_stored, text, Node};
use super::super::Caches;
use super::super::{
    ChartSyncError, Key, CHECK_UNAVAILABLE_MESSAGE, ENVELOPE_VERSIONS, FORMAT, MIN_SECRET_LENGTH,
    READ_HEADERS, SCRUB_VERSION,
};
use super::{LogGate, Reply};
use crate::error::AppError;
use rusqlite::Connection;
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::io::Write as _;
use std::sync::Arc;
use std::time::Duration;

/// The budget a reader gets when it names none (the phone's), and the most.
pub(crate) const DEFAULT_BUDGET: i64 = 1_200_000;
pub(crate) const MAX_BUDGET: i64 = 8_388_608;
/// Replies this large or larger are compressed for a reader that accepts gzip.
const GZIP_MIN_BYTES: usize = 1_024;
const GZIP_LEVEL: u32 = 5;
/// Reads of the store before a reply gives up on rows a save keeps rewriting.
const VIEW_ATTEMPTS: usize = 4;

const REFUSED_HELD: &str = "Chart setup was not sent to a device: a saved key or token is still in it after it was checked again. Look for a custom indicator file name or a setting that holds one.";
const REFUSED_FACTS: &str = "Instrument details were not sent to a device: a saved key or token was in them. Look for a symbol or a setting that holds one.";
const REFUSED_BUSY: &str = "Chart setup was not sent to a device: it changed on every read while its saved keys were being checked. The device will ask again when it next opens.";

static CHECK_FAILURE_LOG: LogGate = LogGate::new();

/// What the request asked: `?v=`, `?budget=`, `If-None-Match` and
/// `Accept-Encoding`, as sent.
#[derive(Debug, Clone, Default)]
pub(crate) struct ReadQuery {
    pub(crate) v: Option<String>,
    pub(crate) budget: Option<String>,
    pub(crate) if_none_match: Option<String>,
    pub(crate) accept_encoding: Option<String>,
}

/// The envelope version to write for a reader that knows up to `value`:
/// the highest this server writes that is not above it; the lowest when
/// it names none or only older ones. Errors: 400 when `value` is not a
/// positive integer of at most 18 digits.
pub(crate) fn negotiate_version(value: Option<&str>) -> Result<u32, ChartSyncError> {
    let lowest = ENVELOPE_VERSIONS.iter().copied().min().unwrap_or(1);
    let Some(value) = value else {
        return Ok(lowest);
    };
    let digits = (1..=18).contains(&value.len()) && value.bytes().all(|b| b.is_ascii_digit());
    let asked: u64 = value.parse().unwrap_or(0);
    if !digits || asked == 0 {
        return Err(ChartSyncError::bad_query());
    }
    Ok(ENVELOPE_VERSIONS
        .iter()
        .copied()
        .filter(|v| u64::from(*v) <= asked)
        .max()
        .unwrap_or(lowest))
}

/// The drawings budget a reader asked for, in bytes (0 to 8 MiB). Errors:
/// 400 for anything else.
pub(crate) fn parse_budget(value: Option<&str>) -> Result<i64, ChartSyncError> {
    let Some(value) = value else {
        return Ok(DEFAULT_BUDGET);
    };
    let digits = (1..=8).contains(&value.len()) && value.bytes().all(|b| b.is_ascii_digit());
    match value.parse::<i64>() {
        Ok(n) if digits && n <= MAX_BUDGET => Ok(n),
        _ => Err(ChartSyncError::bad_query()),
    }
}

/// One read's inputs, decided before the store is read.
pub(crate) struct Read<'a> {
    pub(crate) user: &'a str,
    /// The module manifest's JSON, served as `modules`, and its digest.
    pub(crate) manifest: &'a Value,
    pub(crate) manifest_digest: &'a str,
    pub(crate) credentials: &'a [&'a str],
    pub(crate) version: u32,
    pub(crate) budget: i64,
    pub(crate) query: &'a ReadQuery,
}

/// What one attempt read: the head, the candidate rows, those chosen
/// within the budget, how many were left out, and whether any row needs
/// scrubbing again first.
#[derive(Debug, Default)]
pub(super) struct View {
    head: Option<Head>,
    candidates: Vec<EntryMeta>,
    chosen: Vec<EntryMeta>,
    omitted: usize,
    stale: bool,
}

/// A row's (context, pane, instrument), borrowed.
type Place<'a> = (&'a str, &'a str, &'a str);

fn place(m: &EntryMeta) -> Place<'_> {
    (&m.context, &m.pane, &m.instrument)
}

/// The entries of a reply, in the design's order, within the budget: the
/// on-screen context's entry of each pane's current instrument, then the
/// `grid` entry of the same, then every other entry newest first (ties by
/// key), each taken only if it fits what is left.
pub(super) fn choose(
    panes: &[PaneInstrument],
    context: &str,
    metas: &[EntryMeta],
    budget: i64,
) -> (Vec<EntryMeta>, usize) {
    let by_place: HashMap<Place, &EntryMeta> = metas.iter().map(|m| (place(m), m)).collect();
    let current: Vec<(&str, &str)> = panes
        .iter()
        .filter_map(|p| Some((p.id.as_deref()?, p.instrument.as_deref()?)))
        .collect();
    let mut order: Vec<Place> = current.iter().map(|(p, i)| (context, *p, *i)).collect();
    if context != "grid" {
        order.extend(current.iter().map(|(p, i)| ("grid", *p, *i)));
    }
    let first: Vec<&EntryMeta> = order
        .iter()
        .filter_map(|k| by_place.get(k).copied())
        .collect();
    let first_places: HashSet<Place> = first.iter().map(|m| place(m)).collect();
    let mut rest: Vec<&EntryMeta> = metas
        .iter()
        .filter(|m| !first_places.contains(&place(m)))
        .collect();
    rest.sort_by(|a, b| place(a).cmp(&place(b)));
    rest.sort_by(|a, b| b.changed_at.cmp(&a.changed_at));
    let mut chosen = Vec::new();
    let mut seen: HashSet<Place> = HashSet::new();
    let mut left = budget;
    for meta in first.into_iter().chain(rest) {
        if !seen.insert(place(meta)) {
            continue;
        }
        if meta.bytes <= left {
            left -= meta.bytes;
            chosen.push(meta.clone());
        }
    }
    let omitted = metas.len() - chosen.len();
    (chosen, omitted)
}

fn read_view(conn: &Connection, user: &str, budget: i64) -> Result<View, ChartSyncError> {
    let Some(head) = store::read_head(conn, user)? else {
        return Ok(View::default());
    };
    let context = head
        .workspace_context
        .clone()
        .unwrap_or_else(|| "grid".into());
    let panes: Vec<PaneInstrument> = head
        .workspace_panes
        .iter()
        .filter(|p| p.id.is_some())
        .cloned()
        .collect();
    let mut pane_ids: Vec<String> = Vec::new();
    for id in panes.iter().filter_map(|p| p.id.clone()) {
        if !pane_ids.contains(&id) {
            pane_ids.push(id);
        }
    }
    let mut contexts = vec![context.clone()];
    if context != "grid" {
        contexts.push("grid".into());
    }
    let candidates = if pane_ids.is_empty() {
        Vec::new()
    } else {
        let q = MetaQuery {
            contexts: Some(&contexts),
            panes: Some(&pane_ids),
            ..Default::default()
        };
        store::read_entry_meta(conn, user, &q)?
    };
    let stale = head.scrub_version < SCRUB_VERSION
        || candidates.iter().any(|m| m.scrub_version < SCRUB_VERSION);
    let (chosen, omitted) = choose(&panes, &context, &candidates, budget);
    Ok(View {
        head: Some(head),
        candidates,
        chosen,
        omitted,
        stale,
    })
}

/// `"cs1-" + 32 hex` over everything the reply's bytes depend on.
fn etag(read: &Read, view: &View) -> String {
    let head = view.head.as_ref();
    let rows: Vec<Value> = view
        .chosen
        .iter()
        .map(|m| json!([m.context, m.pane, m.instrument, m.sha256, m.changed_at]))
        .collect();
    let payload = json!([
        read.version,
        head.map(|h| &h.store_id),
        head.map_or(0, |h| h.revision),
        head.and_then(|h| h.workspace_sha.as_ref()),
        head.and_then(|h| h.preferences_sha.as_ref()),
        head.and_then(|h| h.custom_ids_sha.as_ref()),
        head.and_then(|h| h.workspace_context.as_ref()),
        read.budget,
        read.manifest_digest,
        rows,
    ]);
    format!("\"cs1-{}\"", &sha256_hex(canonical(&payload))[..32])
}

/// `{context: {pane: {instrument: <value>}}}` in the order chosen, as text.
fn nested(chosen: &[EntryMeta], value_of: impl Fn(&EntryMeta) -> Option<String>) -> String {
    type Panes = Vec<(String, Vec<(String, String)>)>;
    let mut tree: Vec<(String, Panes)> = Vec::new();
    for meta in chosen {
        let Some(value) = value_of(meta) else {
            continue;
        };
        let at = match tree.iter().position(|(c, _)| *c == meta.context) {
            Some(i) => i,
            None => {
                tree.push((meta.context.clone(), Vec::new()));
                tree.len() - 1
            }
        };
        let panes = &mut tree[at].1;
        match panes.iter_mut().find(|(p, _)| *p == meta.pane) {
            Some((_, items)) => items.push((meta.instrument.clone(), value)),
            None => panes.push((meta.pane.clone(), vec![(meta.instrument.clone(), value)])),
        }
    }
    let join = |parts: Vec<String>| format!("{{{}}}", parts.join(","));
    join(
        tree.into_iter()
            .map(|(context, panes)| {
                let panes = panes
                    .into_iter()
                    .map(|(pane, items)| {
                        let items = items
                            .into_iter()
                            .map(|(k, v)| format!("{}:{}", text(&k), v));
                        format!("{}:{}", text(&pane), join(items.collect()))
                    })
                    .collect();
                format!("{}:{}", text(&context), join(panes))
            })
            .collect(),
    )
}

/// The reply joined from the stored texts, in the web's key order.
fn assemble(conn: &Connection, read: &Read, view: &View) -> Result<String, ChartSyncError> {
    let modules = canonical(read.manifest);
    let fields: Vec<(&str, String)> = match &view.head {
        None => vec![
            ("store_id", "null".into()),
            ("revision", "0".into()),
            ("saved_at", "null".into()),
            ("writer", "null".into()),
            ("workspace_context", "null".into()),
            ("workspace", "null".into()),
            ("drawings", "{}".into()),
            ("drawings_changed", "{}".into()),
            ("drawings_omitted", "0".into()),
            ("preferences", "{}".into()),
            ("custom_ids", "{}".into()),
        ],
        Some(head) => {
            let texts = store::read_head_texts(conn, read.user)?.unwrap_or_default();
            let keys: Vec<Key> = view.chosen.iter().map(EntryMeta::key).collect();
            let documents = store::read_entry_texts(conn, read.user, &keys)?;
            let stored = |t: Option<String>, empty: &str| {
                t.filter(|t| !t.is_empty()).unwrap_or_else(|| empty.into())
            };
            let writer = json!({"library": head.writer_library, "openalgo": head.writer_openalgo});
            vec![
                ("store_id", text(&head.store_id)),
                ("revision", head.revision.to_string()),
                ("saved_at", canonical(&head.saved_at)),
                ("writer", canonical(&writer)),
                ("workspace_context", canonical(&head.workspace_context)),
                ("workspace", stored(texts.workspace, "null")),
                (
                    "drawings",
                    nested(&view.chosen, |m| documents.get(&m.key()).cloned()),
                ),
                (
                    "drawings_changed",
                    nested(&view.chosen, |m| {
                        documents
                            .contains_key(&m.key())
                            .then(|| text(&m.changed_at))
                    }),
                ),
                ("drawings_omitted", view.omitted.to_string()),
                ("preferences", stored(texts.preferences, "{}")),
                ("custom_ids", stored(texts.custom_ids, "{}")),
            ]
        }
    };
    let head = [
        ("format", text(FORMAT)),
        ("version", read.version.to_string()),
    ];
    let data: Vec<String> = head
        .into_iter()
        .chain(fields)
        .chain([("modules", modules)])
        .map(|(name, value)| format!("{}:{}", text(name), value))
        .collect();
    Ok(format!(
        "{{\"status\":\"success\",\"data\":{{{}}}}}",
        data.join(",")
    ))
}

/// Each credential, as it is and as JSON writes it inside a string.
fn patterns(credentials: &[&str]) -> Vec<String> {
    let mut found: Vec<String> = Vec::new();
    for value in credentials
        .iter()
        .filter(|v| v.chars().count() >= MIN_SECRET_LENGTH)
    {
        let escaped = text(value);
        let escaped = escaped[1..escaped.len() - 1].to_string();
        for pattern in [value.to_string(), escaped] {
            if !found.contains(&pattern) {
                found.push(pattern);
            }
        }
    }
    found
}

fn unreadable(_: impl std::fmt::Debug) -> ChartSyncError {
    ChartSyncError::Failed(AppError::Internal(
        "a stored chart setup text does not read".into(),
    ))
}

/// A stored text scrubbed with the current rule, as canonical text.
fn scrubbed(stored: &str, secrets: &[&str]) -> Result<(Node, String), ChartSyncError> {
    let mut value = parse_stored(stored).map_err(unreadable)?;
    scrub(&mut value, secrets);
    let text = canonical(&value);
    Ok((value, text))
}

/// The head's texts scrubbed again, to be written if nothing saved since.
fn head_rescrub(
    conn: &Connection,
    user: &str,
    secrets: &[&str],
) -> Result<Option<HeadRescrub>, ChartSyncError> {
    let Some(stored) = store::read_head_texts(conn, user)? else {
        return Ok(None);
    };
    let mut write = HeadRescrub {
        revision: stored.revision,
        old_workspace_sha: stored.workspace_sha.clone(),
        old_preferences_sha: stored.preferences_sha.clone(),
        old_custom_ids_sha: stored.custom_ids_sha.clone(),
        ..Default::default()
    };
    if let Some(ws) = stored.workspace.as_deref().filter(|t| !t.is_empty()) {
        let (value, text) = scrubbed(ws, secrets)?;
        write.workspace_sha = Some(workspace_fingerprint(
            stored.workspace_context.as_deref(),
            &value,
        ));
        write.workspace_panes = Some(canonical(&pane_instruments(&value)));
        write.workspace = Some(text);
    }
    if let Some(prefs) = stored.preferences.as_deref().filter(|t| !t.is_empty()) {
        let (_, text) = scrubbed(prefs, secrets)?;
        write.preferences_sha = Some(sha256_hex(&text));
        write.preferences = Some(text);
    }
    if let Some(ids) = stored.custom_ids.as_deref().filter(|t| !t.is_empty()) {
        let mut value = parse_stored(ids).map_err(unreadable)?;
        if let Node::Object(entries) = &mut value {
            scrub_ids(entries, secrets);
        }
        let text = canonical(&value);
        write.custom_ids_sha = Some(sha256_hex(&text));
        write.custom_ids = Some(text);
    }
    Ok(Some(write))
}

/// Scrub the reply's rows again with the current rule and write them back:
/// only the rows below the current rule, or with `everything` (a reply
/// found to hold a credential) the head and every chosen row.
fn rescrub(
    conn: &Connection,
    user: &str,
    view: &View,
    secrets: &[&str],
    everything: bool,
) -> Result<(), ChartSyncError> {
    let Some(head) = &view.head else {
        return Ok(());
    };
    let rows: Vec<&EntryMeta> = if everything {
        view.chosen.iter().collect()
    } else {
        view.candidates
            .iter()
            .filter(|m| m.scrub_version < SCRUB_VERSION)
            .collect()
    };
    let head_write = if everything || head.scrub_version < SCRUB_VERSION {
        match head_rescrub(conn, user, secrets)? {
            Some(write) => Some(write),
            None => return Ok(()),
        }
    } else {
        None
    };
    let keys: Vec<Key> = rows.iter().map(|m| m.key()).collect();
    let texts = if keys.is_empty() {
        Default::default()
    } else {
        store::read_entry_texts(conn, user, &keys)?
    };
    let mut writes = Vec::new();
    for meta in rows {
        let Some(stored) = texts.get(&meta.key()) else {
            continue;
        };
        let (value, document) = scrubbed(stored, secrets)?;
        let empty = value
            .get("drawings")
            .and_then(Node::as_array)
            .is_some_and(|d| d.is_empty());
        writes.push(RescrubWrite {
            key: meta.key(),
            old_sha256: meta.sha256.clone(),
            sha256: sha256_hex(&document),
            bytes: document.len() as i64,
            empty,
            document,
        });
    }
    store::rescrub_rows(conn, user, &writes, head_write.as_ref())?;
    Ok(())
}

fn headers(extra: impl IntoIterator<Item = (&'static str, String)>) -> Vec<(&'static str, String)> {
    extra
        .into_iter()
        .chain(READ_HEADERS.iter().map(|(k, v)| (*k, v.to_string())))
        .collect()
}

/// 503 `check_unavailable`: nothing is served that could not be checked.
fn refused(reason: &str) -> Reply {
    if CHECK_FAILURE_LOG.first_in(Duration::from_secs(3600)) {
        tracing::error!("{}", reason);
    }
    let body = format!(
        "{{\"status\":\"error\",\"message\":{},\"reason\":\"check_unavailable\"}}",
        text(CHECK_UNAVAILABLE_MESSAGE)
    );
    Reply {
        status: 503,
        headers: headers([("Content-Type", "application/json".to_string())]),
        body: body.into_bytes(),
    }
}

/// Any other JSON reply to a device (its instrument facts), searched for
/// every credential, raw and as JSON writes it inside a string, before it
/// leaves (web `checked_reply`): 200 with the read headers, or 503
/// `check_unavailable` when it holds one, so a symbol that is a credential
/// is never echoed back.
pub(super) fn checked_reply(payload: &Value, credentials: &[&str]) -> Reply {
    let body = canonical(payload);
    if patterns(credentials)
        .iter()
        .any(|p| body.contains(p.as_str()))
    {
        return refused(REFUSED_FACTS);
    }
    Reply {
        status: 200,
        headers: headers([("Content-Type", "application/json".to_string())]),
        body: body.into_bytes(),
    }
}

fn gzip(raw: &[u8]) -> Result<Vec<u8>, std::io::Error> {
    let mut encoder = flate2::GzBuilder::new()
        .mtime(0)
        .write(Vec::new(), flate2::Compression::new(GZIP_LEVEL));
    encoder.write_all(raw)?;
    encoder.finish()
}

/// The 200, compressed once per (account, ETag) when the reader takes gzip.
fn ok(caches: &Caches, read: &Read, etag: String, body: String) -> Reply {
    let raw = body.into_bytes();
    let mut extra = vec![
        ("Content-Type", "application/json".to_string()),
        ("ETag", etag.clone()),
    ];
    let mut body = raw.clone();
    if raw.len() >= GZIP_MIN_BYTES && accepts_gzip(read.query.accept_encoding.as_deref()) {
        let key = (read.user.to_string(), etag);
        let packed = caches.gzip.get_or_load(
            key,
            std::time::Instant::now(),
            || gzip(&raw).ok().map(Arc::new),
            Option::is_some,
        );
        if let Some(packed) = packed {
            body = packed.to_vec();
            extra.push(("Content-Encoding", "gzip".to_string()));
        }
    }
    Reply {
        status: 200,
        headers: headers(extra),
        body,
    }
}

/// The reader's view of the chart setup: 200 with the document, 304 with no
/// body, or 503 `check_unavailable` when a credential is still in the reply
/// after its rows were scrubbed again (or the view changed on every read).
/// Every attempt reads in one snapshot on `conn`, the pooled connection the
/// caller holds on the blocking pool.
pub(super) fn state_reply(
    conn: &Connection,
    caches: &Caches,
    read: &Read,
) -> Result<Reply, ChartSyncError> {
    let patterns = patterns(read.credentials);
    let mut checked_again = false;
    for _ in 0..VIEW_ATTEMPTS {
        let (view, assembled) = {
            // Read-only: one snapshot of the head, the rows and their texts.
            let snapshot = conn.unchecked_transaction()?;
            let view = read_view(&snapshot, read.user, read.budget)?;
            if view.stale {
                (view, None)
            } else {
                let tag = etag(read, &view);
                if etag_matches(read.query.if_none_match.as_deref(), &tag) {
                    return Ok(Reply {
                        status: 304,
                        headers: headers([("ETag", tag)]),
                        body: Vec::new(),
                    });
                }
                let body = assemble(&snapshot, read, &view)?;
                (view, Some((tag, body)))
            }
        };
        let Some((tag, body)) = assembled else {
            rescrub(conn, read.user, &view, read.credentials, false)?;
            continue;
        };
        if patterns.iter().any(|p| body.contains(p.as_str())) {
            if checked_again {
                return Ok(refused(REFUSED_HELD));
            }
            checked_again = true;
            rescrub(conn, read.user, &view, read.credentials, true)?;
            continue;
        }
        return Ok(ok(caches, read, tag, body));
    }
    Ok(refused(REFUSED_BUSY))
}
