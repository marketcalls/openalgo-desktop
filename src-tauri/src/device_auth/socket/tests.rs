//! The live feed's device rules that need no feed (web
//! `test/test_websocket_device_auth.py`, `test_websocket_device_lifetime.py`).

use super::*;

/// Web ::test_the_action_table_is_the_designs.
#[test]
fn the_action_table_is_the_designs() {
    let table: Vec<(&str, Option<&str>)> = ACTION_SCOPES
        .iter()
        .map(|(a, s)| (*a, s.map(Scope::as_str)))
        .collect();
    assert_eq!(
        table,
        vec![
            ("authenticate", None),
            ("auth", None),
            ("ping", None),
            ("get_broker_info", None),
            ("get_supported_brokers", None),
            ("subscribe", Some("read:market")),
            ("unsubscribe", Some("read:market")),
            ("unsubscribe_all", Some("read:market")),
            ("subscribe_orders", Some("read:account")),
            ("unsubscribe_orders", Some("read:account")),
        ]
    );
    assert_eq!(needed_scope("subscribe"), Some(Some(Scope::ReadMarket)));
    assert_eq!(needed_scope("ping"), Some(None));
    assert_eq!(needed_scope("placeorder"), None);
    assert_eq!(missing(Scope::ReadAccount), NO_ACCOUNT);
    assert_eq!(missing(Scope::ReadMarket), NO_MARKET);
}

/// Web ::test_a_device_socket_past_its_expiry_is_refused_before_the_sweep:
/// a socket lapses only past its token's expiry and the 30 s grace.
#[test]
fn a_socket_lapses_past_its_expiry_and_the_grace() {
    let socket = DeviceSocket {
        grant_id: "d".into(),
        username: "trader".into(),
        client_id: "openalgo-mobile".into(),
        scopes: [Scope::ReadAccount, Scope::ReadMarket]
            .into_iter()
            .collect(),
        exp: 1_000,
        address: "127.0.0.1".into(),
    };
    assert!(!socket.lapsed(1_000 + EXPIRY_GRACE));
    assert!(socket.lapsed(1_001 + EXPIRY_GRACE));
    assert_eq!(socket.scope_list(), vec!["read:market", "read:account"]);
}

/// The close codes the app acts on (docs/mobile.md section 5, design 9.1).
#[test]
fn the_close_codes_are_the_apps() {
    assert_eq!(CLOSE_EXPIRED, (4401, "sign-in expired"));
    assert_eq!(CLOSE_FAILED, (4401, "sign-in failed"));
    assert_eq!(CLOSE_SIGNED_OUT, (4403, "device signed out"));
    assert_eq!(CLOSE_TURNED_OFF, (4403, "device sign-in turned off"));
    assert_eq!(CLOSE_LOCKED, (4403, "OpenAlgo is locked"));
    assert_eq!(CLOSE_BROKER_CHANGED, (1012, "Broker credentials changed"));
}
