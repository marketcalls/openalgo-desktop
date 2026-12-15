//! web: test/test_strategy_module_symbol_resolver.py (ATM offsets)

use super::*;
use chrono::NaiveDate;
use openalgo_desktop_lib::strategy::resolver::{resolve_leg, Failure, ResolvedLeg};

/// One short weekly NIFTY call at `offset`, resolved against the support
/// master (strikes 24000 to 25000 every 50, NIFTY at 24510, so ATM is the
/// eleventh of twenty-one strikes).
async fn resolve(t: &T, offset: &str) -> Result<ResolvedLeg, Failure> {
    let mut leg = short_call_leg();
    leg["atm_offset"] = json!(offset);
    let today = NaiveDate::from_ymd_opt(2026, 10, 7).unwrap();
    resolve_leg(
        &t.symbols.snapshot(),
        t.gw.as_ref(),
        &leg,
        "NIFTY",
        "NSE_INDEX",
        today,
        None,
    )
    .await
}

/// Web test/test_strategy_module_symbol_resolver.py::TestAtmOffsets::test_an_unsupported_offset_is_named
#[tokio::test]
async fn an_unsupported_offset_is_named() {
    let t = t();
    let e = resolve(&t, "ITM51").await.unwrap_err();
    assert_eq!(e.code, "invalid_offset");
    assert!(e.error.contains("ITM51"), "{}", e.error);
    assert!(e.error.contains("ITM1 to ITM50"), "{}", e.error);
}

/// Web test/test_strategy_module_symbol_resolver.py::TestAtmOffsets::test_offsets_up_to_fifty_are_accepted_by_the_pattern
///
/// The web asserts the pattern; here each offset goes through the resolver.
/// ITM49 and OTM50 pass the pattern but walk off this twenty-one strike
/// chain, so they fail as out of range, never as an unknown offset.
#[tokio::test]
async fn offsets_up_to_fifty_are_accepted_by_the_pattern() {
    let t = t();
    for (offset, symbol) in [
        ("ITM6", "NIFTY13OCT2624200CE"),
        ("OTM10", "NIFTY13OCT2625000CE"),
    ] {
        let leg = resolve(&t, offset).await.unwrap();
        assert_eq!(leg.symbol, symbol, "{}", offset);
    }
    for offset in ["ITM49", "OTM50"] {
        let e = resolve(&t, offset).await.unwrap_err();
        assert_eq!(e.code, "offset_out_of_range", "{}", offset);
    }
    for offset in ["ITM0", "OTM51", "ITM100", "OTM05"] {
        let e = resolve(&t, offset).await.unwrap_err();
        assert_eq!(e.code, "invalid_offset", "{}", offset);
    }
}

/// The support master plus CRUDEOIL on MCX: the October future at 9522,
/// the November one at 9300, and 17NOV26 options on 9200 to 9600.
fn with_crude(t: &T) {
    let mut rows = master();
    for (s, e) in [
        ("CRUDEOIL19OCT26FUT", "19-OCT-26"),
        ("CRUDEOIL19NOV26FUT", "19-NOV-26"),
    ] {
        rows.push(row(s, "MCX", "CRUDEOIL", 100, e, 0.0, "FUTCOM"));
    }
    for k in [9200.0, 9300.0, 9400.0, 9500.0, 9600.0] {
        for ot in ["CE", "PE"] {
            let s = format!("CRUDEOIL17NOV26{}{}", k as i64, ot);
            rows.push(row(&s, "MCX", "CRUDEOIL", 100, "17-NOV-26", k, ot));
        }
    }
    t.symbols.load(rows);
    let mut ltps = t.gw.ltps.lock();
    ltps.insert(("CRUDEOIL19OCT26FUT".into(), "MCX".into()), 9522.0);
    ltps.insert(("CRUDEOIL19NOV26FUT".into(), "MCX".into()), 9300.0);
}

/// Web test/test_option_contract_month.py (openalgo#2767): an ATM leg of a
/// later contract month is measured against its own future, read from the
/// symbol whatever the broker's `instrumenttype` (`FUTCOM` here).
#[tokio::test]
async fn an_mcx_atm_leg_is_measured_against_its_own_months_future() {
    let t = t();
    with_crude(&t);
    let mut leg = short_call_leg();
    leg["expiry"] = json!("17NOV26");
    let today = NaiveDate::from_ymd_opt(2026, 10, 7).unwrap();
    let resolved = resolve_leg(
        &t.symbols.snapshot(),
        t.gw.as_ref(),
        &leg,
        "CRUDEOIL",
        "MCX",
        today,
        None,
    )
    .await
    .unwrap();
    assert_eq!(resolved.symbol, "CRUDEOIL17NOV269300CE");
    assert_eq!(resolved.underlying_ltp, Some(9300.0));

    leg["expiry"] = json!("17DEC26");
    let e = resolve_leg(
        &t.symbols.snapshot(),
        t.gw.as_ref(),
        &leg,
        "CRUDEOIL",
        "MCX",
        today,
        None,
    )
    .await
    .unwrap_err();
    assert_eq!(e.code, "no_underlying_contract");
    assert_eq!(
        e.error,
        "No CRUDEOIL futures contract on MCX expires on or after 17DEC26, so there is no contract to price a 17DEC26 option against. Check the expiry, or re-download the master contract."
    );
}
