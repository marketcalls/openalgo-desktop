//! The wire's small shared rules (web `test_chart_sync_document.py` and
//! `test_chart_sync_state_reply.py` cases on times, ETags and gzip).

use super::*;

#[test]
fn sha256_is_lower_case_hex() {
    assert_eq!(
        sha256_hex("abc"),
        "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
    );
}

#[test]
fn times_are_second_precision_utc_and_read_back() {
    let t = DateTime::parse_from_rfc3339("2026-11-28T11:12:40.750+05:30")
        .unwrap()
        .with_timezone(&Utc);
    assert_eq!(iso(t), "2026-11-28T05:42:40Z");
    assert_eq!(iso(to_second(t)), "2026-11-28T05:42:40Z");
    assert_eq!(parse_iso("2026-11-28T05:42:40Z"), Some(to_second(t)));
    assert_eq!(parse_iso("2026-11-28T05:42:40"), Some(to_second(t)));
    assert_eq!(parse_iso("yesterday"), None);
}

/// Web test_chart_sync_document.py::test_acked_at_is_read_for_a_first_run_and_a_bad_time_is_none
#[test]
fn an_acknowledged_time_needs_an_offset() {
    let t = parse_acked("2026-11-21T09:30:00.250+05:30").unwrap();
    assert_eq!(t.to_rfc3339(), "2026-11-21T04:00:00.250+00:00");
    assert!(parse_acked("2026-11-20T04:01:13Z").is_some());
    assert!(parse_acked("2026-11-20T04:01:13z").is_some());
    assert_eq!(parse_acked("2026-11-20T04:01:13"), None);
    assert_eq!(parse_acked("yesterday"), None);
    assert_eq!(
        parse_acked(&format!("2026-11-20T04:01:13.{}Z", "1".repeat(30))),
        None
    );
}

/// Web test_chart_sync_state_reply.py::test_if_none_match_is_read_as_a_list_compared_weakly
/// and ::test_a_mismatch_or_no_header_does_not_match
#[test]
fn if_none_match_is_a_weakly_compared_list_or_a_star() {
    let tag = "\"cs1-abc\"";
    assert!(etag_matches(Some("\"cs1-abc\""), tag));
    assert!(etag_matches(Some("W/\"cs1-abc\""), tag));
    assert!(etag_matches(Some("\"x\", W/\"cs1-abc\""), tag));
    assert!(etag_matches(Some("*"), tag));
    assert!(!etag_matches(Some("\"cs1-abd\""), tag));
    assert!(!etag_matches(Some(""), tag));
    assert!(!etag_matches(None, tag));
    assert!(etag_matches(Some("\"5f3a\""), "W/\"5f3a\""));
}

#[test]
fn gzip_is_accepted_only_with_a_quality_above_zero() {
    assert!(accepts_gzip(Some("gzip")));
    assert!(accepts_gzip(Some("br, gzip;q=0.5")));
    assert!(accepts_gzip(Some("*")));
    assert!(!accepts_gzip(Some("gzip;q=0")));
    assert!(!accepts_gzip(Some("gzip;q=x")));
    assert!(!accepts_gzip(Some("br, deflate")));
    assert!(!accepts_gzip(None));
}
