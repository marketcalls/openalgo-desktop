//! Web `test/test_kotak_funds_2424.py` (openalgo#2557): `availablecash` is
//! the cash free for new orders, `Net - Collateral` of the
//! `/quick/user/limits` reply, read here as the `/api/v1/funds` envelope
//! gives it (`account_service::live_funds`). Each case is a reply the web
//! measured: the #2224 deposit, a same-day Rs 200 deposit, margin in use
//! (the Kotak app showed Cash balance 141 and Available 136.22) and the
//! pledged account of #1955.

use super::*;
use crate::services::account_service::live_funds;

/// A limits reply: every figure `"0"` but `fields`.
fn limits(fields: Value) -> Value {
    let mut base = json!({
        "stat": "Ok",
        "stCode": 200,
        "CollateralValue": "0",
        "Collateral": "0",
        "MarginUsed": "0",
        "RmsPayInAmt": "0",
        "RmsPayOutAmt": "0",
        "Net": "0",
        "UnrealizedMtomPrsnt": "0",
        "RealizedMtomPrsnt": "0",
    });
    for (k, v) in fields.as_object().unwrap() {
        base[k] = v.clone();
    }
    base
}

fn deposit_2224() -> Value {
    limits(json!({"CollateralValue": 1040, "Net": 301040, "RmsPayInAmt": 300000}))
}

fn margin_in_use() -> Value {
    limits(json!({"CollateralValue": "141", "MarginUsed": "4.756", "Net": "136.244"}))
}

fn pledged_1955() -> Value {
    limits(
        json!({"CollateralValue": "179542.8", "Collateral": "222565.5",
                  "MarginUsed": "0.2", "Net": "402108.1"}),
    )
}

/// The `/api/v1/funds` data object for `reply`.
fn funds(reply: &Value) -> Value {
    live_funds(&super::super::funds::readable_limits(reply).unwrap())
}

/// Web `test_availablecash_is_net_minus_collateral`, each of its cases.
#[test]
fn availablecash_is_net_minus_collateral() {
    for (case, reply, expected) in [
        ("deposit_2224", deposit_2224(), "301040.00"),
        (
            "deposit_200",
            limits(json!({"CollateralValue": "0", "Net": "200", "RmsPayInAmt": "200"})),
            "200.00",
        ),
        ("margin_in_use", margin_in_use(), "136.24"),
        ("pledged_1955", pledged_1955(), "179542.60"),
        (
            "no_movement",
            limits(json!({"CollateralValue": "141", "Net": "141"})),
            "141.00",
        ),
    ] {
        assert_eq!(funds(&reply)["availablecash"], expected, "{case}");
    }
}

/// Web `test_same_day_deposit_is_counted`: the deposit sat in
/// `RmsPayInAmt` and was dropped (#2224, #2424).
#[test]
fn same_day_deposit_is_counted() {
    assert_ne!(funds(&deposit_2224())["availablecash"], "1040.00");
}

/// Web `test_availablecash_drops_by_the_margin_in_use` (QA FN-03).
#[test]
fn availablecash_drops_by_the_margin_in_use() {
    let data = funds(&margin_in_use());
    let cash: f64 = data["availablecash"].as_str().unwrap().parse().unwrap();
    assert!((cash - (141.0 - 4.756)).abs() <= 0.01, "{cash}");
    assert_eq!(data["utiliseddebits"], "4.76");
}

/// Web `test_collateral_stays_out_of_availablecash` (#1955).
#[test]
fn collateral_stays_out_of_availablecash() {
    let data = funds(&pledged_1955());
    assert_eq!(data["collateral"], "222565.50");
    let cash: f64 = data["availablecash"].as_str().unwrap().parse().unwrap();
    assert!(cash < 179542.8, "{cash}");
}

/// Web `test_withdrawal_is_taken_off`.
#[test]
fn withdrawal_is_taken_off() {
    let reply = limits(json!({"CollateralValue": "1000", "RmsPayOutAmt": "300", "Net": "700"}));
    assert_eq!(funds(&reply)["availablecash"], "700.00");
}

/// BR-03: an `Ok` reply without `Net`, the figure the cash is read from,
/// is not a zero balance (desktop rule; the web reads it as 0).
#[test]
fn a_reply_without_net_is_not_a_zero_balance() {
    let mut reply = margin_in_use();
    reply.as_object_mut().unwrap().remove("Net");
    let e = super::super::funds::readable_limits(&reply).unwrap_err();
    assert_eq!(e.code(), "BROKER_ERROR", "{e:?}");
    reply["Net"] = Value::Null;
    assert!(super::super::funds::readable_limits(&reply).is_err());
}
