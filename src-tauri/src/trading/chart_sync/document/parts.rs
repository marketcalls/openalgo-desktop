//! A save's parts read out of its body (web `document._read_*`), the name
//! patterns they are held to, and the two values computed from a workspace:
//! its panes' instruments and its change fingerprint.

use super::super::canonical::{parse_acked, sha256_hex};
use super::super::tree::{canonical, Node};
use super::super::{limits, ChartSyncError, Key, DRAWINGS_VERSIONS, TIMEFRAMES_VERSIONS};
use super::walk::{holds, Part};
use super::{Entry, Mode, PartStatus, PartText, Present, Skip};
use chrono::{DateTime, Utc};
use serde::{Serialize, Serializer};
use std::collections::{HashMap, HashSet};

/// Removed from every pane's `chart`: drawings are stored as their own
/// documents, alerts never sync, and the view is the web chart's own.
pub(super) const CHART_REMOVED_FIELDS: &[&str] = &["alerts", "drawings", "viewport", "barSpacing"];

const INSTRUMENT_MAX: usize = 200;

// ---------------------------------------------------------------- patterns

fn all_bytes(value: &str, min: usize, max: usize, ok: impl Fn(u8) -> bool) -> bool {
    (min..=max).contains(&value.len()) && value.bytes().all(ok)
}

/// `^(grid|draft|ws:[0-9a-f]{16})$`
pub(crate) fn is_context(value: &str) -> bool {
    value == "grid" || value == "draft" || value.strip_prefix("ws:").is_some_and(is_store_id)
}

/// `^[A-Za-z0-9_-]{1,32}$`
pub(super) fn is_pane(value: &str) -> bool {
    all_bytes(value, 1, 32, |b| {
        b.is_ascii_alphanumeric() || b == b'_' || b == b'-'
    })
}

/// `^[0-9a-f]{16}$`
pub(super) fn is_store_id(value: &str) -> bool {
    all_bytes(value, 16, 16, |b| {
        b.is_ascii_digit() || (b'a'..=b'f').contains(&b)
    })
}

/// `^[A-Za-z0-9_-]{8,32}$`
fn is_writer(value: &str) -> bool {
    all_bytes(value, 8, 32, |b| {
        b.is_ascii_alphanumeric() || b == b'_' || b == b'-'
    })
}

/// `^[0-9]{1,5}\.[0-9]{1,5}\.[0-9]{1,4}$`
fn is_library(value: &str) -> bool {
    let parts: Vec<&str> = value.split('.').collect();
    parts.len() == 3
        && [5, 5, 4]
            .iter()
            .zip(&parts)
            .all(|(max, p)| all_bytes(p, 1, *max, |b| b.is_ascii_digit()))
}

/// `^[A-Za-z0-9_.:-]{1,128}$`
fn is_custom_id(value: &str) -> bool {
    all_bytes(value, 1, 128, |b| {
        b.is_ascii_alphanumeric() || matches!(b, b'_' | b'.' | b':' | b'-')
    })
}

/// One side of an instrument key: `[A-Za-z0-9\-_.!~*'()%]{1,100}`.
fn instrument_part(value: &str) -> bool {
    all_bytes(value, 1, 100, |b| {
        b.is_ascii_alphanumeric() || b"-_.!~*'()%".contains(&b)
    })
}

/// Whether `key` is an instrument key as the library writes them:
/// `[exchange:]symbol`, each part URI-encoded, 200 characters at most.
pub(super) fn valid_instrument(key: &str) -> bool {
    key.len() <= INSTRUMENT_MAX
        && match key.split_once(':') {
            Some((exchange, symbol)) => instrument_part(exchange) && instrument_part(symbol),
            None => instrument_part(key),
        }
}

fn str_matching(node: Option<&Node>, rule: fn(&str) -> bool) -> Option<&str> {
    node.and_then(Node::as_str).filter(|s| rule(s))
}

// ------------------------------------------------------------ instruments

/// What Python's `str.strip()` strips: Unicode whitespace and the four
/// information separators.
fn py_space(c: char) -> bool {
    c.is_whitespace() || ('\u{1c}'..='\u{1f}').contains(&c)
}

/// JavaScript's `trim()`, which also removes the byte order mark.
fn trim(value: &str) -> &str {
    value
        .trim_matches(py_space)
        .trim_matches('\u{feff}')
        .trim_matches(py_space)
}

/// `encodeURIComponent`: letters, digits and `- _ . ! ~ * ' ( )` as they
/// are, every other UTF-8 byte as `%XX`.
fn encode_uri_component(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for b in value.bytes() {
        if b.is_ascii_alphanumeric() || b"-_.!~*'()".contains(&b) {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{:02X}", b));
        }
    }
    out
}

/// The library's `instrumentDrawingsKey`: `<exchange>:<symbol>`, each
/// URI-encoded. Both parts are trimmed; an empty exchange leaves the symbol
/// alone, and an empty symbol has no key (`""`).
pub(crate) fn instrument_key(exchange: &str, symbol: &str) -> String {
    let sym = trim(symbol);
    if sym.is_empty() {
        return String::new();
    }
    let exch = trim(exchange);
    if exch.is_empty() {
        return encode_uri_component(sym);
    }
    format!(
        "{}:{}",
        encode_uri_component(exch),
        encode_uri_component(sym)
    )
}

/// A pane's id and current instrument, as the head stores them, so a read
/// can choose each pane's drawings without parsing the workspace. Fields in
/// name order: this is written as canonical text.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, serde::Deserialize)]
pub(crate) struct PaneInstrument {
    pub(crate) id: Option<String>,
    pub(crate) instrument: Option<String>,
}

fn pane_instrument(pane: &Node) -> Option<String> {
    let symbol = pane.get("symbol")?.as_str()?;
    let exchange = pane.get("exchange").and_then(Node::as_str).unwrap_or("");
    Some(instrument_key(exchange, symbol)).filter(|k| !k.is_empty())
}

/// `[{"id", "instrument"}]` of a workspace's panes. A pane without a symbol
/// has no current instrument.
pub(crate) fn pane_instruments(workspace: &Node) -> Vec<PaneInstrument> {
    let panes = workspace
        .get("panes")
        .and_then(Node::as_array)
        .unwrap_or(&[]);
    panes
        .iter()
        .filter(|p| p.is_object())
        .map(|pane| PaneInstrument {
            id: pane.get("id").and_then(Node::as_str).map(String::from),
            instrument: pane_instrument(pane),
        })
        .collect()
}

/// A workspace without its `activePaneId`, written as canonical text.
struct WithoutActivePane<'a>(&'a Node);

impl Serialize for WithoutActivePane<'_> {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        match self.0 {
            Node::Object(entries) => Node::Object(
                entries
                    .iter()
                    .filter(|(k, _)| k != "activePaneId")
                    .cloned()
                    .collect(),
            )
            .serialize(s),
            other => other.serialize(s),
        }
    }
}

/// The change fingerprint of a workspace on screen in a context: SHA-256 of
/// `{"context": context, "workspace": <workspace without activePaneId>}`.
/// Selecting another pane is not a change; opening the same grid in another
/// context is.
pub(crate) fn workspace_fingerprint(context: Option<&str>, workspace: &Node) -> String {
    let context = context.map_or_else(|| "null".to_string(), canonical);
    let text = format!(
        "{{\"context\":{},\"workspace\":{}}}",
        context,
        canonical(&WithoutActivePane(workspace))
    );
    sha256_hex(&text)
}

// ---------------------------------------------------------------- envelope

pub(super) struct Envelope {
    pub(super) mode: Mode,
    pub(super) store_id: Option<String>,
    pub(super) base_revision: Option<i64>,
    pub(super) writer: String,
    pub(super) library: String,
    pub(super) context: Option<String>,
    pub(super) removed_credentials: usize,
}

/// A member that is missing or `null` is absent, as `dict.get` reads it.
fn member<'n>(body: &'n Node, key: &str) -> Option<&'n Node> {
    body.get(key).filter(|v| !matches!(v, Node::Null))
}

/// The envelope's fields, each of its form, or the 400.
pub(super) fn envelope(body: &Node, usable: &[&str]) -> Result<Envelope, ChartSyncError> {
    let malformed = ChartSyncError::malformed;
    let mode = match member(body, "mode").and_then(Node::as_str) {
        Some("replace") => Mode::Replace,
        Some("first_run") => Mode::FirstRun,
        Some("mirror") => Mode::Mirror,
        _ => return Err(malformed()),
    };
    let store_id = match member(body, "store_id") {
        None => None,
        Some(v) => Some(
            str_matching(Some(v), is_store_id)
                .ok_or_else(malformed)?
                .to_string(),
        ),
    };
    let base_revision = match member(body, "base_revision") {
        None => None,
        Some(v) => Some(v.as_int().filter(|n| *n >= 0).ok_or_else(malformed)?),
    };
    let writer = str_matching(member(body, "writer"), is_writer).ok_or_else(malformed)?;
    let library = str_matching(member(body, "library"), is_library).ok_or_else(malformed)?;
    let mut context = match member(body, "workspace_context") {
        None => None,
        Some(v) => Some(
            str_matching(Some(v), is_context)
                .ok_or_else(malformed)?
                .to_string(),
        ),
    };
    let mut removed_credentials = 0;
    if context.as_deref().is_some_and(|c| holds(c, usable)) {
        removed_credentials = 1;
        context = None;
    }
    Ok(Envelope {
        mode,
        store_id,
        base_revision,
        writer: writer.to_string(),
        library: library.to_string(),
        context,
        removed_credentials,
    })
}

// ---------------------------------------------------------------- the parts

pub(super) struct WorkspacePart {
    pub(super) text: Option<PartText>,
    pub(super) panes: Vec<PaneInstrument>,
    pub(super) status: PartStatus,
}

/// Whether the workspace has the shape of a `WorkspacePayload`: 1 to 16
/// panes, each an object with a distinct pane id, the active pane one of
/// them, and `layout` and `sync` objects.
fn workspace_shape(workspace: &Node) -> bool {
    let Some(panes) = workspace.get("panes").and_then(Node::as_array) else {
        return false;
    };
    if !(1..=limits::PANES).contains(&panes.len()) {
        return false;
    }
    let mut ids = HashSet::new();
    for pane in panes {
        let id = pane.is_object().then(|| pane.get("id")).flatten();
        match id.and_then(Node::as_str).filter(|id| is_pane(id)) {
            Some(id) if ids.insert(id) => {}
            _ => return false,
        }
    }
    workspace
        .get("activePaneId")
        .and_then(Node::as_str)
        .is_some_and(|a| ids.contains(a))
        && workspace.get("layout").is_some_and(Node::is_object)
        && workspace.get("sync").is_some_and(Node::is_object)
}

/// The workspace's text and fingerprint, or why it was skipped.
pub(super) fn read_workspace(
    body: &mut Node,
    context: Option<&str>,
    too_deep: &HashSet<Part>,
) -> WorkspacePart {
    let mut part = WorkspacePart {
        text: None,
        panes: Vec::new(),
        status: PartStatus::Absent,
    };
    let Node::Object(members) = body else {
        return part;
    };
    let Some((_, workspace)) = members
        .iter_mut()
        .find(|(k, v)| k == "workspace" && !matches!(v, Node::Null))
    else {
        return part;
    };
    part.status = PartStatus::Invalid;
    if !workspace.is_object()
        || too_deep.contains(&Part::Workspace)
        || context.is_none()
        || !workspace_shape(workspace)
    {
        return part;
    }
    strip_chart_view(workspace);
    let text = canonical(workspace);
    if text.len() > limits::WORKSPACE {
        part.status = PartStatus::TooLarge;
        return part;
    }
    part.text = Some(PartText {
        sha: workspace_fingerprint(context, workspace),
        text,
    });
    part.panes = pane_instruments(workspace);
    part.status = PartStatus::Present;
    part
}

/// `alerts`, `drawings`, `viewport` and `barSpacing` out of every pane's chart.
fn strip_chart_view(workspace: &mut Node) {
    let Node::Object(members) = workspace else {
        return;
    };
    for (key, panes) in members.iter_mut() {
        let (true, Node::Array(panes)) = (key == "panes", panes) else {
            continue;
        };
        for pane in panes.iter_mut() {
            let Node::Object(fields) = pane else { continue };
            for (name, chart) in fields.iter_mut() {
                if let (true, Node::Object(chart)) = (name == "chart", chart) {
                    chart.retain(|(k, _)| !CHART_REMOVED_FIELDS.contains(&k.as_str()));
                }
            }
        }
    }
}

/// The interval favourites, of the timeframes format the library writes.
pub(super) fn read_preferences(
    body: &Node,
    too_deep: &HashSet<Part>,
) -> (Option<PartText>, PartStatus) {
    let Some(preferences) = member(body, "preferences") else {
        return (None, PartStatus::Absent);
    };
    let Some(members) = preferences.as_object() else {
        return (None, PartStatus::Invalid);
    };
    if members.iter().any(|(k, _)| k != "timeframes") || too_deep.contains(&Part::Preferences) {
        return (None, PartStatus::Invalid);
    }
    if let Some(timeframes) = member(preferences, "timeframes") {
        let version = timeframes.get("version").and_then(Node::as_int);
        let accepted =
            version.is_some_and(|v| TIMEFRAMES_VERSIONS.iter().any(|a| i64::from(*a) == v));
        if !accepted
            || !timeframes.get("favorites").is_some_and(Node::is_array)
            || !timeframes.get("custom").is_some_and(Node::is_array)
        {
            return (None, PartStatus::Invalid);
        }
    }
    let text = canonical(preferences);
    if text.len() > limits::PREFERENCES {
        return (None, PartStatus::TooLarge);
    }
    let sha = sha256_hex(&text);
    (Some(PartText { text, sha }), PartStatus::Present)
}

/// The custom indicator id-to-file map.
pub(super) fn read_custom_ids(body: &Node) -> (Option<PartText>, PartStatus) {
    let Some(ids) = member(body, "custom_ids") else {
        return (None, PartStatus::Absent);
    };
    let Some(members) = ids.as_object().filter(|m| m.len() <= limits::CUSTOM_IDS) else {
        return (None, PartStatus::Invalid);
    };
    let valid = members.iter().all(|(id, file)| {
        is_custom_id(id)
            && file
                .as_str()
                .is_some_and(crate::trading::names::is_indicator_name)
    });
    if !valid {
        return (None, PartStatus::Invalid);
    }
    let text = canonical(ids);
    let sha = sha256_hex(&text);
    (Some(PartText { text, sha }), PartStatus::Present)
}

/// Whether `value` is an object whose values are objects, `levels` deep.
fn object_of_objects(value: &Node, levels: usize) -> bool {
    match value.as_object() {
        None => false,
        Some(_) if levels == 1 => true,
        Some(members) => members
            .iter()
            .all(|(_, child)| object_of_objects(child, levels - 1)),
    }
}

pub(super) type Acked = HashMap<Key, Option<DateTime<Utc>>>;

/// A first run's `acked_at`: per entry, when the old store had taken it.
pub(super) fn read_acked_at(body: &Node, mode: Mode) -> Result<Acked, ChartSyncError> {
    let Some(acked) = member(body, "acked_at") else {
        return Ok(HashMap::new());
    };
    if mode != Mode::FirstRun || !object_of_objects(acked, 3) {
        return Err(ChartSyncError::malformed());
    }
    let mut out = HashMap::new();
    for (context, panes) in acked.as_object().unwrap_or(&[]) {
        for (pane, instruments) in panes.as_object().unwrap_or(&[]) {
            for (instrument, value) in instruments.as_object().unwrap_or(&[]) {
                let key = (context.clone(), pane.clone(), instrument.clone());
                out.insert(key, value.as_str().and_then(parse_acked));
            }
        }
    }
    Ok(out)
}

/// The drawings entries, and those skipped with why. The first sixteen
/// contexts and, per context, the first sixteen panes in body order are
/// taken.
pub(super) fn read_drawings(
    body: &Node,
    acked: &Acked,
    too_deep: &HashSet<Part>,
) -> Result<(Vec<Entry>, Vec<Skip>), ChartSyncError> {
    let Some(drawings) = member(body, "drawings") else {
        return Ok((Vec::new(), Vec::new()));
    };
    if !object_of_objects(drawings, 3) {
        return Err(ChartSyncError::malformed());
    }
    let mut entries = Vec::new();
    let mut skipped = Vec::new();
    let mut contexts: Vec<&str> = Vec::new();
    for (context, panes) in drawings.as_object().unwrap_or(&[]) {
        let mut context_ok = is_context(context);
        if context_ok && !contexts.contains(&context.as_str()) {
            if contexts.len() >= limits::CONTEXTS {
                context_ok = false;
            } else {
                contexts.push(context);
            }
        }
        for (index, (pane, instruments)) in panes.as_object().unwrap_or(&[]).iter().enumerate() {
            let pane_ok = context_ok && is_pane(pane) && index < limits::PANES;
            for (instrument, doc) in instruments.as_object().unwrap_or(&[]) {
                let key = (context.clone(), pane.clone(), instrument.clone());
                match read_entry(&key, doc, pane_ok, acked, too_deep) {
                    Ok(entry) => entries.push(entry),
                    Err(reason) => skipped.push(Skip::new(&key, reason)),
                }
            }
        }
    }
    Ok((entries, skipped))
}

fn read_entry(
    key: &Key,
    doc: &Node,
    pane_ok: bool,
    acked: &Acked,
    too_deep: &HashSet<Part>,
) -> Result<Entry, &'static str> {
    if !pane_ok || !valid_instrument(&key.2) {
        return Err("invalid");
    }
    let entry = |text: Option<String>, empty: bool, acked_at| Entry {
        context: key.0.clone(),
        pane: key.1.clone(),
        instrument: key.2.clone(),
        sha256: text.as_deref().map(sha256_hex),
        bytes: text.as_ref().map_or(0, |t| t.len() as i64),
        text,
        empty,
        acked_at,
    };
    if matches!(doc, Node::Null) {
        return Ok(entry(None, false, None));
    }
    if !doc.is_object() || too_deep.contains(&Part::Entry(key.clone())) {
        return Err("invalid");
    }
    let Some(version) = doc.get("version").and_then(Node::as_int) else {
        return Err("invalid");
    };
    if !DRAWINGS_VERSIONS.iter().any(|v| i64::from(*v) == version) {
        return Err("unsupported_version");
    }
    let Some(drawings) = doc.get("drawings").and_then(Node::as_array) else {
        return Err("invalid");
    };
    let text = canonical(doc);
    if text.len() > limits::DOCUMENT {
        return Err("too_large");
    }
    let acked_at = acked.get(key).copied().flatten();
    Ok(entry(Some(text), drawings.is_empty(), acked_at))
}

/// A mirror save's `present`.
pub(super) fn read_present(body: &Node, mode: Mode) -> Result<Present, ChartSyncError> {
    let Some(present) = member(body, "present") else {
        return Ok(Vec::new());
    };
    if mode != Mode::Mirror || !object_of_objects(present, 2) {
        return Err(ChartSyncError::malformed());
    }
    let mut out: Present = Vec::new();
    for (context, panes) in present.as_object().unwrap_or(&[]) {
        for (pane, instruments) in panes.as_object().unwrap_or(&[]) {
            let Some(listed) = instruments.as_array() else {
                return Err(ChartSyncError::malformed());
            };
            // Names no stored entry can have: nothing to delete there.
            if !is_context(context) || !is_pane(pane) {
                continue;
            }
            let mut seen = HashSet::new();
            let instruments: Vec<String> = listed
                .iter()
                .filter_map(Node::as_str)
                .filter(|k| valid_instrument(k) && seen.insert(*k))
                .map(String::from)
                .collect();
            match out.iter_mut().find(|(c, _)| c == context) {
                Some((_, panes)) => panes.push((pane.clone(), instruments)),
                None => out.push((context.clone(), vec![(pane.clone(), instruments)])),
            }
        }
    }
    Ok(out)
}

/// The contexts the browser forgot (closed workspaces), each once.
pub(super) fn read_delete_contexts(body: &Node) -> Result<Vec<String>, ChartSyncError> {
    let Some(contexts) = member(body, "delete_contexts") else {
        return Ok(Vec::new());
    };
    let Some(items) = contexts.as_array() else {
        return Err(ChartSyncError::malformed());
    };
    let mut out: Vec<String> = Vec::new();
    for item in items {
        let context = str_matching(Some(item), is_context).ok_or_else(ChartSyncError::malformed)?;
        if !out.iter().any(|c| c == context) {
            out.push(context.to_string());
        }
    }
    Ok(out)
}
