//! A save is read, checked and normalised before anything is stored (web
//! `test/test_chart_sync_document.py`). Values that look like credentials
//! are assembled at run time so no secret scanner reads them as real.

use super::super::tree::canonical;
use super::super::{limits, MALFORMED_MESSAGE, TOO_LARGE_MESSAGE};
use super::walk::{is_private_name, PRIVATE_CONTAINS, PRIVATE_EQUALS, PRIVATE_NAMES};
use super::*;
use crate::trading::chart_sync::canonical::sha256_hex;
use serde_json::{json, Value};
use std::collections::BTreeMap;

/// The web's `parse_save_request`: the route's read and the service's check.
fn parse_save_request(raw: &[u8], secrets: &[&str]) -> Result<SaveRequest, ChartSyncError> {
    check_save(read_body(raw)?, secrets)
}

fn fixture_text(name: &str) -> String {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/chart_sync")
        .join(name);
    std::fs::read_to_string(path).unwrap()
}

/// A fixture as a value, its lone surrogate (`put_replace.json` holds one)
/// read as U+FFFD, as the save's own read does.
fn fixture(name: &str) -> Value {
    let text = fixture_text(name);
    serde_json::from_slice(&super::super::tree::repair_lone_surrogates(text.as_bytes())).unwrap()
}

fn first_run() -> Value {
    fixture("put_first_run.json")
}

fn api_key() -> String {
    "a1b2c3d4".repeat(8)
}

fn broker_token() -> String {
    ["eyJhbGciOiJIUzI1NiJ9", ".brokerBody.sig-part_42"].concat()
}

fn raw(v: &Value) -> Vec<u8> {
    serde_json::to_vec(v).unwrap()
}

fn parse(v: &Value) -> SaveRequest {
    parse_save_request(&raw(v), &[]).unwrap()
}

fn refused(raw: &[u8], status: u16, reason: &str) -> &'static str {
    match parse_save_request(raw, &[]) {
        Err(ChartSyncError::Refused {
            status: s,
            reason: r,
            message,
        }) => {
            assert_eq!((s, r), (status, reason));
            message
        }
        other => panic!("not refused: {:?}", other.map(|r| r.mode)),
    }
}

fn malformed(raw: &[u8]) -> &'static str {
    refused(raw, 400, "malformed")
}

fn with_drawing(doc: Value, instrument: &str) -> Value {
    let mut body = first_run();
    body["drawings"] = json!({"grid": {"p0": {instrument: doc}}});
    body
}

fn keys(r: &SaveRequest) -> Vec<Key> {
    let mut k: Vec<Key> = r.entries.iter().map(Entry::key).collect();
    k.sort();
    k
}

fn skips(r: &SaveRequest) -> BTreeMap<Key, &'static str> {
    r.skipped.iter().map(|s| (s.key(), s.reason)).collect()
}

fn key(c: &str, p: &str, i: &str) -> Key {
    (c.into(), p.into(), i.into())
}

/// Every value of the tree, the root included.
fn count(v: &Value) -> usize {
    1 + match v {
        Value::Object(m) => m.values().map(count).sum(),
        Value::Array(a) => a.iter().map(count).sum(),
        _ => 0,
    }
}

fn nested(levels: usize) -> Value {
    let mut v = json!([]);
    for _ in 1..levels {
        v = json!([v]);
    }
    v
}

fn stored(text: &str) -> Value {
    serde_json::from_str(text).unwrap()
}

// ------------------------------------------------------------ the fixtures

/// Web test_the_first_run_fixture_parses_into_three_entries_and_the_grid
#[test]
fn the_first_run_fixture_parses_into_three_entries_and_the_grid() {
    let r = parse_save_request(fixture_text("put_first_run.json").as_bytes(), &[]).unwrap();
    assert_eq!(r.mode, Mode::FirstRun);
    assert_eq!((r.store_id.as_deref(), r.base_revision), (None, None));
    assert_eq!(r.writer, "q2Jx0bE1n9wYxk3a");
    assert_eq!(r.library, "2.7.5");
    assert_eq!(r.workspace_context.as_deref(), Some("grid"));
    assert_eq!(r.workspace_status, PartStatus::Present);
    assert_eq!(
        serde_json::to_value(&r.workspace_panes).unwrap(),
        json!([{"id": "p0", "instrument": "NSE_INDEX:NIFTY"}, {"id": "p1", "instrument": "NSE:M%26M"}])
    );
    assert_eq!(
        keys(&r),
        vec![
            key("grid", "p0", "NSE:INFY"),
            key("grid", "p0", "NSE_INDEX:NIFTY"),
            key("grid", "p1", "NSE:M%26M"),
        ]
    );
    let by: BTreeMap<&str, &Entry> = r
        .entries
        .iter()
        .map(|e| (e.instrument.as_str(), e))
        .collect();
    assert!(by["NSE:INFY"].empty);
    assert!(!by["NSE_INDEX:NIFTY"].empty);
    for e in &r.entries {
        let text = e.text.as_deref().unwrap();
        assert_eq!(e.sha256.as_deref(), Some(sha256_hex(text).as_str()));
        assert_eq!(e.bytes, text.len() as i64);
        assert_eq!(e.acked_at, None);
    }
    let prefs = r.preferences.as_ref().unwrap();
    assert_eq!(
        stored(&prefs.text),
        json!({"timeframes": {"version": 1, "favorites": ["1m", "5m", "15m", "1h", "D"], "custom": []}})
    );
    assert_eq!(prefs.sha, sha256_hex(&prefs.text));
    assert_eq!(r.custom_ids_status, PartStatus::Absent);
    assert!(r.custom_ids.is_none());
    assert!(r.skipped.is_empty() && r.present.is_empty() && r.delete_contexts.is_empty());
    assert_eq!((r.removed_private, r.removed_credentials), (0, 0));
}

/// Web test_the_replace_fixture_carries_a_delete_a_named_workspace_and_a_lone_surrogate.
/// Desktop: the lone surrogate is stored as U+FFFD, and the save is not
/// refused (serde_json cannot hold the half character).
#[test]
fn the_replace_fixture_carries_a_delete_a_named_workspace_and_a_lone_surrogate() {
    let r = parse_save_request(fixture_text("put_replace.json").as_bytes(), &[]).unwrap();
    assert_eq!(r.mode, Mode::Replace);
    assert_eq!(r.store_id.as_deref(), Some("7f3a9c01b2d4e6f8"));
    assert_eq!(r.base_revision, Some(41));
    assert!(r.workspace.is_none());
    assert_eq!(r.workspace_status, PartStatus::Absent);
    assert_eq!(r.workspace_context, None);
    assert_eq!(r.preferences_status, PartStatus::Absent);
    assert_eq!(r.delete_contexts, vec!["ws:5b1d00e7c2aa9f13".to_string()]);
    let by: BTreeMap<Key, &Entry> = r.entries.iter().map(|e| (e.key(), e)).collect();
    let delete = by[&key("grid", "p0", "NSE:SBIN")];
    assert!(delete.text.is_none() && delete.sha256.is_none());
    assert!(by.contains_key(&key("ws:0c4e7d21a9b3f655", "p0", "NSE:TCS")));
    let infy = by[&key("grid", "p0", "NSE:INFY")];
    let text = infy.text.as_deref().unwrap();
    assert!(text.is_ascii());
    assert!(text.contains("Breakout \\ufffd"));
    assert_eq!(sha256_hex(text), infy.sha256.clone().unwrap());
    assert_eq!(
        stored(text)["drawings"][0]["text"]["value"],
        "Breakout \u{fffd}"
    );
    assert_eq!(canonical(&stored(text)), text);
}

/// Web test_every_member_name_in_both_fixtures_survives_the_name_rule
#[test]
fn every_member_name_in_both_fixtures_survives_the_name_rule() {
    for name in ["put_first_run.json", "put_replace.json"] {
        let body = fixture(name);
        let r = parse_save_request(&raw(&body), &[]).unwrap();
        assert_eq!(r.removed_private, 0, "{}", name);
        if let Some(ws) = &r.workspace {
            assert_eq!(stored(&ws.text), body["workspace"]);
        }
        for e in r.entries.iter().filter(|e| e.text.is_some()) {
            let want = &body["drawings"][&e.context][&e.pane][&e.instrument];
            assert_eq!(&stored(e.text.as_deref().unwrap()), want);
        }
    }
}

// ------------------------------------------- size, entries, nodes and depth

/// Web test_deep_nesting_is_a_400_not_a_500
#[test]
fn deep_nesting_is_a_400_not_a_500() {
    malformed(&b"[".repeat(100_000));
    let mut body = b"{\"mode\": \"replace\", \"workspace\": ".to_vec();
    body.extend(b"[".repeat(100_000));
    body.extend(b"]".repeat(100_000));
    body.push(b'}');
    malformed(&body);
}

/// Desktop: serde_json reads at most 127 levels, so a body nested deeper is
/// a 400 where the web skips the part (the page checks 64 before sending).
#[test]
fn a_body_nested_past_127_levels_is_a_400() {
    let doc = json!({"version": 2, "drawings": [{"id": "d", "props": nested(130)}]});
    malformed(&raw(&with_drawing(doc, "NSE:INFY")));
}

/// Web test_a_body_one_byte_over_a_mebibyte_is_refused_before_it_is_read
#[test]
fn a_body_one_byte_over_a_mebibyte_is_refused() {
    let base = raw(&first_run());
    let mut over = base.clone();
    over.resize(limits::REQUEST + 1, b' ');
    refused(&over, 413, "request_too_large");
    let mut exactly = base;
    exactly.resize(limits::REQUEST, b' ');
    assert_eq!(
        parse_save_request(&exactly, &[]).unwrap().mode,
        Mode::FirstRun
    );
}

fn many_entries(n: usize) -> Value {
    let mut body = first_run();
    let pane: serde_json::Map<String, Value> = (0..n)
        .map(|i| (format!("NSE:S{}", i), Value::Null))
        .collect();
    body["drawings"] = json!({"grid": {"p0": pane}});
    body
}

/// Web test_a_thousand_entries_parse_and_one_more_is_too_large
#[test]
fn a_thousand_entries_parse_and_one_more_is_too_large() {
    assert_eq!(parse(&many_entries(1_000)).entries.len(), 1_000);
    refused(&raw(&many_entries(1_001)), 413, "request_too_large");
}

/// Web test_the_entry_limit_counts_across_contexts_and_panes
#[test]
fn the_entry_limit_counts_across_contexts_and_panes() {
    let pane = |_: usize| -> Value {
        (0..100)
            .map(|i| (format!("NSE:S{}", i), Value::Null))
            .collect::<serde_json::Map<_, _>>()
            .into()
    };
    let mut body = first_run();
    let grid: serde_json::Map<String, Value> =
        (0..6).map(|p| (format!("p{}", p), pane(p))).collect();
    let draft: serde_json::Map<String, Value> =
        (0..5).map(|p| (format!("p{}", p), pane(p))).collect();
    body["drawings"] = json!({"grid": grid, "draft": draft});
    refused(&raw(&body), 413, "request_too_large");
}

/// Web test_the_node_limit_counts_every_value_and_refuses_one_more
#[test]
fn the_node_limit_counts_every_value_and_refuses_one_more() {
    let body_with = |n: usize| {
        with_drawing(
            json!({"version": 2, "drawings": [{"id": "d1", "pad": vec![0; n]}]}),
            "NSE:INFY",
        )
    };
    let nodes = count(&body_with(0));
    let at_limit = body_with(limits::NODES - nodes);
    assert_eq!(count(&at_limit), limits::NODES);
    assert!(!parse(&at_limit).entries.is_empty());
    refused(
        &raw(&body_with(limits::NODES - nodes + 1)),
        413,
        "request_too_large",
    );
}

/// Web test_depth_is_counted_per_part_and_a_deeper_entry_is_skipped
#[test]
fn depth_is_counted_per_part_and_a_deeper_entry_is_skipped() {
    // The document is level 1, its drawings list 2, a drawing 3, "props" 4.
    let doc = |levels| json!({"version": 2, "drawings": [{"id": "d1", "props": nested(levels)}]});
    let mut body = first_run();
    body["drawings"]["grid"]["p0"]["NSE:AT"] = doc(limits::DEPTH - 3);
    body["drawings"]["grid"]["p0"]["NSE:OVER"] = doc(limits::DEPTH - 2);
    let r = parse(&body);
    let k = keys(&r);
    assert!(k.contains(&key("grid", "p0", "NSE:AT")));
    assert!(!k.contains(&key("grid", "p0", "NSE:OVER")));
    assert_eq!(
        skips(&r),
        BTreeMap::from([(key("grid", "p0", "NSE:OVER"), "invalid")])
    );
    assert_eq!(k.len(), 4);
    assert_eq!(r.workspace_status, PartStatus::Present);
}

/// Web test_a_workspace_and_preferences_deeper_than_the_limit_are_skipped
#[test]
fn a_workspace_and_preferences_deeper_than_the_limit_are_skipped() {
    let mut body = first_run();
    body["workspace"]["panes"][0]["settings"]["deep"] = nested(limits::DEPTH);
    body["preferences"]["timeframes"]["custom"] = nested(limits::DEPTH);
    let r = parse(&body);
    assert_eq!(r.workspace_status, PartStatus::Invalid);
    assert!(r.workspace.is_none());
    assert_eq!(r.workspace_context.as_deref(), Some("grid"));
    assert_eq!(r.preferences_status, PartStatus::Invalid);
    assert_eq!(r.entries.len(), 3);
}

/// Web test_a_workspace_over_its_limit_is_skipped_and_the_drawings_still_go_through
#[test]
fn a_workspace_over_its_limit_is_skipped_and_the_drawings_still_go_through() {
    let padded = |size: usize| {
        let mut body = first_run();
        body["workspace"]["panes"][0]["settings"]["note"] = json!("x".repeat(size));
        body
    };
    let base = canonical(&first_run()["workspace"]).len();
    let shell = ",\"note\":\"\"".len();
    let fits = padded(limits::WORKSPACE - base - shell);
    assert_eq!(canonical(&fits["workspace"]).len(), limits::WORKSPACE);
    let r = parse(&fits);
    assert_eq!(r.workspace_status, PartStatus::Present);
    let r = parse(&padded(limits::WORKSPACE - base - shell + 1));
    assert!(r.workspace.is_none() && r.workspace_panes.is_empty());
    assert_eq!(r.workspace_status, PartStatus::TooLarge);
    // The context still travels: it is stored even when its workspace is not.
    assert_eq!(r.workspace_context.as_deref(), Some("grid"));
    assert_eq!(r.entries.len(), 3);
}

/// Web test_a_drawings_document_over_its_limit_is_skipped_and_reported
#[test]
fn a_drawings_document_over_its_limit_is_skipped_and_reported() {
    let doc =
        |size: usize| json!({"version": 2, "drawings": [{"id": "d1", "label": "y".repeat(size)}]});
    let shell = canonical(&doc(0)).len();
    let r = parse(&with_drawing(doc(limits::DOCUMENT - shell), "NSE:INFY"));
    assert_eq!(
        r.entries.iter().map(|e| e.bytes).collect::<Vec<_>>(),
        vec![limits::DOCUMENT as i64]
    );
    assert!(r.skipped.is_empty());
    let r = parse(&with_drawing(doc(limits::DOCUMENT - shell + 1), "NSE:INFY"));
    assert!(r.entries.is_empty());
    assert_eq!(
        r.skipped,
        vec![Skip::new(&key("grid", "p0", "NSE:INFY"), "too_large")]
    );
    assert!(r.workspace.is_some());
}

/// Web test_preferences_over_their_limit_are_skipped_not_refused
#[test]
fn preferences_over_their_limit_are_skipped_not_refused() {
    let mut body = first_run();
    body["preferences"]["timeframes"]["custom"] = json!(["x".repeat(limits::PREFERENCES)]);
    let r = parse(&body);
    assert_eq!(r.preferences_status, PartStatus::TooLarge);
    assert!(r.preferences.is_none());
    assert_eq!(r.workspace_status, PartStatus::Present);
    assert_eq!(r.entries.len(), 3);
}

// ----------------------------------------- only the envelope refuses a save

/// Web test_non_finite_numbers_are_refused
#[test]
fn non_finite_numbers_are_refused() {
    let body = raw(&with_drawing(
        json!({"version": 2, "drawings": [{"id": "d1", "price": 1}]}),
        "NSE:INFY",
    ));
    let text = String::from_utf8(body).unwrap();
    for literal in ["NaN", "Infinity", "-Infinity", "1e400", "-1e400"] {
        let changed = text.replace("\"price\":1", &format!("\"price\":{}", literal));
        malformed(changed.as_bytes());
    }
}

/// Web test_a_body_that_is_not_a_json_object_is_refused
#[test]
fn a_body_that_is_not_a_json_object_is_refused() {
    for raw in [
        &b"[]"[..],
        b"\"replace\"",
        b"null",
        b"12",
        b"{not json",
        b"\xff\xfe\x00",
        b"",
    ] {
        malformed(raw);
    }
}

fn mutated(change: impl Fn(&mut Value)) -> Vec<u8> {
    let mut body = first_run();
    change(&mut body);
    raw(&body)
}

type Change = fn(&mut Value);

fn envelope_cases() -> Vec<(&'static str, Change)> {
    vec![
        ("unknown mode", |b| b["mode"] = json!("merge")),
        ("no mode", |b| {
            b.as_object_mut().unwrap().remove("mode");
        }),
        ("bad workspace context", |b| {
            b["workspace_context"] = json!("ws:XYZ")
        }),
        ("workspace context not a string", |b| {
            b["workspace_context"] = json!(["grid"])
        }),
        ("bad store id", |b| b["store_id"] = json!("XYZ")),
        ("negative base revision", |b| b["base_revision"] = json!(-1)),
        ("boolean base revision", |b| {
            b["base_revision"] = json!(true)
        }),
        ("short writer", |b| b["writer"] = json!("abc")),
        ("no writer", |b| {
            b.as_object_mut().unwrap().remove("writer");
        }),
        ("bad library", |b| b["library"] = json!("2.7")),
        ("drawings not an object", |b| b["drawings"] = json!([1])),
        ("a context not an object", |b| {
            b["drawings"]["grid"] = json!([1])
        }),
        ("a pane not an object", |b| {
            b["drawings"]["grid"]["p0"] = json!(["NSE:INFY"])
        }),
        ("present outside mirror", |b| {
            b["present"] = json!({"grid": {"p0": ["NSE:INFY"]}})
        }),
        ("acked_at outside first run", |b| {
            b["mode"] = json!("replace");
            b["acked_at"] = json!({"grid": {"p0": {"NSE:INFY": "2026-11-20T04:01:13Z"}}});
        }),
        ("acked_at not an object of objects", |b| {
            b["acked_at"] = json!({"grid": ["NSE:INFY"]})
        }),
        ("delete_contexts not a list", |b| {
            b["delete_contexts"] = json!("ws:0c4e7d21a9b3f655")
        }),
        ("bad delete context", |b| {
            b["delete_contexts"] = json!(["nope"])
        }),
    ]
}

/// Web test_a_malformed_envelope_is_a_400
#[test]
fn a_malformed_envelope_is_a_400() {
    for (name, change) in envelope_cases() {
        match parse_save_request(&mutated(change), &[]) {
            Err(ChartSyncError::Refused {
                status: 400,
                reason: "malformed",
                ..
            }) => {}
            other => panic!("{}: {:?}", name, other.map(|r| r.mode)),
        }
    }
}

/// Web test_present_must_be_an_object_of_objects_of_lists
#[test]
fn present_must_be_an_object_of_objects_of_lists() {
    let mut body = first_run();
    body["mode"] = json!("mirror");
    body["present"] = json!({"grid": {"p0": "NSE:INFY"}});
    malformed(&raw(&body));
    body["present"] = json!({"grid": ["p0"]});
    malformed(&raw(&body));
}

/// Web test_one_bad_entry_of_each_kind_is_skipped_while_the_rest_of_the_body_stores
#[test]
fn one_bad_entry_of_each_kind_is_skipped_while_the_rest_of_the_body_stores() {
    let mut body = first_run();
    let long = format!("{}:{}", "N".repeat(100), "S".repeat(100));
    {
        let grid = &mut body["drawings"]["grid"];
        grid["p0"]["NSE:V4"] = json!({"version": 4, "drawings": []});
        grid["p0"]["NSE:TATA MOTORS"] = json!({"version": 2, "drawings": []});
        grid["p 1"] = json!({"NSE:TCS": {"version": 2, "drawings": []}});
        grid["p0"]["NSE:DEEP"] =
            json!({"version": 2, "drawings": [{"id": "d", "props": nested(70)}]});
        grid["p0"]["NSE:V1"] = json!({"version": 1, "drawings": []});
        grid["p0"]["NSE:VBOOL"] = json!({"version": true, "drawings": []});
        grid["p0"]["NSE:LIST"] = json!([{"id": "d"}]);
        grid["p0"]["NSE:NOLIST"] = json!({"version": 2, "drawings": {}});
        grid["p0"]["NSE:A:B"] = Value::Null;
        grid["p0"][long.as_str()] = Value::Null;
    }
    body["drawings"]["ws:XYZ"] = json!({"p0": {"NSE:TCS": {"version": 2, "drawings": []}}});
    let r = parse(&body);
    assert_eq!(
        keys(&r),
        vec![
            key("grid", "p0", "NSE:INFY"),
            key("grid", "p0", "NSE_INDEX:NIFTY"),
            key("grid", "p1", "NSE:M%26M"),
        ]
    );
    let want: BTreeMap<Key, &str> = [
        (key("grid", "p0", "NSE:V4"), "unsupported_version"),
        (key("grid", "p0", "NSE:V1"), "unsupported_version"),
        (key("grid", "p0", "NSE:TATA MOTORS"), "invalid"),
        (key("grid", "p 1", "NSE:TCS"), "invalid"),
        (key("ws:XYZ", "p0", "NSE:TCS"), "invalid"),
        (key("grid", "p0", "NSE:DEEP"), "invalid"),
        (key("grid", "p0", "NSE:VBOOL"), "invalid"),
        (key("grid", "p0", "NSE:LIST"), "invalid"),
        (key("grid", "p0", "NSE:NOLIST"), "invalid"),
        (key("grid", "p0", "NSE:A:B"), "invalid"),
        (key("grid", "p0", &long), "invalid"),
    ]
    .into_iter()
    .collect();
    assert_eq!(skips(&r), want);
    assert_eq!(r.workspace_status, PartStatus::Present);
    assert_eq!(r.preferences_status, PartStatus::Present);
}

/// Web test_version_three_drawings_are_accepted
#[test]
fn version_three_drawings_are_accepted() {
    let r = parse(&with_drawing(
        json!({"version": 3, "drawings": [], "groups": []}),
        "NSE:INFY",
    ));
    assert_eq!(keys(&r), vec![key("grid", "p0", "NSE:INFY")]);
}

/// Web test_the_seventeenth_context_and_pane_of_a_body_are_skipped. The body
/// is written by hand: the rule is about body order, which a sorted map
/// would lose (`p16` sorts before `p2`).
#[test]
fn the_seventeenth_context_and_pane_of_a_body_are_skipped() {
    let envelope = r#""mode":"replace","writer":"q2Jx0bE1n9wYxk3a","library":"2.7.5""#;
    let contexts: Vec<String> = (0..17)
        .map(|i| format!(r#""ws:{:016x}":{{"p0":{{"NSE:A":null}}}}"#, i))
        .collect();
    let body = format!("{{{},\"drawings\":{{{}}}}}", envelope, contexts.join(","));
    let r = parse_save_request(body.as_bytes(), &[]).unwrap();
    assert_eq!(r.entries.len(), 16);
    assert_eq!(
        skips(&r),
        BTreeMap::from([(key(&format!("ws:{:016x}", 16), "p0", "NSE:A"), "invalid")])
    );
    let panes: Vec<String> = (0..17)
        .map(|i| format!(r#""p{}":{{"NSE:A":null}}"#, i))
        .collect();
    let body = format!(
        "{{{},\"drawings\":{{\"grid\":{{{}}}}}}}",
        envelope,
        panes.join(",")
    );
    let r = parse_save_request(body.as_bytes(), &[]).unwrap();
    assert_eq!(r.entries.len(), 16);
    assert_eq!(
        skips(&r),
        BTreeMap::from([(key("grid", "p16", "NSE:A"), "invalid")])
    );
    // In body order, as the web's dict keeps them.
    assert_eq!(r.entries[2].pane, "p2");
}

fn workspace_cases() -> Vec<(&'static str, Change)> {
    vec![
        ("duplicate pane id", |b| {
            b["workspace"]["panes"][1]["id"] = json!("p0")
        }),
        ("active pane names no pane", |b| {
            b["workspace"]["activePaneId"] = json!("p9")
        }),
        ("pane id with a space", |b| {
            b["workspace"]["panes"][1]["id"] = json!("p 1")
        }),
        ("no panes", |b| b["workspace"]["panes"] = json!([])),
        ("seventeen panes", |b| {
            let pane = b["workspace"]["panes"][0].clone();
            b["workspace"]["panes"] = (0..17)
                .map(|i| {
                    let mut p = pane.clone();
                    p["id"] = json!(format!("p{}", i));
                    p
                })
                .collect();
        }),
        ("a pane not an object", |b| {
            b["workspace"]["panes"]
                .as_array_mut()
                .unwrap()
                .push(json!("p2"))
        }),
        ("layout not an object", |b| {
            b["workspace"]["layout"] = json!([])
        }),
        ("sync missing", |b| {
            b["workspace"].as_object_mut().unwrap().remove("sync");
        }),
        ("workspace not an object", |b| b["workspace"] = json!([1])),
        ("workspace without its context", |b| {
            b.as_object_mut().unwrap().remove("workspace_context");
        }),
    ]
}

/// Web test_a_workspace_of_the_wrong_shape_is_skipped_and_the_drawings_parse
#[test]
fn a_workspace_of_the_wrong_shape_is_skipped_and_the_drawings_parse() {
    for (name, change) in workspace_cases() {
        let r = parse_save_request(&mutated(change), &[]).unwrap();
        assert_eq!(r.workspace_status, PartStatus::Invalid, "{}", name);
        assert!(
            r.workspace.is_none() && r.workspace_panes.is_empty(),
            "{}",
            name
        );
        assert_eq!(r.entries.len(), 3, "{}", name);
        assert_eq!(r.preferences_status, PartStatus::Present, "{}", name);
    }
}

/// Web test_preferences_of_another_shape_are_skipped
#[test]
fn preferences_of_another_shape_are_skipped() {
    let cases: Vec<(&str, Change)> = vec![
        ("unknown preference", |b| {
            b["preferences"]["theme"] = json!("dark")
        }),
        ("preferences not an object", |b| {
            b["preferences"] = json!(["1m"])
        }),
        ("timeframes version 2", |b| {
            b["preferences"]["timeframes"]["version"] = json!(2)
        }),
        ("timeframes version true", |b| {
            b["preferences"]["timeframes"]["version"] = json!(true)
        }),
        ("favourites not a list", |b| {
            b["preferences"]["timeframes"]["favorites"] = json!("1m")
        }),
        ("custom missing", |b| {
            b["preferences"]["timeframes"]
                .as_object_mut()
                .unwrap()
                .remove("custom");
        }),
    ];
    for (name, change) in cases {
        let r = parse_save_request(&mutated(change), &[]).unwrap();
        assert_eq!(r.preferences_status, PartStatus::Invalid, "{}", name);
        assert!(r.preferences.is_none(), "{}", name);
        assert_eq!(r.workspace_status, PartStatus::Present, "{}", name);
        assert_eq!(r.entries.len(), 3, "{}", name);
    }
}

/// Web test_custom_ids_are_read_and_checked
#[test]
fn custom_ids_are_read_and_checked() {
    let mut body = first_run();
    body["custom_ids"] =
        json!({"vwap_bands": "vwap_bands.js", "ema": "my_ema.js", "a.b:c-1": "x.js"});
    let r = parse(&body);
    assert_eq!(r.custom_ids_status, PartStatus::Present);
    let ids = r.custom_ids.unwrap();
    assert_eq!(stored(&ids.text), body["custom_ids"]);
    assert_eq!(ids.sha, sha256_hex(&ids.text));
    let too_many: serde_json::Map<String, Value> = (0..=limits::CUSTOM_IDS)
        .map(|i| (format!("id{}", i), json!("x.js")))
        .collect();
    for bad in [
        json!(["ema"]),
        json!({"ema": "my_ema.py"}),
        json!({"ema": ".hidden.js"}),
        json!({"bad id": "x.js"}),
        json!({"ema": 1}),
        Value::Object(too_many),
    ] {
        body["custom_ids"] = bad.clone();
        let r = parse(&body);
        assert_eq!(r.custom_ids_status, PartStatus::Invalid, "{}", bad);
        assert!(r.custom_ids.is_none());
        assert_eq!(r.entries.len(), 3);
    }
    let at_limit: serde_json::Map<String, Value> = (0..limits::CUSTOM_IDS)
        .map(|i| (format!("id{}", i), json!("x.js")))
        .collect();
    body["custom_ids"] = Value::Object(at_limit);
    assert_eq!(parse(&body).custom_ids_status, PartStatus::Present);
}

/// Web test_acked_at_is_read_for_a_first_run_and_a_bad_time_is_none
#[test]
fn acked_at_is_read_for_a_first_run_and_a_bad_time_is_none() {
    let mut body = first_run();
    body["acked_at"] = json!({"grid": {
        "p0": {"NSE_INDEX:NIFTY": "2026-11-20T04:01:13Z", "NSE:INFY": "yesterday"},
        "p1": {"NSE:M%26M": "2026-11-21T09:30:00.250+05:30"},
    }});
    let r = parse(&body);
    let acked: BTreeMap<&str, Option<String>> = r
        .entries
        .iter()
        .map(|e| (e.instrument.as_str(), e.acked_at.map(|t| t.to_rfc3339())))
        .collect();
    assert_eq!(
        acked["NSE_INDEX:NIFTY"].as_deref(),
        Some("2026-11-20T04:01:13+00:00")
    );
    assert_eq!(acked["NSE:INFY"], None);
    assert_eq!(
        acked["NSE:M%26M"].as_deref(),
        Some("2026-11-21T04:00:00.250+00:00")
    );
}

/// Web test_present_is_read_for_a_mirror_save
#[test]
fn present_is_read_for_a_mirror_save() {
    let mut body = first_run();
    body["mode"] = json!("mirror");
    body["present"] =
        json!({"grid": {"p0": ["NSE:INFY", "NSE_INDEX:NIFTY", "NSE:INFY"], "p1": []}});
    let r = parse(&body);
    assert_eq!(r.mode, Mode::Mirror);
    assert_eq!(
        r.present,
        vec![(
            "grid".to_string(),
            vec![
                (
                    "p0".to_string(),
                    vec!["NSE:INFY".to_string(), "NSE_INDEX:NIFTY".to_string()]
                ),
                ("p1".to_string(), vec![]),
            ]
        )]
    );
}

/// Web test_delete_contexts_naming_the_context_on_screen_is_left_to_the_merge
#[test]
fn delete_contexts_naming_the_context_on_screen_is_left_to_the_merge() {
    let mut body = first_run();
    body["delete_contexts"] = json!(["grid", "ws:0c4e7d21a9b3f655", "ws:0c4e7d21a9b3f655"]);
    assert_eq!(
        parse(&body).delete_contexts,
        vec!["grid", "ws:0c4e7d21a9b3f655"]
    );
}

/// Web test_a_context_alone_is_accepted
#[test]
fn a_context_alone_is_accepted() {
    let body = json!({"mode": "replace", "writer": "q2Jx0bE1n9wYxk3a", "library": "2.7.5",
                      "workspace_context": "ws:0c4e7d21a9b3f655"});
    let r = parse(&body);
    assert_eq!(r.workspace_context.as_deref(), Some("ws:0c4e7d21a9b3f655"));
    assert_eq!(r.workspace_status, PartStatus::Absent);
    assert!(r.entries.is_empty());
}

// ------------------------------- private names, credentials, the chart view

/// Web test_the_private_names_are_the_librarys_list_plus_the_wider_rule
#[test]
fn the_private_names_are_the_librarys_list_plus_the_wider_rule() {
    assert_eq!(PRIVATE_NAMES.len(), 26);
    assert_eq!(
        PRIVATE_CONTAINS,
        [
            "token",
            "secret",
            "password",
            "passwd",
            "passphrase",
            "apikey",
            "privatekey",
            "credential",
            "webhook"
        ]
    );
    assert_eq!(
        PRIVATE_EQUALS,
        ["pin", "mpin", "totp", "otp", "jwt", "bearer"]
    );
    for name in [
        "__proto__",
        "armed",
        "oneclick",
        "accountid",
        "account",
        "Authorization",
    ] {
        assert!(is_private_name(name), "{}", name);
    }
}

/// Web test_names_like_a_key_or_token_are_removed_at_every_depth
#[test]
fn names_like_a_key_or_token_are_removed_at_every_depth() {
    let wider = [
        "botToken",
        "apiToken",
        "brokerApiKey",
        "x-api-key",
        "telegram_bot_token",
        "apiKeyValue",
        "webhookUrl",
        "totp",
        "pin",
        "tokenCount",
        "MPIN",
        "client-secret-2",
        "privateKey",
        "user_passphrase",
    ];
    for name in wider {
        let mut body = first_run();
        body["workspace"][name] = json!("w");
        body["workspace"]["panes"][0]["chart"]["indicators"][0]["settings"][name] = json!(1);
        body["workspace"]["panes"][0]["settings"]["list"] = json!([{name: true, "keep": 1}]);
        body["drawings"]["grid"]["p0"]["NSE_INDEX:NIFTY"]["drawings"][0]["props"] =
            json!({name: "p"});
        body["preferences"][name] = json!("x");
        let r = parse(&body);
        assert_eq!(r.removed_private, 5, "{}", name);
        let ws = stored(&r.workspace.as_ref().unwrap().text);
        assert!(ws.get(name).is_none());
        assert!(ws["panes"][0]["chart"]["indicators"][0]["settings"]
            .get(name)
            .is_none());
        assert_eq!(ws["panes"][0]["settings"]["list"], json!([{"keep": 1}]));
        let nifty = r
            .entries
            .iter()
            .find(|e| e.instrument == "NSE_INDEX:NIFTY")
            .unwrap();
        assert_eq!(
            stored(nifty.text.as_deref().unwrap())["drawings"][0]["props"],
            json!({})
        );
        assert_eq!(
            stored(&r.preferences.unwrap().text),
            first_run()["preferences"]
        );
    }
}

/// Web test_names_that_only_look_alike_are_decided_by_the_rule
#[test]
fn names_that_only_look_alike_are_decided_by_the_rule() {
    for name in ["opinion", "spinner", "pinned", "otpLength", "tokenizer_x"] {
        let mut body = first_run();
        body["workspace"]["panes"][0]["settings"][name] = json!(1);
        let ws = stored(&parse(&body).workspace.unwrap().text);
        let kept = ws["panes"][0]["settings"].get(name).is_some();
        // "pin", "otp" are exact matches only; "token" is contained.
        assert_eq!(kept, name != "tokenizer_x", "{}", name);
    }
}

/// Web test_instrument_keys_and_pane_ids_are_never_taken_for_private_names
#[test]
fn instrument_keys_and_pane_ids_are_never_taken_for_private_names() {
    let mut body = first_run();
    body["drawings"] = json!({"grid": {"auth": {"TOKEN": {"version": 2, "drawings": []}}}});
    let r = parse(&body);
    let got: Vec<(&str, &str)> = r
        .entries
        .iter()
        .map(|e| (e.pane.as_str(), e.instrument.as_str()))
        .collect();
    assert_eq!(got, vec![("auth", "TOKEN")]);
    assert_eq!(r.removed_private, 0);
}

/// Web test_every_credential_is_removed_as_a_value_and_as_a_name
#[test]
fn every_credential_is_removed_as_a_value_and_as_a_name() {
    let (key20, api, token) = (api_key()[..20].to_string(), api_key(), broker_token());
    let mut body = first_run();
    body["workspace"]["panes"][0]["chart"]["indicators"][0]["settings"]["feed"] = json!(api);
    body["workspace"]["panes"][1]["settings"]["url"] = json!(format!("https://x/?k={}&a=1", api));
    body["workspace"]["panes"][1]["settings"][format!("cfg_{}", api)] = json!(1);
    {
        let drawing = &mut body["drawings"]["grid"]["p0"]["NSE_INDEX:NIFTY"]["drawings"][0];
        drawing["text"] = json!({"value": format!("key {}", token)});
        drawing["tags"] = json!(["ok", token]);
        drawing["meta"] = json!({token.as_str(): "x", "keep": "y"});
    }
    body["preferences"]["timeframes"]["custom"] = json!([format!("x{}", api)]);
    body["custom_ids"] = json!({"ok_id": "ok.js", format!("id{}", key20): "bad.js"});
    let r = parse_save_request(&raw(&body), &[&api, &token, &key20]).unwrap();
    assert_eq!((r.removed_credentials, r.removed_private), (8, 0));
    let mut texts = vec![
        r.workspace.clone().unwrap().text,
        r.preferences.clone().unwrap().text,
        r.custom_ids.clone().unwrap().text,
    ];
    texts.extend(r.entries.iter().filter_map(|e| e.text.clone()));
    for t in &texts {
        assert!(!t.contains(&api) && !t.contains(&token) && !t.contains(&key20));
    }
    let ws = stored(&r.workspace.unwrap().text);
    assert_eq!(
        ws["panes"][0]["chart"]["indicators"][0]["settings"]["feed"],
        ""
    );
    assert_eq!(
        ws["panes"][1]["settings"],
        json!({"canvas.grid.vertLines": false, "url": ""})
    );
    let nifty = stored(
        r.entries
            .iter()
            .find(|e| e.instrument == "NSE_INDEX:NIFTY")
            .unwrap()
            .text
            .as_deref()
            .unwrap(),
    );
    assert_eq!(nifty["drawings"][0]["text"], json!({"value": ""}));
    assert_eq!(nifty["drawings"][0]["tags"], json!(["ok", ""]));
    assert_eq!(nifty["drawings"][0]["meta"], json!({"keep": "y"}));
    assert_eq!(
        stored(&r.preferences.unwrap().text)["timeframes"]["custom"],
        json!([""])
    );
    assert_eq!(
        stored(&r.custom_ids.unwrap().text),
        json!({"ok_id": "ok.js"})
    );
}

/// Web test_a_credential_in_an_entrys_keys_removes_the_entry
#[test]
fn a_credential_in_an_entrys_keys_removes_the_entry() {
    let api = api_key();
    let mut body = first_run();
    body["drawings"]["grid"]["p0"][format!("NSE:{}", &api[..30])] =
        json!({"version": 2, "drawings": []});
    body["drawings"]["grid"][format!("p{}", &api[..8])] =
        json!({"NSE:X": {"version": 2, "drawings": []}});
    let r = parse_save_request(&raw(&body), &[&api[..30], &api[..8]]).unwrap();
    assert_eq!(r.removed_credentials, 2);
    assert_eq!(r.entries.len(), 3);
    assert!(r
        .entries
        .iter()
        .all(|e| !format!("{:?}", e.key()).contains(&api[..8])));
    assert!(r
        .skipped
        .iter()
        .all(|s| !format!("{:?}", s).contains(&api[..8])));
}

/// Web test_a_numeric_credential_is_removed_from_numbers_too
#[test]
fn a_numeric_credential_is_removed_from_numbers_too() {
    let body = with_drawing(
        json!({"version": 2, "drawings": [{"id": "d1", "price": 123456789, "time": 1764300600}]}),
        "NSE:INFY",
    );
    let r = parse_save_request(&raw(&body), &["123456789"]).unwrap();
    let doc = stored(r.entries[0].text.as_deref().unwrap());
    assert_eq!(
        doc["drawings"][0],
        json!({"id": "d1", "price": "", "time": 1764300600})
    );
    assert_eq!(r.removed_credentials, 1);
}

/// Web test_a_numeric_credential_is_removed_however_the_number_is_written
#[test]
fn a_numeric_credential_is_removed_however_the_number_is_written() {
    let body = raw(&with_drawing(
        json!({"version": 2, "drawings": [{"id": "d1", "price": 0}]}),
        "NSE:INFY",
    ));
    let text = String::from_utf8(body).unwrap();
    for written in ["1.2345678e7", "1234567.8E1", "12345677.99999999999"] {
        let changed = text.replacen("\"price\":0", &format!("\"price\":{}", written), 1);
        assert!(!changed.contains("12345678"));
        let r = parse_save_request(changed.as_bytes(), &["12345678"]).unwrap();
        assert_eq!(r.removed_credentials, 1, "{}", written);
        let doc = r.entries[0].text.clone().unwrap();
        assert!(!doc.contains("12345678"));
        assert_eq!(
            stored(&doc)["drawings"][0],
            json!({"id": "d1", "price": ""})
        );
    }
}

/// Web test_an_escaped_credential_is_found_too
#[test]
fn an_escaped_credential_is_found_too() {
    let secret = ["Zq9wLm3X", "c8Vb"].concat();
    let escaped: String = secret
        .chars()
        .map(|c| format!("\\u{:04x}", c as u32))
        .collect();
    let text = String::from_utf8(raw(&first_run())).unwrap();
    let changed = text.replacen(
        "\"canvas.grid.vertLines\":false",
        &format!("\"note\":\"{}\"", escaped),
        1,
    );
    let r = parse_save_request(changed.as_bytes(), &[&secret]).unwrap();
    assert_eq!(r.removed_credentials, 1);
    assert!(!r.workspace.unwrap().text.contains(&secret));
}

/// Web test_short_and_missing_credentials_match_nothing
#[test]
fn short_and_missing_credentials_match_nothing() {
    let r = parse_save_request(&raw(&first_run()), &["", "short", "1234567"]).unwrap();
    assert_eq!(r.removed_credentials, 0);
    assert_eq!(
        stored(&r.workspace.unwrap().text)["panes"][0]["symbol"],
        "NIFTY"
    );
}

/// Web test_alerts_drawings_and_the_view_are_removed_from_every_pane
#[test]
fn alerts_drawings_and_the_view_are_removed_from_every_pane() {
    let mut body = first_run();
    for pane in body["workspace"]["panes"].as_array_mut().unwrap() {
        pane["chart"]["alerts"] = json!({"version": 1, "alerts": [{"id": "a1"}]});
        pane["chart"]["drawings"] = json!({"version": 2, "drawings": []});
        pane["chart"]["viewport"] = json!({"from": 1, "to": 2});
        pane["chart"]["barSpacing"] = json!(7.5);
    }
    let ws = stored(&parse(&body).workspace.unwrap().text);
    for pane in ws["panes"].as_array().unwrap() {
        for name in ["alerts", "drawings", "viewport", "barSpacing"] {
            assert!(pane["chart"].get(name).is_none());
        }
        assert!(pane["chart"]["indicators"]
            .as_array()
            .is_some_and(|a| !a.is_empty()));
    }
}

/// Web test_the_workspace_fingerprint_covers_the_context_and_not_the_selected_pane
#[test]
fn the_workspace_fingerprint_covers_the_context_and_not_the_selected_pane() {
    let first = parse(&first_run()).workspace.unwrap();
    let mut body = first_run();
    body["workspace"]["activePaneId"] = json!("p1");
    let second = parse(&body).workspace.unwrap();
    assert_ne!(first.text, second.text);
    assert_eq!(first.sha, second.sha);
    body["workspace_context"] = json!("draft");
    let other = parse(&body).workspace.unwrap();
    assert_eq!(other.text, second.text);
    assert_ne!(other.sha, first.sha);
    let ws = super::super::tree::parse_stored(&first.text).unwrap();
    assert_eq!(first.sha, workspace_fingerprint(Some("grid"), &ws));
    let mut plain = stored(&first.text);
    plain.as_object_mut().unwrap().remove("activePaneId");
    assert_eq!(
        first.sha,
        sha256_hex(canonical(&json!({"context": "grid", "workspace": plain})))
    );
    body["workspace"]["panes"][1]["interval"] = json!("1h");
    assert_ne!(parse(&body).workspace.unwrap().sha, other.sha);
}

/// Web test_scrub_applies_the_same_rule_to_a_stored_part
#[test]
fn scrub_applies_the_same_rule_to_a_stored_part() {
    let api = api_key();
    let text = canonical(
        &json!({"version": 2, "drawings": [{"id": "d1", "botToken": "x", "text": {"value": format!("k {}", api)}}]}),
    );
    let mut value = super::super::tree::parse_stored(&text).unwrap();
    assert_eq!(scrub(&mut value, &[&api]), (1, 1));
    assert_eq!(
        canonical(&value),
        canonical(&json!({"version": 2, "drawings": [{"id": "d1", "text": {"value": ""}}]}))
    );
    let mut scalar = Node::String(format!("a {}", api));
    assert_eq!(scrub(&mut scalar, &[&api]), (0, 1));
    assert_eq!(scalar, Node::String(String::new()));
    let mut list = super::super::tree::parse_stored("[1,\"x\"]").unwrap();
    assert_eq!(scrub(&mut list, &[]), (0, 0));
    assert_eq!(canonical(&list), "[1,\"x\"]");
}

// ------------------------------------------------------------ instrument keys

/// Web test_instrument_key_follows_the_librarys_rule
#[test]
fn instrument_key_follows_the_librarys_rule() {
    for (exchange, symbol, want) in [
        ("NSE", "M&M", "NSE:M%26M"),
        ("NSE_INDEX", "NIFTY", "NSE_INDEX:NIFTY"),
        ("NFO", "NIFTY28MAR2420800CE", "NFO:NIFTY28MAR2420800CE"),
        ("NSE", "BAJAJ-AUTO", "NSE:BAJAJ-AUTO"),
        ("BSE", "A B(1)!*'~.", "BSE:A%20B(1)!*'~."),
        ("", "NIFTY", "NIFTY"),
        (" NSE ", " INFY ", "NSE:INFY"),
        ("NSE", "\u{20b9}", "NSE:%E2%82%B9"),
        ("\u{feff}NSE", "INFY\u{1f}", "NSE:INFY"),
    ] {
        assert_eq!(instrument_key(exchange, symbol), want);
    }
}

/// Web test_a_pane_without_a_symbol_has_no_current_instrument
#[test]
fn a_pane_without_a_symbol_has_no_current_instrument() {
    let mut body = first_run();
    body["workspace"]["panes"][1]["symbol"] = json!("");
    let r = parse(&body);
    assert_eq!(
        r.workspace_panes[1],
        PaneInstrument {
            id: Some("p1".into()),
            instrument: None
        }
    );
}

// ----------------------------------------- every refusal is a trader's sentence

/// Web test_no_refusal_names_a_status_code_a_field_or_an_exception
#[test]
fn no_refusal_names_a_status_code_a_field_or_an_exception() {
    let mut messages: Vec<&str> = envelope_cases()
        .into_iter()
        .map(|(_, change)| malformed(&mutated(change)))
        .collect();
    messages.push(malformed(&b"[".repeat(100_000)));
    messages.push(malformed(b"NaN"));
    messages.push(refused(
        &b" ".repeat(limits::REQUEST + 1),
        413,
        "request_too_large",
    ));
    messages.push(refused(
        &raw(&many_entries(1_001)),
        413,
        "request_too_large",
    ));
    for m in &messages {
        assert!(
            m.ends_with('.') && m.chars().next().is_some_and(char::is_uppercase),
            "{}",
            m
        );
        assert!(
            !m.contains("Error") && !m.contains("JSON") && !m.contains('_'),
            "{}",
            m
        );
        assert!(!m.chars().any(|c| "[]{}".contains(c)), "{}", m);
        assert!(
            !m.split_whitespace()
                .any(|w| w.len() == 3 && w.chars().all(|c| c.is_ascii_digit())),
            "{}",
            m
        );
    }
    messages.sort();
    messages.dedup();
    assert_eq!(messages, vec![MALFORMED_MESSAGE, TOO_LARGE_MESSAGE]);
}
