use super::*;
use std::collections::BTreeSet;

fn web_inventory() -> Vec<(String, String)> {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../tests/fixtures/web/route_inventory.json");
    let doc: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
    doc["routes"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| {
            let (m, p) = r.as_str().unwrap().split_once(' ').unwrap();
            (m.to_string(), p.to_string())
        })
        .collect()
}

/// Web test/test_device_auth_api_scope_map.py::test_every_registered_pair_is_in_exactly_one_list
/// and ::test_the_counts_are_the_designs: every web endpoint is mapped or
/// named as not for devices, once, with the web's counts (17/17/25/1/17).
#[test]
fn every_web_endpoint_is_in_exactly_one_list() {
    let mapped: Vec<(String, String)> = WRITE_ORDERS
        .iter()
        .chain(READ_ACCOUNT.iter())
        .chain(READ_MARKET_POST.iter())
        .map(|n| ("POST".to_string(), format!("{}{}", P, n)))
        .chain(
            READ_MARKET_GET
                .iter()
                .map(|n| ("GET".into(), format!("{}{}", P, n))),
        )
        .chain(std::iter::once(("POST".into(), format!("{}ping", P))))
        .collect();
    let refused: Vec<(String, String)> = NOT_FOR_DEVICES
        .iter()
        .map(|(n, m)| (m.to_string(), format!("{}{}", P, n)))
        .collect();
    assert_eq!(
        (
            WRITE_ORDERS.len(),
            READ_ACCOUNT.len(),
            READ_MARKET_POST.len() + READ_MARKET_GET.len()
        ),
        (17, 17, 25)
    );
    let all: Vec<_> = mapped.iter().chain(refused.iter()).cloned().collect();
    let unique: BTreeSet<_> = all.iter().cloned().collect();
    assert_eq!(unique.len(), all.len(), "a pair is in two lists");
    let web: BTreeSet<_> = web_inventory().into_iter().collect();
    assert_eq!(web.len(), 77);
    assert_eq!(unique, web, "the map and the web's endpoints differ");
}

/// Web test/test_device_auth_api_scope_map.py::test_head_is_never_mapped,
/// ::test_trailing_slashes_do_not_matter, ::test_anything_unmapped_is_refused,
/// ::test_ping_takes_any_granted_scope and ::test_analyzer_toggle_is_not_for_devices:
/// the rule as axum routes it.
#[test]
fn the_scope_follows_the_rule_and_the_method() {
    assert_eq!(
        required_scope("/api/v1/placeorder", "POST"),
        Required::Scope(Scope::WriteOrders)
    );
    assert_eq!(
        required_scope("/api/v1/funds/", "POST"),
        Required::Scope(Scope::ReadAccount)
    );
    assert_eq!(
        required_scope("/api/v1/ticker/{symbol}", "GET"),
        Required::Scope(Scope::ReadMarket)
    );
    assert_eq!(required_scope("/api/v1/ping", "POST"), Required::Any);
    for (rule, method) in [
        ("/api/v1/funds", "GET"),
        ("/api/v1/funds", "HEAD"),
        ("/api/v1/ticker/{symbol}", "HEAD"),
        ("/api/v1/analyzer/toggle", "POST"),
        ("/api/v1/telegram/notify", "POST"),
        ("/api/v1/chart", "GET"),
        ("/api/v1/something-new", "POST"),
        ("/api/v1", "GET"),
    ] {
        assert_eq!(
            required_scope(rule, method),
            Required::NotForDevices,
            "{} {}",
            method,
            rule
        );
    }
}
