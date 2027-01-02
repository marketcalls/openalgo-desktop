//! On a `logs.db` as each version that had the component left it: 1.0.4 to
//! 1.0.16 made two shapes of it, read from their sources.

use super::*;
use crate::db::sqlite::logs::LogsDb;
use crate::services::error_log::kept_while;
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
    assert!(remove_once(&conn).unwrap().is_none());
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

/// Nothing to remove, in a new folder as well: it is recorded and silent.
#[test]
fn a_new_folder_has_nothing_to_remove() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("logs.db");
    let (db, said) = kept_while(|| LogsDb::new(&path).unwrap());
    drop(db);
    assert!(done(&path) && said.is_empty(), "{:?}", said);
}
