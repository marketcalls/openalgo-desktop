//! The drawings budgets of one save, decided inside its transaction (web
//! `chart_sync_service._Budget`): at most 2,000 non-empty documents per
//! (context, pane) and 8 MiB of non-empty documents per account, counted
//! with `SUM(bytes)`. The oldest go first, never an entry of this body and
//! never the current instrument of a pane on screen; what still does not
//! fit is skipped `over_budget`. A drawings budget never refuses a
//! workspace.

use super::super::store::{self, EntryMeta, MetaQuery};
use super::super::{ChartSyncError, Key};
use super::save::{removed_entry, Decision};

/// Eviction candidates read per page.
const EVICT_PAGE: i64 = 500;

/// How a budget measures a document: one per document, or its bytes.
type Measure = fn(&EntryMeta) -> i64;

impl Decision<'_> {
    /// The bytes an upsert replaces: none when the old row was empty or
    /// leaves with its context.
    fn old_bytes(&self, key: &Key) -> i64 {
        match self.stored.get(key) {
            Some(old) if !old.empty && !self.gone.contains(&key.0) => old.bytes,
            _ => 0,
        }
    }

    fn growth(&self, key: &Key) -> i64 {
        let new = self
            .upserts
            .get(key)
            .map_or(0, |e| if e.empty { 0 } else { e.bytes });
        new - self.old_bytes(key)
    }

    /// Whether an upsert adds a non-empty document where there was none.
    fn adds_one(&self, key: &Key) -> bool {
        self.upserts.get(key).is_some_and(|e| !e.empty) && self.old_bytes(key) == 0
    }

    fn evictable(&self, meta: &EntryMeta) -> bool {
        let key = meta.key();
        !self.body_keys.contains(&key)
            && !self.protected.contains(&key)
            && !self.deletes.contains(&key)
            && !self.gone.contains(&meta.context)
    }

    /// The oldest evictable documents, until `need` is covered or none are left.
    fn candidates(
        &self,
        need: i64,
        measure: Measure,
        scope: Option<(&[String], &[String])>,
    ) -> Result<Vec<EntryMeta>, ChartSyncError> {
        let mut found = Vec::new();
        let mut covered = 0;
        let mut offset = 0;
        while covered < need {
            let q = MetaQuery {
                contexts: scope.map(|s| s.0),
                panes: scope.map(|s| s.1),
                non_empty_only: true,
                oldest_first: true,
                limit: Some(EVICT_PAGE),
                offset,
                ..Default::default()
            };
            let page = store::read_entry_meta(self.tx, self.user, &q)?;
            if page.is_empty() {
                break;
            }
            offset += page.len() as i64;
            for meta in page {
                if self.evictable(&meta) {
                    covered += measure(&meta);
                    found.push(meta);
                    if covered >= need {
                        break;
                    }
                }
            }
        }
        Ok(found)
    }

    /// Skip the body's additions that cannot fit (the last added first),
    /// then evict what is still needed. Evictions are never spent on an
    /// entry that cannot fit anyway.
    fn settle(
        &mut self,
        mut excess: i64,
        candidates: Vec<EntryMeta>,
        measure: Measure,
        growth: impl Fn(&Self, &Key) -> i64,
        keys: &[Key],
    ) {
        let available: i64 = candidates.iter().map(measure).sum();
        for key in keys.iter().rev() {
            if excess <= available {
                break;
            }
            excess -= growth(self, key);
            self.skip(key, "over_budget");
        }
        for meta in candidates {
            if excess <= 0 {
                break;
            }
            excess -= measure(&meta);
            self.removals.push(removed_entry(&meta, "evicted"));
            self.deletes.insert(meta.key(), meta);
        }
    }

    /// At most 2,000 non-empty documents in one (context, pane).
    pub(super) fn per_pane_budget(&mut self) -> Result<(), ChartSyncError> {
        let mut panes: Vec<((String, String), Vec<Key>)> = Vec::new();
        for key in self.upserts.keys() {
            if !self.adds_one(&key) {
                continue;
            }
            let pane = (key.0.clone(), key.1.clone());
            match panes.iter_mut().find(|(p, _)| *p == pane) {
                Some((_, added)) => added.push(key),
                None => panes.push((pane, vec![key])),
            }
        }
        for ((context, pane), added) in panes {
            let mut count = if self.gone.contains(&context) {
                0
            } else {
                store::count_non_empty(self.tx, self.user, &context, &pane)?
            };
            let here = |k: &Key| k.0 == context && k.1 == pane;
            count -= self
                .deletes
                .iter()
                .filter(|(k, old)| here(k) && !old.empty)
                .count() as i64;
            count -= self
                .upserts
                .iter()
                .filter(|(k, e)| here(k) && e.empty && self.old_bytes(k) > 0)
                .count() as i64;
            let excess = count + added.len() as i64 - self.caps.instruments;
            if excess <= 0 {
                continue;
            }
            let scope = ([context.clone()], [pane.clone()]);
            let candidates = self.candidates(excess, |_| 1, Some((&scope.0, &scope.1)))?;
            self.settle(excess, candidates, |_| 1, |_, _| 1, &added);
        }
        Ok(())
    }

    /// At most 8 MiB of non-empty documents per account.
    pub(super) fn overall_budget(&mut self) -> Result<(), ChartSyncError> {
        let mut total = store::non_empty_bytes(self.tx, self.user)?;
        if !self.gone.is_empty() {
            let mut gone: Vec<String> = self.gone.iter().cloned().collect();
            gone.sort();
            let totals = store::context_totals(self.tx, self.user, &gone)?;
            total -= totals.values().map(|(_, bytes)| bytes).sum::<i64>();
        }
        total -= self
            .deletes
            .iter()
            .filter(|(k, old)| !self.gone.contains(&k.0) && !old.empty)
            .map(|(_, old)| old.bytes)
            .sum::<i64>();
        let keys = self.upserts.keys();
        total += keys.iter().map(|k| self.growth(k)).sum::<i64>();
        let excess = total - self.caps.stored_drawings;
        if excess <= 0 {
            return Ok(());
        }
        let growing: Vec<Key> = keys.into_iter().filter(|k| self.growth(k) > 0).collect();
        let candidates = self.candidates(excess, |m| m.bytes, None)?;
        self.settle(excess, candidates, |m| m.bytes, Self::growth, &growing);
        Ok(())
    }
}
