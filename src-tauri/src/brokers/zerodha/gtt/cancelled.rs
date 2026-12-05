//! GTTs cancelled through OpenAlgo, for the GTT history book (web
//! `gtt_api._CANCELLED`, marketcalls/openalgo#2511).
//!
//! Kite keeps a cancelled GTT (status `deleted`, readable by id) but leaves
//! it out of `GET /gtt/triggers`, so without this the history book
//! (`"status": "all"`) could never show a cancel. Each cancel reads the GTT
//! back once and keeps Kite's trigger for 18 hours (512 at most), as the
//! web does; the book adds every kept GTT Kite's list leaves out.
//!
//! A cache under the app's rules (`crate::cache::TtlCache`,
//! `docs/port/no-keychain.md`): it holds the trader's GTTs, so it is
//! cleared by `on_logout` (a logout, a broker switch, the daily boundary),
//! where the web keeps it until it restarts; the generation is read before
//! the cancel, so a cancel answering after a logout keeps nothing. After a
//! restart or a logout, a repeated cancel of the same GTT (which Kite
//! refuses) records it again.

use super::{KiteGtt, ZerodhaBroker};
use crate::brokers::types::AuthToken;
use crate::brokers::zerodha::{Body, Category};
use crate::cache::TtlCache;
use reqwest::Method;
use std::collections::HashSet;
use std::time::{Duration, Instant};

/// GTTs kept at once (web `maxsize=512`).
const KEPT: usize = 512;

/// How long a cancelled GTT stays in the history book (web `ttl=18 * 3600`).
const KEPT_FOR: Duration = Duration::from_secs(18 * 60 * 60);

/// Trigger id -> Kite's trigger as read back after its cancel.
pub(crate) struct CancelledGtts(TtlCache<String, KiteGtt>);

impl Default for CancelledGtts {
    fn default() -> Self {
        Self(TtlCache::new(KEPT, KEPT_FOR))
    }
}

impl CancelledGtts {
    /// Read before the cancel is sent (`TtlCache::fill`).
    pub(crate) fn generation(&self) -> u64 {
        self.0.generation()
    }

    pub(crate) fn clear(&self) {
        self.0.clear();
    }

    /// `rows` (Kite's GTT list) with every kept GTT the list leaves out,
    /// in the order they were cancelled (web `get_gtt_book`).
    pub(crate) fn add_unlisted(&self, rows: &mut Vec<KiteGtt>) {
        let listed: HashSet<String> = rows.iter().map(|g| g.id.clone()).collect();
        rows.extend(
            self.0
                .live_entries(Instant::now())
                .into_iter()
                .filter(|(id, _)| !listed.contains(id))
                .map(|(_, g)| g),
        );
    }
}

/// Keep a cancelled GTT for the book (web `_remember_cancelled`). `accepted`:
/// Kite has just accepted the cancel, so the GTT is kept even when it cannot
/// be read back (a bare row with its id and Kite's `deleted`); otherwise it
/// is kept only when Kite says it is cancelled (a cancel refused because the
/// GTT already was: a retry, or one sent before a restart).
pub(super) async fn remember(
    b: &ZerodhaBroker,
    auth: &AuthToken,
    trigger_id: &str,
    accepted: bool,
    generation: u64,
) {
    if trigger_id.is_empty() {
        return;
    }
    let read = read_back(b, auth, trigger_id).await;
    let cancelled = read.as_ref().is_some_and(|g| {
        let status = g.status.to_ascii_lowercase();
        status == "deleted" || status == "cancelled"
    });
    let kept = match read {
        Some(g) if cancelled => g,
        _ if accepted => KiteGtt {
            id: trigger_id.to_string(),
            status: "deleted".into(),
            ..KiteGtt::default()
        },
        _ => return,
    };
    b.cancelled_gtts
        .0
        .fill(trigger_id.to_string(), kept, generation, Instant::now());
}

/// Kite's trigger by id (it still answers for a cancelled one), or `None`
/// (web `_fetch_trigger`).
async fn read_back(b: &ZerodhaBroker, auth: &AuthToken, trigger_id: &str) -> Option<KiteGtt> {
    let path = format!("/gtt/triggers/{}", urlencoding::encode(trigger_id));
    match b
        .call::<KiteGtt>(Method::GET, &path, auth, Body::None, Category::Other)
        .await
    {
        Ok(g) => Some(g),
        Err(e) => {
            tracing::info!(
                "Zerodha GTT {} could not be read back after its cancel ({})",
                trigger_id,
                e.code()
            );
            None
        }
    }
}
