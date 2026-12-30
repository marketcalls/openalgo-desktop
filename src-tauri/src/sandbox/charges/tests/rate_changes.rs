//! Rates that change on a date (web `test/sandbox/test_charges.py`, "Rates
//! that change on a date", marketcalls/openalgo#2998): BSE's equity and
//! index option charges of 1 January 2027, and the lower charge on its other
//! options.

use super::super::rates::{RATE_CHANGES, STATUTORY_SCHEDULE_AS_OF};
use super::*;
use chrono::Days;

const NEW_YEAR: &str = "2027-01-01";

/// The exchange charge on one crore, so a rate reads off directly.
fn per_crore(seg: &str, exchange: &str, symbol: &str, action: &str, on: NaiveDate) -> Decimal {
    let fill = Fill {
        exchange,
        symbol,
        action,
        trade_value: dec!(10000000),
        on,
    };
    compute_charges(segment(seg), &fill, dec!(0), dec!(0)).exchange_charges
}

/// Web test_charges.py::test_bse_charges_change_with_the_first_trade_of_2027
/// (BSE notices 20261217-21 and 20261217-22, both of 17 December 2026).
#[test]
fn bse_charges_change_with_the_first_trade_of_2027() {
    for (seg, exchange, symbol, before, after) in [
        ("equity_delivery", "BSE", "SBIN", "375.00", "300.00"),
        ("equity_intraday", "BSE", "SBIN", "375.00", "300.00"),
        ("fno_options", "BFO", SENSEX_OPTION, "3250.00", "3550.00"),
        (
            "fno_options",
            "BFO",
            "BANKEX28JAN2765000PE",
            "3250.00",
            "3550.00",
        ),
    ] {
        for action in ["BUY", "SELL"] {
            let paid = |on| per_crore(seg, exchange, symbol, action, on);
            let first = date(NEW_YEAR);
            assert_eq!(paid(date(DAY)), d(before), "{seg} {symbol} {action}");
            assert_eq!(paid(first), d(after), "{seg} {symbol} {action}");
            let later = first + Days::new(400);
            assert_eq!(paid(later), d(after), "{seg} {symbol} {action}");
        }
    }
}

/// Web test_charges.py::test_the_rates_are_dated_by_the_last_change_in_force
#[test]
fn the_rates_are_dated_by_the_last_change_in_force() {
    assert_eq!(STATUTORY_SCHEDULE_AS_OF, date("2026-12-30"));
    assert_eq!(schedule_as_of(date("2026-10-05")), STATUTORY_SCHEDULE_AS_OF);
    assert_eq!(schedule_as_of(date(DAY)), STATUTORY_SCHEDULE_AS_OF);
    assert_eq!(schedule_as_of(date(NEW_YEAR)), date(NEW_YEAR));
    assert_eq!(schedule_as_of(date("2027-06-01")), date(NEW_YEAR));
}

/// Web test_charges.py::test_no_other_exchange_charge_changes_on_that_day
/// and ::test_the_main_exchange_stays_first_after_a_change
#[test]
fn no_other_exchange_charge_changes_on_that_day() {
    let mut changed = Vec::new();
    for s in SEGMENTS.iter() {
        let before = s.exchange_rates_on(date(DAY));
        let after = s.exchange_rates_on(date(NEW_YEAR));
        let exchanges = |rates: &[(&'static str, Decimal)]| -> Vec<&'static str> {
            rates.iter().map(|(e, _)| *e).collect()
        };
        assert_eq!(before, s.exchange_txn, "{}", s.key);
        assert_eq!(exchanges(&after), exchanges(s.exchange_txn), "{}", s.key);
        for ((exchange, old), (_, new)) in before.iter().zip(&after) {
            if old != new {
                changed.push((s.key, *exchange));
            }
        }
    }
    assert_eq!(
        changed,
        [
            ("equity_delivery", "BSE"),
            ("equity_intraday", "BSE"),
            ("fno_options", "BFO"),
        ]
    );
}

/// Web test_charges.py::test_other_bse_options_pay_the_lower_rate_before_and_after:
/// Rs 500 per crore of premium on Sensex 50 and stock options (BSE notice
/// 20240927-37).
#[test]
fn other_bse_options_pay_the_lower_rate_before_and_after() {
    for symbol in [
        "SENSEX5028JAN2728000CE",
        "RELIANCE28JAN271500PE",
        "BANKEXTRA28JAN27100CE",
    ] {
        for on in [DAY, NEW_YEAR] {
            let paid = per_crore("fno_options", "BFO", symbol, "SELL", date(on));
            assert_eq!(paid, dec!(500.00), "{symbol} {on}");
        }
    }
}

/// Web test_charges.py::test_only_bse_options_are_billed_by_their_underlying
#[test]
fn only_bse_options_are_billed_by_their_underlying() {
    let options = segment("fno_options").unwrap();
    let futures = segment("fno_futures").unwrap();
    let on = date(NEW_YEAR);
    assert_eq!(
        options.exchange_rate("NFO", on, Some("RELIANCE28JAN271500PE")),
        dec!(0.03553)
    );
    assert_eq!(
        futures.exchange_rate("BFO", on, Some("SENSEX5028JAN27FUT")),
        dec!(0)
    );
    // The calculator knows no symbol, and prices the contracts nearly
    // everyone trades.
    assert_eq!(options.exchange_rate("BFO", on, None), dec!(0.0355));
    // An order's exchange and symbol may be typed in small letters.
    assert_eq!(
        options.exchange_rate("bfo", on, Some("sensex07jan2785000ce")),
        dec!(0.0355)
    );
}

/// Web test_charges.py::test_every_announced_change_names_a_rate_on_the_card_and_they_are_in_order
#[test]
fn every_announced_change_names_a_rate_on_the_card_and_they_are_in_order() {
    for change in &RATE_CHANGES {
        let row = segment(change.segment).unwrap();
        assert!(
            row.exchange_txn.iter().any(|(e, _)| *e == change.exchange),
            "{change:?}"
        );
    }
    assert!(RATE_CHANGES.windows(2).all(|w| w[0].since <= w[1].since));
}

/// Web test_charges.py::test_the_calculator_prices_a_round_trip_at_the_rates_of_the_day
#[test]
fn the_calculator_prices_a_round_trip_at_the_rates_of_the_day() {
    let exchange_line = |on| {
        let trade = BuyAndSell {
            on: date(on),
            ..both("fno_options", "BFO", ["500", "500"], "1000")
        };
        estimate_round_trip(&trade, dec!(20), dec!(0))
            .unwrap()
            .total
            .exchange_charges
    };
    assert_eq!(exchange_line(DAY), dec!(325.00));
    assert_eq!(exchange_line(NEW_YEAR), dec!(355.00));
}
