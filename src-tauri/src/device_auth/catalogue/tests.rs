use super::*;

fn on() -> DeviceSettings {
    DeviceSettings {
        enabled: true,
        ..Default::default()
    }
}

fn writes_off() -> DeviceSettings {
    DeviceSettings {
        enabled: true,
        write_enabled: false,
        ..Default::default()
    }
}

fn names(scopes: &[Scope]) -> Vec<&'static str> {
    scopes.iter().map(|s| s.as_str()).collect()
}

/// Web test/test_device_auth_catalogue.py::test_catalogue_entries_and_default_ticks
/// (Desktop: no `write:charts`).
#[test]
fn catalogue_entries_and_default_ticks() {
    assert_eq!(
        names(&Scope::ALL),
        ["read:market", "read:account", "write:orders", "read:charts"]
    );
    let labels: Vec<_> = Scope::ALL.iter().map(|s| s.label()).collect();
    assert_eq!(labels, ["Market data", "Account", "Trading", "Charts"]);
    assert!(!Scope::WriteOrders.default_ticked());
    assert!(Scope::ReadMarket.default_ticked());
    assert!(Scope::ReadAccount.default_ticked());
    assert!(Scope::ReadCharts.default_ticked());
    for s in Scope::ALL {
        assert!(!s.description().is_empty());
        assert_eq!(Scope::parse(s.as_str()), Some(s));
    }
}

/// The web's descriptions, word for word, except Charts, which names this
/// computer instead of the web (design revision R2.1).
#[test]
fn descriptions_are_the_webs_and_charts_names_this_computer() {
    assert_eq!(
        Scope::ReadMarket.description(),
        "Quotes, depth, history, option chains and Greeks, symbol search, expiries, holidays \
         and timings, research tools, and the live market feed."
    );
    assert_eq!(
        Scope::ReadCharts.description(),
        "Reading your chart layouts, indicators and their settings, drawings, OpenScript \
         studies and watchlists. Custom JavaScript indicators stay on this computer."
    );
}

/// Web test/test_device_auth_catalogue.py::test_reserved_names (Desktop
/// reserves nothing: `write:charts` is not in its catalogue, decision
/// 2026-12-03).
#[test]
fn change_charts_is_not_a_scope_here() {
    assert_eq!(Scope::parse("write:charts"), None);
    for raw in ["write:charts", "read:market write:charts"] {
        assert!(parse_requested(Some(raw), &[Scope::ReadMarket], &on()).is_err());
    }
}

/// Web test/test_device_auth_catalogue.py::test_writes_off_drops_trading_from_grantable_and_refuses_it
#[test]
fn writes_off_drops_trading_from_grantable_and_refuses_it() {
    let mut want = vec!["read:market", "read:account"];
    if crate::device_auth::charts::offered() {
        want.push("read:charts");
    }
    assert_eq!(names(&grantable_now(&writes_off())), want);
    assert_eq!(
        parse_requested(
            Some("read:market write:orders"),
            &[Scope::ReadMarket],
            &writes_off()
        ),
        Err(InvalidScope("write:orders".into()))
    );
}

/// Web test/test_device_auth_catalogue.py::test_charts_can_be_asked_for_alone_or_with_others,
/// Desktop: Charts is grantable only once chart sync serves devices
/// (`charts::offered`, design revision R2.2), and refused until then.
#[test]
fn charts_follow_the_one_switch() {
    let asked = parse_requested(Some("read:charts"), &[Scope::ReadMarket], &on());
    if crate::device_auth::charts::offered() {
        assert_eq!(asked, Ok(vec![Scope::ReadCharts]));
        assert_eq!(
            parse_requested(Some("read:charts read:market"), &[], &on()),
            Ok(vec![Scope::ReadMarket, Scope::ReadCharts])
        );
        assert!(grantable_now(&on()).contains(&Scope::ReadCharts));
    } else {
        assert!(asked.is_err());
        assert!(!grantable_now(&on()).contains(&Scope::ReadCharts));
        assert_eq!(
            parse_requested(None, MOBILE.default_scopes, &on()),
            Ok(vec![
                Scope::ReadMarket,
                Scope::ReadAccount,
                Scope::WriteOrders
            ]),
            "the client's default Charts is dropped, not refused"
        );
    }
}

/// Web test/test_device_auth_catalogue.py::test_unknown_scopes_are_refused
#[test]
fn unknown_scopes_are_refused() {
    for raw in [
        "admin",
        "read:market admin",
        "READ:MARKET",
        "read:market,read:account",
    ] {
        assert!(
            parse_requested(Some(raw), &[Scope::ReadMarket], &on()).is_err(),
            "{}",
            raw
        );
    }
}

/// Web test/test_device_auth_catalogue.py::test_empty_request_gets_the_defaults
#[test]
fn empty_request_gets_the_defaults() {
    let default = [Scope::ReadMarket, Scope::ReadAccount, Scope::WriteOrders];
    for raw in [None, Some(""), Some("   ")] {
        assert_eq!(parse_requested(raw, &default, &on()), Ok(default.to_vec()));
    }
}

/// Web test/test_device_auth_catalogue.py::test_defaults_drop_trading_when_writes_are_off
#[test]
fn defaults_drop_trading_when_writes_are_off() {
    let default = [Scope::ReadMarket, Scope::ReadAccount, Scope::WriteOrders];
    assert_eq!(
        parse_requested(None, &default, &writes_off()),
        Ok(vec![Scope::ReadMarket, Scope::ReadAccount])
    );
}

/// Web test/test_device_auth_catalogue.py::test_parse_dedupes_and_keeps_catalogue_order
#[test]
fn parse_dedupes_and_keeps_catalogue_order() {
    assert_eq!(
        parse_requested(Some("write:orders read:market  read:market"), &[], &on()),
        Ok(vec![Scope::ReadMarket, Scope::WriteOrders])
    );
    assert_eq!(
        scope_text(&[Scope::ReadMarket, Scope::WriteOrders]),
        "read:market write:orders"
    );
    assert_eq!(
        scopes_of_text("write:orders junk read:market"),
        vec![Scope::ReadMarket, Scope::WriteOrders]
    );
}

/// Web test/test_device_auth_catalogue.py::test_first_party_clients
#[test]
fn first_party_clients() {
    let ids: Vec<_> = CLIENTS.iter().map(|c| c.client_id).collect();
    assert_eq!(ids, ["openalgo-mobile", "openalgo-tv"]);
    let mobile = client("openalgo-mobile").unwrap();
    let tv = client("openalgo-tv").unwrap();
    assert_eq!(mobile.display_name, "OpenAlgo Mobile");
    assert_eq!(tv.display_name, "OpenAlgo TV");
    assert_eq!(
        names(mobile.default_scopes),
        ["read:market", "read:account", "write:orders", "read:charts"]
    );
    assert_eq!(
        names(tv.default_scopes),
        ["read:market", "read:account", "read:charts"]
    );
    assert_eq!(client("openalgo-desktop"), None);
    assert_eq!(client(""), None);
}

/// Web test/test_device_auth_catalogue.py::test_clean_device_name
#[test]
fn clean_device_name_cases() {
    let long = "A".repeat(60);
    let forty = "A".repeat(40);
    let cases: [(Option<&str>, &str); 12] = [
        (Some("Pixel 8 (2)"), "Pixel 8 (2)"),
        (Some("  Pixel 8  "), "Pixel 8"),
        (Some("Sam's TV-1_a.b"), "Sam's TV-1_a.b"),
        (Some(&long), &forty),
        // Cyrillic "i" looks like a Latin "i".
        (Some("P\u{0456}xel 8"), "OpenAlgo Mobile"),
        (Some("Pixel \u{1F600}"), "OpenAlgo Mobile"),
        (Some("Pixel\u{0}8"), "OpenAlgo Mobile"),
        (Some("Pixel\u{1b}[31m"), "OpenAlgo Mobile"),
        (Some("Pixel<script>"), "OpenAlgo Mobile"),
        (Some("     "), "OpenAlgo Mobile"),
        (Some(""), "OpenAlgo Mobile"),
        (None, "OpenAlgo Mobile"),
    ];
    for (raw, expected) in cases {
        assert_eq!(clean_device_name(raw, &MOBILE), expected, "{:?}", raw);
    }
}

/// Web test/test_device_auth_catalogue.py::test_clean_device_name_never_ends_in_a_space_after_the_cap
#[test]
fn clean_device_name_never_ends_in_a_space_after_the_cap() {
    let name = format!("{} C", "B".repeat(39));
    assert_eq!(clean_device_name(Some(&name), &MOBILE), "B".repeat(39));
}
