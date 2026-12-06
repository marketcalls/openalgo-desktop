//! A save merged per part and the summary (web
//! `test/test_chart_sync_service.py`). Where the web patches `LIMITS` or
//! `REMOVED_MAX`, these tests pass smaller [`Caps`]; where it patches
//! `write_save` to prove a save wrote nothing, they compare every row
//! before and after.

use super::save::{save_within, Caps, SaveResult};
use crate::trading::chart_sync::document::{check_save, read_body, workspace_fingerprint};
use crate::trading::chart_sync::store::{self, MetaQuery};
use crate::trading::chart_sync::testkit::db;
use crate::trading::chart_sync::tree::{canonical, parse_stored};
use crate::trading::chart_sync::{ChartSyncError, Key};
use chrono::{DateTime, Duration, Utc};
use rusqlite::Connection;
use serde_json::{json, Value};
use std::collections::BTreeMap;

mod reply;

const USER: &str = "trader";
const WRITER: &str = "q2Jx0bE1n9wYxk3a";
const WS_A: &str = "ws:0c4e7d21a9b3f655";
const WS_B: &str = "ws:5b1d00e7c2aa9f13";

fn t0() -> DateTime<Utc> {
    DateTime::parse_from_rfc3339("2026-11-28T11:12:40Z")
        .unwrap()
        .with_timezone(&Utc)
}

/// A fixture as a value, its lone surrogate (`put_replace.json` holds one)
/// read as U+FFFD, as the save's own read does.
fn fixture(name: &str) -> Value {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/chart_sync")
        .join(name);
    let bytes = std::fs::read(path).unwrap();
    serde_json::from_slice(&crate::trading::chart_sync::tree::repair_lone_surrogates(
        &bytes,
    ))
    .unwrap()
}

fn first_run_body() -> Value {
    fixture("put_first_run.json")
}

fn workspace() -> Value {
    first_run_body()["workspace"].clone()
}

fn doc(ids: &[&str]) -> Value {
    let drawings: Vec<Value> = ids
        .iter()
        .map(|i| json!({"id": i, "tool": "trendline"}))
        .collect();
    json!({"version": 2, "drawings": drawings})
}

fn empty() -> Value {
    json!({"version": 2, "drawings": []})
}

fn body(mode: &str, parts: Value) -> Value {
    let mut b = json!({"mode": mode, "writer": WRITER, "library": "2.7.5"});
    for (k, v) in parts.as_object().unwrap() {
        b[k] = v.clone();
    }
    b
}

fn replace(parts: Value) -> Value {
    body("replace", parts)
}

fn save_full(
    conn: &Connection,
    b: &Value,
    when: DateTime<Utc>,
    user: &str,
    caps: Caps,
) -> Result<SaveResult, ChartSyncError> {
    let request = check_save(read_body(&serde_json::to_vec(b).unwrap()).unwrap(), &[]).unwrap();
    save_within(conn, user, &request, ("1.0.11", when), caps)
}

fn save(conn: &Connection, b: &Value, when: DateTime<Utc>) -> SaveResult {
    save_full(conn, b, when, USER, Caps::DESIGN).unwrap()
}

fn save_capped(conn: &Connection, b: &Value, when: DateTime<Utc>, caps: Caps) -> SaveResult {
    save_full(conn, b, when, USER, caps).unwrap()
}

fn first_run(conn: &Connection) -> SaveResult {
    save(conn, &first_run_body(), t0())
}

fn key(c: &str, p: &str, i: &str) -> Key {
    (c.into(), p.into(), i.into())
}

fn sorted(mut keys: Vec<Key>) -> Vec<Key> {
    keys.sort();
    keys
}

/// Every stored drawings row: (document, changed_at).
fn rows(conn: &Connection) -> BTreeMap<Key, (Value, String)> {
    let mut stmt = conn
        .prepare("SELECT context, pane, instrument, document, changed_at FROM chart_sync_drawings WHERE username = ?1")
        .unwrap();
    let rows = stmt
        .query_map([USER], |r| {
            Ok((
                (r.get(0)?, r.get(1)?, r.get(2)?),
                (
                    serde_json::from_str(&r.get::<_, String>(3)?).unwrap(),
                    r.get(4)?,
                ),
            ))
        })
        .unwrap();
    rows.map(|r| r.unwrap()).collect()
}

fn sum(conn: &Connection) -> i64 {
    store::non_empty_bytes(conn, USER).unwrap()
}

fn bytes_hold(conn: &Connection) {
    assert_eq!(
        store::read_head(conn, USER)
            .unwrap()
            .unwrap()
            .drawings_bytes,
        sum(conn)
    );
}

fn removed(r: &SaveResult) -> Vec<Value> {
    r.removed.clone()
}

/// Web test_the_first_run_fixture_on_an_empty_store_stores_everything
#[test]
fn the_first_run_fixture_on_an_empty_store_stores_everything() {
    let (_d, db) = db();
    let conn = db.conn().unwrap();
    let result = first_run(&conn);

    let id = result.store_id.clone().unwrap();
    assert!(id.len() == 16 && id.bytes().all(|b| b.is_ascii_hexdigit()));
    assert_eq!(
        (result.revision, result.saved_at.as_deref()),
        (1, Some("2026-11-28T11:12:40Z"))
    );
    assert_eq!(
        (result.workspace, result.preferences, result.custom_ids),
        ("taken", "taken", "absent")
    );
    assert_eq!(
        sorted(result.taken.clone()),
        [
            key("grid", "p0", "NSE:INFY"),
            key("grid", "p0", "NSE_INDEX:NIFTY"),
            key("grid", "p1", "NSE:M%26M")
        ]
    );
    assert!(result.kept.is_empty() && result.skipped.is_empty() && result.removed.is_empty());
    assert_eq!(
        rows(&conn).keys().cloned().collect::<Vec<_>>(),
        sorted(result.taken.clone())
    );
    let head = store::read_head(&conn, USER).unwrap().unwrap();
    assert_eq!(head.store_id, id);
    assert_eq!(head.workspace_context.as_deref(), Some("grid"));
    let texts = store::read_head_texts(&conn, USER).unwrap().unwrap();
    assert_eq!(
        serde_json::from_str::<Value>(&texts.workspace.unwrap()).unwrap(),
        workspace()
    );
    assert_eq!(
        serde_json::to_value(&head.workspace_panes).unwrap(),
        json!([{"id": "p0", "instrument": "NSE_INDEX:NIFTY"}, {"id": "p1", "instrument": "NSE:M%26M"}])
    );
    assert_eq!(head.writer_id.as_deref(), Some(WRITER));
    assert_eq!(head.writer_library.as_deref(), Some("2.7.5"));
    assert_eq!(head.writer_openalgo.as_deref(), Some("1.0.11"));
    assert_eq!(
        head.contexts_seen,
        BTreeMap::from([("grid".into(), "2026-11-28T11:12:40Z".into())])
    );
    bytes_hold(&conn);
    let data = result.to_json(false);
    let taken: Vec<Value> = result
        .taken
        .iter()
        .map(|(c, p, i)| json!([c, p, i]))
        .collect();
    assert_eq!(data["taken"], json!(taken));
}

/// Web test_the_same_body_again_stores_nothing_and_keeps_the_revision
#[test]
fn the_same_body_again_stores_nothing_and_keeps_the_revision() {
    let (_d, db) = db();
    let conn = db.conn().unwrap();
    let first = first_run(&conn);
    let before = rows(&conn);

    let again = save(&conn, &first_run_body(), t0() + Duration::minutes(1));

    assert_eq!(again.revision, 1);
    assert_eq!(again.store_id, first.store_id);
    assert_eq!(again.saved_at.as_deref(), Some("2026-11-28T11:12:40Z"));
    assert_eq!((again.workspace, again.preferences), ("same", "same"));
    assert_eq!(sorted(again.taken), sorted(first.taken));
    assert!(again.kept.is_empty());
    assert_eq!(rows(&conn), before);
    assert_eq!(
        store::read_head(&conn, USER)
            .unwrap()
            .unwrap()
            .saved_at
            .as_deref(),
        Some("2026-11-28T11:12:40Z")
    );
}

/// Web test_another_selected_pane_is_the_same_and_another_context_is_a_change
#[test]
fn another_selected_pane_is_the_same_and_another_context_is_a_change() {
    let (_d, db) = db();
    let conn = db.conn().unwrap();
    first_run(&conn);
    let mut b = first_run_body();
    b["mode"] = json!("replace");
    b["workspace"]["activePaneId"] = json!("p1");
    let same = save(&conn, &b, t0());
    assert_eq!((same.workspace, same.revision), ("same", 1));

    b["workspace_context"] = json!("draft");
    let result = save(&conn, &b, t0() + Duration::minutes(1));

    assert_eq!((result.workspace, result.revision), ("taken", 2));
    let head = store::read_head(&conn, USER).unwrap().unwrap();
    assert_eq!(head.workspace_context.as_deref(), Some("draft"));
    let ws = parse_stored(&canonical(&b["workspace"])).unwrap();
    assert_eq!(
        head.workspace_sha,
        Some(workspace_fingerprint(Some("draft"), &ws))
    );
}

/// Web test_a_context_alone_is_a_stored_change_with_a_new_fingerprint
#[test]
fn a_context_alone_is_a_stored_change_with_a_new_fingerprint() {
    let (_d, db) = db();
    let conn = db.conn().unwrap();
    first_run(&conn);

    let result = save(
        &conn,
        &replace(json!({"workspace_context": WS_A})),
        t0() + Duration::minutes(1),
    );

    assert_eq!((result.workspace, result.revision), ("absent", 2));
    let head = store::read_head(&conn, USER).unwrap().unwrap();
    assert_eq!(head.workspace_context.as_deref(), Some(WS_A));
    let texts = store::read_head_texts(&conn, USER).unwrap().unwrap();
    assert_eq!(
        serde_json::from_str::<Value>(&texts.workspace.unwrap()).unwrap(),
        workspace()
    );
    let ws = parse_stored(&canonical(&workspace())).unwrap();
    assert_eq!(
        head.workspace_sha,
        Some(workspace_fingerprint(Some(WS_A), &ws))
    );
    assert!(head.contexts_seen.contains_key(WS_A));

    // A skipped workspace still carries its context.
    let b = replace(json!({"workspace_context": "draft", "workspace": {"panes": "not a list"}}));
    let result = save(&conn, &b, t0() + Duration::minutes(2));
    assert_eq!((result.workspace, result.revision), ("invalid", 3));
    assert_eq!(
        store::read_head(&conn, USER)
            .unwrap()
            .unwrap()
            .workspace_context
            .as_deref(),
        Some("draft")
    );
}

/// Web test_the_replace_fixture_updates_deletes_adds_and_keeps
#[test]
fn the_replace_fixture_updates_deletes_adds_and_keeps() {
    let (_d, db) = db();
    let conn = db.conn().unwrap();
    first_run(&conn);
    let b = replace(json!({
        "workspace_context": "grid",
        "drawings": {
            "grid": {"p0": {"NSE:SBIN": doc(&["s1"])}},
            WS_B: {"p0": {"NSE:TCS": doc(&["b1"])}, "p1": {"NSE:A": doc(&["b2"])}},
        }
    }));
    save(&conn, &b, t0() + Duration::minutes(1));
    let head = store::read_head(&conn, USER).unwrap().unwrap();
    assert_eq!(head.revision, 2);

    let replace_body = fixture("put_replace.json");
    assert_ne!(replace_body["store_id"], json!(head.store_id));
    let result = save(&conn, &replace_body, t0() + Duration::minutes(2));

    assert_eq!(result.revision, 3);
    assert_eq!(result.store_id.as_deref(), Some(head.store_id.as_str()));
    assert_eq!(
        sorted(result.taken.clone()),
        [
            key("grid", "p0", "NSE:INFY"),
            key("grid", "p0", "NSE:SBIN"),
            key(WS_A, "p0", "NSE:TCS")
        ]
    );
    assert_eq!(
        removed(&result),
        [json!({"context": WS_B, "reason": "deleted_context"})]
    );
    let rows = rows(&conn);
    assert_eq!(
        rows.keys().cloned().collect::<Vec<_>>(),
        [
            key("grid", "p0", "NSE:INFY"),
            key("grid", "p0", "NSE_INDEX:NIFTY"),
            key("grid", "p1", "NSE:M%26M"),
            key(WS_A, "p0", "NSE:TCS"),
        ]
    );
    // Desktop: the lone surrogate is stored as U+FFFD (design section 3.1).
    let label = &rows[&key("grid", "p0", "NSE:INFY")].0["drawings"][0]["text"]["value"];
    assert_eq!(label, "Breakout \u{fffd}");
    let head = store::read_head(&conn, USER).unwrap().unwrap();
    assert_eq!(head.workspace_context.as_deref(), Some("grid"));
    assert!(!head.contexts_seen.contains_key(WS_B));
    bytes_hold(&conn);
}

/// Web test_delete_contexts_is_checked_against_the_bodys_context
#[test]
fn delete_contexts_is_checked_against_the_bodys_context() {
    let (_d, db) = db();
    let conn = db.conn().unwrap();
    let b = replace(json!({"workspace_context": WS_A, "workspace": workspace(),
        "drawings": {WS_A: {"p0": {"NSE:TCS": doc(&["w"])}}}}));
    save(&conn, &b, t0());

    // The context on screen after this body is "draft", so the stored one goes.
    let b = replace(json!({"workspace_context": "draft", "delete_contexts": [WS_A]}));
    let result = save(&conn, &b, t0() + Duration::minutes(1));
    assert_eq!(
        removed(&result),
        [json!({"context": WS_A, "reason": "deleted_context"})]
    );
    assert!(rows(&conn).is_empty());

    // The context on screen after the body is never deleted, nor is grid.
    let b = replace(
        json!({"drawings": {"draft": {"p0": {"NSE:X": doc(&["x"])}}, "grid": {"p0": {"NSE:G": doc(&["g"])}}}}),
    );
    save(&conn, &b, t0() + Duration::minutes(2));
    let b = replace(json!({"workspace_context": "draft", "delete_contexts": ["draft", "grid"]}));
    let result = save(&conn, &b, t0() + Duration::minutes(3));
    assert!(result.removed.is_empty());
    assert_eq!(
        rows(&conn).keys().cloned().collect::<Vec<_>>(),
        [key("draft", "p0", "NSE:X"), key("grid", "p0", "NSE:G")]
    );
}

/// Web test_changed_at_moves_only_when_the_content_changes
#[test]
fn changed_at_moves_only_when_the_content_changes() {
    let (_d, db) = db();
    let conn = db.conn().unwrap();
    first_run(&conn);
    let nifty = first_run_body()["drawings"]["grid"]["p0"]["NSE_INDEX:NIFTY"].clone();
    let b = replace(
        json!({"drawings": {"grid": {"p0": {"NSE_INDEX:NIFTY": nifty, "NSE:INFY": doc(&["i"])}}}}),
    );

    save(&conn, &b, t0() + Duration::hours(1));

    let rows = rows(&conn);
    assert_eq!(
        rows[&key("grid", "p0", "NSE_INDEX:NIFTY")].1,
        "2026-11-28T11:12:40Z"
    );
    assert_eq!(
        rows[&key("grid", "p0", "NSE:INFY")].1,
        "2026-11-28T12:12:40Z"
    );
}

/// Web test_the_revision_grows_by_exactly_one_per_stored_change
#[test]
fn the_revision_grows_by_exactly_one_per_stored_change() {
    let (_d, db) = db();
    let conn = db.conn().unwrap();
    let mut revisions = vec![first_run(&conn).revision];
    for minute in 1..6 {
        let b = replace(
            json!({"drawings": {"grid": {"p0": {"NSE:INFY": doc(&[&format!("d{}", minute)])}}}}),
        );
        revisions.push(save(&conn, &b, t0() + Duration::minutes(minute)).revision);
        revisions.push(
            save(
                &conn,
                &b,
                t0() + Duration::minutes(minute) + Duration::seconds(30),
            )
            .revision,
        );
    }
    assert_eq!(revisions, [1, 2, 2, 3, 3, 4, 4, 5, 5, 6, 6]);
}

/// Web test_a_null_deletes_and_entries_the_body_does_not_name_are_kept
#[test]
fn a_null_deletes_and_entries_the_body_does_not_name_are_kept() {
    let (_d, db) = db();
    let conn = db.conn().unwrap();
    first_run(&conn);

    let result = save(
        &conn,
        &replace(json!({"drawings": {"grid": {"p0": {"NSE:INFY": null, "NSE:NEVER": null}}}})),
        t0(),
    );

    assert_eq!(result.revision, 2);
    assert_eq!(
        sorted(result.taken),
        [
            key("grid", "p0", "NSE:INFY"),
            key("grid", "p0", "NSE:NEVER")
        ]
    );
    assert_eq!(
        rows(&conn).keys().cloned().collect::<Vec<_>>(),
        [
            key("grid", "p0", "NSE_INDEX:NIFTY"),
            key("grid", "p1", "NSE:M%26M")
        ]
    );

    // A null for an entry the store does not hold changes nothing.
    let again = save(
        &conn,
        &replace(json!({"drawings": {"grid": {"p0": {"NSE:NEVER": null}}}})),
        t0(),
    );
    assert_eq!(again.revision, 2);
}

/// Web test_skipped_parts_and_entries_are_reported_and_the_rest_stores
#[test]
fn skipped_parts_and_entries_are_reported_and_the_rest_stores() {
    let (_d, db) = db();
    let conn = db.conn().unwrap();
    let mut b = first_run_body();
    b["preferences"] = json!({"theme": "dark"});
    b["drawings"]["grid"]["p0"]["NSE:V4"] = json!({"version": 4, "drawings": []});

    let result = save(&conn, &b, t0());

    assert_eq!((result.workspace, result.preferences), ("taken", "invalid"));
    assert_eq!(
        serde_json::to_value(&result.skipped).unwrap(),
        json!([{"context": "grid", "pane": "p0", "instrument": "NSE:V4", "reason": "unsupported_version"}])
    );
    assert_eq!(result.taken.len(), 3);
}

/// Web test_a_first_run_onto_a_stored_setup_adds_only_what_the_store_lacks
#[test]
fn a_first_run_onto_a_stored_setup_adds_only_what_the_store_lacks() {
    let (_d, db) = db();
    let conn = db.conn().unwrap();
    first_run(&conn);
    let stored = store::read_head_texts(&conn, USER).unwrap().unwrap();
    let mut other = first_run_body();
    other["writer"] = json!("anotherBrowser01");
    other["workspace"]["panes"][0]["interval"] = json!("1h");
    other["preferences"]["timeframes"]["favorites"] = json!(["D"]);
    other["custom_ids"] = json!({"ema": "my_ema.js"});
    other["drawings"]["grid"]["p0"]["NSE_INDEX:NIFTY"]["drawings"][0]["style"]["color"] =
        json!("#000000");
    other["drawings"]["grid"]["p0"]["NSE:SBIN"] = doc(&["new"]);
    other["drawings"]["grid"]["p0"]["NSE:GONE"] = Value::Null;

    let result = save(&conn, &other, t0() + Duration::minutes(5));

    assert_eq!(
        (result.workspace, result.preferences, result.custom_ids),
        ("kept", "kept", "taken")
    );
    assert_eq!(
        sorted(result.taken),
        [
            key("grid", "p0", "NSE:GONE"),
            key("grid", "p0", "NSE:INFY"),
            key("grid", "p0", "NSE:SBIN"),
            key("grid", "p1", "NSE:M%26M")
        ]
    );
    assert_eq!(result.kept, [key("grid", "p0", "NSE_INDEX:NIFTY")]);
    let head = store::read_head_texts(&conn, USER).unwrap().unwrap();
    assert_eq!(
        (head.workspace, head.workspace_context, head.preferences),
        (
            stored.workspace,
            stored.workspace_context,
            stored.preferences
        )
    );
    assert_eq!(
        serde_json::from_str::<Value>(&head.custom_ids.unwrap()).unwrap(),
        json!({"ema": "my_ema.js"})
    );
    let rows = rows(&conn);
    assert_eq!(
        rows[&key("grid", "p0", "NSE_INDEX:NIFTY")].0["drawings"][0]["style"]["color"],
        "#f23645"
    );
    assert!(rows.contains_key(&key("grid", "p0", "NSE:SBIN")));
}

fn restore_body(id: &str, acked: &str) -> Value {
    body(
        "first_run",
        json!({
            "workspace_context": "grid", "workspace": workspace(),
            "drawings": {"grid": {"p0": {"NSE:INFY": doc(&[id])}}},
            "acked_at": {"grid": {"p0": {"NSE:INFY": acked}}},
        }),
    )
}

/// Web test_acked_at_newer_than_the_stored_copy_replaces_it_and_keeps_that_time
#[test]
fn acked_at_newer_than_the_stored_copy_replaces_it_and_keeps_that_time() {
    let (_d, db) = db();
    let conn = db.conn().unwrap();
    let two_days_ago = t0() - Duration::days(2);
    save(
        &conn,
        &replace(json!({"drawings": {"grid": {"p0": {"NSE:INFY": doc(&["stored"])}}}})),
        two_days_ago,
    );
    save(
        &conn,
        &replace(json!({"workspace_context": "grid", "workspace": workspace()})),
        two_days_ago,
    );

    let newer = save(
        &conn,
        &restore_body("restored", "2026-11-27T09:00:00Z"),
        t0(),
    );
    assert_eq!(newer.taken, [key("grid", "p0", "NSE:INFY")]);
    let (stored, changed_at) = rows(&conn)[&key("grid", "p0", "NSE:INFY")].clone();
    assert_eq!(stored, doc(&["restored"]));
    assert_eq!(changed_at, "2026-11-27T09:00:00Z");

    let older = save(
        &conn,
        &restore_body("older", "2026-11-26T09:00:00Z"),
        t0() + Duration::minutes(1),
    );
    assert_eq!(older.kept, [key("grid", "p0", "NSE:INFY")]);
    assert_eq!(
        rows(&conn)[&key("grid", "p0", "NSE:INFY")].0,
        doc(&["restored"])
    );
}

/// Web test_two_browsers_restoring_end_with_the_newer_acknowledged_copy
#[test]
fn two_browsers_restoring_end_with_the_newer_acknowledged_copy() {
    for newer_last in [true, false] {
        let (_d, db) = db();
        let conn = db.conn().unwrap();
        let one = restore_body("browser-one", "2026-11-25T10:00:00Z");
        let two = restore_body("browser-two", "2026-11-26T10:00:00Z");
        let bodies = if newer_last { [one, two] } else { [two, one] };
        for (i, b) in bodies.iter().enumerate() {
            save(&conn, b, t0() + Duration::minutes(i as i64));
        }
        let (stored, changed_at) = rows(&conn)[&key("grid", "p0", "NSE:INFY")].clone();
        assert_eq!(stored, doc(&["browser-two"]));
        assert_eq!(changed_at, "2026-11-26T10:00:00Z");
    }
}

/// Web test_an_acknowledgement_from_the_future_is_taken_as_now
#[test]
fn an_acknowledgement_from_the_future_is_taken_as_now() {
    let (_d, db) = db();
    let conn = db.conn().unwrap();
    save(&conn, &restore_body("x", "2027-01-01T00:00:00Z"), t0());
    assert_eq!(
        rows(&conn)[&key("grid", "p0", "NSE:INFY")].1,
        "2026-11-28T11:12:40Z"
    );
}

/// Web test_mirror_deletes_what_present_does_not_list_in_that_pane_only
#[test]
fn mirror_deletes_what_present_does_not_list_in_that_pane_only() {
    let (_d, db) = db();
    let conn = db.conn().unwrap();
    first_run(&conn);
    let b = replace(json!({"drawings": {
        "grid": {"p0": {"NSE:OLD": doc(&["o"])}, "p1": {"NSE:OTHER": doc(&["p"])}},
        WS_A: {"p0": {"NSE:W": doc(&["w"])}},
    }}));
    save(&conn, &b, t0() + Duration::minutes(1));

    let b = body(
        "mirror",
        json!({
            "drawings": {"grid": {"p0": {"NSE:NEW": doc(&["n"])}}},
            "present": {"grid": {"p0": ["NSE_INDEX:NIFTY", "NSE:NEW"]}},
        }),
    );
    let result = save(&conn, &b, t0() + Duration::minutes(2));

    let mut gone = removed(&result);
    gone.sort_by_key(|v| v["instrument"].as_str().unwrap_or_default().to_string());
    assert_eq!(
        gone,
        [
            json!({"context": "grid", "pane": "p0", "instrument": "NSE:INFY", "reason": "mirror"}),
            json!({"context": "grid", "pane": "p0", "instrument": "NSE:OLD", "reason": "mirror"}),
        ]
    );
    assert_eq!(
        rows(&conn).keys().cloned().collect::<Vec<_>>(),
        [
            key("grid", "p0", "NSE:NEW"),
            key("grid", "p0", "NSE_INDEX:NIFTY"),
            key("grid", "p1", "NSE:M%26M"),
            key("grid", "p1", "NSE:OTHER"),
            key(WS_A, "p0", "NSE:W"),
        ]
    );
    bytes_hold(&conn);
}

/// `count` non-empty instruments in grid/p2, oldest first, 1,000 a save.
fn fill_pane(conn: &Connection, count: usize, start: DateTime<Utc>) {
    for offset in (0..count).step_by(1_000) {
        let mut pane = serde_json::Map::new();
        for i in offset..count.min(offset + 1_000) {
            pane.insert(format!("NSE:S{}", i), doc(&[&format!("d{}", i)]));
        }
        let b = replace(json!({"drawings": {"grid": {"p2": pane}}}));
        save(conn, &b, start + Duration::minutes((offset / 1_000) as i64));
    }
}

/// Web test_the_two_thousand_and_first_instrument_evicts_the_oldest
#[test]
fn the_two_thousand_and_first_instrument_evicts_the_oldest() {
    let (_d, db) = db();
    let conn = db.conn().unwrap();
    fill_pane(&conn, 2_000, t0());
    // An empty document does not count.
    save(
        &conn,
        &replace(json!({"drawings": {"grid": {"p2": {"NSE:EMPTY": empty()}}}})),
        t0() + Duration::hours(1),
    );
    assert_eq!(rows(&conn).len(), 2_001);

    let result = save(
        &conn,
        &replace(json!({"drawings": {"grid": {"p2": {"NSE:NEXT": doc(&["n"])}}}})),
        t0() + Duration::hours(2),
    );

    assert_eq!(result.taken, [key("grid", "p2", "NSE:NEXT")]);
    assert_eq!(
        removed(&result),
        [json!({"context": "grid", "pane": "p2", "instrument": "NSE:S0", "reason": "evicted"})]
    );
    let rows = rows(&conn);
    assert!(!rows.contains_key(&key("grid", "p2", "NSE:S0")));
    assert!(rows.contains_key(&key("grid", "p2", "NSE:EMPTY")));
    assert_eq!(
        store::count_non_empty(&conn, USER, "grid", "p2").unwrap(),
        2_000
    );
    bytes_hold(&conn);
}

fn size(v: &Value) -> i64 {
    canonical(v).len() as i64
}

fn bytes_cap(stored_drawings: i64) -> Caps {
    Caps {
        stored_drawings,
        ..Caps::DESIGN
    }
}

/// Web test_past_the_stored_budget_the_oldest_go_but_never_a_pane_on_screen
#[test]
fn past_the_stored_budget_the_oldest_go_but_never_a_pane_on_screen() {
    let (_d, db) = db();
    let conn = db.conn().unwrap();
    first_run(&conn);
    let protected = sum(&conn);
    let unit = size(&doc(&["x0001"]));
    let caps = bytes_cap(protected + 2 * unit);
    for (i, id) in ["x0001", "x0002"].iter().enumerate() {
        let b =
            replace(json!({"drawings": {"grid": {"p3": {format!("NSE:X{}", i + 1): doc(&[id])}}}}));
        save_capped(&conn, &b, t0() + Duration::minutes(i as i64 + 1), caps);
    }
    assert_eq!(sum(&conn), protected + 2 * unit);

    let mut ws = workspace();
    ws["panes"][1]["interval"] = json!("1h");
    let b = replace(
        json!({"workspace_context": "grid", "workspace": ws, "drawings": {"grid": {"p3": {"NSE:X3": doc(&["x0003"])}}}}),
    );
    let result = save_capped(&conn, &b, t0() + Duration::minutes(3), caps);

    assert_eq!(result.workspace, "taken");
    assert_eq!(result.taken, [key("grid", "p3", "NSE:X3")]);
    // The first-run entries are older but are each pane's current instrument.
    assert_eq!(
        removed(&result),
        [json!({"context": "grid", "pane": "p3", "instrument": "NSE:X1", "reason": "evicted"})]
    );
    assert_eq!(sum(&conn), protected + 2 * unit);
    bytes_hold(&conn);
}

/// Web test_with_nothing_left_to_evict_the_new_entries_are_over_budget
#[test]
fn with_nothing_left_to_evict_the_new_entries_are_over_budget() {
    let (_d, db) = db();
    let conn = db.conn().unwrap();
    first_run(&conn);
    let protected = sum(&conn);
    let mut ws = workspace();
    ws["panes"][0]["interval"] = json!("1h");
    let b = replace(
        json!({"workspace_context": "grid", "workspace": ws, "drawings": {
        "grid": {"p3": {"NSE:BIG": doc(&["too-big-to-fit"])}, "p0": {"NSE:INFY": doc(&["i"])}}}}),
    );

    let result = save_capped(
        &conn,
        &b,
        t0() + Duration::minutes(1),
        bytes_cap(protected + 10),
    );

    assert_eq!((result.workspace, result.revision), ("taken", 2));
    assert!(result.removed.is_empty());
    let skipped: BTreeMap<Key, &str> = result.skipped.iter().map(|s| (s.key(), s.reason)).collect();
    assert_eq!(
        skipped,
        BTreeMap::from([
            (key("grid", "p0", "NSE:INFY"), "over_budget"),
            (key("grid", "p3", "NSE:BIG"), "over_budget")
        ])
    );
    assert!(!rows(&conn).contains_key(&key("grid", "p3", "NSE:BIG")));
    assert_eq!(sum(&conn), protected);
    bytes_hold(&conn);
}

/// Web test_a_save_whose_every_entry_is_over_budget_stores_nothing_and_keeps_the_revision
#[test]
fn a_save_whose_every_entry_is_over_budget_stores_nothing_and_keeps_the_revision() {
    for by_bytes in [true, false] {
        let (_d, db) = db();
        let conn = db.conn().unwrap();
        let first = first_run(&conn);
        let (k, d, caps) = if by_bytes {
            // Bigger than everything stored, so no eviction could make room.
            let big = "h".repeat(sum(&conn) as usize);
            (
                key("grid", "p3", "NSE:BIG"),
                doc(&[&big]),
                bytes_cap(sum(&conn)),
            )
        } else {
            // p1 holds one document, its current instrument, never evicted.
            (
                key("grid", "p1", "NSE:NEW"),
                doc(&["n"]),
                Caps {
                    instruments: 1,
                    ..Caps::DESIGN
                },
            )
        };
        let before = rows(&conn);

        let b = replace(json!({"drawings": {k.0.clone(): {k.1.clone(): {k.2.clone(): d}}}}));
        let result = save_capped(&conn, &b, t0() + Duration::minutes(1), caps);

        assert_eq!(
            (result.revision, result.store_id.clone()),
            (1, first.store_id.clone())
        );
        assert_eq!(result.saved_at.as_deref(), Some("2026-11-28T11:12:40Z"));
        assert!(result.taken.is_empty() && result.kept.is_empty() && result.removed.is_empty());
        assert_eq!(
            serde_json::to_value(&result.skipped).unwrap(),
            json!([{"context": k.0, "pane": k.1, "instrument": k.2, "reason": "over_budget"}])
        );
        let head = store::read_head(&conn, USER).unwrap().unwrap();
        assert_eq!(
            (head.revision, head.saved_at.as_deref()),
            (1, Some("2026-11-28T11:12:40Z"))
        );
        assert_eq!(rows(&conn), before);
        bytes_hold(&conn);
    }
}

/// Web test_evictions_are_not_spent_on_an_entry_that_cannot_fit_anyway
#[test]
fn evictions_are_not_spent_on_an_entry_that_cannot_fit_anyway() {
    let (_d, db) = db();
    let conn = db.conn().unwrap();
    first_run(&conn);
    let caps = bytes_cap(sum(&conn) + size(&doc(&["s"])));
    save_capped(
        &conn,
        &replace(json!({"drawings": {"grid": {"p3": {"NSE:SMALL": doc(&["s"])}}}})),
        t0() + Duration::minutes(1),
        caps,
    );

    let b = replace(
        json!({"drawings": {"grid": {"p3": {"NSE:HUGE": doc(&[&"h".repeat(200)])}}, "draft": {"p0": {"NSE:T": empty()}}}}),
    );
    let result = save_capped(&conn, &b, t0() + Duration::minutes(2), caps);

    assert_eq!(
        serde_json::to_value(&result.skipped).unwrap(),
        json!([{"context": "grid", "pane": "p3", "instrument": "NSE:HUGE", "reason": "over_budget"}])
    );
    assert!(result.removed.is_empty());
    assert!(rows(&conn).contains_key(&key("grid", "p3", "NSE:SMALL")));
}

/// Web test_an_empty_document_is_pruned_thirty_days_after_it_became_empty
#[test]
fn an_empty_document_is_pruned_thirty_days_after_it_became_empty() {
    let (_d, db) = db();
    let conn = db.conn().unwrap();
    save(
        &conn,
        &replace(json!({"drawings": {"grid": {"p0": {"NSE:OLD": empty()}}}})),
        t0() - Duration::days(31),
    );
    save(
        &conn,
        &replace(json!({"drawings": {"grid": {"p0": {"NSE:RECENT": empty()}}}})),
        t0() - Duration::days(29),
    );

    let result = save(
        &conn,
        &replace(json!({"drawings": {"grid": {"p1": {"NSE:A": doc(&["a"])}}}})),
        t0(),
    );

    assert_eq!(
        removed(&result),
        [
            json!({"context": "grid", "pane": "p0", "instrument": "NSE:OLD", "reason": "pruned_empty"})
        ]
    );
    assert_eq!(
        rows(&conn).keys().cloned().collect::<Vec<_>>(),
        [key("grid", "p0", "NSE:RECENT"), key("grid", "p1", "NSE:A")]
    );
}

fn summary_at(conn: &Connection, now: DateTime<Utc>) -> Value {
    let head = store::read_head(conn, USER).unwrap();
    super::summary::summary(head.as_ref(), now, false)
}

/// Web test_a_context_not_seen_for_ninety_days_is_pruned_but_never_grid
#[test]
fn a_context_not_seen_for_ninety_days_is_pruned_but_never_grid() {
    let (_d, db) = db();
    let conn = db.conn().unwrap();
    let days = |n: i64| t0() - Duration::days(n);
    // grid is on screen 400 days ago and never again.
    save(
        &conn,
        &replace(
            json!({"workspace_context": "grid", "workspace": workspace(), "drawings": {"grid": {"p0": {"NSE:G": doc(&["g"])}}}}),
        ),
        days(400),
    );
    save(
        &conn,
        &replace(json!({"workspace_context": "draft"})),
        days(399),
    );
    // WS_B only ever carries entries, which is enough to count as seen.
    save(
        &conn,
        &replace(json!({"drawings": {WS_B: {"p0": {"NSE:B": doc(&["b"])}}}})),
        days(95),
    );
    // WS_A is on screen 91 days ago, then never again.
    save(
        &conn,
        &replace(
            json!({"workspace_context": WS_A, "drawings": {WS_A: {"p0": {"NSE:W": doc(&["w"])}}}}),
        ),
        days(91),
    );
    save(
        &conn,
        &replace(
            json!({"workspace_context": "draft", "drawings": {WS_B: {"p0": {"NSE:B2": doc(&["b2"])}}}}),
        ),
        days(2),
    );

    let result = save(
        &conn,
        &replace(
            json!({"workspace_context": "draft", "drawings": {"draft": {"p0": {"NSE:D": doc(&["d"])}}}}),
        ),
        t0(),
    );

    assert_eq!(
        removed(&result),
        [json!({"context": WS_A, "reason": "pruned_context"})]
    );
    let contexts: std::collections::BTreeSet<String> =
        rows(&conn).keys().map(|k| k.0.clone()).collect();
    assert_eq!(
        contexts,
        ["draft", "grid", WS_B]
            .iter()
            .map(|c| c.to_string())
            .collect()
    );
    assert_eq!(
        summary_at(&conn, t0())["pruned_contexts"],
        json!({WS_A: "2026-11-28T11:12:40Z"})
    );
    assert_eq!(
        summary_at(&conn, t0() + Duration::days(91))["pruned_contexts"],
        json!({})
    );
    assert!(!store::read_head(&conn, USER)
        .unwrap()
        .unwrap()
        .contexts_seen
        .contains_key(WS_A));
    bytes_hold(&conn);
}

/// Web test_the_seventeenth_context_drops_the_one_seen_least_recently
#[test]
fn the_seventeenth_context_drops_the_one_seen_least_recently() {
    let (_d, db) = db();
    let conn = db.conn().unwrap();
    save(
        &conn,
        &replace(
            json!({"workspace_context": "grid", "workspace": workspace(), "drawings": {"grid": {"p0": {"NSE:G": doc(&["g"])}}}}),
        ),
        t0() - Duration::days(60),
    );
    let contexts: Vec<String> = (0..16).map(|i| format!("ws:{:016x}", i)).collect();
    for (i, c) in contexts[..15].iter().enumerate() {
        save(
            &conn,
            &replace(json!({"drawings": {c.clone(): {"p0": {"NSE:A": doc(&[c])}}}})),
            t0() - Duration::days(50 - i as i64),
        );
    }
    assert_eq!(
        store::read_head(&conn, USER)
            .unwrap()
            .unwrap()
            .contexts_seen
            .len(),
        16
    );

    let result = save(
        &conn,
        &replace(json!({"drawings": {contexts[15].clone(): {"p0": {"NSE:A": doc(&["new"])}}}})),
        t0(),
    );

    assert_eq!(
        removed(&result),
        [json!({"context": contexts[0], "reason": "dropped_context"})]
    );
    let seen = store::read_head(&conn, USER)
        .unwrap()
        .unwrap()
        .contexts_seen;
    assert_eq!(seen.len(), 16);
    assert!(seen.contains_key("grid") && !seen.contains_key(&contexts[0]));
    assert_eq!(
        summary_at(&conn, t0())["pruned_contexts"],
        json!({contexts[0].clone(): "2026-11-28T11:12:40Z"})
    );
    bytes_hold(&conn);
}

/// Web test_the_removed_list_is_capped_and_counts_the_rest
#[test]
fn the_removed_list_is_capped_and_counts_the_rest() {
    let (_d, db) = db();
    let conn = db.conn().unwrap();
    let mut pane = serde_json::Map::new();
    for i in 0..5 {
        pane.insert(format!("NSE:E{}", i), empty());
    }
    save(
        &conn,
        &replace(json!({"drawings": {"grid": {"p0": pane}}})),
        t0() - Duration::days(40),
    );

    let caps = Caps {
        removed: 2,
        ..Caps::DESIGN
    };
    let result = save_capped(
        &conn,
        &replace(json!({"drawings": {"grid": {"p1": {"NSE:A": doc(&["a"])}}}})),
        t0(),
        caps,
    );

    assert_eq!((result.removed.len(), result.removed_more), (2, 3));
    assert_eq!(rows(&conn).len(), 1);
}

/// Web test_drawings_bytes_equals_the_sum_after_every_mode
#[test]
fn drawings_bytes_equals_the_sum_after_every_mode() {
    let (_d, db) = db();
    let conn = db.conn().unwrap();
    first_run(&conn);
    bytes_hold(&conn);
    save(
        &conn,
        &fixture("put_replace.json"),
        t0() + Duration::minutes(1),
    );
    bytes_hold(&conn);
    let b = body(
        "mirror",
        json!({"drawings": {"grid": {"p0": {"NSE:N": doc(&["n"])}}}, "present": {"grid": {"p0": ["NSE:N"]}}}),
    );
    save(&conn, &b, t0() + Duration::minutes(2));
    bytes_hold(&conn);
    let mut other = first_run_body();
    other["drawings"]["grid"]["p1"]["NSE:NEW"] = doc(&["q"]);
    save(&conn, &other, t0() + Duration::minutes(3));
    bytes_hold(&conn);
}

/// Web test_a_lost_compare_and_set_decides_again_and_three_in_a_row_are_a_conflict
/// (the conflict half: every compare-and-set loses, as a trigger that
/// ignores the head's update makes it).
#[test]
fn three_lost_compare_and_sets_in_a_row_are_a_conflict() {
    let (_d, db) = db();
    let conn = db.conn().unwrap();
    first_run(&conn);
    let before = rows(&conn);
    conn.execute_batch(
        "CREATE TRIGGER lose_every_race BEFORE UPDATE OF revision ON chart_sync_state
         BEGIN SELECT RAISE(IGNORE); END;",
    )
    .unwrap();

    let b = replace(json!({"drawings": {"grid": {"p0": {"NSE:INFY": doc(&["lost"])}}}}));
    let refused = save_full(&conn, &b, t0() + Duration::minutes(2), USER, Caps::DESIGN);

    match refused {
        Err(ChartSyncError::Refused {
            status,
            reason,
            message,
        }) => {
            assert_eq!((status, reason), (409, "conflict"));
            assert_eq!(message, crate::trading::chart_sync::CONFLICT_MESSAGE);
        }
        other => panic!("not a conflict: {:?}", other.map(|r| r.revision)),
    }
    assert_eq!(store::read_head(&conn, USER).unwrap().unwrap().revision, 1);
    assert_eq!(rows(&conn), before);
}

/// Web test_missing_tables_are_unavailable_and_logged_once and
/// test_a_missing_column_is_unavailable_too
#[test]
fn missing_tables_or_columns_are_unavailable() {
    let (_d, db) = db();
    let conn = db.conn().unwrap();
    conn.execute_batch("ALTER TABLE chart_sync_drawings DROP COLUMN scrub_version")
        .unwrap();
    for _ in 0..2 {
        let r = save_full(&conn, &first_run_body(), t0(), USER, Caps::DESIGN);
        assert!(
            matches!(r, Err(ChartSyncError::Unavailable)),
            "{:?}",
            r.map(|r| r.revision)
        );
    }
    conn.execute_batch("DROP TABLE chart_sync_drawings; DROP TABLE chart_sync_state")
        .unwrap();
    let r = save_full(&conn, &first_run_body(), t0(), USER, Caps::DESIGN);
    assert!(matches!(r, Err(ChartSyncError::Unavailable)));
    let read: ChartSyncError = store::read_head(&conn, USER).unwrap_err().into();
    assert!(matches!(read, ChartSyncError::Unavailable));
}

/// Web test_the_summary_before_anything_is_saved
#[test]
fn the_summary_before_anything_is_saved() {
    let (_d, db) = db();
    let conn = db.conn().unwrap();
    assert_eq!(
        summary_at(&conn, t0()),
        json!({"store_id": null, "revision": 0, "saved_at": null, "writer_id": null, "devices_reading": false, "pruned_contexts": {}})
    );
}

/// Web test_the_summary_after_a_save
#[test]
fn the_summary_after_a_save() {
    let (_d, db) = db();
    let conn = db.conn().unwrap();
    let result = first_run(&conn);
    assert_eq!(
        summary_at(&conn, t0()),
        json!({"store_id": result.store_id, "revision": 1, "saved_at": "2026-11-28T11:12:40Z",
               "writer_id": WRITER, "devices_reading": false, "pruned_contexts": {}})
    );
}

/// Web test/test_chart_sync_devices_reading.py::test_no_device_is_false and
/// ::test_device_sign_in_off_is_false_without_a_read: device sign-in's own
/// reader answers (the route tests sign a device in and out).
#[tokio::test]
async fn no_device_signed_in_reads_charts() {
    let t = crate::state::testing::build(crate::brokers::BrokerRegistry::default(), t0());
    assert!(!super::devices_reading(&t.ctx, USER));
}

/// Web test_saves_of_two_accounts_never_meet
#[test]
fn saves_of_two_accounts_never_meet() {
    let (_d, db) = db();
    let conn = db.conn().unwrap();
    first_run(&conn);
    let other = save_full(
        &conn,
        &first_run_body(),
        t0(),
        "other-account",
        Caps::DESIGN,
    )
    .unwrap();
    assert_eq!(other.revision, 1);
    assert_ne!(
        other.store_id,
        Some(store::read_head(&conn, USER).unwrap().unwrap().store_id)
    );
    let n: i64 = conn
        .query_row("SELECT COUNT(*) FROM chart_sync_drawings", [], |r| r.get(0))
        .unwrap();
    assert_eq!(n, 6);
    let q = MetaQuery::default();
    assert_eq!(
        store::read_entry_meta(&conn, "other-account", &q)
            .unwrap()
            .len(),
        3
    );
}

/// Web test_the_seen_contexts_are_capped_keeping_grid_the_one_on_screen_and_the_newest:
/// a save that changes nothing notes its contexts (once a day), capped too.
#[test]
fn the_seen_contexts_stay_capped_keeping_grid_and_the_one_on_screen() {
    let (_d, db) = db();
    let conn = db.conn().unwrap();
    save(
        &conn,
        &replace(json!({"workspace_context": "grid", "workspace": workspace()})),
        t0() - Duration::days(30),
    );
    for i in 0..20 {
        let c = format!("ws:{:016x}", i);
        save(
            &conn,
            &replace(json!({"drawings": {c.clone(): {"p0": {"NSE:A": doc(&[&c])}}}})),
            t0() - Duration::days(20 - i),
        );
    }
    let seen = store::read_head(&conn, USER)
        .unwrap()
        .unwrap()
        .contexts_seen;
    assert_eq!(seen.len(), 16);
    assert!(seen.contains_key("grid") && seen.contains_key(&format!("ws:{:016x}", 19)));
    assert!(!seen.contains_key(&format!("ws:{:016x}", 0)));
}

/// Web test_chart_sync_db.py::test_the_lock_is_taken_before_the_read_and_readers_are_not_blocked:
/// a save opens `BEGIN IMMEDIATE` before its first read, so a save that
/// starts while another holds the lock waits for it and then reads its
/// revision, and a plain reader is not held up meanwhile (WAL).
#[test]
fn the_lock_is_taken_before_the_read_and_readers_are_not_blocked() {
    let (_d, db) = db();
    first_run(&db.conn().unwrap());
    let later = t0() + Duration::minutes(1);
    {
        let conn = db.conn().unwrap();
        let b = replace(json!({"drawings": {"grid": {"p0": {"NSE:A": doc(&["a"])}}}}));
        let seen = crate::trading::chart_sync::testkit::statements(&conn, || {
            save(&conn, &b, later);
        });
        assert!(
            seen.first()
                .is_some_and(|s| s.starts_with("BEGIN IMMEDIATE")),
            "{:?}",
            seen
        );
    }

    let db = std::sync::Arc::new(db);
    let holder = db.conn().unwrap();
    let held = crate::db::sqlite::write_transaction(&holder).unwrap();
    let second = {
        let db = db.clone();
        std::thread::spawn(move || {
            let conn = db.conn().unwrap();
            let b = replace(json!({"drawings": {"grid": {"p0": {"NSE:B": doc(&["b"])}}}}));
            save_full(&conn, &b, later, USER, Caps::DESIGN).map(|r| r.revision)
        })
    };
    std::thread::sleep(std::time::Duration::from_millis(400));
    assert!(
        !second.is_finished(),
        "the second save did not wait for the lock"
    );
    let started = std::time::Instant::now();
    let head = store::read_head(&db.conn().unwrap(), USER)
        .unwrap()
        .unwrap();
    assert_eq!(head.revision, 2);
    assert!(started.elapsed() < std::time::Duration::from_millis(300));
    held.execute(
        "UPDATE chart_sync_state SET revision = revision + 1 WHERE username = ?1",
        [USER],
    )
    .unwrap();
    held.commit().unwrap();

    assert_eq!(second.join().unwrap().unwrap(), 4);
    let stored = rows(&db.conn().unwrap());
    assert!(stored.contains_key(&key("grid", "p0", "NSE:A")));
    assert!(stored.contains_key(&key("grid", "p0", "NSE:B")));
}

/// Web test_gthread_chart_sync.py::test_eight_saves_of_different_instruments_all_land:
/// eight saves at once, each on its own pooled connection and thread, all
/// land and none is refused as a conflict.
#[test]
fn eight_concurrent_saves_of_different_instruments_all_land() {
    let (_d, db) = db();
    first_run(&db.conn().unwrap());
    let db = std::sync::Arc::new(db);
    let threads: Vec<_> = (0..8)
        .map(|i| {
            let db = db.clone();
            std::thread::spawn(move || {
                let conn = db.conn().unwrap();
                let b = replace(
                    json!({"drawings": {"grid": {"p0": {format!("NSE:T{}", i): doc(&["t"])}}}}),
                );
                save_full(&conn, &b, t0() + Duration::minutes(1), USER, Caps::DESIGN)
                    .map(|r| r.revision)
            })
        })
        .collect();
    let mut revisions: Vec<i64> = threads
        .into_iter()
        .map(|t| t.join().unwrap().unwrap())
        .collect();
    revisions.sort();
    assert_eq!(revisions, (2..10).collect::<Vec<_>>());
    assert_eq!(rows(&db.conn().unwrap()).len(), 11);
}

/// Web test_gthread_chart_sync.py::test_eight_first_runs_on_an_empty_store_leave_one_workspace_and_every_instrument
#[test]
fn eight_first_runs_on_an_empty_store_leave_one_workspace_and_every_instrument() {
    let (_d, db) = db();
    let db = std::sync::Arc::new(db);
    let threads: Vec<_> = (0..8)
        .map(|i| {
            let db = db.clone();
            std::thread::spawn(move || {
                let conn = db.conn().unwrap();
                let mut b = first_run_body();
                b["drawings"]["grid"]["p1"][format!("NSE:F{}", i)] = doc(&["f"]);
                save_full(&conn, &b, t0(), USER, Caps::DESIGN).map(|r| r.workspace)
            })
        })
        .collect();
    let statuses: Vec<&str> = threads
        .into_iter()
        .map(|t| t.join().unwrap().unwrap())
        .collect();
    assert_eq!(
        statuses.iter().filter(|s| **s == "taken").count(),
        1,
        "{:?}",
        statuses
    );
    let conn = db.conn().unwrap();
    let rows = rows(&conn);
    assert!((0..8).all(|i| rows.contains_key(&key("grid", "p1", &format!("NSE:F{}", i)))));
    let heads: i64 = conn
        .query_row("SELECT COUNT(*) FROM chart_sync_state", [], |r| r.get(0))
        .unwrap();
    assert_eq!(heads, 1);
}
