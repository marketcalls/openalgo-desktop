//! The chart setup store's statements (web `test/test_chart_sync_db.py`)
//! and its migration (web `test/test_migrate_chart_sync.py`). The web's
//! SQLAlchemy session, NullPool and app-teardown cases have no desktop
//! counterpart and are not ported.

use super::*;
use crate::db::sqlite::write_transaction;
use crate::trading::chart_sync::canonical::sha256_hex;
use crate::trading::chart_sync::document::PartText;
use crate::trading::chart_sync::testkit::{db, statements};
use crate::trading::chart_sync::tree::canonical;
use serde_json::json;

const USER: &str = "trader";
const T0: &str = "2026-11-28T11:12:40Z";
const STORE_ID: &str = "7f3a9c01b2d4e6f8";
const WS: &str = "ws:0c4e7d21a9b3f655";

fn workspace() -> String {
    canonical(&json!({
        "activePaneId": "p0", "layout": {"kind": "single"}, "sync": {},
        "panes": [{"id": "p0", "symbol": "INFY", "exchange": "NSE"}]
    }))
}

/// A drawings document holding drawings with these ids.
fn doc(ids: &[&str]) -> String {
    let drawings: Vec<_> = ids.iter().map(|id| json!({"id": id})).collect();
    canonical(&json!({"version": 2, "drawings": drawings}))
}

fn entry_at(c: &str, p: &str, i: &str, document: String, at: &str) -> EntryWrite {
    EntryWrite {
        context: c.into(),
        pane: p.into(),
        instrument: i.into(),
        sha256: sha256_hex(&document),
        bytes: document.len() as i64,
        empty: document.contains("\"drawings\":[]"),
        document,
        changed_at: at.into(),
    }
}

fn entry(c: &str, p: &str, i: &str, document: String) -> EntryWrite {
    entry_at(c, p, i, document, T0)
}

fn head_at(at: &str) -> HeadWrite {
    HeadWrite {
        saved_at: at.into(),
        contexts_seen: canonical(&json!({"grid": at})),
        contexts_pruned: "{}".into(),
        writer_id: Some("q2Jx0bE1n9wYxk3a".into()),
        writer_library: Some("2.7.5".into()),
        writer_openalgo: Some("1.0.11".into()),
        store_id: Some(STORE_ID.into()),
        ..Default::default()
    }
}

fn with_workspace(mut head: HeadWrite, text: &str, context: &str) -> HeadWrite {
    let panes = canonical(&json!([{"id": "p0", "instrument": "NSE:INFY"}]));
    head.workspace = Some((
        PartText {
            text: text.into(),
            sha: sha256_hex(text),
        },
        panes,
    ));
    head.workspace_context = Some(context.into());
    head
}

fn key(c: &str, p: &str, i: &str) -> Key {
    (c.into(), p.into(), i.into())
}

/// One save's write in its own transaction, committed only when the
/// compare-and-set held.
fn save(
    conn: &Connection,
    expected: i64,
    head: &HeadWrite,
    upserts: &[EntryWrite],
    deletes: &[Key],
    contexts: &[String],
) -> Result<bool> {
    let tx = write_transaction(conn)?;
    let written = write_save(&tx, USER, expected, head, upserts, deletes, contexts)?;
    if written {
        tx.commit()?;
    }
    Ok(written)
}

fn changes(conn: &Connection, expected: i64, upserts: &[EntryWrite], deletes: &[Key]) -> bool {
    save(conn, expected, &head_at(T0), upserts, deletes, &[]).unwrap()
}

fn first_save(conn: &Connection) {
    let head = with_workspace(head_at(T0), &workspace(), "grid");
    let upserts = [
        entry("grid", "p0", "NSE:INFY", doc(&["d1"])),
        entry("grid", "p0", "NSE:SBIN", doc(&[])),
    ];
    assert!(save(conn, 0, &head, &upserts, &[], &[]).unwrap());
}

/// Every row of both tables, as text.
fn dump(conn: &Connection) -> Vec<String> {
    let mut rows = Vec::new();
    for table in ["chart_sync_state", "chart_sync_drawings"] {
        let mut stmt = conn
            .prepare(&format!("SELECT * FROM {} ORDER BY 1, 2, 3", table))
            .unwrap();
        let n = stmt.column_count();
        let mut q = stmt.query([]).unwrap();
        while let Some(r) = q.next().unwrap() {
            let cells: Vec<String> = (0..n)
                .map(|i| format!("{:?}", r.get_ref(i).unwrap()))
                .collect();
            rows.push(format!("{}: {}", table, cells.join(" | ")));
        }
    }
    rows
}

fn sum(conn: &Connection) -> i64 {
    conn.query_row(
        "SELECT COALESCE(SUM(bytes), 0) FROM chart_sync_drawings WHERE empty = 0",
        [],
        |r| r.get(0),
    )
    .unwrap()
}

fn all_meta(conn: &Connection) -> Vec<EntryMeta> {
    read_entry_meta(conn, USER, &MetaQuery::default()).unwrap()
}

/// Web test_a_first_save_inserts_the_head_with_its_store_id
#[test]
fn a_first_save_inserts_the_head_with_its_store_id() {
    let (_d, db) = db();
    let conn = db.conn().unwrap();
    assert_eq!(read_head(&conn, USER).unwrap(), None);

    first_save(&conn);

    let head = read_head(&conn, USER).unwrap().unwrap();
    assert_eq!(head.store_id, STORE_ID);
    assert_eq!(head.revision, 1);
    assert_eq!(head.workspace_context.as_deref(), Some("grid"));
    assert_eq!(
        head.workspace_panes,
        vec![PaneInstrument {
            id: Some("p0".into()),
            instrument: Some("NSE:INFY".into())
        }]
    );
    assert_eq!(head.workspace_sha, Some(sha256_hex(workspace())));
    assert_eq!((head.preferences_sha, head.custom_ids_sha), (None, None));
    assert_eq!(
        head.scrub_version,
        crate::trading::chart_sync::SCRUB_VERSION
    );
    assert_eq!(
        head.contexts_seen,
        BTreeMap::from([("grid".to_string(), T0.to_string())])
    );
    assert!(head.contexts_pruned.is_empty());
    assert_eq!(head.drawings_bytes, doc(&["d1"]).len() as i64);
    assert_eq!(head.writer_id.as_deref(), Some("q2Jx0bE1n9wYxk3a"));
    assert_eq!(head.writer_library.as_deref(), Some("2.7.5"));
    assert_eq!(head.writer_openalgo.as_deref(), Some("1.0.11"));
    assert_eq!(head.saved_at.as_deref(), Some(T0));
    let created: String = conn
        .query_row("SELECT created_at FROM chart_sync_state", [], |r| r.get(0))
        .unwrap();
    assert_eq!(created, T0);

    let metas: HashMap<Key, EntryMeta> =
        all_meta(&conn).into_iter().map(|m| (m.key(), m)).collect();
    assert!(metas[&key("grid", "p0", "NSE:SBIN")].empty);
    let infy = &metas[&key("grid", "p0", "NSE:INFY")];
    assert_eq!(infy.bytes, doc(&["d1"]).len() as i64);
    assert_eq!(infy.changed_at, T0);
    assert_eq!(
        infy.scrub_version,
        crate::trading::chart_sync::SCRUB_VERSION
    );
}

/// Web test_new_store_ids_are_sixteen_random_hex_characters
#[test]
fn new_store_ids_are_sixteen_random_hex_characters() {
    let ids: std::collections::HashSet<String> = (0..50).map(|_| new_store_id()).collect();
    assert_eq!(ids.len(), 50);
    assert!(ids.iter().all(|id| id.len() == 16
        && id
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))));
}

/// Web test_two_heads_cannot_be_inserted_and_the_loser_writes_nothing
#[test]
fn two_heads_cannot_be_inserted_and_the_loser_writes_nothing() {
    let (_d, db) = db();
    let conn = db.conn().unwrap();
    first_save(&conn);
    let before = dump(&conn);

    let head = with_workspace(head_at(T0), "{\"other\":1}", "grid");
    let upserts = [entry("grid", "p1", "NSE:TCS", doc(&["d9"]))];
    assert!(!save(&conn, 0, &head, &upserts, &[], &[]).unwrap());

    assert_eq!(dump(&conn), before);
}

/// Web test_an_update_at_the_stored_revision_moves_it_by_one_and_lands_the_rows
#[test]
fn an_update_at_the_stored_revision_moves_it_by_one_and_lands_the_rows() {
    let (_d, db) = db();
    let conn = db.conn().unwrap();
    first_save(&conn);
    let later = "2026-11-28T11:17:40Z";

    let upserts = [
        entry_at("grid", "p0", "NSE:INFY", doc(&["d1", "d2"]), later),
        entry_at("grid", "p1", "NSE:TCS", doc(&["d3"]), later),
    ];
    let mut head = head_at(later);
    head.store_id = None;
    assert!(save(
        &conn,
        1,
        &head,
        &upserts,
        &[key("grid", "p0", "NSE:SBIN")],
        &[]
    )
    .unwrap());

    let head = read_head(&conn, USER).unwrap().unwrap();
    assert_eq!((head.revision, head.store_id.as_str()), (2, STORE_ID));
    assert_eq!(head.saved_at.as_deref(), Some(later));
    // Fields the write did not name keep what is stored.
    assert_eq!(head.workspace_sha, Some(sha256_hex(workspace())));
    assert_eq!(head.workspace_context.as_deref(), Some("grid"));
    let texts = read_entry_texts(
        &conn,
        USER,
        &[
            key("grid", "p0", "NSE:INFY"),
            key("grid", "p1", "NSE:TCS"),
            key("grid", "p0", "NSE:SBIN"),
        ],
    )
    .unwrap();
    assert_eq!(
        texts,
        HashMap::from([
            (key("grid", "p0", "NSE:INFY"), doc(&["d1", "d2"])),
            (key("grid", "p1", "NSE:TCS"), doc(&["d3"])),
        ])
    );
    let infy = all_meta(&conn)
        .into_iter()
        .find(|m| m.instrument == "NSE:INFY")
        .unwrap();
    assert_eq!(infy.changed_at, later);
    assert_eq!(
        head.drawings_bytes,
        (doc(&["d1", "d2"]).len() + doc(&["d3"]).len()) as i64
    );
}

/// Web test_a_context_change_alone_writes_the_context_and_its_fingerprint
#[test]
fn a_context_change_alone_writes_the_context_and_its_fingerprint() {
    let (_d, db) = db();
    let conn = db.conn().unwrap();
    first_save(&conn);
    let mut head = head_at(T0);
    head.workspace_context = Some(WS.into());
    head.workspace_sha = Some("f".repeat(64));

    assert!(save(&conn, 1, &head, &[], &[], &[]).unwrap());

    let stored = read_head_texts(&conn, USER).unwrap().unwrap();
    assert_eq!(stored.workspace_context.as_deref(), Some(WS));
    assert_eq!(stored.workspace_sha, Some("f".repeat(64)));
    assert_eq!(stored.workspace, Some(workspace()));
    let head = read_head(&conn, USER).unwrap().unwrap();
    assert_eq!(
        head.workspace_panes[0].instrument.as_deref(),
        Some("NSE:INFY")
    );
}

/// Web test_a_write_that_loses_the_compare_and_set_changes_no_row_in_either_table
#[test]
fn a_write_that_loses_the_compare_and_set_changes_no_row_in_either_table() {
    let (_d, db) = db();
    let conn = db.conn().unwrap();
    first_save(&conn);
    assert!(changes(&conn, 1, &[], &[]));
    let before = dump(&conn);

    let head = with_workspace(head_at(T0), "{\"stale\":true}", "grid");
    let upserts = [
        entry("grid", "p0", "NSE:INFY", doc(&["stale"])),
        entry("grid", "p3", "NSE:NEW", doc(&["stale"])),
    ];
    let lost = save(
        &conn,
        1,
        &head,
        &upserts,
        &[key("grid", "p0", "NSE:SBIN")],
        &["grid".into()],
    );
    assert!(!lost.unwrap());

    assert_eq!(dump(&conn), before);
    assert_eq!(read_head(&conn, USER).unwrap().unwrap().revision, 2);
}

/// The stored texts: no read that needs only hashes may name one.
fn names_a_text_column(sql: &str) -> bool {
    let lower = sql.to_lowercase();
    [
        "workspace,",
        "workspace ",
        "preferences,",
        "preferences ",
        "custom_ids,",
        "custom_ids ",
        "document",
    ]
    .iter()
    .any(|c| lower.contains(c))
}

/// Web test_reads_that_need_only_hashes_select_no_text_column
#[test]
fn reads_that_need_only_hashes_select_no_text_column() {
    let (_d, db) = db();
    let conn = db.conn().unwrap();
    first_save(&conn);
    let keys = [key("grid", "p0", "NSE:INFY")];
    let (grid, p0) = (["grid".to_string()], ["p0".to_string()]);
    let seen = statements(&conn, || {
        read_head(&conn, USER).unwrap();
        read_entry_meta(&conn, USER, &MetaQuery::default()).unwrap();
        let q = MetaQuery {
            contexts: Some(&grid),
            panes: Some(&p0),
            ..Default::default()
        };
        read_entry_meta(&conn, USER, &q).unwrap();
        read_entry_meta_keys(&conn, USER, &keys).unwrap();
        let q = MetaQuery {
            non_empty_only: true,
            oldest_first: true,
            limit: Some(10),
            ..Default::default()
        };
        read_entry_meta(&conn, USER, &q).unwrap();
        let q = MetaQuery {
            empty_only: true,
            changed_before: Some("2026-12-29T00:00:00Z".into()),
            ..Default::default()
        };
        read_entry_meta(&conn, USER, &q).unwrap();
        non_empty_bytes(&conn, USER).unwrap();
        count_non_empty(&conn, USER, "grid", "p0").unwrap();
        context_totals(&conn, USER, &grid).unwrap();
    });
    assert_eq!(seen.len(), 9, "{:?}", seen);
    for sql in &seen {
        assert!(
            sql.trim_start().to_uppercase().starts_with("SELECT"),
            "{}",
            sql
        );
        assert!(!names_a_text_column(sql), "{}", sql);
    }

    let seen = statements(&conn, || {
        let texts = read_head_texts(&conn, USER).unwrap().unwrap();
        assert_eq!(texts.workspace, Some(workspace()));
    });
    assert!(seen.iter().any(|s| names_a_text_column(s)));
}

/// Web test_a_save_runs_one_upsert_statement_for_a_thousand_entries: one
/// prepared upsert, run per entry in the save's transaction (rusqlite has
/// no executemany), within a ceiling that catches a statement per row.
#[test]
fn a_save_runs_one_upsert_statement_for_a_thousand_entries() {
    let (_d, db) = db();
    let conn = db.conn().unwrap();
    first_save(&conn);
    let upserts: Vec<EntryWrite> = (0..1_000)
        .map(|i| {
            entry(
                "grid",
                "p1",
                &format!("NSE:S{}", i),
                doc(&[&format!("d{}", i)]),
            )
        })
        .collect();

    let started = std::time::Instant::now();
    let seen = statements(&conn, || assert!(changes(&conn, 1, &upserts, &[])));
    let elapsed = started.elapsed();

    let upsert_texts: std::collections::HashSet<&String> = seen
        .iter()
        .filter(|s| s.to_uppercase().contains("ON CONFLICT"))
        .collect();
    assert_eq!(upsert_texts.len(), 1);
    let inserts = seen
        .iter()
        .filter(|s| s.trim_start().to_uppercase().starts_with("INSERT"));
    assert!(inserts
        .clone()
        .all(|s| s.to_uppercase().contains("ON CONFLICT")));
    assert_eq!(inserts.count(), 1_000);
    assert!(elapsed < std::time::Duration::from_secs(5), "{:?}", elapsed);
    let (grid, p1) = (["grid".to_string()], ["p1".to_string()]);
    let q = MetaQuery {
        contexts: Some(&grid),
        panes: Some(&p1),
        ..Default::default()
    };
    assert_eq!(read_entry_meta(&conn, USER, &q).unwrap().len(), 1_000);

    // The same upsert replaces rows that exist.
    let changed: Vec<EntryWrite> = (0..3)
        .map(|i| {
            entry(
                "grid",
                "p1",
                &format!("NSE:S{}", i),
                doc(&["x", &format!("d{}", i)]),
            )
        })
        .collect();
    assert!(changes(&conn, 2, &changed, &[]));
    let texts = read_entry_texts(&conn, USER, &[key("grid", "p1", "NSE:S0")]).unwrap();
    assert_eq!(texts[&key("grid", "p1", "NSE:S0")], doc(&["x", "d0"]));
}

/// Web test_drawings_bytes_equals_the_sum_of_non_empty_rows_after_every_write
#[test]
fn drawings_bytes_equals_the_sum_of_non_empty_rows_after_every_write() {
    let (_d, db) = db();
    let conn = db.conn().unwrap();
    let stored = |conn: &Connection| read_head(conn, USER).unwrap().unwrap().drawings_bytes;
    first_save(&conn);
    assert_eq!(
        (stored(&conn), sum(&conn)),
        (doc(&["d1"]).len() as i64, doc(&["d1"]).len() as i64)
    );

    assert!(changes(
        &conn,
        1,
        &[entry(WS, "p0", "NSE:T", doc(&["t"]))],
        &[]
    ));
    let both = (doc(&["d1"]).len() + doc(&["t"]).len()) as i64;
    assert_eq!((stored(&conn), sum(&conn)), (both, both));

    // An update that empties a document.
    assert!(changes(
        &conn,
        2,
        &[entry("grid", "p0", "NSE:INFY", doc(&[]))],
        &[]
    ));
    let t = doc(&["t"]).len() as i64;
    assert_eq!((stored(&conn), sum(&conn)), (t, t));

    // A delete.
    assert!(changes(
        &conn,
        3,
        &[entry("grid", "p1", "NSE:Q", doc(&["q", "r"]))],
        &[]
    ));
    assert!(changes(&conn, 4, &[], &[key("grid", "p1", "NSE:Q")]));
    assert_eq!((stored(&conn), sum(&conn)), (t, t));

    // A context delete.
    assert!(save(&conn, 5, &head_at(T0), &[], &[], &[WS.into()]).unwrap());
    assert_eq!((stored(&conn), sum(&conn)), (0, 0));

    // A rescrub that changes a document's size.
    assert!(changes(
        &conn,
        6,
        &[entry("grid", "p0", "NSE:L", doc(&["long-id"]))],
        &[]
    ));
    let meta = read_entry_meta_keys(&conn, USER, &[key("grid", "p0", "NSE:L")])
        .unwrap()
        .remove(0);
    let short = doc(&["s"]);
    let write = RescrubWrite {
        key: meta.key(),
        old_sha256: meta.sha256,
        sha256: sha256_hex(&short),
        bytes: short.len() as i64,
        empty: false,
        document: short.clone(),
    };
    assert!(rescrub_rows(&conn, USER, &[write], None).unwrap());
    assert_eq!(
        (stored(&conn), sum(&conn)),
        (short.len() as i64, short.len() as i64)
    );
}

/// Web test_context_totals_count_rows_and_non_empty_bytes
#[test]
fn context_totals_count_rows_and_non_empty_bytes() {
    let (_d, db) = db();
    let conn = db.conn().unwrap();
    first_save(&conn);
    let upserts = [
        entry(WS, "p0", "NSE:T", doc(&["t"])),
        entry(WS, "p1", "NSE:E", doc(&[])),
    ];
    assert!(changes(&conn, 1, &upserts, &[]));

    let totals = context_totals(&conn, USER, &["grid".into(), WS.into(), "draft".into()]).unwrap();
    assert_eq!(
        totals,
        HashMap::from([
            ("grid".to_string(), (2, doc(&["d1"]).len() as i64)),
            (WS.to_string(), (2, doc(&["t"]).len() as i64)),
        ])
    );
}

/// Web test_a_context_delete_removes_that_context_only
#[test]
fn a_context_delete_removes_that_context_only() {
    let (_d, db) = db();
    let conn = db.conn().unwrap();
    first_save(&conn);
    let other = "ws:5b1d00e7c2aa9f13";
    let upserts = [
        entry(WS, "p0", "NSE:TCS", doc(&["w1"])),
        entry(WS, "p1", "NSE:TCS", doc(&["w2"])),
        entry(other, "p0", "NSE:TCS", doc(&["w3"])),
    ];
    assert!(changes(&conn, 1, &upserts, &[]));

    assert!(save(&conn, 2, &head_at(T0), &[], &[], &[WS.into()]).unwrap());

    let mut keys: Vec<Key> = all_meta(&conn).iter().map(EntryMeta::key).collect();
    keys.sort();
    assert_eq!(
        keys,
        vec![
            key("grid", "p0", "NSE:INFY"),
            key("grid", "p0", "NSE:SBIN"),
            key(other, "p0", "NSE:TCS")
        ]
    );
}

/// Web test_eviction_and_pruning_candidates_come_oldest_first
#[test]
fn eviction_and_pruning_candidates_come_oldest_first() {
    let (_d, db) = db();
    let conn = db.conn().unwrap();
    let upserts = [
        entry_at("grid", "p0", "NSE:A", doc(&["a"]), "2026-11-25T11:12:40Z"),
        entry_at("grid", "p0", "NSE:B", doc(&["b"]), "2026-11-23T11:12:40Z"),
        entry_at("grid", "p0", "NSE:OLD", doc(&[]), "2026-10-28T11:12:40Z"),
        entry("grid", "p0", "NSE:NEW", doc(&[])),
        entry_at("grid", "p1", "NSE:C", doc(&["c"]), "2026-11-24T11:12:40Z"),
    ];
    assert!(save(&conn, 0, &head_at(T0), &upserts, &[], &[]).unwrap());

    assert_eq!(count_non_empty(&conn, USER, "grid", "p0").unwrap(), 2);
    assert_eq!(count_non_empty(&conn, USER, "grid", "p1").unwrap(), 1);
    assert_eq!(count_non_empty(&conn, USER, "draft", "p0").unwrap(), 0);
    let names = |q: &MetaQuery| -> Vec<String> {
        read_entry_meta(&conn, USER, q)
            .unwrap()
            .into_iter()
            .map(|m| m.instrument)
            .collect()
    };
    let oldest = MetaQuery {
        non_empty_only: true,
        oldest_first: true,
        ..Default::default()
    };
    assert_eq!(names(&oldest), ["NSE:B", "NSE:C", "NSE:A"]);
    assert_eq!(
        names(&MetaQuery {
            limit: Some(1),
            ..oldest.clone()
        }),
        ["NSE:B"]
    );
    let (grid, p0) = (["grid".to_string()], ["p0".to_string()]);
    let in_pane = MetaQuery {
        contexts: Some(&grid),
        panes: Some(&p0),
        ..oldest.clone()
    };
    assert_eq!(names(&in_pane), ["NSE:B", "NSE:A"]);
    let stale = MetaQuery {
        empty_only: true,
        changed_before: Some("2026-10-29T11:12:40Z".into()),
        ..Default::default()
    };
    assert_eq!(names(&stale), ["NSE:OLD"]);
    assert!(
        read_entry_meta(&conn, "someone-else", &MetaQuery::default())
            .unwrap()
            .is_empty()
    );
}

/// Web test_a_canonical_text_with_escapes_round_trips_byte_for_byte
#[test]
fn a_canonical_text_with_escapes_round_trips_byte_for_byte() {
    let (_d, db) = db();
    let conn = db.conn().unwrap();
    let text = canonical(
        &json!({"version": 2, "drawings": [{"id": "t1", "text": {"value": "Breakout \u{fffd} \u{20b9}"}}]}),
    );
    assert!(text.is_ascii() && text.contains("\\ufffd") && text.contains("\\u20b9"));
    let mut head = head_at(T0);
    head.preferences = Some(PartText {
        text: "{\"timeframes\":{}}".into(),
        sha: "0".repeat(64),
    });
    head.custom_ids = Some(PartText {
        text: "{\"ema\":\"my_ema.js\"}".into(),
        sha: "1".repeat(64),
    });
    assert!(save(
        &conn,
        0,
        &head,
        &[entry("grid", "p0", "NSE:INFY", text.clone())],
        &[],
        &[]
    )
    .unwrap());

    let k = key("grid", "p0", "NSE:INFY");
    let stored = read_entry_texts(&conn, USER, std::slice::from_ref(&k))
        .unwrap()
        .remove(&k)
        .unwrap();
    assert_eq!(stored, text);
    assert_eq!(sha256_hex(&stored), all_meta(&conn)[0].sha256);
    let texts = read_head_texts(&conn, USER).unwrap().unwrap();
    assert_eq!(texts.preferences.as_deref(), Some("{\"timeframes\":{}}"));
    assert_eq!(texts.preferences_sha, Some("0".repeat(64)));
    assert_eq!(texts.custom_ids.as_deref(), Some("{\"ema\":\"my_ema.js\"}"));
    assert_eq!(texts.custom_ids_sha, Some("1".repeat(64)));
}

/// Web test_touching_the_context_keeps_the_revision
#[test]
fn touching_the_context_keeps_the_revision() {
    let (_d, db) = db();
    let conn = db.conn().unwrap();
    first_save(&conn);
    let seen = canonical(&json!({"grid": "2026-11-29T09:00:00Z"}));

    assert!(touch_context(&conn, USER, 1, &seen).unwrap());
    let head = read_head(&conn, USER).unwrap().unwrap();
    assert_eq!(head.revision, 1);
    assert_eq!(head.contexts_seen["grid"], "2026-11-29T09:00:00Z");
    assert_eq!(head.saved_at.as_deref(), Some(T0));

    assert!(!touch_context(&conn, USER, 7, "{}").unwrap());
    assert_eq!(
        read_head(&conn, USER).unwrap().unwrap().contexts_seen["grid"],
        "2026-11-29T09:00:00Z"
    );
}

/// Web test_rescrub_rewrites_text_hash_and_version_and_keeps_the_revision
#[test]
fn rescrub_rewrites_text_hash_and_version_and_keeps_the_revision() {
    let (_d, db) = db();
    let conn = db.conn().unwrap();
    let mut head = with_workspace(head_at(T0), &workspace(), "grid");
    head.preferences = Some(PartText {
        text: "{\"a\":1}".into(),
        sha: sha256_hex("{\"a\":1}"),
    });
    assert!(save(
        &conn,
        0,
        &head,
        &[entry("grid", "p0", "NSE:INFY", doc(&["botToken"]))],
        &[],
        &[]
    )
    .unwrap());
    conn.execute_batch("UPDATE chart_sync_drawings SET scrub_version = 1; UPDATE chart_sync_state SET scrub_version = 1")
        .unwrap();
    let head = read_head(&conn, USER).unwrap().unwrap();
    let meta = all_meta(&conn).remove(0);
    assert_eq!(meta.scrub_version, 1);
    let clean = doc(&["clean"]);

    let rows = [RescrubWrite {
        key: meta.key(),
        old_sha256: meta.sha256.clone(),
        sha256: sha256_hex(&clean),
        bytes: clean.len() as i64,
        empty: false,
        document: clean.clone(),
    }];
    let head_write = HeadRescrub {
        revision: head.revision,
        old_workspace_sha: head.workspace_sha.clone(),
        old_preferences_sha: head.preferences_sha.clone(),
        old_custom_ids_sha: head.custom_ids_sha.clone(),
        workspace: Some("{\"activePaneId\":\"p0\",\"panes\":[],\"x\":1}".into()),
        workspace_sha: Some("a".repeat(64)),
        workspace_panes: Some("[]".into()),
        preferences: Some("{\"a\":2}".into()),
        preferences_sha: Some("b".repeat(64)),
        custom_ids: None,
        custom_ids_sha: None,
    };
    assert!(rescrub_rows(&conn, USER, &rows, Some(&head_write)).unwrap());

    let after = read_head(&conn, USER).unwrap().unwrap();
    assert_eq!(
        (after.revision, after.saved_at.clone()),
        (head.revision, head.saved_at.clone())
    );
    assert_eq!(
        after.scrub_version,
        crate::trading::chart_sync::SCRUB_VERSION
    );
    assert_eq!(after.workspace_sha, Some("a".repeat(64)));
    assert!(after.workspace_panes.is_empty());
    let texts = read_head_texts(&conn, USER).unwrap().unwrap();
    assert_eq!(
        texts.workspace.as_deref(),
        Some("{\"activePaneId\":\"p0\",\"panes\":[],\"x\":1}")
    );
    assert_eq!(texts.preferences.as_deref(), Some("{\"a\":2}"));
    let row = all_meta(&conn).remove(0);
    assert_eq!(row.sha256, sha256_hex(&clean));
    assert_eq!(row.scrub_version, crate::trading::chart_sync::SCRUB_VERSION);
    assert_eq!(row.changed_at, meta.changed_at);
    assert_eq!(
        read_entry_texts(&conn, USER, &[row.key()]).unwrap()[&row.key()],
        clean
    );
}

/// Web test_a_rescrub_that_lost_to_a_save_writes_nothing
#[test]
fn a_rescrub_that_lost_to_a_save_writes_nothing() {
    let (_d, db) = db();
    let conn = db.conn().unwrap();
    first_save(&conn);
    let meta = read_entry_meta_keys(&conn, USER, &[key("grid", "p0", "NSE:INFY")])
        .unwrap()
        .remove(0);
    let head = read_head(&conn, USER).unwrap().unwrap();
    assert!(changes(
        &conn,
        1,
        &[entry("grid", "p0", "NSE:INFY", doc(&["newer"]))],
        &[]
    ));
    let before = dump(&conn);

    let rows = [RescrubWrite {
        key: meta.key(),
        old_sha256: meta.sha256,
        sha256: sha256_hex(doc(&[])),
        bytes: doc(&[]).len() as i64,
        empty: true,
        document: doc(&[]),
    }];
    let head_write = HeadRescrub {
        revision: head.revision,
        old_workspace_sha: head.workspace_sha,
        workspace: Some("{}".into()),
        workspace_sha: Some("c".repeat(64)),
        workspace_panes: Some("[]".into()),
        ..Default::default()
    };
    assert!(!rescrub_rows(&conn, USER, &rows, Some(&head_write)).unwrap());

    assert_eq!(dump(&conn), before);
}

/// Web test_many_keys_are_read_in_chunks
#[test]
fn many_keys_are_read_in_chunks() {
    let (_d, db) = db();
    let conn = db.conn().unwrap();
    let upserts: Vec<EntryWrite> = (0..1_200)
        .map(|i| {
            entry(
                "grid",
                "p0",
                &format!("NSE:S{}", i),
                doc(&[&format!("d{}", i)]),
            )
        })
        .collect();
    assert!(save(&conn, 0, &head_at(T0), &upserts, &[], &[]).unwrap());

    let mut keys: Vec<Key> = (0..1_200)
        .map(|i| key("grid", "p0", &format!("NSE:S{}", i)))
        .collect();
    keys.push(key("grid", "p0", "NSE:MISSING"));
    assert_eq!(
        read_entry_meta_keys(&conn, USER, &keys).unwrap().len(),
        1_200
    );
    assert_eq!(read_entry_texts(&conn, USER, &keys).unwrap().len(), 1_200);
    assert!(changes(&conn, 1, &[], &keys[..1_100]));
    let left: i64 = conn
        .query_row("SELECT COUNT(*) FROM chart_sync_drawings", [], |r| r.get(0))
        .unwrap();
    assert_eq!(left, 100);
}

/// Web test_a_save_that_fails_after_its_compare_and_set_rolls_the_head_back_too
#[test]
fn a_save_that_fails_after_its_compare_and_set_rolls_the_head_back_too() {
    let (_d, db) = db();
    let conn = db.conn().unwrap();
    first_save(&conn);
    conn.execute_batch(
        "CREATE TRIGGER refuse_broken BEFORE INSERT ON chart_sync_drawings
         WHEN NEW.instrument = 'NSE:BROKEN' BEGIN SELECT RAISE(ABORT, 'broken'); END;",
    )
    .unwrap();
    let before = dump(&conn);

    let head = with_workspace(head_at(T0), "{\"half\":true}", "grid");
    let upserts = [
        entry("grid", "p0", "NSE:INFY", doc(&["x"])),
        entry("grid", "p0", "NSE:BROKEN", doc(&[])),
    ];
    let failed = save(
        &conn,
        1,
        &head,
        &upserts,
        &[key("grid", "p0", "NSE:SBIN")],
        &[],
    );
    assert!(failed.is_err());

    assert_eq!(dump(&conn), before);
    assert_eq!(read_head(&conn, USER).unwrap().unwrap().revision, 1);
}

// ------------------------------------------------------------ the migration

fn columns(conn: &Connection, table: &str) -> Vec<String> {
    let mut stmt = conn
        .prepare(&format!("PRAGMA table_info({})", table))
        .unwrap();
    stmt.query_map([], |r| r.get::<_, String>(1))
        .unwrap()
        .map(|c| c.unwrap())
        .collect()
}

fn indexes(conn: &Connection) -> Vec<String> {
    let mut stmt = conn
        .prepare("SELECT name FROM sqlite_master WHERE type = 'index' AND name LIKE 'ix_chart_sync%' ORDER BY name")
        .unwrap();
    stmt.query_map([], |r| r.get::<_, String>(0))
        .unwrap()
        .map(|c| c.unwrap())
        .collect()
}

/// Web test_the_tables_have_the_models_columns and
/// test_the_script_creates_every_part_and_touches_nothing_else: the app's
/// own migration (run on every open) creates both tables, their columns and
/// both indexes.
#[test]
fn the_migration_creates_every_part() {
    let (_d, db) = db();
    let conn = db.conn().unwrap();
    assert_eq!(
        columns(&conn, "chart_sync_state"),
        [
            "username",
            "store_id",
            "revision",
            "workspace",
            "workspace_sha",
            "workspace_context",
            "workspace_panes",
            "preferences",
            "preferences_sha",
            "custom_ids",
            "custom_ids_sha",
            "scrub_version",
            "contexts_seen",
            "contexts_pruned",
            "drawings_bytes",
            "writer_id",
            "writer_library",
            "writer_openalgo",
            "saved_at",
            "created_at",
        ]
    );
    assert_eq!(
        columns(&conn, "chart_sync_drawings"),
        [
            "username",
            "context",
            "pane",
            "instrument",
            "document",
            "sha256",
            "bytes",
            "empty",
            "scrub_version",
            "changed_at",
        ]
    );
    assert_eq!(
        indexes(&conn),
        [
            "ix_chart_sync_drawings_user_changed",
            "ix_chart_sync_drawings_user_empty_bytes"
        ]
    );
    let applied: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM migrations WHERE name = '104_chart_sync'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(applied, 1);
}

/// Web test_a_second_run_changes_nothing_and_succeeds and
/// test_a_missing_index_is_added_to_tables_that_exist, on a populated store
/// (CLAUDE.md: migrations are tested on populated databases).
#[test]
fn a_second_run_keeps_every_row_and_adds_a_missing_index() {
    let (_d, db) = db();
    let conn = db.conn().unwrap();
    first_save(&conn);
    conn.execute_batch("DROP INDEX ix_chart_sync_drawings_user_changed")
        .unwrap();
    let before = dump(&conn);

    migrate(&conn).unwrap();
    migrate(&conn).unwrap();

    assert_eq!(dump(&conn), before);
    assert_eq!(indexes(&conn).len(), 2);
}

/// Web test_missing_tables_are_unavailable_and_logged_once (the store's
/// half): an error naming the tables or a column of them is told apart.
#[test]
fn a_missing_table_or_column_is_told_apart_from_other_errors() {
    let (_d, db) = db();
    let conn = db.conn().unwrap();
    conn.execute_batch("DROP TABLE chart_sync_drawings")
        .unwrap();
    let e = read_entry_meta(&conn, USER, &MetaQuery::default()).unwrap_err();
    assert!(schema_missing(&e));
    conn.execute_batch("ALTER TABLE chart_sync_state DROP COLUMN contexts_pruned")
        .unwrap();
    let e = read_head(&conn, USER).unwrap_err();
    assert!(schema_missing(&e));
    let other = AppError::Database(rusqlite::Error::QueryReturnedNoRows);
    assert!(!schema_missing(&other));
}
