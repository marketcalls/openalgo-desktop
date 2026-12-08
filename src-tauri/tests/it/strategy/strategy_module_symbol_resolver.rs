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
