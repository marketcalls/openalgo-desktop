//! The guard's session counters in `openalgo.db` (migration
//! `099_agent_safety`): each Agent session's order count, duplicate
//! registry and pending claims.
//!
//! D-003: the web keeps these in memory (`get_guard`'s TTL cache), so a
//! restart forgot how many orders a session had claimed and which it had
//! just sent. Here a session's book is one row, read, checked and written
//! back inside one `BEGIN IMMEDIATE` transaction: the write lock taken at
//! the start is the lock the check and the claim share, across every
//! connection, so two approvals racing cannot both pass the same cap or
//! the same duplicate window. An order's check reads the trader's other
//! chats in the same transaction ([`with_other_chats`]), so two chats racing
//! send the same order once (openalgo#2621).
//!
//! Same lifetime as the web's cache: a session's order count lasts six hours
//! from its first check (`_GUARD_TTL_SECONDS`), after which it starts again.
//! The orders it was just allowed stay, as the web keeps them apart from the
//! count: a chat still trading as its book turns six hours old would
//! otherwise be forgotten seconds after an order. A book nothing changed for
//! six hours is deleted, so the table stays bounded.

use super::risk::book::Book;
use crate::db::sqlite::write_transaction;
use crate::error::Result;
use chrono::{DateTime, Duration, Utc};
use rusqlite::{params, Connection, OptionalExtension};

/// How long a session's book lives (the web's `_GUARD_TTL_SECONDS`).
pub const SESSION_TTL: Duration = Duration::hours(6);

/// Migration `099_agent_safety`.
pub fn migrate(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS ag_risk_session (
            session_id TEXT PRIMARY KEY,
            book TEXT NOT NULL,
            created_at TEXT NOT NULL,
            updated_at TEXT NOT NULL
        );
        CREATE INDEX IF NOT EXISTS ix_ag_risk_session_created
            ON ag_risk_session (created_at);",
    )?;
    Ok(())
}

fn stamp(t: DateTime<Utc>) -> String {
    crate::agent::conversations::store::stamp(t)
}

/// Run `decide` on a session's book and keep what it changed, all in one
/// write transaction. The book a session had before is loaded first; past
/// [`SESSION_TTL`] its order count starts again.
pub fn with_book<T>(
    conn: &Connection,
    session_id: &str,
    now: DateTime<Utc>,
    decide: impl FnOnce(&mut Book) -> T,
) -> Result<T> {
    with_other_chats(conn, session_id, now, 0, decide)
}

/// [`with_book`], the book also carrying what the trader's other chats were
/// allowed in the last `window` seconds. A book of theirs that cannot be
/// read is an error, never "no such order".
pub fn with_other_chats<T>(
    conn: &Connection,
    session_id: &str,
    now: DateTime<Utc>,
    window: i64,
    decide: impl FnOnce(&mut Book) -> T,
) -> Result<T> {
    let tx = write_transaction(conn)?;
    let cutoff = stamp(now - SESSION_TTL);
    tx.execute(
        "DELETE FROM ag_risk_session WHERE created_at <= ?1 AND updated_at <= ?1",
        [&cutoff],
    )?;
    let stored: Option<(String, String)> = tx
        .query_row(
            "SELECT book, created_at FROM ag_risk_session WHERE session_id = ?1",
            [session_id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?;
    let (before, created_at) = match stored {
        Some((text, created)) if created > cutoff => (parse(&text, session_id), created),
        Some((text, _)) => {
            let mut earlier = parse(&text, session_id);
            earlier.orders_claimed = 0;
            (earlier, stamp(now))
        }
        None => (Book::default(), stamp(now)),
    };
    let mut book = before.clone();
    book.other_chats = other_chats(&tx, session_id, now, window)?;
    let out = decide(&mut book);
    book.other_chats.clear();
    if book != before {
        let text = serde_json::to_string(&book)?;
        tx.execute(
            "INSERT INTO ag_risk_session (session_id, book, created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT (session_id) DO UPDATE
             SET book = ?2, created_at = ?3, updated_at = ?4",
            params![session_id, text, created_at, stamp(now)],
        )?;
    }
    tx.commit()?;
    Ok(out)
}

/// The books of every other session changed in the last `window` seconds;
/// allowing an order changes its session's.
fn other_chats(
    conn: &Connection,
    session_id: &str,
    now: DateTime<Utc>,
    window: i64,
) -> Result<Vec<Book>> {
    if window <= 0 {
        return Ok(Vec::new());
    }
    // A window too long to subtract reaches back to every book kept.
    let since = Duration::try_seconds(window).map_or(SESSION_TTL, |w| w.min(SESSION_TTL));
    let mut statement = conn.prepare_cached(
        "SELECT book FROM ag_risk_session WHERE session_id != ?1 AND updated_at >= ?2",
    )?;
    let texts = statement
        .query_map(params![session_id, stamp(now - since)], |r| {
            r.get::<_, String>(0)
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    texts
        .iter()
        .map(|text| Ok(serde_json::from_str(text)?))
        .collect()
}

/// A stored book that cannot be read fails closed for the cap: it is
/// treated as having claimed everything, so the session cap refuses
/// rather than restarting the count at zero.
fn parse(text: &str, session_id: &str) -> Book {
    serde_json::from_str(text).unwrap_or_else(|e| {
        tracing::error!(
            "The Agent risk counters of session {} could not be read; refusing new orders in it: {}",
            session_id,
            e
        );
        Book {
            orders_claimed: i64::MAX / 2,
            ..Book::default()
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    fn db() -> Connection {
        let c = Connection::open_in_memory().unwrap();
        migrate(&c).unwrap();
        migrate(&c).unwrap();
        c
    }

    fn claimed(n: i64) -> impl FnOnce(&mut Book) {
        move |b: &mut Book| b.orders_claimed += n
    }

    #[test]
    fn a_book_is_kept_and_read_back() {
        let c = db();
        let now = Utc::now();
        with_book(&c, "s1", now, claimed(2)).unwrap();
        with_book(&c, "s1", now, |b| {
            b.recent.insert("f".into(), now);
        })
        .unwrap();
        let b = with_book(&c, "s1", now, |b| b.clone()).unwrap();
        assert_eq!(b.orders_claimed, 2);
        assert_eq!(b.recent, BTreeMap::from([("f".to_string(), now)]));
        assert_eq!(with_book(&c, "s2", now, |b| b.orders_claimed).unwrap(), 0);
    }

    #[test]
    fn an_order_count_lasts_six_hours_from_its_first_check() {
        let c = db();
        let t0 = Utc::now();
        with_book(&c, "s", t0, claimed(3)).unwrap();
        with_book(&c, "s", t0 + Duration::hours(5), claimed(1)).unwrap();
        assert_eq!(
            with_book(
                &c,
                "s",
                t0 + Duration::hours(5) + Duration::minutes(59),
                |b| b.orders_claimed
            )
            .unwrap(),
            4
        );
        assert_eq!(
            with_book(&c, "s", t0 + Duration::hours(6), |b| b.orders_claimed).unwrap(),
            0
        );
        // The next count has its own six hours.
        let again = t0 + Duration::hours(6);
        with_book(&c, "s", again, claimed(2)).unwrap();
        let count = |at| with_book(&c, "s", at, |b| b.orders_claimed).unwrap();
        assert_eq!(count(again + Duration::hours(5)), 2);
        assert_eq!(count(again + Duration::hours(6)), 0);
        let rows: i64 = c
            .query_row("SELECT COUNT(*) FROM ag_risk_session", [], |r| r.get(0))
            .unwrap();
        assert_eq!(rows, 0, "a book left alone for six hours is deleted");
    }

    /// openalgo#2621: a chat still trading as its book turns six hours old
    /// had its last order forgotten with the book, so the same order from
    /// another chat, or from itself, was sent seconds later.
    #[test]
    fn an_order_is_still_known_as_its_chats_book_turns_six_hours_old() {
        let c = db();
        let first = Utc::now();
        let last = first + SESSION_TTL - Duration::seconds(2);
        with_book(&c, "a", first, claimed(1)).unwrap();
        with_book(&c, "a", last, |b| b.recent.insert("f".into(), last)).unwrap();
        let now = last + Duration::seconds(4);
        for chat in ["b", "c"] {
            let seen = chats_seen(&c, chat, now).unwrap();
            assert_eq!(seen.len(), 1, "{}", chat);
            assert_eq!(seen[0].recent.get("f"), Some(&last));
        }
        let own = with_book(&c, "a", now, |b| b.clone()).unwrap();
        assert_eq!((own.orders_claimed, own.recent.get("f")), (0, Some(&last)));
    }

    #[test]
    fn a_book_that_cannot_be_read_refuses_rather_than_restarting_at_zero() {
        let c = db();
        let now = Utc::now();
        c.execute(
            "INSERT INTO ag_risk_session VALUES ('s', 'not json', ?1, ?1)",
            [stamp(now)],
        )
        .unwrap();
        let count = with_book(&c, "s", now, |b| b.orders_claimed).unwrap();
        assert!(count > 1_000_000);
    }

    fn chats_seen(c: &Connection, session: &str, now: DateTime<Utc>) -> Result<Vec<Book>> {
        with_other_chats(c, session, now, 10, |b| b.other_chats.clone())
    }

    /// Only the other chats' recent books come with a check, and they are
    /// not saved into this chat's.
    #[test]
    fn a_check_reads_the_other_chats_changed_inside_the_window() {
        let c = db();
        let now = Utc::now();
        with_book(&c, "old", now - Duration::seconds(11), claimed(1)).unwrap();
        with_book(&c, "new", now - Duration::seconds(9), claimed(2)).unwrap();
        with_other_chats(&c, "mine", now, 10, claimed(3)).unwrap();
        let seen = chats_seen(&c, "mine", now).unwrap();
        assert_eq!(seen.len(), 1);
        assert_eq!(seen[0].orders_claimed, 2);
        let mine = with_book(&c, "mine", now, |b| b.clone()).unwrap();
        assert_eq!((mine.orders_claimed, mine.other_chats.len()), (3, 0));
    }

    /// Another chat's book that cannot be read is an error, so the order is
    /// not placed: it is never read as "no such order".
    #[test]
    fn another_chats_unreadable_book_is_an_error() {
        let c = db();
        let now = Utc::now();
        c.execute(
            "INSERT INTO ag_risk_session VALUES ('s', 'not json', ?1, ?1)",
            [stamp(now)],
        )
        .unwrap();
        assert!(chats_seen(&c, "mine", now).is_err());
        assert!(chats_seen(&c, "mine", now + Duration::seconds(11)).is_ok());
    }

    /// A book an earlier version wrote reads as before; it does not say
    /// where its orders went.
    #[test]
    fn a_book_from_an_earlier_version_is_read() {
        let c = db();
        let now = Utc::now();
        let text = serde_json::json!({
            "orders_claimed": 1, "recent": {"f": now}, "claims": {}
        })
        .to_string();
        c.execute(
            "INSERT INTO ag_risk_session VALUES ('s', ?1, ?2, ?2)",
            [text, stamp(now)],
        )
        .unwrap();
        let b = with_book(&c, "s", now, |b| b.clone()).unwrap();
        assert_eq!(
            (b.orders_claimed, b.recent.len(), b.sandbox.len()),
            (1, 1, 0)
        );
    }

    /// The migration on a populated database: rows written before it ran
    /// again (another table's and its own) are all still there.
    #[tokio::test]
    async fn the_migration_runs_on_a_populated_database() {
        let t =
            crate::state::testing::build(crate::brokers::BrokerRegistry::new(), chrono::Utc::now());
        let conn = t.ctx.sqlite.conn().unwrap();
        let now = Utc::now();
        crate::agent::conversations::store::create_conversation(
            &conn,
            "trader",
            Some("t"),
            "chat",
            now,
        )
        .unwrap();
        with_book(&conn, "s", now, claimed(3)).unwrap();
        conn.execute("DELETE FROM migrations WHERE name = '099_agent_safety'", [])
            .unwrap();
        crate::db::sqlite::migrations::run_migrations(&conn).unwrap();
        assert!(crate::db::sqlite::migrations::is_applied(&conn, "099_agent_safety").unwrap());
        assert_eq!(with_book(&conn, "s", now, |b| b.orders_claimed).unwrap(), 3);
        let conversations: i64 = conn
            .query_row("SELECT COUNT(*) FROM ag_conversation", [], |r| r.get(0))
            .unwrap();
        assert_eq!(conversations, 1);
    }
}
