//! Pending broker OAuth flows.
//!
//! The server generates a random `state` when the trader starts a broker
//! login, stores only its SHA-256 with the broker and an expiry, and the
//! callback consumes it exactly once. The table never holds more than a
//! handful of rows: expired ones are purged on every insert and the count is
//! capped.

use crate::error::Result;
use chrono::{DateTime, Duration, Utc};
use rusqlite::{params, Connection, OptionalExtension};
use sha2::{Digest, Sha256};

pub const MAX_PENDING: i64 = 16;

/// How long a sign-in can be completed by a redirect that does not carry
/// `state`: much shorter than the general expiry, since the browser
/// session is then the only link between the start and the callback.
pub const STATELESS_WINDOW_SECONDS: i64 = 180;

pub fn hash_state(state: &str) -> String {
    hex::encode(Sha256::digest(state.as_bytes()))
}

/// A pending sign-in, consumed by its callback.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pending {
    /// The callback address the authorize URL was built with.
    pub redirect_uri: Option<String>,
    /// Hash of the broker-issued login id recorded at the start (Dhan's
    /// `consentAppId`); a callback that repeats an id must match it.
    pub binding_hash: Option<String>,
}

impl Pending {
    /// A pending sign-in with only a redirect address.
    pub fn with_redirect(redirect_uri: Option<String>) -> Self {
        Self {
            redirect_uri,
            binding_hash: None,
        }
    }

    /// Whether `id` (from the callback) is the login id recorded at the
    /// start. True when nothing was recorded.
    pub fn binding_matches(&self, id: &str) -> bool {
        self.binding_hash
            .as_deref()
            .is_none_or(|h| h == hash_state(id))
    }
}

/// A browser sign-in that has started and waits for its callback.
#[derive(Debug, Clone, Copy)]
pub struct PendingSignIn<'a> {
    /// The OAuth `state` sent with it (stored hashed).
    pub state: &'a str,
    pub broker: &'a str,
    pub redirect_uri: Option<&'a str>,
    /// The browser session that started it (stored hashed).
    pub session_id: Option<&'a str>,
    /// The broker's own binding value, when it has one (stored hashed).
    pub binding: Option<&'a str>,
}

/// Record a sign-in in progress, valid for `ttl` from `now`.
pub fn insert(
    conn: &Connection,
    pending: PendingSignIn<'_>,
    now: DateTime<Utc>,
    ttl: Duration,
) -> Result<()> {
    let PendingSignIn {
        state,
        broker,
        redirect_uri,
        session_id,
        binding,
    } = pending;
    conn.execute(
        "DELETE FROM pending_oauth WHERE expires_at <= ?1",
        [now.to_rfc3339()],
    )?;
    conn.execute(
        "INSERT INTO pending_oauth (state_hash, broker, created_at, expires_at, redirect_uri, session_hash, binding_hash) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
        params![
            hash_state(state),
            broker,
            now.to_rfc3339(),
            (now + ttl).to_rfc3339(),
            redirect_uri,
            session_id.map(hash_state),
            binding.map(hash_state)
        ],
    )?;
    conn.execute(
        "DELETE FROM pending_oauth WHERE state_hash NOT IN
            (SELECT state_hash FROM pending_oauth ORDER BY created_at DESC LIMIT ?1)",
        [MAX_PENDING],
    )?;
    Ok(())
}

/// Consume `state` for `broker`: the pending sign-in only for a matching,
/// unexpired, unused state. The row is deleted whether or not it was still
/// valid.
pub fn consume(
    conn: &Connection,
    state: &str,
    broker: &str,
    now: DateTime<Utc>,
) -> Result<Option<Pending>> {
    let h = hash_state(state);
    take(conn, "state_hash = ?1", &h, broker, now)
}

/// Consume `state` for `broker` only if the browser session `session_id`
/// started it (an address the signed-in trader pasted). The row is
/// deleted either way.
pub fn consume_for_session(
    conn: &Connection,
    state: &str,
    broker: &str,
    session_id: &str,
    now: DateTime<Utc>,
) -> Result<Option<Pending>> {
    let h = hash_state(state);
    let owner: Option<Option<String>> = conn
        .query_row(
            "SELECT session_hash FROM pending_oauth WHERE state_hash = ?1",
            [&h],
            |r| r.get(0),
        )
        .optional()?;
    let p = take(conn, "state_hash = ?1", &h, broker, now)?;
    let mine = owner.flatten().is_some_and(|o| o == hash_state(session_id));
    Ok(p.filter(|_| mine))
}

/// Consume the newest pending sign-in for `broker` started from the
/// browser session `session_id`: a redirect that does not return `state`
/// (Dhan, the Noren pages; `window` is then three minutes) or an address
/// the trader pasted without one. Only the most recent sign-in of that
/// broker and browser session matches, only within `window` of its start
/// and before its expiry, and only once: every pending row of that broker
/// and session is removed whether or not one matched.
pub fn consume_latest(
    conn: &Connection,
    broker: &str,
    session_id: &str,
    now: DateTime<Utc>,
    window: Duration,
) -> Result<Option<Pending>> {
    let sh = hash_state(session_id);
    // One statement removes and returns the rows, so two callbacks arriving
    // together cannot both read the same sign-in (security review S-11).
    let rows: Vec<(String, String, Option<String>, Option<String>)> = {
        let mut st = conn.prepare(
            "DELETE FROM pending_oauth WHERE broker = ?1 AND session_hash = ?2
             RETURNING created_at, expires_at, redirect_uri, binding_hash",
        )?;
        let v = st
            .query_map(params![broker, sh], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        v
    };
    let Some((created, expires, redirect_uri, binding_hash)) =
        rows.into_iter().max_by(|a, b| a.0.cmp(&b.0))
    else {
        return Ok(None);
    };
    let at = |t: &str| DateTime::parse_from_rfc3339(t).map(|d| d.with_timezone(&Utc));
    let fresh = match (at(&created), at(&expires)) {
        (Ok(c), Ok(e)) => e > now && c <= now && now - c <= window,
        _ => false,
    };
    Ok(fresh.then_some(Pending {
        redirect_uri,
        binding_hash,
    }))
}

fn take(
    conn: &Connection,
    filter: &str,
    key: &str,
    broker: &str,
    now: DateTime<Utc>,
) -> Result<Option<Pending>> {
    // Single use by construction: the row is removed and read in one
    // statement (security review S-11).
    let row: Option<(String, String, Option<String>, Option<String>)> = {
        let mut stmt = conn.prepare(&format!(
            "DELETE FROM pending_oauth WHERE {} \
             RETURNING broker, expires_at, redirect_uri, binding_hash",
            filter
        ))?;
        let mut rows = stmt.query([key])?;
        match rows.next()? {
            Some(r) => Some((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
            None => None,
        }
    };
    let Some((stored_broker, expires, redirect_uri, binding_hash)) = row else {
        return Ok(None);
    };
    let not_expired = DateTime::parse_from_rfc3339(&expires)
        .map(|e| e.with_timezone(&Utc) > now)
        .unwrap_or(false);
    Ok((not_expired && stored_broker == broker).then_some(Pending {
        redirect_uri,
        binding_hash,
    }))
}

/// Forget every broker sign-in in progress: a logout voids them, so a
/// broker's answer to one started before it cannot complete after it, even
/// once the trader signs in again (web login eval
/// `logout-voids-a-started-broker-login`). Returns how many were dropped.
pub fn clear(conn: &Connection) -> Result<usize> {
    Ok(conn.execute("DELETE FROM pending_oauth", [])?)
}

pub fn count(conn: &Connection) -> Result<i64> {
    Ok(conn.query_row("SELECT COUNT(*) FROM pending_oauth", [], |r| r.get(0))?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    /// A database as the previous build left it: the 040 table with a
    /// pending sign-in in flight, before migration 064.
    fn populated_old_db(now: DateTime<Utc>) -> Connection {
        let c = Connection::open_in_memory().unwrap();
        crate::db::sqlite::migrations::run_legacy_schema(&c).unwrap();
        c.execute_batch(
            "CREATE TABLE pending_oauth (
                state_hash TEXT PRIMARY KEY,
                broker TEXT NOT NULL,
                created_at TEXT NOT NULL,
                expires_at TEXT NOT NULL
            );",
        )
        .unwrap();
        c.execute(
            "INSERT INTO pending_oauth (state_hash, broker, created_at, expires_at) VALUES (?1, 'zerodha', ?2, ?3)",
            params![
                hash_state("old-state"),
                now.to_rfc3339(),
                (now + Duration::minutes(10)).to_rfc3339()
            ],
        )
        .unwrap();
        c
    }

    /// S-11: a sign-in state is single use even when callbacks carrying it
    /// arrive at the same moment on different pooled connections.
    #[test]
    fn a_state_is_single_use_under_concurrent_callbacks() {
        let dir = tempfile::tempdir().unwrap();
        let db = crate::db::sqlite::SqliteDb::new(&dir.path().join("t.db")).unwrap();
        let now = Utc::now();
        let threads = 4;
        for trial in 0..200 {
            let state = format!("s{}", trial);
            insert(
                &db.conn().unwrap(),
                PendingSignIn {
                    state: &state,
                    broker: "zerodha",
                    redirect_uri: None,
                    session_id: None,
                    binding: None,
                },
                now,
                Duration::minutes(10),
            )
            .unwrap();
            let barrier = std::sync::Barrier::new(threads);
            let wins = std::thread::scope(|s| {
                let handles: Vec<_> = (0..threads)
                    .map(|_| {
                        let conn = db.conn().unwrap();
                        let (barrier, state) = (&barrier, &state);
                        s.spawn(move || {
                            barrier.wait();
                            consume(&conn, state, "zerodha", now).unwrap().is_some()
                        })
                    })
                    .collect();
                handles
                    .into_iter()
                    .map(|h| h.join().unwrap())
                    .filter(|won| *won)
                    .count()
            });
            assert!(
                wins <= 1,
                "trial {}: {} callbacks took the same state",
                trial,
                wins
            );
        }
    }

    #[test]
    fn migration_keeps_a_pending_sign_in_and_records_redirects() {
        let now = Utc.with_ymd_and_hms(2026, 10, 3, 4, 0, 0).unwrap();
        let c = populated_old_db(now);
        crate::db::sqlite::migrations::run_migrations(&c).unwrap();
        // Idempotent.
        crate::db::sqlite::migrations::run_migrations(&c).unwrap();
        assert_eq!(count(&c).unwrap(), 1);
        // The in-flight sign-in still completes, with no recorded redirect.
        assert_eq!(
            consume(&c, "old-state", "zerodha", now).unwrap(),
            Some(Pending::with_redirect(None))
        );
        assert_eq!(consume(&c, "old-state", "zerodha", now).unwrap(), None);
        // New sign-ins carry their redirect address to the code exchange.
        insert(
            &c,
            PendingSignIn {
                state: "s1",
                broker: "upstox",
                redirect_uri: Some("http://127.0.0.1:5500/upstox/callback"),
                session_id: None,
                binding: None,
            },
            now,
            Duration::minutes(10),
        )
        .unwrap();
        assert_eq!(
            consume(&c, "s1", "upstox", now).unwrap(),
            Some(Pending::with_redirect(Some(
                "http://127.0.0.1:5500/upstox/callback".into()
            )))
        );
        // The master contract status table exists after the migrations.
        crate::db::sqlite::master_contract_status::update(&c, "upstox", "pending", "x", None, now)
            .unwrap();
    }

    #[test]
    fn state_less_callbacks_take_only_the_newest_fresh_sign_in_once() {
        let now = Utc.with_ymd_and_hms(2026, 10, 3, 4, 0, 0).unwrap();
        let c = populated_old_db(now);
        crate::db::sqlite::migrations::run_migrations(&c).unwrap();
        let w = Duration::seconds(STATELESS_WINDOW_SECONDS);
        assert_eq!(consume_latest(&c, "dhan", "sess", now, w).unwrap(), None);
        let ttl = Duration::minutes(10);
        let sec = Duration::seconds;
        insert(
            &c,
            PendingSignIn {
                state: "d1",
                broker: "dhan",
                redirect_uri: Some("r1"),
                session_id: Some("sess"),
                binding: None,
            },
            now,
            ttl,
        )
        .unwrap();
        insert(
            &c,
            PendingSignIn {
                state: "d2",
                broker: "dhan",
                redirect_uri: Some("r2"),
                session_id: Some("sess"),
                binding: Some("cid"),
            },
            now + sec(1),
            ttl,
        )
        .unwrap();
        insert(
            &c,
            PendingSignIn {
                state: "d3",
                broker: "dhan",
                redirect_uri: Some("r3"),
                session_id: Some("other"),
                binding: None,
            },
            now + sec(1),
            ttl,
        )
        .unwrap();
        let p = consume_latest(&c, "dhan", "sess", now + sec(2), w)
            .unwrap()
            .unwrap();
        assert_eq!(p.redirect_uri.as_deref(), Some("r2"));
        assert!(p.binding_matches("cid") && !p.binding_matches("someone-else"));
        // The older sign-in of the same session went with it.
        assert_eq!(
            consume_latest(&c, "dhan", "sess", now + sec(2), w).unwrap(),
            None
        );
        // Another broker's or another session's row is never taken.
        assert_eq!(consume_latest(&c, "fyers", "other", now, w).unwrap(), None);
        // The other session's row is past the three-minute window.
        let late = now + sec(STATELESS_WINDOW_SECONDS + 2);
        assert_eq!(consume_latest(&c, "dhan", "other", late, w).unwrap(), None);
        // ... and it was used up by that attempt.
        assert_eq!(
            consume_latest(&c, "dhan", "other", now + sec(2), w).unwrap(),
            None
        );
        // A pasted address completes only the sign-in its own session started.
        insert(
            &c,
            PendingSignIn {
                state: "p1",
                broker: "dhan",
                redirect_uri: None,
                session_id: Some("sess"),
                binding: None,
            },
            now,
            ttl,
        )
        .unwrap();
        assert_eq!(
            consume_for_session(&c, "p1", "dhan", "other", now).unwrap(),
            None
        );
        assert_eq!(consume(&c, "p1", "dhan", now).unwrap(), None, "used up");
        insert(
            &c,
            PendingSignIn {
                state: "p2",
                broker: "dhan",
                redirect_uri: None,
                session_id: Some("sess"),
                binding: None,
            },
            now,
            ttl,
        )
        .unwrap();
        assert!(consume_for_session(&c, "p2", "dhan", "sess", now)
            .unwrap()
            .is_some());
        // A row with state still completes by state within the general expiry.
        insert(
            &c,
            PendingSignIn {
                state: "d4",
                broker: "dhan",
                redirect_uri: None,
                session_id: Some("sess"),
                binding: None,
            },
            now,
            ttl,
        )
        .unwrap();
        assert!(consume(&c, "d4", "dhan", now + Duration::minutes(5))
            .unwrap()
            .is_some());
    }
}
