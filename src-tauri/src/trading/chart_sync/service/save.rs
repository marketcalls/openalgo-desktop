//! One save merged into the store (web `chart_sync_service.save` and
//! `_decide`), ported rule for rule and split into the steps it reads as:
//!
//! 1. [`Decision::open`]: the head, the three head parts' statuses and the
//!    context the save leaves on screen (the body's, applied first).
//! 2. [`Decision::entries`]: each drawings entry taken, kept or deleted by
//!    the mode's merge rule (`replace`, `first_run`, `mirror`).
//! 3. [`Decision::context_deletes`] and [`Decision::mirror`].
//! 4. Nothing changed: store nothing, keep the revision ([`Decision::unchanged`]).
//! 5. Alongside a change, [`Decision::prune`]: contexts not seen for 90
//!    days, past sixteen, and documents empty for 30 days.
//! 6. The drawings budgets (`budget.rs`); then, if a change is left,
//!    [`Decision::plan`] for the write.
//!
//! Every step reads inside the save's `BEGIN IMMEDIATE` transaction, from
//! the head row and the rows the body names, never from everything stored.

use super::super::canonical::{iso, parse_iso, to_second};
use super::super::document::{
    workspace_fingerprint, Entry, Mode, PaneInstrument, PartStatus, SaveRequest, Skip,
};
use super::super::store::{self, EntryMeta, EntryWrite, Head, HeadWrite, MetaQuery};
use super::super::tree::{canonical, parse_stored};
use super::super::{limits, ChartSyncError, Key};
use chrono::{DateTime, Duration, Utc};
use rusqlite::Connection;
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

/// Attempts at a save whose compare-and-set lost before answering 409.
const ATTEMPTS: usize = 3;
/// An empty document is pruned this long after it became empty.
const EMPTY_RETENTION_DAYS: i64 = 30;
/// A context not on screen for this long is pruned.
const CONTEXT_RETENTION_DAYS: i64 = 90;
/// How long pruned or dropped contexts are reported, and how many.
pub(super) const PRUNED_RETENTION_DAYS: i64 = 90;
const PRUNED_MAX: usize = 64;
/// Items in a reply's `removed`; the rest are counted in `removed_more`.
const REMOVED_MAX: usize = 1_000;
/// Empty documents pruned by one save at most; the rest go with the next.
const PRUNE_BATCH: i64 = 1_000;
/// A save that changes nothing records `contexts_seen` at most this often.
const TOUCH_EVERY_DAYS: i64 = 1;

/// The budgets a save is held to: the design's, or smaller ones a test
/// sets (the web's tests patch `LIMITS` and `REMOVED_MAX`).
#[derive(Debug, Clone, Copy)]
pub(super) struct Caps {
    /// Non-empty documents per (context, pane).
    pub(super) instruments: i64,
    /// Bytes of non-empty documents per account.
    pub(super) stored_drawings: i64,
    /// Items a reply's `removed` lists.
    pub(super) removed: usize,
}

impl Caps {
    pub(super) const DESIGN: Caps = Caps {
        instruments: limits::INSTRUMENTS as i64,
        stored_drawings: limits::STORED_DRAWINGS,
        removed: REMOVED_MAX,
    };
}

/// A stored time, or the earliest one when it does not read.
pub(super) fn when(text: Option<&str>) -> DateTime<Utc> {
    text.and_then(parse_iso).unwrap_or(DateTime::<Utc>::MIN_UTC)
}

/// A map that keeps insertion order, as the web's dicts do (which upserts
/// a budget skips first depends on it). A key removed and added again goes
/// to the end, as in a Python dict.
pub(super) struct Ordered<V> {
    items: Vec<(Key, Option<V>)>,
    index: HashMap<Key, usize>,
}

impl<V> Ordered<V> {
    fn new() -> Self {
        Ordered {
            items: Vec::new(),
            index: HashMap::new(),
        }
    }

    pub(super) fn insert(&mut self, key: Key, value: V) {
        match self.index.get(&key) {
            Some(&i) => self.items[i].1 = Some(value),
            None => {
                self.index.insert(key.clone(), self.items.len());
                self.items.push((key, Some(value)));
            }
        }
    }

    pub(super) fn remove(&mut self, key: &Key) -> Option<V> {
        let i = self.index.remove(key)?;
        self.items[i].1.take()
    }

    pub(super) fn get(&self, key: &Key) -> Option<&V> {
        self.index.get(key).and_then(|&i| self.items[i].1.as_ref())
    }

    pub(super) fn contains(&self, key: &Key) -> bool {
        self.index.contains_key(key)
    }

    pub(super) fn iter(&self) -> impl Iterator<Item = (&Key, &V)> {
        self.items
            .iter()
            .filter_map(|(k, v)| v.as_ref().map(|v| (k, v)))
    }

    pub(super) fn keys(&self) -> Vec<Key> {
        self.iter().map(|(k, _)| k.clone()).collect()
    }

    pub(super) fn is_empty(&self) -> bool {
        self.index.is_empty()
    }
}

/// What a save did, part by part, for the browser's bookkeeping.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct SaveResult {
    pub(crate) store_id: Option<String>,
    pub(crate) revision: i64,
    pub(crate) saved_at: Option<String>,
    pub(crate) workspace: &'static str,
    pub(crate) preferences: &'static str,
    pub(crate) custom_ids: &'static str,
    pub(crate) taken: Vec<Key>,
    pub(crate) kept: Vec<Key>,
    pub(crate) skipped: Vec<Skip>,
    pub(crate) removed: Vec<Value>,
    pub(crate) removed_more: usize,
    pub(crate) removed_private: usize,
    pub(crate) removed_credentials: usize,
}

impl SaveResult {
    /// The reply's `data`. Keys sorted, as Flask's `jsonify` writes them
    /// (design review m3).
    pub(crate) fn to_json(&self, devices_reading: bool) -> Value {
        let keys = |list: &[Key]| -> Vec<Value> {
            list.iter().map(|(c, p, i)| json!([c, p, i])).collect()
        };
        json!({
            "store_id": self.store_id,
            "revision": self.revision,
            "saved_at": self.saved_at,
            "workspace": self.workspace,
            "preferences": self.preferences,
            "custom_ids": self.custom_ids,
            "taken": keys(&self.taken),
            "kept": keys(&self.kept),
            "skipped": self.skipped,
            "removed": self.removed,
            "removed_more": self.removed_more,
            "removed_private": self.removed_private,
            "removed_credentials": self.removed_credentials,
            "devices_reading": devices_reading,
        })
    }
}

/// The write a decided save makes.
struct Write {
    head: HeadWrite,
    expected: i64,
    upserts: Vec<EntryWrite>,
    deletes: Vec<Key>,
    delete_contexts: Vec<String>,
}

struct Plan {
    result: SaveResult,
    write: Option<Write>,
    /// (revision, contexts_seen text): a save that stored nothing notes
    /// when its contexts were on screen, keeping the revision.
    touch: Option<(i64, String)>,
}

/// Merge one save into the store, on `conn` (a pooled connection the
/// caller holds on the blocking pool). Errors: 409 when three
/// compare-and-sets in a row lost; 503 `unavailable` when the tables are
/// missing.
pub(crate) fn save(
    conn: &Connection,
    user: &str,
    request: &SaveRequest,
    openalgo: &str,
    now: DateTime<Utc>,
) -> Result<SaveResult, ChartSyncError> {
    save_within(conn, user, request, (openalgo, now), Caps::DESIGN)
}

/// [`save`] held to `caps`; `at` is the app version and the save's time.
pub(super) fn save_within(
    conn: &Connection,
    user: &str,
    request: &SaveRequest,
    at: (&str, DateTime<Utc>),
    caps: Caps,
) -> Result<SaveResult, ChartSyncError> {
    let (openalgo, now) = (at.0, to_second(at.1));
    for _ in 0..ATTEMPTS {
        let tx = crate::db::sqlite::write_transaction(conn)?;
        let plan = decide(&tx, user, request, (now, caps), openalgo)?;
        if let Some(w) = &plan.write {
            let written = store::write_save(
                &tx,
                user,
                w.expected,
                &w.head,
                &w.upserts,
                &w.deletes,
                &w.delete_contexts,
            )?;
            if !written {
                tx.rollback()?;
                continue;
            }
            tx.commit()?;
        } else {
            tx.rollback()?;
        }
        if let Some((revision, seen)) = &plan.touch {
            store::touch_context(conn, user, *revision, seen)?;
        }
        return Ok(plan.result);
    }
    Err(ChartSyncError::conflict())
}

fn decide(
    tx: &Connection,
    user: &str,
    request: &SaveRequest,
    (now, caps): (DateTime<Utc>, Caps),
    openalgo: &str,
) -> Result<Plan, ChartSyncError> {
    let mut d = Decision::open(tx, user, request, now)?;
    d.caps = caps;
    d.entries()?;
    d.context_deletes()?;
    d.mirror()?;
    if !d.changed() {
        return Ok(d.unchanged());
    }
    let pruned = d.prune()?;
    d.per_pane_budget()?;
    d.overall_budget()?;
    // The budgets may have skipped every upsert and evicted nothing: that
    // stores nothing and keeps the revision too.
    if !d.changed() {
        return Ok(d.unchanged());
    }
    Ok(d.plan(pruned, openalgo))
}

/// One save's decision, built step by step inside its transaction.
pub(super) struct Decision<'a> {
    pub(super) tx: &'a Connection,
    pub(super) user: &'a str,
    request: &'a SaveRequest,
    now: DateTime<Utc>,
    pub(super) caps: Caps,
    head: Option<Head>,
    workspace: &'static str,
    preferences: &'static str,
    custom_ids: &'static str,
    /// The context on screen after this save.
    context: Option<String>,
    context_changed: bool,
    /// The fingerprint to store: the body's, or the stored workspace's
    /// recomputed for a new context.
    workspace_sha: Option<String>,
    panes: Vec<PaneInstrument>,
    pub(super) body_keys: HashSet<Key>,
    pub(super) stored: HashMap<Key, EntryMeta>,
    pub(super) upserts: Ordered<EntryWrite>,
    pub(super) deletes: Ordered<EntryMeta>,
    pub(super) taken: Vec<Key>,
    kept: Vec<Key>,
    pub(super) skipped: Vec<Skip>,
    pub(super) removals: Vec<Value>,
    removed_contexts: Vec<String>,
    /// Contexts removed by this save, whose rows go with them.
    pub(super) gone: HashSet<String>,
    /// Each pane's current instrument in `grid` and the context on screen:
    /// never evicted.
    pub(super) protected: HashSet<Key>,
    seen: BTreeMap<String, String>,
    seen_now: BTreeSet<String>,
}

fn status_name(status: PartStatus) -> &'static str {
    match status {
        PartStatus::Present => "taken",
        PartStatus::TooLarge => "too_large",
        PartStatus::Invalid => "invalid",
        PartStatus::Absent => "absent",
    }
}

/// `taken`, `same`, `kept`, or why the part was not present.
fn part_status(
    status: PartStatus,
    body_sha: Option<&str>,
    stored_sha: Option<&str>,
    keep_stored: bool,
) -> &'static str {
    if status != PartStatus::Present {
        return status_name(status);
    }
    if body_sha == stored_sha {
        "same"
    } else if keep_stored && stored_sha.is_some() {
        "kept"
    } else {
        "taken"
    }
}

/// An entry removed besides the body's own nulls, for the reply.
pub(super) fn removed_entry(meta: &EntryMeta, reason: &str) -> Value {
    json!({"context": meta.context, "pane": meta.pane, "instrument": meta.instrument, "reason": reason})
}

fn removed_context(name: &str, reason: &str) -> Value {
    json!({"context": name, "reason": reason})
}

impl<'a> Decision<'a> {
    fn open(
        tx: &'a Connection,
        user: &'a str,
        request: &'a SaveRequest,
        now: DateTime<Utc>,
    ) -> Result<Self, ChartSyncError> {
        let head = store::read_head(tx, user)?;
        let stored_context = head.as_ref().and_then(|h| h.workspace_context.clone());
        let has_setup = head.as_ref().is_some_and(|h| h.workspace_sha.is_some());
        let onto_setup = request.mode == Mode::FirstRun && has_setup;
        if let (Some(h), Some(id)) = (&head, &request.store_id) {
            if *id != h.store_id || request.base_revision != Some(h.revision) {
                tracing::info!(
                    "Chart setup save from a browser that last saw another copy of the store"
                );
            }
        }
        let sha = |p: &Option<super::super::document::PartText>| p.as_ref().map(|t| t.sha.clone());
        let stored = |f: fn(&Head) -> &Option<String>| head.as_ref().and_then(|h| f(h).clone());
        let workspace = part_status(
            request.workspace_status,
            sha(&request.workspace).as_deref(),
            stored(|h| &h.workspace_sha).as_deref(),
            onto_setup,
        );
        let preferences = part_status(
            request.preferences_status,
            sha(&request.preferences).as_deref(),
            stored(|h| &h.preferences_sha).as_deref(),
            onto_setup,
        );
        let custom_ids = part_status(
            request.custom_ids_status,
            sha(&request.custom_ids).as_deref(),
            stored(|h| &h.custom_ids_sha).as_deref(),
            onto_setup,
        );
        let context = if onto_setup || request.workspace_context.is_none() {
            stored_context.clone()
        } else {
            request.workspace_context.clone()
        };
        let context_changed = context != stored_context;
        let workspace_sha = if workspace == "taken" {
            sha(&request.workspace)
        } else if context_changed && has_setup {
            // The fingerprint covers the context: recompute it over the
            // stored workspace, read only for this.
            recomputed_fingerprint(tx, user, context.as_deref())?
        } else {
            None
        };
        let panes = if workspace == "taken" {
            request.workspace_panes.clone()
        } else {
            head.as_ref()
                .map(|h| h.workspace_panes.clone())
                .unwrap_or_default()
        };
        let seen = head
            .as_ref()
            .map(|h| h.contexts_seen.clone())
            .unwrap_or_default();
        Ok(Decision {
            tx,
            user,
            request,
            now,
            caps: Caps::DESIGN,
            head,
            workspace,
            preferences,
            custom_ids,
            context,
            context_changed,
            workspace_sha,
            panes,
            body_keys: HashSet::new(),
            stored: HashMap::new(),
            upserts: Ordered::new(),
            deletes: Ordered::new(),
            taken: Vec::new(),
            kept: Vec::new(),
            skipped: request.skipped.clone(),
            removals: Vec::new(),
            removed_contexts: Vec::new(),
            gone: HashSet::new(),
            protected: HashSet::new(),
            seen,
            seen_now: BTreeSet::new(),
        })
    }

    fn stored_revision(&self) -> i64 {
        self.head.as_ref().map_or(0, |h| h.revision)
    }

    fn protected_contexts(&self) -> Vec<&str> {
        let mut names = vec!["grid"];
        if let Some(c) = self.context.as_deref().filter(|c| *c != "grid") {
            names.push(c);
        }
        names
    }

    /// Each entry of the body by its mode's rule.
    fn entries(&mut self) -> Result<(), ChartSyncError> {
        let request = self.request;
        self.body_keys = request.entries.iter().map(Entry::key).collect();
        self.body_keys.extend(request.skipped.iter().map(Skip::key));
        let keys: Vec<Key> = request.entries.iter().map(Entry::key).collect();
        self.stored = store::read_entry_meta_keys(self.tx, self.user, &keys)?
            .into_iter()
            .map(|m| (m.key(), m))
            .collect();
        let has_setup = self
            .head
            .as_ref()
            .is_some_and(|h| h.workspace_sha.is_some());
        let onto_setup = request.mode == Mode::FirstRun && has_setup;
        for entry in &request.entries {
            let key = entry.key();
            let old = self.stored.get(&key).cloned();
            let Some(text) = &entry.text else {
                if onto_setup && old.is_some() {
                    self.kept.push(key);
                } else if onto_setup {
                    self.taken.push(key);
                } else {
                    if let Some(old) = old {
                        self.deletes.insert(key.clone(), old);
                    }
                    self.taken.push(key);
                }
                continue;
            };
            if old
                .as_ref()
                .is_some_and(|o| Some(&o.sha256) == entry.sha256.as_ref())
            {
                self.taken.push(key);
                continue;
            }
            let acked = match (request.mode, entry.acked_at) {
                (Mode::FirstRun, Some(a)) => Some(a.min(self.now)),
                _ => None,
            };
            if let (true, Some(old)) = (onto_setup, &old) {
                if acked.is_none_or(|a| when(Some(&old.changed_at)) >= a) {
                    self.kept.push(key);
                    continue;
                }
            }
            self.upserts.insert(
                key.clone(),
                EntryWrite {
                    context: entry.context.clone(),
                    pane: entry.pane.clone(),
                    instrument: entry.instrument.clone(),
                    document: text.clone(),
                    sha256: entry.sha256.clone().unwrap_or_default(),
                    bytes: entry.bytes,
                    empty: entry.empty,
                    changed_at: iso(to_second(acked.unwrap_or(self.now))),
                },
            );
            self.taken.push(key);
        }
        self.seen_now = request.entries.iter().map(|e| e.context.clone()).collect();
        if let Some(c) = &self.context {
            self.seen_now.insert(c.clone());
        }
        Ok(())
    }

    /// The contexts the browser forgot, never `grid` or the one on screen,
    /// and only those the store knows.
    fn context_deletes(&mut self) -> Result<(), ChartSyncError> {
        let protected = self.protected_contexts();
        let candidates: Vec<String> = self
            .request
            .delete_contexts
            .iter()
            .filter(|c| !protected.contains(&c.as_str()))
            .cloned()
            .collect();
        let totals = store::context_totals(self.tx, self.user, &candidates)?;
        for name in candidates {
            if totals.contains_key(&name) || self.seen.contains_key(&name) {
                self.removals
                    .push(removed_context(&name, "deleted_context"));
                self.removed_contexts.push(name);
            }
        }
        Ok(())
    }

    /// A mirror save: in each pane it lists, the store keeps exactly what
    /// the browser holds.
    fn mirror(&mut self) -> Result<(), ChartSyncError> {
        if self.request.mode != Mode::Mirror {
            return Ok(());
        }
        for (name, panes) in &self.request.present {
            if self.removed_contexts.contains(name) {
                continue;
            }
            for (pane, listed) in panes {
                let wanted: HashSet<&String> = listed.iter().collect();
                let (contexts, panes) = ([name.clone()], [pane.clone()]);
                let q = MetaQuery {
                    contexts: Some(&contexts),
                    panes: Some(&panes),
                    ..Default::default()
                };
                for meta in store::read_entry_meta(self.tx, self.user, &q)? {
                    let key = meta.key();
                    if wanted.contains(&meta.instrument)
                        || self.body_keys.contains(&key)
                        || self.deletes.contains(&key)
                    {
                        continue;
                    }
                    self.removals.push(removed_entry(&meta, "mirror"));
                    self.deletes.insert(key, meta);
                }
            }
        }
        Ok(())
    }

    fn changed(&self) -> bool {
        [self.workspace, self.preferences, self.custom_ids].contains(&"taken")
            || self.context_changed
            || !self.upserts.is_empty()
            || !self.deletes.is_empty()
            || !self.removed_contexts.is_empty()
    }

    /// Store nothing and keep the revision; at most note the contexts seen.
    fn unchanged(self) -> Plan {
        let mut touch = None;
        if let Some(head) = &self.head {
            // From the head as read: pruning changes `seen` in place.
            let mut noted = head.contexts_seen.clone();
            let stale_before = self.now - Duration::days(TOUCH_EVERY_DAYS);
            let stale: Vec<&String> = self
                .seen_now
                .iter()
                .filter(|n| when(noted.get(*n).map(String::as_str)) < stale_before)
                .collect();
            if !stale.is_empty() {
                for name in stale {
                    noted.insert(name.clone(), iso(self.now));
                }
                let capped = capped_seen(&noted, self.context.as_deref());
                touch = Some((head.revision, canonical(&capped)));
            }
        }
        let result = SaveResult {
            store_id: self.head.as_ref().map(|h| h.store_id.clone()),
            revision: self.stored_revision(),
            saved_at: self.head.as_ref().and_then(|h| h.saved_at.clone()),
            workspace: self.workspace,
            preferences: self.preferences,
            custom_ids: self.custom_ids,
            taken: self.taken,
            kept: self.kept,
            skipped: self.skipped,
            removed: Vec::new(),
            removed_more: 0,
            removed_private: self.request.removed_private,
            removed_credentials: self.request.removed_credentials,
        };
        Plan {
            result,
            write: None,
            touch,
        }
    }

    /// Contexts not seen for 90 days, contexts past sixteen, and documents
    /// empty for 30 days, alongside a change. `grid` and the context on
    /// screen are never pruned or dropped. Returns the pruned contexts to
    /// store.
    fn prune(&mut self) -> Result<BTreeMap<String, String>, ChartSyncError> {
        let now_text = iso(self.now);
        let retained = self.now - Duration::days(PRUNED_RETENTION_DAYS);
        let mut pruned: BTreeMap<String, String> = self
            .head
            .as_ref()
            .map(|h| h.contexts_pruned.clone())
            .unwrap_or_default()
            .into_iter()
            .filter(|(_, at)| when(Some(at)) >= retained)
            .collect();
        let protected: Vec<String> = self
            .protected_contexts()
            .into_iter()
            .map(String::from)
            .collect();
        let cutoff = self.now - Duration::days(CONTEXT_RETENTION_DAYS);
        let old: Vec<String> = self
            .seen
            .iter()
            .filter(|(name, at)| {
                !protected.contains(name)
                    && !self.seen_now.contains(*name)
                    && !self.removed_contexts.contains(name)
                    && when(Some(at)) < cutoff
            })
            .map(|(name, _)| name.clone())
            .collect();
        for name in old {
            pruned.insert(name.clone(), now_text.clone());
            self.removals.push(removed_context(&name, "pruned_context"));
            self.removed_contexts.push(name);
        }
        for name in &self.seen_now {
            self.seen.insert(name.clone(), now_text.clone());
        }
        for name in &self.removed_contexts {
            self.seen.remove(name);
        }
        self.drop_past_sixteen(&protected, &mut pruned);
        self.gone = self.removed_contexts.iter().cloned().collect();
        self.prune_empty()?;
        self.protected = self.protected_keys(&protected);
        Ok(pruned)
    }

    /// Past sixteen contexts, the one seen least recently goes, and what
    /// this save was adding to it is skipped `over_budget`.
    fn drop_past_sixteen(&mut self, protected: &[String], pruned: &mut BTreeMap<String, String>) {
        while self.seen.len() > limits::CONTEXTS {
            let droppable = self
                .seen
                .iter()
                .filter(|(name, _)| !protected.contains(name))
                .min_by(|a, b| (when(Some(a.1)), a.0).cmp(&(when(Some(b.1)), b.0)))
                .map(|(name, _)| name.clone());
            let Some(name) = droppable else { break };
            self.seen.remove(&name);
            pruned.insert(name.clone(), iso(self.now));
            self.removals
                .push(removed_context(&name, "dropped_context"));
            for key in self.upserts.keys().into_iter().filter(|k| k.0 == name) {
                self.skip(&key, "over_budget");
            }
            self.removed_contexts.push(name);
        }
    }

    /// Documents empty for 30 days, at most a batch per save.
    fn prune_empty(&mut self) -> Result<(), ChartSyncError> {
        let q = MetaQuery {
            empty_only: true,
            changed_before: Some(iso(self.now - Duration::days(EMPTY_RETENTION_DAYS))),
            oldest_first: true,
            limit: Some(PRUNE_BATCH),
            ..Default::default()
        };
        for meta in store::read_entry_meta(self.tx, self.user, &q)? {
            let key = meta.key();
            if self.body_keys.contains(&key)
                || self.deletes.contains(&key)
                || self.gone.contains(&meta.context)
            {
                continue;
            }
            self.removals.push(removed_entry(&meta, "pruned_empty"));
            self.deletes.insert(key, meta);
        }
        Ok(())
    }

    fn protected_keys(&self, contexts: &[String]) -> HashSet<Key> {
        let mut keys = HashSet::new();
        for pane in &self.panes {
            if let (Some(id), Some(instrument)) = (&pane.id, &pane.instrument) {
                for name in contexts {
                    keys.insert((name.clone(), id.clone(), instrument.clone()));
                }
            }
        }
        keys
    }

    /// An upsert the budgets cannot fit, reported `over_budget`.
    pub(super) fn skip(&mut self, key: &Key, reason: &'static str) {
        self.upserts.remove(key);
        if let Some(i) = self.taken.iter().position(|k| k == key) {
            self.taken.remove(i);
        }
        self.skipped.push(Skip::new(key, reason));
    }

    /// The write, and what the reply says it did.
    fn plan(self, pruned: BTreeMap<String, String>, openalgo: &str) -> Plan {
        let r = self.request;
        let taken = |status: &str| status == "taken";
        let head = HeadWrite {
            saved_at: iso(self.now),
            contexts_seen: canonical(&capped_seen(&self.seen, self.context.as_deref())),
            contexts_pruned: canonical(&capped_pruned(&pruned)),
            writer_id: Some(r.writer.clone()),
            writer_library: Some(r.library.clone()),
            writer_openalgo: Some(openalgo.chars().take(16).collect::<String>())
                .filter(|v| !v.is_empty()),
            store_id: self.head.is_none().then(store::new_store_id),
            workspace: r
                .workspace
                .clone()
                .filter(|_| taken(self.workspace))
                .map(|ws| (ws, canonical(&r.workspace_panes))),
            workspace_sha: self
                .workspace_sha
                .clone()
                .filter(|_| !taken(self.workspace)),
            workspace_context: self
                .context
                .clone()
                .filter(|_| self.context_changed || taken(self.workspace)),
            preferences: r.preferences.clone().filter(|_| taken(self.preferences)),
            custom_ids: r.custom_ids.clone().filter(|_| taken(self.custom_ids)),
        };
        let removed_more = self.removals.len().saturating_sub(self.caps.removed);
        let mut removed = self.removals;
        removed.truncate(self.caps.removed);
        let mut delete_contexts: Vec<String> = Vec::new();
        for c in &self.removed_contexts {
            if !delete_contexts.contains(c) {
                delete_contexts.push(c.clone());
            }
        }
        let result = SaveResult {
            store_id: self
                .head
                .as_ref()
                .map(|h| h.store_id.clone())
                .or_else(|| head.store_id.clone()),
            revision: self.head.as_ref().map_or(0, |h| h.revision) + 1,
            saved_at: Some(iso(self.now)),
            workspace: self.workspace,
            preferences: self.preferences,
            custom_ids: self.custom_ids,
            taken: self.taken,
            kept: self.kept,
            skipped: self.skipped,
            removed,
            removed_more,
            removed_private: r.removed_private,
            removed_credentials: r.removed_credentials,
        };
        let gone = self.gone;
        let write = Write {
            expected: self.head.as_ref().map_or(0, |h| h.revision),
            upserts: self.upserts.iter().map(|(_, w)| w.clone()).collect(),
            deletes: self
                .deletes
                .keys()
                .into_iter()
                .filter(|k| !gone.contains(&k.0))
                .collect(),
            delete_contexts,
            head,
        };
        Plan {
            result,
            write: Some(write),
            touch: None,
        }
    }
}

/// The stored workspace's fingerprint under another context.
fn recomputed_fingerprint(
    tx: &Connection,
    user: &str,
    context: Option<&str>,
) -> Result<Option<String>, ChartSyncError> {
    let texts = store::read_head_texts(tx, user)?;
    let Some(text) = texts.and_then(|t| t.workspace) else {
        return Ok(None);
    };
    let workspace = parse_stored(&text).map_err(|_| {
        ChartSyncError::Failed(crate::error::AppError::Internal(
            "a stored chart workspace does not read".into(),
        ))
    })?;
    Ok(Some(workspace_fingerprint(context, &workspace)))
}

/// At most the context limit, keeping `grid`, the one on screen, then the
/// newest.
fn capped_seen(
    seen: &BTreeMap<String, String>,
    on_screen: Option<&str>,
) -> BTreeMap<String, String> {
    if seen.len() <= limits::CONTEXTS {
        return seen.clone();
    }
    let kept: Vec<&String> = seen
        .keys()
        .filter(|n| n.as_str() == "grid" || Some(n.as_str()) == on_screen)
        .collect();
    let mut newest: Vec<&String> = seen.keys().filter(|n| !kept.contains(n)).collect();
    newest.sort_by_key(|n| std::cmp::Reverse(when(seen.get(*n).map(String::as_str))));
    let room = limits::CONTEXTS.saturating_sub(kept.len());
    kept.into_iter()
        .chain(newest.into_iter().take(room))
        .map(|n| (n.clone(), seen[n].clone()))
        .collect()
}

/// The newest 64 pruned contexts (by their stored text, as the web sorts).
fn capped_pruned(pruned: &BTreeMap<String, String>) -> BTreeMap<String, String> {
    let mut newest: Vec<(&String, &String)> = pruned.iter().collect();
    newest.sort_by(|a, b| b.1.cmp(a.1));
    newest
        .into_iter()
        .take(PRUNED_MAX)
        .map(|(n, at)| (n.clone(), at.clone()))
        .collect()
}
