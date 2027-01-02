//! On a `logs.db` as each version that had the component left it: 1.0.4 to
//! 1.0.16 made two shapes of it, read from their sources.

use super::rebuild::Room;
use super::*;
use crate::db::sqlite::logs::LogsDb;
use crate::services::error_log::kept_while;
use rusqlite::limits::Limit;
use rusqlite::params;
use std::path::{Path, PathBuf};

const FROM_1_0_4: &str = include_str!("logs_of_1_0_4.sql");
const FROM_1_0_11: &str = include_str!("logs_of_1_0_11.sql");

/// Stands for a key in a line. Long enough to fill pages of its own.
const QUOTED: &str = "the-key-the-provider-quoted-";

/// Loggers of the component, as its modules are named.
const ITS: [&str; 4] = [
    "genai",
    "genai::webc::web_stream",
    "genai::adapter::adapters::openai::streamer",
    "genai::adapter::adapters::gemini::streamer",
];

/// Lines of others, those that look like it among them.
const OTHERS: [Option<&str>; 9] = [
    Some("openalgo_desktop_lib::agent::run"),
    Some("openalgo_desktop_lib::agent::providers::genai"),
    Some("genai_tools::stream"),
    Some("genai:"),
    Some("Genai::adapter"),
    Some("my::genai::adapter"),
    Some("reqwest::connect"),
    Some(""),
    None,
];

fn add(conn: &Connection, logger: Option<&str>, message: &str) {
    conn.execute(
        "INSERT INTO error_logs (ts, level, logger, module, file, message)
         VALUES ('2026-12-30 04:00:00', 'ERROR', ?1, 'streamer', 'src/streamer.rs:140', ?2)",
        params![logger, message],
    )
    .unwrap();
}

/// A `logs.db` an older version left, with lines of both kinds in turn, one
/// of them about the component in another's words, and a line of an order.
fn left_by(shape: &str) -> (tempfile::TempDir, PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("logs.db");
    let conn = Connection::open(&path).unwrap();
    conn.execute_batch(shape).unwrap();
    for (at, other) in OTHERS.iter().enumerate() {
        add(&conn, *other, &format!("line {} of genai::adapter", at));
        let its = ITS[at % ITS.len()];
        add(&conn, Some(its), &format!("Error: {}", QUOTED.repeat(300)));
    }
    let order = "INSERT INTO order_logs (api_type, request_data, response_data) VALUES ('placeorder', 'genai::x', '{}')";
    conn.execute(order, []).unwrap();
    (dir, path)
}

type Line = (i64, Option<String>, String);

fn lines(path: &Path) -> Vec<Line> {
    let conn = Connection::open(path).unwrap();
    let mut read = conn
        .prepare("SELECT id, logger, ts || level || module || file || message FROM error_logs ORDER BY id")
        .unwrap();
    let rows = read.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)));
    rows.unwrap().collect::<rusqlite::Result<_>>().unwrap()
}

fn is_its(line: &Line) -> bool {
    line.1
        .as_deref()
        .is_some_and(|logger| ITS.contains(&logger))
}

fn done(path: &Path) -> bool {
    applied(&Connection::open(path).unwrap(), NAME).unwrap()
}

/// Whether the file, or the write-ahead log beside it, holds the quoted key.
fn holds_the_key(path: &Path) -> bool {
    let wal = path.with_file_name("logs.db-wal");
    [path.to_path_buf(), wal].iter().any(|file| {
        let bytes = std::fs::read(file).unwrap_or_default();
        bytes
            .windows(QUOTED.len())
            .any(|at| at == QUOTED.as_bytes())
    })
}

#[test]
fn the_update_takes_its_lines_out_and_no_other() {
    for version in 4..=16 {
        let shape = if version < 11 {
            FROM_1_0_4
        } else {
            FROM_1_0_11
        };
        let (_dir, path) = left_by(shape);
        let (its, others): (Vec<Line>, Vec<Line>) = lines(&path).into_iter().partition(is_its);
        assert_eq!((its.len(), others.len()), (OTHERS.len(), OTHERS.len()));
        assert!(holds_the_key(&path), "1.0.{}", version);

        let (db, said) = kept_while(|| LogsDb::new(&path).unwrap());
        assert!(!holds_the_key(&path), "1.0.{}: while it is open", version);
        assert_eq!(db.count_order_logs().unwrap(), 1);
        drop(db);
        assert!(!holds_the_key(&path), "1.0.{}", version);
        assert_eq!(lines(&path), others, "1.0.{}", version);
        assert!(done(&path));
        assert!(said.is_empty(), "{:?}", said);
    }
}

/// Once: what comes later goes with its age, as every line does.
#[test]
fn it_is_done_once() {
    let (_dir, path) = left_by(FROM_1_0_11);
    drop(LogsDb::new(&path).unwrap());
    let conn = Connection::open(&path).unwrap();
    assert!(remove_once(&conn, false, &unasked()).unwrap().is_none());
    add(&conn, Some(ITS[1]), "later");
    drop(conn);
    drop(LogsDb::new(&path).unwrap());
    assert!(lines(&path).iter().any(is_its));
}

/// The start goes on with the lines still there, says nothing of them, and
/// the next start removes them.
#[test]
fn a_failure_is_harmless_and_is_tried_again() {
    let (_dir, path) = left_by(FROM_1_0_11);
    let conn = Connection::open(&path).unwrap();
    let refuse = "CREATE TRIGGER refuse BEFORE DELETE ON error_logs
                  BEGIN SELECT RAISE(ABORT, 'refused'); END";
    conn.execute_batch(refuse).unwrap();
    let before = lines(&path);

    let (db, said) = kept_while(|| LogsDb::new(&path).unwrap());
    db.insert_order_log("placeorder", &serde_json::json!({}), &serde_json::json!({}))
        .unwrap();
    drop(db);
    assert_eq!(lines(&path), before);
    assert!(!done(&path));
    assert_eq!(said.len(), 1, "{:?}", said);
    assert!(
        said[0].contains("The next start tries again"),
        "{}",
        said[0]
    );
    assert!(!said[0].contains(QUOTED), "{}", said[0]);

    conn.execute_batch("DROP TRIGGER refuse").unwrap();
    drop(conn);
    drop(LogsDb::new(&path).unwrap());
    assert!(done(&path) && !lines(&path).iter().any(is_its));
    assert!(!holds_the_key(&path));
}

/// A file this start made holds nothing to write anew: it is recorded and
/// silent, and nobody asks for the room.
#[test]
fn a_new_folder_has_nothing_to_remove() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("logs.db");
    let (db, said) = kept_while(|| LogsDb::new(&path).unwrap());
    drop(db);
    assert!(done(&path) && said.is_empty(), "{:?}", said);

    let (_dir, path) = left_by(FROM_1_0_11);
    let conn = Connection::open(&path).unwrap();
    assert!(remove_once(&conn, true, &unasked()).unwrap().is_none());
    assert!(done(&path));
}

/// A `logs.db` whose lines of the component went with their age, as the
/// clean-up of every version removes them, and were partly written over since.
fn purged() -> (tempfile::TempDir, PathBuf) {
    let (dir, path) = left_by(FROM_1_0_11);
    let conn = Connection::open(&path).unwrap();
    conn.execute(&format!("DELETE FROM error_logs WHERE {}", ITS_LINES), [])
        .unwrap();
    let logged = |table: &str, from: i64, to: i64| {
        let sql = format!(
            "WITH RECURSIVE n (i) AS (SELECT ?1 UNION ALL SELECT i + 1 FROM n WHERE i < ?2)
             INSERT INTO {} (api_type, request_data, response_data, created_at)
             SELECT 'placeorder', '{{\"symbol\": \"SBIN' || i || '\"}}', '{{}}', '2026-12-30T04:00:00Z'
             FROM n",
            table
        );
        conn.execute(&sql, [from, to]).unwrap();
    };
    logged("order_logs", 1, 40);
    logged("analyzer_logs", 1, 40);
    // Gaps, so that a row that lost its id would show.
    conn.execute("DELETE FROM order_logs WHERE id % 7 = 3", [])
        .unwrap();
    drop(conn);
    (dir, path)
}

/// Every row of every table but `migrations`, each with its id.
fn rows(path: &Path) -> Vec<String> {
    let conn = Connection::open(path).unwrap();
    let tables: Vec<String> = conn
        .prepare("SELECT name FROM sqlite_master WHERE type = 'table' AND name NOT LIKE 'sqlite%'")
        .unwrap()
        .query_map([], |r| r.get(0))
        .unwrap()
        .collect::<rusqlite::Result<_>>()
        .unwrap();
    let mut all = Vec::new();
    for table in tables.iter().filter(|name| *name != "migrations") {
        let mut read = conn
            .prepare(&format!("SELECT rowid, * FROM {} ORDER BY rowid", table))
            .unwrap();
        let columns = read.column_count();
        let found = read.query_map([], |r| {
            let values = (0..columns).map(|at| r.get_ref(at).map(|v| format!("{:?}", v)));
            values.collect::<rusqlite::Result<Vec<_>>>()
        });
        for row in found.unwrap() {
            all.push(format!("{} {}", table, row.unwrap().join(", ")));
        }
    }
    all
}

/// The names that stand for a rebuild that began.
fn begun(path: &Path) -> i64 {
    let conn = Connection::open(path).unwrap();
    let sql = "SELECT COUNT(*) FROM migrations WHERE name GLOB '182_rebuild_begun_*'";
    conn.query_row(sql, [], |r| r.get(0)).unwrap()
}

fn with_room(beside: Option<u64>, temp: Option<u64>) -> Limits<'static> {
    Limits {
        largest: u64::MAX / 8,
        room: Box::new(move || Room { beside, temp }),
    }
}

/// Plenty of it.
fn any() -> Limits<'static> {
    with_room(Some(u64::MAX / 2), Some(u64::MAX / 2))
}

/// Nothing may get as far as a rebuild.
fn unasked() -> Limits<'static> {
    Limits {
        largest: u64::MAX / 8,
        room: Box::new(|| panic!("the room was asked for")),
    }
}

/// What was removed before, without writing over it, is in neither file after
/// the first start, and no row has gone or has another id.
#[test]
fn nothing_is_left_of_lines_that_went_before() {
    let (_dir, path) = purged();
    assert!(!lines(&path).iter().any(is_its));
    assert!(holds_the_key(&path), "the test has nothing to find");
    let before = rows(&path);

    let (db, said) = kept_while(|| LogsDb::new(&path).unwrap());
    assert!(!holds_the_key(&path), "while it is open");
    drop(db);
    assert!(!holds_the_key(&path));
    assert_eq!(rows(&path), before);
    assert!(done(&path) && begun(&path) == 0);
    assert!(said.is_empty(), "{:?}", said);
}

/// Each table of today has the id that `VACUUM` keeps.
#[test]
fn every_table_keeps_its_ids() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("logs.db");
    drop(LogsDb::new(&path).unwrap());
    let conn = Connection::open(&path).unwrap();
    let others = "SELECT COALESCE(group_concat(m.name), '') FROM sqlite_master m
                  WHERE m.type = 'table' AND m.name NOT LIKE 'sqlite%'
                    AND NOT EXISTS (SELECT 1 FROM pragma_table_info(m.name) c
                                    WHERE c.pk = 1 AND upper(c.type) = 'INTEGER')";
    let others: String = conn.query_row(others, [], |r| r.get(0)).unwrap();
    assert_eq!(others, "");
}

/// Too large, or without the room in both places: the lines go, the file
/// stays as it is, no try is used up, and a later start does it.
#[test]
fn it_does_not_begin_without_the_room_or_for_a_large_file() {
    let bytes = |path: &Path| std::fs::metadata(path).unwrap().len();
    let (_dir, path) = purged();
    let conn = Connection::open(&path).unwrap();
    add(&conn, Some(ITS[0]), "one that is still there");
    let size = bytes(&path);
    let (once, twice) = (Some(size + size / 4), Some(2 * (size + size / 4)));
    let less = |of: Option<u64>| of.map(|bytes| bytes - 5000);

    for room in [
        (less(twice), once),
        (twice, less(once)),
        (None, once),
        (twice, None),
    ] {
        let became = remove_once(&conn, false, &with_room(room.0, room.1)).unwrap();
        assert!(matches!(became, Some(Rebuild::NoRoom(_))), "{:?}", became);
    }
    let small = Limits {
        largest: size - 5000,
        ..unasked()
    };
    let became = remove_once(&conn, false, &small).unwrap();
    assert!(matches!(became, Some(Rebuild::TooLarge(_))), "{:?}", became);
    assert!(!lines(&path).iter().any(is_its));
    assert!(!done(&path) && begun(&path) == 0 && holds_the_key(&path));

    let became = remove_once(&conn, false, &with_room(twice, once)).unwrap();
    assert!(matches!(became, Some(Rebuild::Done(_))), "{:?}", became);
    assert!(done(&path) && !holds_the_key(&path));
}

/// Three that fail, and the fourth start tries no more.
#[test]
fn it_is_tried_three_times() {
    let (_dir, path) = purged();
    let before = rows(&path);
    let conn = Connection::open(&path).unwrap();
    // `VACUUM` attaches the new file.
    conn.set_limit(Limit::SQLITE_LIMIT_ATTACHED, 0).unwrap();
    for start in 1..=2 {
        let became = remove_once(&conn, false, &any()).unwrap();
        assert!(matches!(became, Some(Rebuild::Failed(_))), "{:?}", became);
        assert!(!done(&path) && begun(&path) == start);
    }
    let became = remove_once(&conn, false, &any()).unwrap();
    assert!(matches!(became, Some(Rebuild::GivenUp)), "{:?}", became);
    drop(conn);

    let (db, said) = kept_while(|| LogsDb::new(&path).unwrap());
    drop(db);
    assert!(said.is_empty(), "{:?}", said);
    assert!(holds_the_key(&path), "the fourth start wrote it anew");
    assert_eq!(rows(&path), before);
    assert_eq!(begun(&path), 3);
}

/// Three starts that were killed in it count like three that failed.
#[test]
fn a_start_that_was_killed_counts() {
    let (_dir, path) = purged();
    let conn = Connection::open(&path).unwrap();
    let begin = "INSERT INTO migrations (name) VALUES ('182_rebuild_begun_1'),
                     ('182_rebuild_begun_2'), ('182_rebuild_begun_3')";
    conn.execute_batch(begin).unwrap();
    drop(conn);
    let (_, said) = kept_while(|| LogsDb::new(&path).unwrap());
    assert!(said.len() == 1 && said[0].contains("could not be rebuilt in 3 starts"));
    assert!(done(&path) && holds_the_key(&path));
    let (_, said) = kept_while(|| LogsDb::new(&path).unwrap());
    assert!(said.is_empty(), "{:?}", said);
}

/// Somebody reads the file, so its write-ahead log cannot be emptied: SQLite
/// says so in a column and not as an error.
#[test]
fn a_file_in_use_is_not_done() {
    let (_dir, path) = purged();
    let conn = Connection::open(&path).unwrap();
    conn.execute_batch("PRAGMA journal_mode = WAL").unwrap();
    conn.busy_timeout(std::time::Duration::ZERO).unwrap();
    let reader = Connection::open(&path).unwrap();
    reader
        .execute_batch("BEGIN; SELECT * FROM order_logs LIMIT 1;")
        .unwrap();
    let became = remove_once(&conn, false, &any()).unwrap();
    assert!(
        matches!(&became, Some(Rebuild::Failed(why)) if why.contains("in use")),
        "{:?}",
        became
    );
    assert!(!done(&path));
    drop((reader, conn));
    drop(LogsDb::new(&path).unwrap());
    assert!(done(&path) && !holds_the_key(&path));
}

/// The app is killed while the new pages are written: into the write-ahead
/// log, after the last of them, and while they go from there into the file.
/// Every row is there at the next start, which finishes it.
#[test]
fn a_kill_in_the_middle_loses_nothing() {
    let (_dir, path) = purged();
    let conn = Connection::open(&path).unwrap();
    conn.execute_batch(
        "PRAGMA journal_mode = WAL; PRAGMA wal_autocheckpoint = 0;
         INSERT INTO migrations (name) VALUES ('182_rebuild_begun_1');
         PRAGMA wal_checkpoint(TRUNCATE);",
    )
    .unwrap();
    let old = std::fs::read(&path).unwrap();
    conn.execute_batch("VACUUM").unwrap();
    let log = std::fs::read(path.with_file_name("logs.db-wal")).unwrap();
    conn.execute_batch("PRAGMA wal_checkpoint(TRUNCATE)")
        .unwrap();
    let new = std::fs::read(&path).unwrap();
    drop(conn);
    let before = rows(&path);
    assert!(log.len() > new.len() && old.len() > new.len());

    let half = [&new[..new.len() / 2], &old[new.len() / 2..]].concat();
    let moments = [
        ("half of the log", &old, &log[..log.len() / 2]),
        ("the whole log", &old, &log[..]),
        ("half of the file", &half, &log[..]),
    ];
    for (moment, file, log) in moments {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("logs.db");
        std::fs::write(&path, file).unwrap();
        std::fs::write(path.with_file_name("logs.db-wal"), log).unwrap();
        assert!(holds_the_key(&path), "{}", moment);
        drop(LogsDb::new(&path).unwrap());
        assert_eq!(rows(&path), before, "{}", moment);
        assert!(done(&path) && !holds_the_key(&path), "{}", moment);
        let whole: String = Connection::open(&path)
            .unwrap()
            .query_row("PRAGMA integrity_check", [], |r| r.get(0))
            .unwrap();
        assert_eq!(whole, "ok", "{}", moment);
    }
}
