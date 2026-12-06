//! The state reply (web `test/test_chart_sync_state_reply.py`). Where the
//! web patches `SCRUB_VERSION` to hold an ETag from before an upgrade, the
//! row is marked as stored under the old rule after that ETag was read;
//! where it patches `scrub` to let a credential survive, the credential is
//! in the manifest, which no rescrub can change; where it counts
//! `gzip.compress` calls, the compressed-reply cache is read.

use super::super::reply::{self, negotiate_version, parse_budget, Read, ReadQuery};
use super::*;
use crate::trading::chart_sync::canonical::{etag_matches, sha256_hex};
use crate::trading::chart_sync::testkit::statements;
use crate::trading::chart_sync::{Caches, CHECK_UNAVAILABLE_MESSAGE};
use std::io::Read as _;

fn manifest() -> Value {
    json!({"indicators": [{"file": "vwap_bands.js", "sha256": "4f".repeat(32), "bytes": 4120}],
           "openscript": [], "skipped": []})
}

fn api_key() -> String {
    [
        "6f1c0d3e9b8a7f6e5d4c3b2a1908172635443322",
        "1100ffeeddccbbaa99887766",
    ]
    .concat()
}

/// What one reply is asked with; the web's `_reply` defaults.
struct Ask {
    manifest: Value,
    digest: String,
    credentials: Vec<String>,
    budget: i64,
    query: ReadQuery,
}

impl Default for Ask {
    fn default() -> Self {
        Ask {
            manifest: manifest(),
            digest: "ab".repeat(32),
            credentials: Vec::new(),
            budget: reply::DEFAULT_BUDGET,
            query: ReadQuery::default(),
        }
    }
}

fn ask(conn: &Connection, caches: &Caches, a: &Ask) -> super::super::Reply {
    let credentials: Vec<&str> = a.credentials.iter().map(String::as_str).collect();
    let read = Read {
        user: USER,
        manifest: &a.manifest,
        manifest_digest: &a.digest,
        credentials: &credentials,
        version: 1,
        budget: a.budget,
        query: &a.query,
    };
    reply::state_reply(conn, caches, &read).unwrap()
}

fn header<'a>(r: &'a super::super::Reply, name: &str) -> Option<&'a str> {
    r.headers
        .iter()
        .find(|(n, _)| n.eq_ignore_ascii_case(name))
        .map(|(_, v)| v.as_str())
}

fn data(r: &super::super::Reply) -> Value {
    let payload: Value = serde_json::from_slice(&r.body).unwrap();
    assert_eq!(payload["status"], "success");
    payload["data"].clone()
}

fn chosen(data: &Value) -> Vec<Key> {
    let mut out = Vec::new();
    for (context, panes) in data["drawings"].as_object().unwrap() {
        for (pane, instruments) in panes.as_object().unwrap() {
            for instrument in instruments.as_object().unwrap().keys() {
                out.push(key(context, pane, instrument));
            }
        }
    }
    out
}

/// The chosen entries in the reply's own order (a `Value`'s map sorts),
/// as the web's `_chosen` lists them.
fn chosen_in_order(r: &super::super::Reply) -> Vec<Key> {
    let payload = crate::trading::chart_sync::tree::parse(&r.body, None).unwrap();
    let drawings = payload.get("data").and_then(|d| d.get("drawings"));
    let mut out = Vec::new();
    for (context, panes) in drawings.and_then(|d| d.as_object()).unwrap() {
        for (pane, instruments) in panes.as_object().unwrap() {
            for (instrument, _) in instruments.as_object().unwrap() {
                out.push(key(context, pane, instrument));
            }
        }
    }
    out
}

fn first_run_with_ids(conn: &Connection) -> SaveResult {
    let mut b = first_run_body();
    b["custom_ids"] = json!({"vwap_bands": "vwap_bands.js", "ema": "my_ema.js"});
    save(conn, &b, t0())
}

/// A stored row written directly, bypassing the save and its scrub.
fn set_row(conn: &Connection, instrument: &str, document: &str, scrub_version: i64) {
    conn.execute(
        "UPDATE chart_sync_drawings SET document = ?1, sha256 = ?2, bytes = ?3, empty = 0,
             scrub_version = ?4 WHERE username = ?5 AND context = 'grid' AND instrument = ?6",
        rusqlite::params![
            document,
            sha256_hex(document),
            document.len() as i64,
            scrub_version,
            USER,
            instrument
        ],
    )
    .unwrap();
}

fn size_of(path: &[&str]) -> i64 {
    let mut v = first_run_body()["drawings"].clone();
    for p in path {
        v = v[*p].clone();
    }
    canonical(&v).len() as i64
}

/// Web test_after_a_first_run_the_reply_carries_the_setup_and_the_manifest
#[test]
fn after_a_first_run_the_reply_carries_the_setup_and_the_manifest() {
    let (_d, db) = db();
    let conn = db.conn().unwrap();
    let saved = first_run_with_ids(&conn);

    let r = ask(&conn, &Caches::default(), &Ask::default());

    assert_eq!(r.status, 200);
    let d = data(&r);
    assert_eq!(
        (d["format"].as_str(), d["version"].as_i64()),
        (Some("openalgo.chart-setup"), Some(1))
    );
    assert_eq!(d["store_id"], json!(saved.store_id));
    assert_eq!(
        (d["revision"].as_i64(), d["saved_at"].as_str()),
        (Some(1), Some("2026-11-28T11:12:40Z"))
    );
    assert_eq!(
        d["writer"],
        json!({"library": "2.7.5", "openalgo": "1.0.11"})
    );
    assert_eq!(d["workspace_context"], "grid");
    assert_eq!(d["workspace"], workspace());
    assert_eq!(
        sorted(chosen(&d)),
        [
            key("grid", "p0", "NSE:INFY"),
            key("grid", "p0", "NSE_INDEX:NIFTY"),
            key("grid", "p1", "NSE:M%26M")
        ]
    );
    let at = "2026-11-28T11:12:40Z";
    assert_eq!(
        d["drawings_changed"],
        json!({"grid": {"p0": {"NSE_INDEX:NIFTY": at, "NSE:INFY": at}, "p1": {"NSE:M%26M": at}}})
    );
    assert_eq!(d["drawings_omitted"], 0);
    assert_eq!(d["preferences"], first_run_body()["preferences"]);
    assert_eq!(
        d["custom_ids"],
        json!({"vwap_bands": "vwap_bands.js", "ema": "my_ema.js"})
    );
    assert_eq!(d["modules"], manifest());
    let tag = header(&r, "ETag").unwrap();
    assert!(
        tag.len() == 38 && tag.starts_with("\"cs1-") && tag.ends_with('"'),
        "{}",
        tag
    );
}

/// Web test_the_stored_texts_are_joined_byte_for_byte_without_parsing
#[test]
fn the_stored_texts_are_joined_byte_for_byte() {
    let (_d, db) = db();
    let conn = db.conn().unwrap();
    first_run_with_ids(&conn);
    let head = store::read_head_texts(&conn, USER).unwrap().unwrap();
    let keys: Vec<Key> = store::read_entry_meta(&conn, USER, &MetaQuery::default())
        .unwrap()
        .iter()
        .map(|m| m.key())
        .collect();
    let texts = store::read_entry_texts(&conn, USER, &keys).unwrap();

    let r = ask(&conn, &Caches::default(), &Ask::default());

    let body = String::from_utf8(r.body).unwrap();
    assert!(body.is_ascii());
    let workspace = head.workspace.unwrap();
    for stored in [
        &workspace,
        head.preferences.as_ref().unwrap(),
        head.custom_ids.as_ref().unwrap(),
    ]
    .into_iter()
    .chain(texts.values())
    {
        assert!(body.contains(stored.as_str()), "{}", stored);
    }
    assert!(body.contains(&format!("\"workspace\":{}", workspace)));
    assert!(body.starts_with(
        "{\"status\":\"success\",\"data\":{\"format\":\"openalgo.chart-setup\",\"version\":1,"
    ));
}

/// Web test_nothing_saved_yet_still_carries_the_manifest
#[test]
fn nothing_saved_yet_still_carries_the_manifest() {
    let (_d, db) = db();
    let conn = db.conn().unwrap();

    let r = ask(&conn, &Caches::default(), &Ask::default());

    assert_eq!(r.status, 200);
    let d = data(&r);
    assert_eq!(
        (
            d["revision"].as_i64(),
            d["store_id"].is_null(),
            d["workspace"].is_null()
        ),
        (Some(0), true, true)
    );
    assert_eq!(
        (d["drawings"].clone(), d["drawings_omitted"].clone()),
        (json!({}), json!(0))
    );
    assert_eq!(
        (d["preferences"].clone(), d["custom_ids"].clone()),
        (json!({}), json!({}))
    );
    assert_eq!(d["modules"], manifest());
    assert!(header(&r, "ETag").unwrap().starts_with("\"cs1-"));
}

/// Web test_the_headers_keep_the_reply_private_and_typed
#[test]
fn the_headers_keep_the_reply_private_and_typed() {
    let (_d, db) = db();
    let conn = db.conn().unwrap();
    first_run_with_ids(&conn);
    let r = ask(&conn, &Caches::default(), &Ask::default());

    assert_eq!(r.status, 200);
    assert_eq!(header(&r, "Content-Type"), Some("application/json"));
    assert_eq!(header(&r, "Cache-Control"), Some("private, no-cache"));
    assert_eq!(
        header(&r, "Vary"),
        Some("Authorization, Cookie, Accept-Encoding")
    );
    assert_eq!(header(&r, "X-Content-Type-Options"), Some("nosniff"));
    assert_eq!(header(&r, "Content-Encoding"), None);
}

/// Web test_the_reader_chooses_the_highest_version_the_server_writes and
/// test_a_version_that_is_not_a_positive_integer_is_a_400
#[test]
fn the_version_is_negotiated_and_a_bad_one_is_a_400() {
    for (value, version) in [(None, 1), (Some("1"), 1), (Some("7"), 1), (Some("0001"), 1)] {
        assert_eq!(negotiate_version(value).unwrap(), version);
    }
    for value in [
        "x",
        "0",
        "-1",
        "1.0",
        "",
        " 1",
        "1e3",
        "1234567890123456789",
    ] {
        match negotiate_version(Some(value)) {
            Err(ChartSyncError::Refused {
                status: 400,
                reason: "malformed",
                message,
            }) => {
                assert!(
                    !message.contains('{') && !message.contains('_'),
                    "{}",
                    message
                );
            }
            other => panic!("{:?} was not refused: {:?}", value, other.ok()),
        }
    }
}

/// Web test_the_budget_is_read_from_the_query and test_a_budget_out_of_range_is_a_400
#[test]
fn the_budget_is_read_and_one_out_of_range_is_a_400() {
    for (value, budget) in [
        (None, 1_200_000),
        (Some("0"), 0),
        (Some("200"), 200),
        (Some("8388608"), 8_388_608),
    ] {
        assert_eq!(parse_budget(value).unwrap(), budget);
    }
    for value in ["8388609", "-1", "x", "1.5", "", "123456789"] {
        assert!(
            matches!(
                parse_budget(Some(value)),
                Err(ChartSyncError::Refused { status: 400, .. })
            ),
            "{}",
            value
        );
    }
}

/// Web test_the_same_etag_is_a_304_read_from_metadata_alone
#[test]
fn the_same_etag_is_a_304_read_from_metadata_alone() {
    let (_d, db) = db();
    let conn = db.conn().unwrap();
    first_run_with_ids(&conn);
    let caches = Caches::default();
    let tag = header(&ask(&conn, &caches, &Ask::default()), "ETag")
        .unwrap()
        .to_string();

    let mut a = Ask::default();
    a.query.if_none_match = Some(tag.clone());
    let mut r = None;
    let seen = statements(&conn, || r = Some(ask(&conn, &caches, &a)));
    let r = r.unwrap();

    assert_eq!(r.status, 304);
    assert!(r.body.is_empty());
    assert_eq!(header(&r, "ETag"), Some(tag.as_str()));
    assert_eq!(header(&r, "Cache-Control"), Some("private, no-cache"));
    assert_eq!(header(&r, "Content-Type"), None);
    for sql in seen {
        let lower = sql.to_lowercase();
        assert!(
            !lower.contains("document")
                && !lower.contains("workspace, ")
                && !lower.contains("preferences,"),
            "{}",
            sql
        );
    }
}

/// Web test_if_none_match_is_read_as_a_list_compared_weakly and
/// test_a_mismatch_or_no_header_does_not_match
#[test]
fn if_none_match_is_a_weakly_compared_list() {
    let tag = format!("\"cs1-{}\"", "0".repeat(32));
    let bare = tag.trim_matches('"');
    for h in [
        format!("\"{}\"", bare),
        format!("W/\"{}\"", bare),
        format!("\"other\", \"{}\"", bare),
        format!("\"a\" ,  W/\"{}\" , \"b\"", bare),
        "*".into(),
    ] {
        assert!(etag_matches(Some(&h), &tag), "{}", h);
    }
    for h in [
        None,
        Some(String::new()),
        Some("\"cs1-other\"".into()),
        Some(bare.to_string()),
        Some("W/\"x\", \"y\"".into()),
    ] {
        assert!(!etag_matches(h.as_deref(), &tag), "{:?}", h);
    }
}

/// Web test_the_etag_names_the_exact_content
#[test]
fn the_etag_names_the_exact_content() {
    let (_d, db) = db();
    let conn = db.conn().unwrap();
    first_run_with_ids(&conn);
    let caches = Caches::default();
    let tag = |a: &Ask| header(&ask(&conn, &caches, a), "ETag").unwrap().to_string();
    let first = tag(&Ask::default());

    // The manifest digest changes it: an indicator file edited, no save.
    assert_ne!(
        tag(&Ask {
            digest: "cd".repeat(32),
            ..Ask::default()
        }),
        first
    );
    // So does the budget.
    assert_ne!(
        tag(&Ask {
            budget: 100,
            ..Ask::default()
        }),
        first
    );
    // The same revision with different content (a restored store) changes it.
    conn.execute(
        "UPDATE chart_sync_drawings SET sha256 = ?1 WHERE instrument = 'NSE_INDEX:NIFTY'",
        [&"9".repeat(64)],
    )
    .unwrap();
    let other_content = tag(&Ask::default());
    assert_ne!(other_content, first);
    assert_eq!(store::read_head(&conn, USER).unwrap().unwrap().revision, 1);
    // A new store id at the same revision changes it too.
    conn.execute(
        "UPDATE chart_sync_state SET store_id = '0123456789abcdef'",
        [],
    )
    .unwrap();
    let other_store = tag(&Ask::default());
    assert!(other_store != first && other_store != other_content);
    // And the same state gives the same ETag.
    assert_eq!(tag(&Ask::default()), other_store);
}

/// Web test_a_small_budget_keeps_each_panes_current_instrument_first
#[test]
fn a_small_budget_keeps_each_panes_current_instrument_first() {
    let (_d, db) = db();
    let conn = db.conn().unwrap();
    first_run_with_ids(&conn);
    let caches = Caches::default();
    let nifty = size_of(&["grid", "p0", "NSE_INDEX:NIFTY"]);
    let mm = size_of(&["grid", "p1", "NSE:M%26M"]);
    let with = |budget: i64| {
        data(&ask(
            &conn,
            &caches,
            &Ask {
                budget,
                ..Ask::default()
            },
        ))
    };

    let d = with(nifty + mm);
    assert_eq!(
        sorted(chosen(&d)),
        [
            key("grid", "p0", "NSE_INDEX:NIFTY"),
            key("grid", "p1", "NSE:M%26M")
        ]
    );
    assert_eq!(d["drawings_omitted"], 1);

    let d = with(nifty);
    assert_eq!(chosen(&d), [key("grid", "p0", "NSE_INDEX:NIFTY")]);
    assert_eq!(d["drawings_omitted"], 2);

    // An entry larger than what is left is passed over; smaller ones fit.
    let d = with(nifty - 1);
    assert!(chosen(&d).contains(&key("grid", "p0", "NSE:INFY")));
    assert!(!chosen(&d).contains(&key("grid", "p0", "NSE_INDEX:NIFTY")));
}

/// Web test_panes_not_on_screen_and_other_contexts_are_never_sent
#[test]
fn panes_not_on_screen_and_other_contexts_are_never_sent() {
    let (_d, db) = db();
    let conn = db.conn().unwrap();
    first_run_with_ids(&conn);
    let b = replace(json!({"drawings": {
        "grid": {"p7": {"NSE:OFF": doc(&["off"])}},
        WS_A: {"p0": {"NSE_INDEX:NIFTY": doc(&["ws"])}},
        "draft": {"p0": {"NSE:D": doc(&["d"])}},
    }}));
    save(&conn, &b, t0() + Duration::minutes(1));

    let d = data(&ask(
        &conn,
        &Caches::default(),
        &Ask {
            budget: 8_388_608,
            ..Ask::default()
        },
    ));

    let chosen = chosen(&d);
    assert!(!chosen.contains(&key("grid", "p7", "NSE:OFF")));
    assert!(chosen.iter().all(|k| k.0 == "grid"));
    assert_eq!(d["drawings_omitted"], 0);
}

/// Web test_with_a_named_workspace_on_screen_its_entry_comes_before_the_grids
#[test]
fn with_a_named_workspace_on_screen_its_entry_comes_before_the_grids() {
    let (_d, db) = db();
    let conn = db.conn().unwrap();
    first_run_with_ids(&conn);
    let ws_doc = doc(&["ws"]);
    let b = replace(json!({"workspace_context": WS_A,
        "drawings": {WS_A: {"p0": {"NSE_INDEX:NIFTY": ws_doc.clone(), "NSE:OTHER": doc(&["o"])}}}}));
    save(&conn, &b, t0() + Duration::minutes(1));
    let caches = Caches::default();
    let ws_size = canonical(&ws_doc).len() as i64;
    let grid_size = size_of(&["grid", "p0", "NSE_INDEX:NIFTY"]);
    let with = |budget: i64| {
        ask(
            &conn,
            &caches,
            &Ask {
                budget,
                ..Ask::default()
            },
        )
    };

    assert_eq!(
        chosen_in_order(&with(ws_size)),
        [key(WS_A, "p0", "NSE_INDEX:NIFTY")]
    );
    assert_eq!(
        chosen_in_order(&with(ws_size + grid_size)),
        [
            key(WS_A, "p0", "NSE_INDEX:NIFTY"),
            key("grid", "p0", "NSE_INDEX:NIFTY")
        ]
    );
    let r = with(8_388_608);
    assert_eq!(data(&r)["workspace_context"], WS_A);
    let all = chosen_in_order(&r);
    assert!(all.contains(&key(WS_A, "p0", "NSE:OTHER")));
    assert!(all.contains(&key("grid", "p1", "NSE:M%26M")));
    // The reply's own key order: the context on screen first.
    let mut contexts: Vec<String> = all.into_iter().map(|k| k.0).collect();
    contexts.dedup();
    assert_eq!(contexts, [WS_A, "grid"]);
}

/// Web test_other_entries_come_newest_first
#[test]
fn other_entries_come_newest_first() {
    let (_d, db) = db();
    let conn = db.conn().unwrap();
    first_run_with_ids(&conn);
    for (minute, name) in [(1, "NSE:OLDER"), (2, "NSE:NEWER")] {
        let b =
            replace(json!({"drawings": {"grid": {"p0": {name: doc(&[&name.to_lowercase()])}}}}));
        save(&conn, &b, t0() + Duration::minutes(minute));
    }
    let budget = size_of(&["grid", "p0", "NSE_INDEX:NIFTY"])
        + size_of(&["grid", "p1", "NSE:M%26M"])
        + canonical(&doc(&["nse:newer"])).len() as i64;

    let d = data(&ask(
        &conn,
        &Caches::default(),
        &Ask {
            budget,
            ..Ask::default()
        },
    ));

    assert!(chosen(&d).contains(&key("grid", "p0", "NSE:NEWER")));
    assert!(!chosen(&d).contains(&key("grid", "p0", "NSE:OLDER")));
}

/// Web test_a_row_stored_under_the_old_rule_is_scrubbed_before_it_is_served
#[test]
fn a_row_stored_under_the_old_rule_is_scrubbed_before_it_is_served() {
    let (_d, db) = db();
    let conn = db.conn().unwrap();
    first_run_with_ids(&conn);
    let leaky = canonical(
        &json!({"version": 2, "drawings": [{"id": "d1", "botToken": "123:abc", "x": 1}]}),
    );
    set_row(&conn, "NSE_INDEX:NIFTY", &leaky, 2);
    let caches = Caches::default();
    // The ETag a reader holds from before the rule changed.
    let before = header(&ask(&conn, &caches, &Ask::default()), "ETag")
        .unwrap()
        .to_string();
    conn.execute(
        "UPDATE chart_sync_drawings SET scrub_version = 1 WHERE instrument = 'NSE_INDEX:NIFTY'",
        [],
    )
    .unwrap();
    let revision = store::read_head(&conn, USER).unwrap().unwrap().revision;

    let mut a = Ask::default();
    a.query.if_none_match = Some(before.clone());
    let r = ask(&conn, &caches, &a);

    assert_eq!(r.status, 200);
    assert_ne!(header(&r, "ETag"), Some(before.as_str()));
    assert_eq!(
        data(&r)["drawings"]["grid"]["p0"]["NSE_INDEX:NIFTY"],
        json!({"version": 2, "drawings": [{"id": "d1", "x": 1}]})
    );
    assert!(!String::from_utf8_lossy(&r.body).contains("botToken"));
    let meta = store::read_entry_meta_keys(&conn, USER, &[key("grid", "p0", "NSE_INDEX:NIFTY")])
        .unwrap()
        .remove(0);
    assert_eq!(
        meta.scrub_version,
        crate::trading::chart_sync::SCRUB_VERSION
    );
    let head = store::read_head(&conn, USER).unwrap().unwrap();
    assert_eq!(head.revision, revision);
    assert_eq!(head.drawings_bytes, sum(&conn));
}

/// Web test_the_rescrub_runs_on_the_304_path_too
#[test]
fn the_rescrub_runs_on_the_304_path_too() {
    let (_d, db) = db();
    let conn = db.conn().unwrap();
    first_run_with_ids(&conn);
    let leaky = canonical(&json!({"version": 2, "drawings": [{"id": "d1", "api_token": "zz"}]}));
    set_row(&conn, "NSE:M%26M", &leaky, 2);
    let caches = Caches::default();
    let before = header(&ask(&conn, &caches, &Ask::default()), "ETag")
        .unwrap()
        .to_string();
    conn.execute(
        "UPDATE chart_sync_drawings SET scrub_version = 1 WHERE instrument = 'NSE:M%26M'",
        [],
    )
    .unwrap();

    let mut a = Ask::default();
    a.query.if_none_match = Some(before);
    let r = ask(&conn, &caches, &a);
    assert_eq!(r.status, 200);

    // Once rewritten, the new ETag is a 304 and nothing is rewritten again.
    a.query.if_none_match = header(&r, "ETag").map(String::from);
    let again = ask(&conn, &caches, &a);
    assert_eq!((again.status, again.body.is_empty()), (304, true));
    assert_eq!(header(&again, "ETag"), header(&r, "ETag"));
    let k = key("grid", "p1", "NSE:M%26M");
    assert!(
        !store::read_entry_texts(&conn, USER, std::slice::from_ref(&k)).unwrap()[&k]
            .contains("api_token")
    );
}

/// Web test_a_head_stored_under_the_old_rule_is_scrubbed_too
#[test]
fn a_head_stored_under_the_old_rule_is_scrubbed_too() {
    let (_d, db) = db();
    let conn = db.conn().unwrap();
    first_run_with_ids(&conn);
    let head = store::read_head_texts(&conn, USER).unwrap().unwrap();
    let mut ws: Value = serde_json::from_str(head.workspace.as_ref().unwrap()).unwrap();
    ws["panes"][0]["settings"]["webhookUrl"] = json!("https://example.invalid/x");
    conn.execute(
        "UPDATE chart_sync_state SET workspace = ?1, scrub_version = 1",
        [canonical(&ws)],
    )
    .unwrap();

    let r = ask(&conn, &Caches::default(), &Ask::default());

    assert_eq!(r.status, 200);
    assert!(!String::from_utf8_lossy(&r.body).contains("webhookUrl"));
    let after = store::read_head(&conn, USER).unwrap().unwrap();
    assert_eq!(
        after.scrub_version,
        crate::trading::chart_sync::SCRUB_VERSION
    );
    assert_eq!(after.revision, head.revision);
    assert!(!store::read_head_texts(&conn, USER)
        .unwrap()
        .unwrap()
        .workspace
        .unwrap()
        .contains("webhookUrl"));
}

/// Web test_a_credential_that_reached_a_stored_row_is_removed_before_it_is_sent
#[test]
fn a_credential_that_reached_a_stored_row_is_removed_before_it_is_sent() {
    let (_d, db) = db();
    let conn = db.conn().unwrap();
    first_run_with_ids(&conn);
    let key_value = api_key();
    set_row(
        &conn,
        "NSE_INDEX:NIFTY",
        &canonical(
            &json!({"version": 2, "drawings": [{"id": "d1", "text": {"value": key_value}}]}),
        ),
        2,
    );

    let r = ask(
        &conn,
        &Caches::default(),
        &Ask {
            credentials: vec![key_value.clone(), "short".into()],
            ..Ask::default()
        },
    );

    assert_eq!(r.status, 200);
    assert!(!String::from_utf8_lossy(&r.body).contains(&key_value));
    assert_eq!(
        data(&r)["drawings"]["grid"]["p0"]["NSE_INDEX:NIFTY"]["drawings"][0]["text"],
        json!({"value": ""})
    );
    let k = key("grid", "p0", "NSE_INDEX:NIFTY");
    assert!(
        !store::read_entry_texts(&conn, USER, std::slice::from_ref(&k)).unwrap()[&k]
            .contains(&key_value)
    );
}

/// Web test_an_escaped_credential_is_found_too
#[test]
fn an_escaped_credential_is_found_too() {
    let (_d, db) = db();
    let conn = db.conn().unwrap();
    first_run_with_ids(&conn);
    let secret = "cl\u{e9}-secr\u{e8}te-123".to_string();
    set_row(
        &conn,
        "NSE_INDEX:NIFTY",
        &canonical(&json!({"version": 2, "drawings": [{"id": "d1", "label": secret}]})),
        2,
    );

    let r = ask(
        &conn,
        &Caches::default(),
        &Ask {
            credentials: vec![secret.clone()],
            ..Ask::default()
        },
    );

    assert_eq!(r.status, 200);
    let escaped = crate::trading::chart_sync::tree::text(&secret);
    assert!(!String::from_utf8_lossy(&r.body).contains(&escaped[1..escaped.len() - 1]));
}

/// Web test_a_credential_that_survives_the_rescrub_is_a_503: a credential in
/// a module file name the manifest names cannot be scrubbed from the rows.
#[test]
fn a_credential_that_survives_the_rescrub_is_a_503() {
    let (_d, db) = db();
    let conn = db.conn().unwrap();
    first_run_with_ids(&conn);
    let key_value = api_key();
    let leaky = json!({"indicators": [{"file": format!("{}.js", key_value), "sha256": "4f".repeat(32), "bytes": 1}], "openscript": [], "skipped": []});

    for _ in 0..2 {
        let r = ask(
            &conn,
            &Caches::default(),
            &Ask {
                manifest: leaky.clone(),
                credentials: vec![key_value.clone()],
                ..Ask::default()
            },
        );
        assert_eq!(r.status, 503);
        assert!(!String::from_utf8_lossy(&r.body).contains(&key_value));
        let payload: Value = serde_json::from_slice(&r.body).unwrap();
        assert_eq!(
            payload,
            json!({"status": "error", "reason": "check_unavailable", "message": CHECK_UNAVAILABLE_MESSAGE})
        );
        assert_eq!(header(&r, "ETag"), None);
    }
}

fn gunzip(data: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    flate2::read::GzDecoder::new(data)
        .read_to_end(&mut out)
        .unwrap();
    out
}

/// Web test_gzip_is_used_once_per_etag_when_the_device_accepts_it
#[test]
fn gzip_is_used_once_per_etag_when_the_reader_accepts_it() {
    let (_d, db) = db();
    let conn = db.conn().unwrap();
    first_run_with_ids(&conn);
    let caches = Caches::default();
    let plain = ask(&conn, &caches, &Ask::default());
    assert!(plain.body.len() >= 1024);
    assert_eq!(caches.gzip.len(), 0);

    let mut a = Ask::default();
    a.query.accept_encoding = Some("br, gzip;q=0.8".into());
    let packed = ask(&conn, &caches, &a);
    a.query.accept_encoding = Some("gzip".into());
    let again = ask(&conn, &caches, &a);

    assert_eq!(packed.status, 200);
    assert_eq!(header(&packed, "Content-Encoding"), Some("gzip"));
    assert_eq!(header(&packed, "ETag"), header(&plain, "ETag"));
    assert_eq!(gunzip(&packed.body), plain.body);
    assert_eq!(again.body, packed.body);
    assert_eq!(caches.gzip.len(), 1, "compressed once for the ETag");

    a.query.accept_encoding = Some("gzip;q=0, deflate".into());
    let refused = ask(&conn, &caches, &a);
    assert_eq!(header(&refused, "Content-Encoding"), None);
    assert_eq!(refused.body, plain.body);
}

/// Web test_a_small_reply_is_not_compressed
#[test]
fn a_small_reply_is_not_compressed() {
    let (_d, db) = db();
    let conn = db.conn().unwrap();
    let mut a = Ask {
        manifest: json!({}),
        ..Ask::default()
    };
    a.query.accept_encoding = Some("gzip".into());
    let r = ask(&conn, &Caches::default(), &a);
    assert!(r.body.len() < 1024);
    assert_eq!(header(&r, "Content-Encoding"), None);
}

/// Web test_missing_tables_are_unavailable
#[test]
fn missing_tables_are_unavailable() {
    let (_d, db) = db();
    let conn = db.conn().unwrap();
    conn.execute_batch("DROP TABLE chart_sync_state").unwrap();
    let credentials: Vec<&str> = Vec::new();
    let read = Read {
        user: USER,
        manifest: &manifest(),
        manifest_digest: "ab",
        credentials: &credentials,
        version: 1,
        budget: 1,
        query: &ReadQuery::default(),
    };
    assert!(matches!(
        reply::state_reply(&conn, &Caches::default(), &read),
        Err(ChartSyncError::Unavailable)
    ));
}
