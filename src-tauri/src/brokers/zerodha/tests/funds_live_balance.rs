//! Web `test/test_zerodha_funds_live_balance.py` (openalgo#2548,
//! `dfe685ecb`): `availablecash` is Kite's live cash balance
//! (`available.live_balance`, "Available cash" on Kite's Funds page),
//! read as the `/api/v1/funds` envelope gives it
//! (`account_service::live_funds`).
//!
//! Each equity segment is a real `/user/margins` reply of the web test: an
//! account with 11.40 blocked (Kite showed 583.50, OpenAlgo 594.90), the
//! #1582 account whose F&O margin came from collateral (its live balance
//! equals its cash), and two same-day snapshots with an F&O position open
//! and after the exit, where OpenAlgo reported the opening balance both
//! times.

use super::*;
use crate::brokers::zerodha::funds::readable_margins;
use crate::services::account_service::live_funds;
use serde_json::json;

fn empty_segment() -> Value {
    json!({
        "enabled": true,
        "net": 0,
        "available": {"adhoc_margin": 0, "cash": 0, "opening_balance": 0,
                      "live_balance": 0, "collateral": 0, "intraday_payin": 0},
        "utilised": {"debits": 0},
    })
}

fn equity_margin_in_use() -> Value {
    json!({
        "enabled": true,
        "net": 593.14145,
        "available": {"adhoc_margin": 0, "cash": 594.9, "opening_balance": 594.9,
                      "live_balance": 583.5, "collateral": 9.64145, "intraday_payin": 0},
        "utilised": {"debits": 11.4, "stock_collateral": 9.64145},
    })
}

fn issue_1582() -> Value {
    json!({
        "enabled": true,
        "net": 3155235,
        "available": {"adhoc_margin": 0, "cash": 349513.7, "opening_balance": 349513.7,
                      "live_balance": 349513.7, "collateral": 3136436.5, "intraday_payin": 0},
        "utilised": {"debits": 330715.2, "span": 205624, "exposure": 125091.2},
    })
}

fn fno_open() -> Value {
    json!({
        "enabled": true,
        "net": 117047.04,
        "available": {"opening_balance": 408451.4, "live_balance": 21984.56,
                      "collateral": 485273.32},
        "utilised": {"debits": 776677.68},
    })
}

fn fno_exited() -> Value {
    json!({
        "enabled": true,
        "net": 896688.72,
        "available": {"opening_balance": 408451.4, "live_balance": 411415.4,
                      "collateral": 485273.32},
        "utilised": {"debits": -2964},
    })
}

/// The `/api/v1/funds` data object for one `/user/margins` reply (web
/// `_funds`; its empty position book leaves the M2M fields at 0).
fn funds(equity: Value, commodity: Value) -> Value {
    let margins = readable_margins(json!({"equity": equity, "commodity": commodity})).unwrap();
    live_funds(&funds_from_margins(&margins))
}

/// Web `test_availablecash_is_kite_live_balance`, each of its cases.
#[test]
fn availablecash_is_kite_live_balance() {
    for (case, equity, expected) in [
        ("equity_margin_in_use", equity_margin_in_use(), "583.50"),
        ("issue_1582", issue_1582(), "349513.70"),
        ("fno_position_open", fno_open(), "21984.56"),
        ("fno_position_exited", fno_exited(), "411415.40"),
    ] {
        assert_eq!(
            funds(equity, empty_segment())["availablecash"],
            expected,
            "{case}"
        );
    }
}

/// Web `test_availablecash_moves_with_margin_use`: the opening balance is
/// the same in both snapshots; the cash is not.
#[test]
fn availablecash_moves_with_margin_use() {
    let opened = funds(fno_open(), empty_segment())["availablecash"].clone();
    let exited = funds(fno_exited(), empty_segment())["availablecash"].clone();
    assert_ne!(opened, exited);
    assert!(opened != "408451.40" && exited != "408451.40");
}

/// Web `test_collateral_and_used_margin_unchanged`.
#[test]
fn collateral_and_used_margin_unchanged() {
    let data = funds(equity_margin_in_use(), empty_segment());
    assert_eq!(data["collateral"], "9.64");
    assert_eq!(data["utiliseddebits"], "11.40");
}

/// Web `test_commodity_live_balance_is_added`.
#[test]
fn commodity_live_balance_is_added() {
    let mut commodity = empty_segment();
    commodity["available"]["live_balance"] = json!(1000.25);
    assert_eq!(
        funds(equity_margin_in_use(), commodity)["availablecash"],
        "1583.75"
    );
}

/// BR-03: margins whose equity segment has no live balance, the cash
/// figure, are not a zero balance (desktop rule; the web's KeyError gives
/// no funds either).
#[test]
fn margins_without_the_live_balance_are_not_a_zero_balance() {
    let mut equity = equity_margin_in_use();
    equity["available"]
        .as_object_mut()
        .unwrap()
        .remove("live_balance");
    let reply = json!({"equity": equity, "commodity": empty_segment()});
    let e = readable_margins(reply).unwrap_err();
    assert_eq!(e.code(), "BROKER_ERROR", "{e:?}");
}
