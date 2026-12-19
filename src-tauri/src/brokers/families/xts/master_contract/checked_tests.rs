//! RMoney's checked master (web test/test_rmoney_master_contract.py,
//! openalgo#2849). The store's side (rows keyed by exchange and token, the
//! swap only once the download is whole) is the master contract
//! service's, pinned by its own tests; the download path against the fake
//! XTS is in `tests/it/brokers_xts.rs`.

use super::checked::{indices, segment};
use super::{parse_index_list, parse_segment};
use crate::brokers::common::symbols::SymToken;
use crate::brokers::rmoney::CONFIG;
use serde_json::json;

/// A future and a calendar spread of the same underlying and expiry: the
/// template reads both as NIFTY27JAN26FUT.
const NFO: &str = concat!(
    "NSEFO|49229|1|NIFTY|NIFTY26JANFUT|FUTIDX|NIFTY-FUTIDX|2602700049229|28369.8|23211.8|1801|0.1|65|1|-1|Nifty 50|2026-01-27T14:30:00|NIFTY 27JAN2026|2|1|NIFTY26JANFUT\n",
    "NSEFO|60000|4|NIFTY|NIFTY26JAN26FEBFUT|FUTIDX|NIFTY-FUTIDX|1|1|1|1|0.1|65|1|-1|Nifty 50|2026-01-27T14:30:00|NIFTY SPD|1|1|NIFTYSPD\n",
);

/// BSE cash: an equity of series A, an index (SPOT), and two listings of
/// one symbol.
const BSE: &str = concat!(
    "BSECM|500325|8|RELIANCE|RELIANCE|A|RELIANCE-A|1|1|1|1|0.05|1|1|RELIANCE\n",
    "BSECM|1|8|SENSEX|SENSEX|SPOT|SENSEX-SPOT|1|1|1|1|0.05|1|1|SENSEX\n",
    "BSECM|900|8|TATA|TATA|A|TATA-A|1|1|1|1|0.05|1|1|TATA\n",
    "BSECM|950|8|TATA|TATA|A|TATA-A|1|1|1|1|0.05|1|1|TATA\n",
);

fn checked(seg: &str, body: &str) -> Vec<SymToken> {
    segment("RMoney", seg, body, parse_segment(seg, body, &CONFIG.hooks)).unwrap()
}

#[test]
fn calendar_spreads_are_dropped() {
    // Without the rule both rows would take the future's symbol.
    let template = parse_segment("NSEFO", NFO, &CONFIG.hooks);
    assert_eq!(template.len(), 2);
    assert!(template.iter().all(|r| r.symbol == template[0].symbol));
    let rows = checked("NSEFO", NFO);
    let tokens: Vec<&str> = rows.iter().map(|r| r.token.as_str()).collect();
    assert_eq!(tokens, ["49229"]);
}

#[test]
fn cash_rows_are_eq_and_the_newest_listing_wins() {
    let rows = checked("BSECM", BSE);
    let got: Vec<(&str, &str, &str, &str)> = rows
        .iter()
        .map(|r| {
            (
                r.symbol.as_str(),
                r.exchange.as_str(),
                r.token.as_str(),
                r.instrument_type.as_str(),
            )
        })
        .collect();
    assert_eq!(
        got,
        [
            ("RELIANCE", "BSE", "500325", "EQ"),
            ("SENSEX", "BSE_INDEX", "1", "EQ"),
            ("TATA", "BSE", "950", "EQ"),
        ]
    );
}

#[test]
fn a_segment_without_usable_rows_stops_the_refresh() {
    let e = segment("RMoney", "NSEFO", "", Vec::new()).unwrap_err();
    assert!(e
        .to_string()
        .contains("RMoney NSE F&O symbol file had no usable rows"));
}

#[test]
fn index_rows_are_eq() {
    let listed = parse_index_list(1, &json!({"indexList": ["NIFTY 50_26000"]}));
    let rows = indices("rmoney", listed, false, Vec::new());
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].symbol, "NIFTY");
    assert_eq!(rows[0].instrument_type, "EQ");
}

#[test]
fn the_same_token_on_two_exchanges_is_two_instruments() {
    let mut listed = parse_index_list(1, &json!({"indexList": ["BHARATBOND-APR30_26135"]}));
    listed.extend(parse_index_list(
        11,
        &json!({"indexList": ["CAPINS_26135"]}),
    ));
    assert_eq!(indices("rmoney", listed, false, Vec::new()).len(), 2);
}

#[test]
fn a_failed_index_list_carries_the_stored_index_rows() {
    let stored_row = |symbol: &str, exchange: &str| SymToken {
        symbol: symbol.into(),
        brsymbol: symbol.into(),
        name: symbol.into(),
        exchange: exchange.into(),
        brexchange: exchange.into(),
        token: "1".into(),
        expiry: String::new(),
        strike: 1.0,
        lot_size: 1,
        instrument_type: "EQ".into(),
        tick_size: 0.05,
    };
    let stored = vec![
        stored_row("NIFTY", "NSE_INDEX"),
        stored_row("SENSEX", "BSE_INDEX"),
        stored_row("RELIANCE", "NSE"),
    ];
    let half = parse_index_list(1, &json!({"indexList": ["NIFTY 50_26000"]}));
    let rows = indices("rmoney", half, true, stored);
    let symbols: Vec<&str> = rows.iter().map(|r| r.symbol.as_str()).collect();
    assert_eq!(symbols, ["NIFTY", "SENSEX"]);
}
