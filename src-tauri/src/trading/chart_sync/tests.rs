//! The constants are pinned to the fixture the carried page's own test pins
//! to the installed openalgo-charts (web `versions.json`), and to the design.

use super::*;

fn versions() -> serde_json::Value {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/chart_sync/versions.json");
    serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
}

fn list(v: &serde_json::Value) -> Vec<u32> {
    v.as_array()
        .unwrap()
        .iter()
        .map(|n| n.as_u64().unwrap() as u32)
        .collect()
}

/// Web test_chart_sync_document.py::test_accepted_versions_and_the_scrub_version_equal_versions_json
#[test]
fn accepted_versions_and_the_scrub_version_equal_versions_json() {
    let pinned = versions();
    assert_eq!(ENVELOPE_VERSIONS, list(&pinned["envelope"]));
    assert_eq!(CHART_STATE_VERSIONS, list(&pinned["chart_state"]));
    assert_eq!(DRAWINGS_VERSIONS, list(&pinned["drawings"]));
    assert_eq!(TIMEFRAMES_VERSIONS, list(&pinned["timeframes"]));
    assert_eq!(SCRUB_VERSION, pinned["scrub"].as_i64().unwrap());
    assert_eq!(LIBRARY, pinned["library"]);
}

/// Web test_chart_sync_document.py::test_the_limits_are_the_designs
#[test]
fn the_limits_are_the_designs() {
    use limits::*;
    assert_eq!(
        (
            REQUEST,
            ENTRIES,
            WORKSPACE,
            DOCUMENT,
            PREFERENCES,
            CUSTOM_IDS
        ),
        (1_048_576, 1_000, 524_288, 524_288, 65_536, 512)
    );
    assert_eq!(
        (NODES, DEPTH, CONTEXTS, PANES, INSTRUMENTS, STORED_DRAWINGS),
        (250_000, 64, 16, 16, 2_000, 8_388_608)
    );
    // The app's own body limit is the save's request limit.
    assert_eq!(crate::config::BODY_LIMIT_BYTES, REQUEST);
}

/// The custom indicator file rule is the custom indicator routes' own
/// (web test_the_custom_file_rule_is_the_custom_indicators_rule): one
/// function, `trading::names::is_indicator_name`, serves both.
#[test]
fn the_custom_file_rule_is_the_custom_indicator_routes_rule() {
    use crate::trading::names::is_indicator_name;
    assert!(is_indicator_name("vwap_bands.js"));
    assert!(!is_indicator_name(".hidden.js"));
    assert!(!is_indicator_name("my_ema.py"));
}
