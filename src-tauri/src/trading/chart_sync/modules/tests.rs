//! The module listing and the module reply (web
//! `test/test_chart_sync_modules.py`, `test_chart_sync_module_reply.py` and
//! `test_chart_sync_modules_credentials.py`). The web's cases about Python
//! types, imports and `LockedTTLCache` have no desktop counterpart; the
//! guide's wording is checked in the docs, not here. Credential values are
//! assembled at run time.

use super::*;
use crate::brokers::BrokerRegistry;
use crate::state::testing::{build, TestCtx};
use std::fs;
use std::path::Path;

const KIB: usize = 1024;

fn ctx() -> TestCtx {
    let now = chrono::DateTime::parse_from_rfc3339("2026-11-28T11:12:40Z")
        .unwrap()
        .with_timezone(&chrono::Utc);
    let t = build(BrokerRegistry::default(), now);
    fs::create_dir_all(&t.ctx.trading.indicators_dir).unwrap();
    fs::create_dir_all(t.ctx.trading.scripts.dir()).unwrap();
    t
}

fn indicators(t: &TestCtx) -> PathBuf {
    t.ctx.trading.indicators_dir.clone()
}

fn scripts(t: &TestCtx) -> PathBuf {
    t.ctx.trading.scripts.dir().to_path_buf()
}

fn write(dir: &Path, name: &str, data: &[u8]) -> Vec<u8> {
    fs::write(dir.join(name), data).unwrap();
    data.to_vec()
}

/// Let the clock pass the file's times before an edit that keeps its size.
/// A filesystem keeps times coarsely (ext4 to a kernel tick of a few
/// milliseconds), so an edit inside the same tick leaves the hash cache's
/// key unchanged; the listing then names the old hash until a read
/// disagrees with it and drops it
/// (`a_stale_hash_the_read_disagrees_with_is_dropped`). CI failed this way
/// on Linux (run 47696261799).
fn past_a_clock_tick() {
    std::thread::sleep(std::time::Duration::from_millis(20));
}

fn none() -> Held {
    Held::default()
}

/// A plainly fake API key, distinct from the `ab` hashes and `new_key`.
fn api_key() -> String {
    "ef".repeat(24)
}

fn broker_token() -> String {
    ["eyJ0eXAiOiJKV1QiLCJhbGc", ".sessionPart_42"].concat()
}

fn bot_token() -> String {
    ["7123456789", ":AAH-fakeBotTokenPart"].concat()
}

fn alert_hook() -> String {
    [
        "https://hooks.slack.com/services/T000",
        "/B000/fakewebhookpart",
    ]
    .concat()
}

fn creds() -> Held {
    Held::of(&[
        (Kind::ApiKey, &api_key()),
        (Kind::BrokerToken, &broker_token()),
        (Kind::Telegram, &bot_token()),
        (Kind::AlertChannel, &alert_hook()),
    ])
}

fn files(m: &Manifest) -> (Vec<&str>, Vec<&str>) {
    (
        m.indicators.iter().map(|e| e.file.as_str()).collect(),
        m.openscript.iter().map(|e| e.file.as_str()).collect(),
    )
}

fn skips(m: &Manifest) -> Vec<(String, &'static str, Option<Kind>)> {
    m.skipped
        .iter()
        .map(|s| (s.file.clone(), s.reason, s.credential))
        .collect()
}

fn body_text(r: &Reply) -> Value {
    serde_json::from_slice(&r.body).unwrap()
}

fn header<'a>(r: &'a Reply, name: &str) -> Option<&'a str> {
    r.headers
        .iter()
        .find(|(n, _)| *n == name)
        .map(|(_, v)| v.as_str())
}

/// Web test_three_indicators_and_two_scripts_are_listed_with_their_hashes
#[tokio::test]
async fn indicators_and_scripts_are_listed_with_their_hashes() {
    let t = ctx();
    let vwap = write(
        &indicators(&t),
        "vwap_bands.js",
        b"export default function (api) { /* vwap */ }\n",
    );
    write(
        &indicators(&t),
        "ema-ribbon.js",
        b"export default function (api) { /* ema */ }\n",
    );
    write(
        &indicators(&t),
        "Oi.Feed.js",
        b"export default function (api) { /* oi */ }\n",
    );
    let rsi = write(
        &scripts(&t),
        "rsi_div.oscript",
        b"study('RSI divergence')\n",
    );
    write(&scripts(&t), "my.trend.oscript", b"study('Trend')\n");

    let m = manifest(&t.ctx, &none());

    assert_eq!(
        files(&m),
        (
            vec!["Oi.Feed.js", "ema-ribbon.js", "vwap_bands.js"],
            vec!["my.trend.oscript", "rsi_div.oscript"]
        )
    );
    let v = m
        .indicators
        .iter()
        .find(|e| e.file == "vwap_bands.js")
        .unwrap();
    assert_eq!(
        (v.sha256.clone(), v.bytes),
        (sha256_hex(&vwap), vwap.len() as u64)
    );
    let j = m.to_json();
    assert_eq!(j["openscript"][1]["id"], "openscript:rsi_div");
    assert_eq!(j["openscript"][0]["id"], "openscript:my.trend");
    assert_eq!(j["openscript"][1]["sha256"], sha256_hex(&rsi));
    assert!(m.skipped.is_empty());
}

/// Web test_as_json_is_the_shape_the_design_fixes
#[tokio::test]
async fn the_json_is_the_shape_the_design_fixes() {
    let t = ctx();
    let vwap = write(
        &indicators(&t),
        "vwap_bands.js",
        b"export default () => {}\n",
    );
    let rsi = write(&scripts(&t), "rsi_div.oscript", b"study('x')\n");
    write(&indicators(&t), "huge.js", &vec![b'x'; 256 * KIB + 1]);

    assert_eq!(
        manifest(&t.ctx, &none()).to_json(),
        json!({
            "indicators": [{"file": "vwap_bands.js", "sha256": sha256_hex(&vwap), "bytes": vwap.len()}],
            "openscript": [{"file": "rsi_div.oscript", "id": "openscript:rsi_div", "sha256": sha256_hex(&rsi), "bytes": rsi.len()}],
            "skipped": [{"file": "huge.js", "reason": "too_large"}],
        })
    );
}

/// Web test_names_the_rules_refuse_programs_backups_and_directories_are_not_listed
/// and test_a_name_with_a_trailing_newline_is_not_listed
#[tokio::test]
async fn names_the_rules_refuse_are_not_listed() {
    let t = ctx();
    write(&indicators(&t), "good.js", b"export default () => {}\n");
    for name in [
        "_hidden.js",
        ".dot.js",
        "notes.txt",
        "good.js.bak",
        "line\n.js",
    ] {
        let _ = fs::write(indicators(&t).join(name), b"x");
    }
    fs::create_dir(indicators(&t).join("dir.js")).unwrap();
    write(&scripts(&t), "s.oscript", b"study('s')\n");
    write(&scripts(&t), "s.oscript.program.json", b"{}");
    write(&scripts(&t), "s.oscript.bak", b"x");

    let m = manifest(&t.ctx, &none());

    assert_eq!(files(&m), (vec!["good.js"], vec!["s.oscript"]));
    assert!(m.skipped.is_empty());
}

/// Web test_a_missing_folder_lists_nothing and test_a_folder_that_is_a_file_lists_nothing
#[tokio::test]
async fn a_missing_folder_or_one_that_is_a_file_lists_nothing() {
    let t = ctx();
    fs::remove_dir_all(indicators(&t)).unwrap();
    fs::remove_dir_all(scripts(&t)).unwrap();
    fs::write(scripts(&t), b"not a folder").unwrap();
    let m = manifest(&t.ctx, &none());
    assert_eq!(files(&m), (vec![], vec![]));
    let r = module_reply(&t.ctx, &"a".repeat(64), &none());
    assert_eq!(r.status, 404);
}

/// Web test_a_link_inside_the_folder_pointing_outside_it_is_skipped,
/// test_a_link_to_a_file_in_the_same_folder_is_skipped_too and
/// test_a_link_is_never_followed. Creating a link needs a privilege on
/// Windows, so these run on Unix.
#[cfg(unix)]
#[tokio::test]
async fn a_link_is_skipped_and_never_followed() {
    let t = ctx();
    let outside = tempfile::tempdir().unwrap();
    let secret = write(
        outside.path(),
        "elsewhere.js",
        b"export default () => { /* outside */ }\n",
    );
    std::os::unix::fs::symlink(
        outside.path().join("elsewhere.js"),
        indicators(&t).join("out.js"),
    )
    .unwrap();
    let real = write(&indicators(&t), "real.js", b"export default () => {}\n");
    std::os::unix::fs::symlink(
        indicators(&t).join("real.js"),
        indicators(&t).join("same.js"),
    )
    .unwrap();

    let m = manifest(&t.ctx, &none());

    assert_eq!(files(&m).0, ["real.js"]);
    assert_eq!(
        skips(&m),
        [
            ("out.js".to_string(), "outside_folder", None),
            ("same.js".to_string(), "outside_folder", None)
        ]
    );
    assert_eq!(
        module_reply(&t.ctx, &sha256_hex(&secret), &none()).status,
        404
    );
    assert_eq!(
        module_reply(&t.ctx, &sha256_hex(&real), &none()).status,
        200
    );
}

/// Web test_a_file_swapped_for_a_link_after_the_listing_is_not_served
#[cfg(unix)]
#[tokio::test]
async fn a_file_swapped_for_a_link_is_not_read() {
    let t = ctx();
    let outside = tempfile::tempdir().unwrap();
    write(outside.path(), "x.js", b"export default () => {}\n");
    let path = indicators(&t).join("swap.js");
    std::os::unix::fs::symlink(outside.path().join("x.js"), &path).unwrap();
    assert_eq!(files::read_bytes(&path), None);
}

/// Web test_a_file_over_256_kib_is_too_large_and_one_at_the_limit_is_listed
/// and test_a_module_at_the_size_limit_is_served_whole
#[tokio::test]
async fn a_file_over_256_kib_is_too_large_and_one_at_the_limit_is_listed() {
    let t = ctx();
    let at_limit = write(&indicators(&t), "a.js", &vec![b'a'; 256 * KIB]);
    write(&indicators(&t), "b.js", &vec![b'b'; 256 * KIB + 1]);

    let m = manifest(&t.ctx, &none());

    assert_eq!(files(&m).0, ["a.js"]);
    assert_eq!(skips(&m), [("b.js".to_string(), "too_large", None)]);
    let r = module_reply(&t.ctx, &sha256_hex(&at_limit), &none());
    assert_eq!((r.status, r.body.len()), (200, 256 * KIB));
}

/// Web test_the_65th_file_of_a_kind_is_too_many
#[tokio::test]
async fn the_65th_file_of_a_kind_is_too_many() {
    let t = ctx();
    for i in 0..65 {
        write(
            &indicators(&t),
            &format!("i{:02}.js", i),
            format!("// {}\n", i).as_bytes(),
        );
    }
    let m = manifest(&t.ctx, &none());
    assert_eq!(m.indicators.len(), 64);
    assert_eq!(skips(&m), [("i64.js".to_string(), "too_many", None)]);
}

/// Web test_four_mib_in_all_by_name_order and test_skipped_files_do_not_use_up_the_allowance
#[tokio::test]
async fn four_mib_in_all_by_name_order_and_skips_use_up_nothing() {
    let t = ctx();
    for i in 0..16 {
        write(
            &indicators(&t),
            &format!("f{:02}.js", i),
            &vec![b'a' + i as u8; 256 * KIB],
        );
    }
    write(&indicators(&t), "a_big.js", &vec![b'z'; 256 * KIB + 1]);
    write(&scripts(&t), "z.oscript", b"study('z')\n");

    let m = manifest(&t.ctx, &none());

    assert_eq!(
        m.indicators.len(),
        16,
        "the too-large file took no allowance"
    );
    assert_eq!(
        skips(&m),
        [
            ("a_big.js".to_string(), "too_large", None),
            ("z.oscript".to_string(), "too_many", None)
        ]
    );
}

/// Web test_a_second_listing_with_nothing_changed_hashes_nothing and
/// test_an_edit_that_keeps_the_size_changes_the_hash
#[tokio::test]
async fn an_unchanged_file_is_hashed_once_and_an_edit_is_hashed_again() {
    let t = ctx();
    write(&indicators(&t), "a.js", b"export default 1;\n");
    let first = manifest(&t.ctx, &none());
    assert_eq!(t.ctx.trading.chart_sync.module_hashes.len(), 1);
    assert_eq!(manifest(&t.ctx, &none()), first);
    assert_eq!(t.ctx.trading.chart_sync.module_hashes.len(), 1);

    past_a_clock_tick();
    let edited = write(&indicators(&t), "a.js", b"export default 2;\n");
    let second = manifest(&t.ctx, &none());
    assert_eq!(second.indicators[0].sha256, sha256_hex(&edited));
    assert_ne!(second.digest, first.digest);
}

/// Web test_the_digest_is_the_hash_of_the_sorted_rows and
/// test_a_new_skipped_file_changes_the_digest
#[tokio::test]
async fn the_digest_is_the_hash_of_the_sorted_rows() {
    let t = ctx();
    let a = write(&indicators(&t), "a.js", b"// a\n");
    let s = write(&scripts(&t), "s.oscript", b"study('s')\n");
    let m = manifest(&t.ctx, &none());
    let rows = json!([
        ["indicator", "a.js", sha256_hex(&a)],
        ["openscript", "s.oscript", sha256_hex(&s)]
    ]);
    assert_eq!(m.digest, sha256_hex(canonical(&rows)));

    write(&indicators(&t), "huge.js", &vec![b'x'; 256 * KIB + 1]);
    let skipped = manifest(&t.ctx, &none());
    let rows = json!([
        ["indicator", "a.js", sha256_hex(&a)],
        ["indicator", "huge.js", "skipped:too_large"],
        ["openscript", "s.oscript", sha256_hex(&s)]
    ]);
    assert_eq!(skipped.digest, sha256_hex(canonical(&rows)));
}

/// Web test_each_credential_the_review_named_is_skipped_with_its_kind
#[tokio::test]
async fn each_credential_is_skipped_with_its_kind_and_never_served() {
    let t = ctx();
    let leaky = [
        (
            "oi_feed.js",
            format!("const k = '{}'\nexport default () => {{}}\n", api_key()),
        ),
        (
            "orders.js",
            format!("// session {}\nexport default () => {{}}\n", broker_token()),
        ),
        (
            "notify.js",
            format!("const bot = '{}'\nexport default () => {{}}\n", bot_token()),
        ),
    ];
    for (name, data) in &leaky {
        write(&indicators(&t), name, data.as_bytes());
    }
    write(&indicators(&t), "vwap.js", b"export default () => {}\n");
    let alert = format!("// alerts go to {}\nstudy('x')\n", alert_hook());
    write(&scripts(&t), "alerting.oscript", alert.as_bytes());
    write(&scripts(&t), "clean.oscript", b"study('clean')\n");

    let m = manifest(&t.ctx, &creds());

    assert_eq!(files(&m), (vec!["vwap.js"], vec!["clean.oscript"]));
    assert_eq!(
        skips(&m),
        [
            (
                "notify.js".to_string(),
                "contains_credential",
                Some(Kind::Telegram)
            ),
            (
                "oi_feed.js".to_string(),
                "contains_credential",
                Some(Kind::ApiKey)
            ),
            (
                "orders.js".to_string(),
                "contains_credential",
                Some(Kind::BrokerToken)
            ),
            (
                "alerting.oscript".to_string(),
                "contains_credential",
                Some(Kind::AlertChannel)
            ),
        ]
    );
    assert_eq!(
        m.to_json()["skipped"][0],
        json!({"file": "notify.js", "reason": "contains_credential", "credential": "telegram"})
    );
    for data in leaky
        .iter()
        .map(|(_, d)| d.as_str())
        .chain([alert.as_str()])
    {
        let r = module_reply(&t.ctx, &sha256_hex(data), &creds());
        assert_eq!(r.status, 404);
        assert_eq!(body_text(&r)["message"], NOT_ON_OPENALGO_MESSAGE);
        assert!(!m.to_json().to_string().contains(&sha256_hex(data)));
    }
}

/// Web test_the_credential_is_found_at_the_very_start_and_end_of_a_file and
/// test_the_kind_named_is_the_credential_found_first_in_the_file
#[tokio::test]
async fn a_credential_at_either_end_is_found_and_the_first_names_the_kind() {
    let t = ctx();
    write(&indicators(&t), "start.js", api_key().as_bytes());
    write(
        &indicators(&t),
        "end.js",
        format!("// x\n{}", broker_token()).as_bytes(),
    );
    write(
        &indicators(&t),
        "both.js",
        format!("{} {}", broker_token(), api_key()).as_bytes(),
    );

    let m = manifest(&t.ctx, &creds());

    assert_eq!(
        skips(&m),
        [
            (
                "both.js".to_string(),
                "contains_credential",
                Some(Kind::BrokerToken)
            ),
            (
                "end.js".to_string(),
                "contains_credential",
                Some(Kind::BrokerToken)
            ),
            (
                "start.js".to_string(),
                "contains_credential",
                Some(Kind::ApiKey)
            ),
        ]
    );
}

/// Web test_the_order_the_pairs_come_in_changes_nothing and
/// test_a_value_held_under_two_kinds_is_named_by_the_first_kind_of_the_design
/// (the reader keeps a value under the first kind it finds; the search
/// takes it as held).
#[tokio::test]
async fn the_order_the_credentials_come_in_changes_nothing() {
    let t = ctx();
    write(&indicators(&t), "x.js", api_key().as_bytes());
    let one = Held::of(&[
        (Kind::ServerSecret, &api_key()),
        (Kind::BrokerKey, &bot_token()),
    ]);
    let two = Held::of(&[
        (Kind::BrokerKey, &bot_token()),
        (Kind::ServerSecret, &api_key()),
    ]);
    assert_eq!(Search::of(&one).fingerprint, Search::of(&two).fingerprint);
    let m = manifest(&t.ctx, &one);
    assert_eq!(m, manifest(&t.ctx, &two));
    assert_eq!(
        skips(&m),
        [(
            "x.js".to_string(),
            "contains_credential",
            Some(Kind::ServerSecret)
        )]
    );
    let twice = Held::of(&[(Kind::ServerSecret, &api_key()), (Kind::ApiKey, &api_key())]);
    assert_eq!(twice.values().len(), 1);
}

/// Web test_a_file_holding_another_64_hex_string_is_listed
#[tokio::test]
async fn a_file_holding_another_64_hex_string_is_listed() {
    let t = ctx();
    write(
        &indicators(&t),
        "hash.js",
        format!("// {}\n", "ab".repeat(32)).as_bytes(),
    );
    assert_eq!(files(&manifest(&t.ctx, &creds())).0, ["hash.js"]);
}

/// Web test_a_regenerated_key_is_checked_again and
/// test_the_check_cache_is_keyed_by_file_hash_and_a_fingerprint_of_the_set
#[tokio::test]
async fn a_regenerated_key_is_checked_again() {
    let t = ctx();
    let new_key = ["99887766554433221100", "ffeeddccbbaa0011"].concat();
    write(
        &indicators(&t),
        "x.js",
        format!("// {}\n", new_key).as_bytes(),
    );

    assert_eq!(files(&manifest(&t.ctx, &creds())).0, ["x.js"]);
    let regenerated = Held::of(&[(Kind::ApiKey, &new_key)]);
    assert!(files(&manifest(&t.ctx, &regenerated)).0.is_empty());
    assert_eq!(t.ctx.trading.chart_sync.module_checks.len(), 2);
}

/// Web test_an_empty_set_lists_everything_and_searches_nothing
#[tokio::test]
async fn an_empty_set_lists_everything_and_searches_nothing() {
    let t = ctx();
    write(&indicators(&t), "x.js", api_key().as_bytes());
    assert_eq!(files(&manifest(&t.ctx, &none())).0, ["x.js"]);
    assert_eq!(t.ctx.trading.chart_sync.module_checks.len(), 0);
}

/// Web test_a_file_named_with_a_credential_is_left_out_without_its_name
#[tokio::test]
async fn a_file_named_with_a_credential_is_left_out_without_its_name() {
    let t = ctx();
    let name = format!("k{}.js", &api_key()[..40]);
    let held = Held::of(&[(Kind::ApiKey, &api_key()[..40])]);
    write(&indicators(&t), &name, b"export default () => {}\n");

    let m = manifest(&t.ctx, &held);

    assert!(m.indicators.is_empty() && m.skipped.is_empty());
    assert!(!m.to_json().to_string().contains(&api_key()[..40]));
}

/// Web test_no_value_reaches_a_log_line_an_exception_a_repr_or_the_output
#[tokio::test]
async fn no_value_reaches_the_output() {
    let t = ctx();
    write(&indicators(&t), "k.js", api_key().as_bytes());
    let m = manifest(&t.ctx, &creds());
    let shown = format!("{:?} {}", m, m.to_json());
    for value in [api_key(), broker_token(), bot_token(), alert_hook()] {
        assert!(!shown.contains(&value));
    }
}

/// Web test_a_listed_indicator_is_served_by_its_hash and
/// test_an_openscript_source_is_served_as_plain_text
#[tokio::test]
async fn a_listed_module_is_served_by_its_hash_typed_by_kind() {
    let t = ctx();
    let js = write(&indicators(&t), "vwap.js", b"export default () => {}\n");
    let os = write(&scripts(&t), "s.oscript", b"study('s')\n");

    let r = module_reply(&t.ctx, &sha256_hex(&js), &creds());
    assert_eq!((r.status, r.body.clone()), (200, js.clone()));
    assert_eq!(
        header(&r, "Content-Type"),
        Some("text/javascript; charset=utf-8")
    );
    assert_eq!(
        header(&r, "Cache-Control"),
        Some("private, max-age=31536000, immutable")
    );
    assert_eq!(
        header(&r, "ETag").map(String::from),
        Some(format!("\"{}\"", sha256_hex(&js)))
    );
    assert_eq!(header(&r, "X-Content-Type-Options"), Some("nosniff"));
    let r = module_reply(&t.ctx, &sha256_hex(&os), &creds());
    assert_eq!(
        header(&r, "Content-Type"),
        Some("text/plain; charset=utf-8")
    );
    assert_eq!((r.status, r.body), (200, os));
}

/// Web test_a_file_edited_after_the_listing_is_the_changed_sentence and
/// test_an_unknown_hash_is_the_changed_sentence
#[tokio::test]
async fn an_unknown_or_edited_hash_is_the_changed_sentence() {
    let t = ctx();
    let old = write(&indicators(&t), "v.js", b"// one\n");
    manifest(&t.ctx, &none());
    write(&indicators(&t), "v.js", b"// two, longer\n");

    for sha in [sha256_hex(&old), "0".repeat(64)] {
        let r = module_reply(&t.ctx, &sha, &none());
        assert_eq!(r.status, 404);
        assert_eq!(
            body_text(&r),
            json!({"status": "error", "message": CHANGED_MESSAGE})
        );
        assert_eq!(header(&r, "Cache-Control"), Some("no-store"));
    }
}

/// Web test_a_malformed_hash_is_not_on_openalgo_and_never_raises
#[tokio::test]
async fn a_malformed_hash_is_not_on_openalgo() {
    let t = ctx();
    for sha in [
        "",
        "x",
        &"A".repeat(64),
        &"a".repeat(63),
        &"a".repeat(65),
        "../../etc/passwd",
    ] {
        let r = module_reply(&t.ctx, sha, &none());
        assert_eq!(r.status, 404);
        assert_eq!(body_text(&r)["message"], NOT_ON_OPENALGO_MESSAGE);
        assert_eq!(
            r.body,
            br#"{"status": "error", "message": "This indicator is not on OpenAlgo."}"#.to_vec()
        );
    }
}

/// Web test_a_file_skipped_as_too_large_is_not_served,
/// test_a_file_past_the_count_that_was_never_listed_is_not_served and
/// test_a_listed_file_pushed_past_the_count_is_not_on_openalgo
#[tokio::test]
async fn files_left_out_are_not_served() {
    let t = ctx();
    let big = write(&indicators(&t), "big.js", &vec![b'x'; 256 * KIB + 1]);
    assert_eq!(
        body_text(&module_reply(&t.ctx, &sha256_hex(&big), &none()))["message"],
        CHANGED_MESSAGE
    );

    let last = write(&indicators(&t), "z63.js", b"// listed first\n");
    manifest(&t.ctx, &none());
    for i in 0..64 {
        write(
            &indicators(&t),
            &format!("a{:02}.js", i),
            format!("// {}\n", i).as_bytes(),
        );
    }
    let r = module_reply(&t.ctx, &sha256_hex(&last), &none());
    assert_eq!(
        (r.status, body_text(&r)["message"].clone()),
        (404, json!(NOT_ON_OPENALGO_MESSAGE))
    );
}

/// Web test_bytes_holding_a_credential_are_never_served_whatever_the_check_cache_said
#[tokio::test]
async fn bytes_holding_a_credential_are_never_served_whatever_the_check_cache_said() {
    let t = ctx();
    let data = write(&indicators(&t), "x.js", api_key().as_bytes());
    let sha = sha256_hex(&data);
    let held = creds();
    let search = Search::of(&held);
    t.ctx.trading.chart_sync.module_checks.fill(
        (sha.clone(), search.fingerprint.clone()),
        Some(Check::Clean),
        t.ctx.trading.chart_sync.module_checks.generation(),
        std::time::Instant::now(),
    );

    let r = module_reply(&t.ctx, &sha, &held);

    assert_eq!(
        (r.status, body_text(&r)["message"].clone()),
        (404, json!(NOT_ON_OPENALGO_MESSAGE))
    );
    assert!(!String::from_utf8_lossy(&r.body).contains(&api_key()));
}

/// Web test_repeated_listings_leave_no_descriptor_open and
/// test_repeated_replies_leave_no_descriptor_open (fd-audit)
#[cfg(unix)]
#[tokio::test]
async fn repeated_listings_and_replies_leave_no_descriptor_open() {
    let t = ctx();
    let data = write(&indicators(&t), "x.js", b"export default () => {}\n");
    write(&scripts(&t), "s.oscript", b"study('s')\n");
    let open = || fs::read_dir("/dev/fd").map(|d| d.count()).unwrap_or(0);
    manifest(&t.ctx, &creds());
    let before = open();
    for _ in 0..100 {
        manifest(&t.ctx, &creds());
        assert_eq!(
            module_reply(&t.ctx, &sha256_hex(&data), &creds()).status,
            200
        );
    }
    // Other tests in this process open and close files too: a leak of one
    // descriptor a call would show as 200 here.
    assert!(open() < before + 50, "{} -> {}", before, open());
}

/// The kinds are the web's six, in its order.
#[test]
fn the_kinds_are_the_designs() {
    let names: Vec<&str> = Kind::ALL.iter().map(|k| k.as_str()).collect();
    assert_eq!(
        names,
        [
            "api_key",
            "broker_key",
            "broker_token",
            "telegram",
            "alert_channel",
            "server_secret"
        ]
    );
    let mut sorted = Kind::ALL.to_vec();
    sorted.sort();
    assert_eq!(sorted, Kind::ALL);
}

/// `first_match` takes the earliest position, ties to the earlier pattern.
#[test]
fn the_first_match_is_the_earliest_and_a_tie_goes_to_the_earlier_pattern() {
    assert_eq!(
        files::first_match(b"xx bbbb aaaa", &["aaaa", "bbbb"]),
        Some(1)
    );
    assert_eq!(files::first_match(b"abcdef", &["abcd", "abc"]), Some(0));
    assert_eq!(files::first_match(b"abcdef", &["abc", "abcd"]), Some(0));
    assert_eq!(files::first_match(b"abc", &["abcd"]), None);
    assert_eq!(files::first_match(b"", &["a"]), None);
}

/// What the hash cache holds after an edit the file's times did not show
/// (web `_plant_stale_hash`): a filesystem that keeps coarse times can
/// leave size and times unchanged across an edit.
fn plant_stale_hash(t: &TestCtx, name: &str) -> String {
    let path = fs::canonicalize(indicators(t)).unwrap().join(name);
    let st = fs::symlink_metadata(&path).unwrap();
    let stale = sha256_hex(b"what the file held before an edit its times did not show");
    let cache = &t.ctx.trading.chart_sync.module_hashes;
    cache.fill(
        files::hash_key(&path, &st),
        Some((stale.clone(), st.len())),
        cache.generation(),
        std::time::Instant::now(),
    );
    stale
}

/// Web test_a_stale_hash_the_read_disagrees_with_is_dropped
#[tokio::test]
async fn a_stale_hash_the_read_disagrees_with_is_dropped() {
    let t = ctx();
    let data = write(&indicators(&t), "vwap.js", b"export default () => {}\n");
    manifest(&t.ctx, &none());
    let stale = plant_stale_hash(&t, "vwap.js");
    assert_eq!(manifest(&t.ctx, &none()).indicators[0].sha256, stale);

    let r = module_reply(&t.ctx, &stale, &none());
    assert_eq!(
        (r.status, body_text(&r)["message"].clone()),
        (404, json!(CHANGED_MESSAGE))
    );

    // The next listing names the bytes really there, instead of a hash no
    // read can satisfy for the rest of the day.
    assert_eq!(
        manifest(&t.ctx, &none()).indicators[0].sha256,
        sha256_hex(&data)
    );
    assert_eq!(
        module_reply(&t.ctx, &sha256_hex(&data), &none()).status,
        200
    );
}

/// Web test_a_stale_hash_the_key_check_disagrees_with_is_dropped
#[tokio::test]
async fn a_stale_hash_the_key_check_disagrees_with_is_dropped() {
    let t = ctx();
    let data = write(&indicators(&t), "vwap.js", b"export default () => {}\n");
    manifest(&t.ctx, &creds());
    t.ctx.trading.chart_sync.module_checks.clear();
    plant_stale_hash(&t, "vwap.js");

    // The check reads the file, finds other bytes, and leaves it out this once.
    assert!(manifest(&t.ctx, &creds()).indicators.is_empty());

    let again = manifest(&t.ctx, &creds());
    let listed: Vec<&str> = again.indicators.iter().map(|e| e.sha256.as_str()).collect();
    assert_eq!(listed, [sha256_hex(&data)]);
}

/// Web test_a_file_that_now_holds_the_key_is_not_served
#[tokio::test]
async fn a_file_that_now_holds_the_key_is_not_served() {
    let t = ctx();
    write(&indicators(&t), "vwap.js", b"export default () => {}\n");
    let listed = manifest(&t.ctx, &creds()).indicators[0].sha256.clone();
    std::thread::sleep(std::time::Duration::from_millis(20));
    let leaky = write(
        &indicators(&t),
        "vwap.js",
        format!("const apikey = '{}'\n", api_key()).as_bytes(),
    );

    // The old bytes are gone: that hash names nothing now.
    let r = module_reply(&t.ctx, &listed, &creds());
    assert_eq!(
        (r.status, body_text(&r)["message"].clone()),
        (404, json!(CHANGED_MESSAGE))
    );
    assert!(!String::from_utf8_lossy(&r.body).contains(&api_key()));
    // The new bytes are known, and held back.
    let again = module_reply(&t.ctx, &sha256_hex(&leaky), &creds());
    assert_eq!(
        (again.status, body_text(&again)["message"].clone()),
        (404, json!(NOT_ON_OPENALGO_MESSAGE))
    );
    assert!(!String::from_utf8_lossy(&again.body).contains(&api_key()));
}

/// Web test_bytes_shared_by_a_listed_file_and_a_left_out_one_are_served: a
/// copy pushed past the count does not hold back the listed file with its
/// bytes.
#[tokio::test]
async fn bytes_shared_by_a_listed_file_and_a_left_out_one_are_served() {
    let t = ctx();
    let data = write(&indicators(&t), "vwap.js", b"export default () => {}\n");
    write(&indicators(&t), "zz_copy.js", &data);
    manifest(&t.ctx, &creds());
    for i in 0..63 {
        write(
            &indicators(&t),
            &format!("a{:02}.js", i),
            format!("// {}\n", i).as_bytes(),
        );
    }
    let now = manifest(&t.ctx, &creds());
    assert!(skips(&now).contains(&("zz_copy.js".into(), "too_many", None)));
    assert!(now.indicators.iter().any(|e| e.sha256 == sha256_hex(&data)));

    let r = module_reply(&t.ctx, &sha256_hex(&data), &creds());

    assert_eq!((r.status, r.body), (200, data));
}

/// Web test_a_compiled_program_is_never_returned and
/// test_a_missing_folder_serves_nothing
#[tokio::test]
async fn a_compiled_program_or_a_missing_folder_serves_nothing() {
    let t = ctx();
    let program = write(
        &scripts(&t),
        "rsi_div.oscript.program.json",
        br#"{"version": 1, "code": []}"#,
    );
    let r = module_reply(&t.ctx, &sha256_hex(&program), &creds());
    assert_eq!(
        (r.status, body_text(&r)["message"].clone()),
        (404, json!(CHANGED_MESSAGE))
    );

    let js = write(&indicators(&t), "vwap.js", b"export default () => {}\n");
    fs::remove_dir_all(indicators(&t)).unwrap();
    fs::remove_dir_all(scripts(&t)).unwrap();
    let r = module_reply(&t.ctx, &sha256_hex(&js), &creds());
    assert_eq!(
        (r.status, body_text(&r)["message"].clone()),
        (404, json!(CHANGED_MESSAGE))
    );
}

/// Web test_an_empty_set_serves_and_searches_nothing
#[tokio::test]
async fn an_empty_set_serves_and_searches_nothing() {
    let t = ctx();
    let leaky = write(
        &indicators(&t),
        "leak.js",
        format!("// {}\n", api_key()).as_bytes(),
    );

    let r = module_reply(&t.ctx, &sha256_hex(&leaky), &none());

    assert_eq!((r.status, r.body), (200, leaky));
    assert_eq!(t.ctx.trading.chart_sync.module_checks.len(), 0);
}

// ------------------------------------------------------------------ devices

/// Web test/test_chart_sync_read_routes.py::test_a_device_gets_openscript_and_no_custom_javascript_indicator
/// and ::test_a_skip_for_another_reason_keeps_its_reason_on_a_device
/// (`chart_sync_service.device_manifest`).
#[tokio::test]
async fn a_devices_listing_offers_no_indicator_and_keeps_every_other_skip() {
    let t = ctx();
    write(&indicators(&t), "vwap_bands.js", b"export default 1;\n");
    write(
        &indicators(&t),
        "keyed.js",
        format!("const k = '{}';\n", api_key()).as_bytes(),
    );
    let script = write(&scripts(&t), "rsi_div.oscript", b"// rsi\n");
    let m = manifest(&t.ctx, &creds());

    let (view, digest) = m.for_device();

    assert_eq!(
        view,
        json!({
            "indicators": [],
            "openscript": [{"file": "rsi_div.oscript", "id": "openscript:rsi_div",
                            "sha256": sha256_hex(&script), "bytes": script.len()}],
            "skipped": [
                {"file": "keyed.js", "reason": "contains_credential", "credential": "api_key"},
                {"file": "vwap_bands.js", "reason": "not_on_devices"},
            ],
        })
    );
    assert_eq!(digest, sha256_hex(canonical(&view)));
    assert_ne!(digest, m.digest);
}

/// Web ::test_editing_an_indicator_leaves_a_devices_etag_and_moves_the_sessions:
/// a device's digest follows what a device reads.
#[tokio::test]
async fn editing_an_indicator_leaves_the_device_digest_and_a_script_moves_it() {
    let t = ctx();
    write(&indicators(&t), "vwap_bands.js", b"export default 1;\n");
    write(&scripts(&t), "rsi_div.oscript", b"// rsi\n");
    let before = manifest(&t.ctx, &none());

    past_a_clock_tick();
    write(&indicators(&t), "vwap_bands.js", b"export default 2;\n");
    let edited = manifest(&t.ctx, &none());
    past_a_clock_tick();
    write(&scripts(&t), "rsi_div.oscript", b"// rsi, tuned\n");
    let script_edited = manifest(&t.ctx, &none());

    assert_eq!(before.for_device().1, edited.for_device().1);
    assert_ne!(before.digest, edited.digest);
    assert_ne!(edited.for_device().1, script_edited.for_device().1);
}

/// Web ::test_a_device_gets_openscript_and_no_custom_javascript_indicator
/// (`_device_module`): an OpenScript source's bytes as plain text, an
/// indicator's hash the 404 that says why, never its bytes.
#[tokio::test]
async fn a_device_gets_a_script_as_text_and_an_indicator_never() {
    let t = ctx();
    let js = write(&indicators(&t), "vwap_bands.js", b"export default 1;\n");
    let script = write(&scripts(&t), "rsi_div.oscript", b"// rsi\n");

    let r = device_module_reply(&t.ctx, &sha256_hex(&script), &none());
    assert_eq!(r.status, 200);
    assert_eq!(r.body, script);
    assert_eq!(
        header(&r, "Content-Type"),
        Some("text/plain; charset=utf-8")
    );
    assert_eq!(
        header(&r, "Cache-Control"),
        Some("private, max-age=31536000, immutable")
    );

    let r = device_module_reply(&t.ctx, &sha256_hex(&js), &none());
    assert_eq!(r.status, 404);
    assert_eq!(
        body_text(&r),
        json!({"status": "error", "message": NOT_ON_DEVICES_MESSAGE, "reason": "not_on_devices"})
    );
    assert_eq!(header(&r, "Cache-Control"), Some("no-store"));
    assert!(!String::from_utf8_lossy(&r.body).contains("export default"));
    // The session still gets the indicator.
    let r = module_reply(&t.ctx, &sha256_hex(&js), &none());
    assert_eq!(r.status, 200);
    assert_eq!(
        header(&r, "Content-Type"),
        Some("text/javascript; charset=utf-8")
    );
}

/// Web `_device_module`: a hash an OpenScript file has is served to a
/// device as OpenScript even when an indicator has the very same bytes
/// (it would otherwise lend its content type); a stale or malformed hash
/// keeps the session's sentences.
#[tokio::test]
async fn bytes_an_indicator_shares_with_a_script_reach_a_device_as_text() {
    let t = ctx();
    let same = b"// same bytes\n";
    write(&indicators(&t), "a.js", same);
    write(&scripts(&t), "b.oscript", same);

    let r = device_module_reply(&t.ctx, &sha256_hex(same), &none());
    assert_eq!(r.status, 200);
    assert_eq!(
        header(&r, "Content-Type"),
        Some("text/plain; charset=utf-8")
    );

    let stale = device_module_reply(&t.ctx, &"ab".repeat(32), &none());
    assert_eq!(body_text(&stale)["message"], CHANGED_MESSAGE);
    let malformed = device_module_reply(&t.ctx, "NOT-A-HASH", &none());
    assert_eq!(body_text(&malformed)["message"], NOT_ON_OPENALGO_MESSAGE);
}
