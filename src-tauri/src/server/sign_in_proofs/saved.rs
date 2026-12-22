//! The proofs a restart keeps (pre-release review 2026-12-22, H2). In
//! memory only, a restart forgot them, and strangers who kept the account's
//! remote budget spent then kept the owner's own browser and address out
//! for as long as they went on, with the vault, the API and the bots locked
//! behind that sign-in.
//!
//! Kept in `openalgo.db` (`db::sqlite::sign_in_proofs`), whose files are the
//! owner's alone: digests, until when each proof holds, and the login it
//! was made under, a digest of the stored password hash. That is the
//! account generation on disk: every way of replacing the login stores a
//! new hash (its salt is random), so a proof of the old one counts for
//! nothing at the next start even when nothing had the time to delete it,
//! and an older copy of the database put back never makes a proof of
//! another login count.

use super::{prune, Holder, Proof, SignInProofs, PROVEN_FOR};
use crate::db::sqlite::sign_in_proofs::{self as table, Kind, Row};
use crate::error::Result;
use crate::state::AppState;
use chrono::{DateTime, Utc};
use std::time::Instant;

/// Write the proofs that hold under `generation`, off the async runtime. A
/// failure is logged: the proofs hold until the next restart, and the
/// sign-in that made them stands.
pub async fn save(ctx: &std::sync::Arc<AppState>, generation: u64) {
    let saved = ctx.blocking(move |c| write(c, generation)).await;
    if let Err(e) = saved {
        tracing::warn!(
            "This browser may count as a new one after a restart: its sign-in could not be recorded ({})",
            e
        );
    }
}

/// [`save`]'s write: every proof that holds now, in place of what was kept.
/// Under the lock every change of the login holds and only while
/// `generation` is still the account's, so a write that comes after a
/// password change never records the old login's proofs under the new one.
fn write(ctx: &AppState, generation: u64) -> Result<()> {
    ctx.security
        .while_generation(generation, || {
            let conn = ctx.sqlite.conn()?;
            let rows = ctx
                .limiter
                .backoff
                .proofs
                .rows(generation, ctx.limiter.now());
            table::replace(&conn, &rows)
        })
        .unwrap_or(Ok(()))
}

/// Read back, at start, the proofs of the login there is now; the rest
/// (another login's, expired ones) are deleted. A failure is logged and
/// leaves every source unproven, as on a new install.
pub fn restore(ctx: &AppState) {
    let at = ctx.now();
    let rows = ctx
        .sqlite
        .conn()
        .and_then(|conn| table::load(&conn, at.timestamp()));
    match rows {
        Ok(rows) => ctx.limiter.backoff.proofs.restore(
            &rows,
            ctx.security.account_generation(),
            ctx.limiter.now(),
            at,
        ),
        Err(e) => tracing::warn!("Known browsers and addresses could not be read: {}", e),
    }
}

impl SignInProofs {
    /// The proofs that hold under `generation` at `now`, as they are kept.
    fn rows(&self, generation: u64, now: Instant) -> Vec<Row> {
        let of = |kind, table: &std::collections::HashMap<Holder, Proof>| {
            table
                .iter()
                .filter(|(_, p)| p.holds(generation, now))
                .map(|(h, p)| Row {
                    kind,
                    digest: hex::encode(h.0),
                    until: p.until_at.timestamp(),
                })
                .collect::<Vec<_>>()
        };
        let mut rows = of(Kind::Address, &self.addresses.lock());
        rows.extend(of(Kind::Browser, &self.browsers.lock()));
        rows
    }

    /// Take `rows` back under `generation`. None holds longer than a new
    /// proof would, whatever the clock said when it was kept.
    fn restore(&self, rows: &[Row], generation: u64, now: Instant, at: DateTime<Utc>) {
        for row in rows {
            let Some(digest) = hex::decode(&row.digest)
                .ok()
                .and_then(|d| <[u8; 32]>::try_from(d).ok())
            else {
                continue;
            };
            let Some(until_at) = DateTime::from_timestamp(row.until, 0) else {
                continue;
            };
            let left = (until_at - at).to_std().unwrap_or_default().min(PROVEN_FOR);
            let mut table = match row.kind {
                Kind::Address => self.addresses.lock(),
                Kind::Browser => self.browsers.lock(),
            };
            table.insert(
                Holder(digest),
                Proof {
                    until: now + left,
                    until_at: at + left,
                    generation,
                },
            );
            prune(&mut table, generation, now);
        }
    }
}
