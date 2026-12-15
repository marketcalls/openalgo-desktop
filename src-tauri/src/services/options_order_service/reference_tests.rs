//! Which multi-orders share one underlying price (openalgo#2767).

use super::legs_share_one_reference;

#[test]
fn a_bare_product_on_a_no_spot_exchange_shares_no_price() {
    // Each MCX expiry is written on its own future: no single price.
    assert!(!legs_share_one_reference("CRUDEOIL", "MCX"));
    assert!(!legs_share_one_reference("USDINR", "cds"));
    assert!(!legs_share_one_reference("GOLD", "NCO"));
}

#[test]
fn a_named_future_or_a_spot_is_every_legs_reference() {
    assert!(legs_share_one_reference("CRUDEOIL19NOV26FUT", "MCX"));
    assert!(legs_share_one_reference("NIFTY", "NSE_INDEX"));
    assert!(legs_share_one_reference("RELIANCE", "NSE"));
}
