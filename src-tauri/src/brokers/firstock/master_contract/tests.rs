//! Instrument types, and which rows are kept (web
//! `test/test_firstock_instrument_types.py`, openalgo#3009).

use super::*;

const HEADER: &str = "Exchange,Token,LotSize,TradingSymbol,CompanyName,ISIN,TickSize,FreezeQty\n";

/// `symbol exchange type` of each row.
fn typed(rows: &[SymToken]) -> Vec<String> {
    let one = |r: &SymToken| format!("{} {} {}", r.symbol, r.exchange, r.instrument_type);
    rows.iter().map(one).collect()
}

/// web test_nse_shares_of_every_series_and_indices_are_eq and
/// test_bse_shares_and_indices_are_eq.
#[test]
fn shares_of_every_series_and_indices_are_eq() {
    let nse = HEADER.to_string()
        + "NSE,2885,1,RELIANCE-EQ,RELIANCE,INE002A01018,0.1,100\n"
        + "NSE,7759,1,ABAN-BE,ABAN OFFSHORE,INE421A01028,0.01,100\n"
        + "NSE,26009,0,BANKNIFTY,NIFTY BANK,,0,0\n";
    let rows = parse_file("NSE", &nse);
    assert_eq!(
        typed(&rows),
        ["RELIANCE NSE EQ", "ABAN NSE EQ", "BANKNIFTY NSE_INDEX EQ"]
    );
    let sent: Vec<&str> = rows.iter().map(|r| r.brsymbol.as_str()).collect();
    assert_eq!(sent, ["RELIANCE-EQ", "ABAN-BE", "BANKNIFTY"]);

    let bse = HEADER.to_string()
        + "BSE,500325,1,RELIANCE,RELIANCE,INE002A01018,0.05,100\n"
        + "BSE,1,0,SENSEX,SENSEX,,0,0\n";
    assert_eq!(
        typed(&parse_file("BSE", &bse)),
        ["RELIANCE BSE EQ", "SENSEX BSE_INDEX EQ"]
    );
}

fn index_list() -> Vec<SymToken> {
    parse_index_list(&json!({"status": "success", "data": [
        {"exchange": "NSE", "token": "26000", "tradingSymbol": "Nifty 50", "idxname": "NIFTY"},
        {"exchange": "BSE", "token": 1008, "tradingSymbol": "BSE200", "idxname": "BSE200"},
    ]}))
}

/// web test_indices_from_the_index_list_are_eq,
/// test_an_index_from_both_the_file_and_the_index_list_is_stored_once and
/// test_a_token_used_on_two_exchanges_keeps_both_instruments: the desktop
/// stored an index of both sources twice.
#[test]
fn an_instrument_is_kept_once_and_a_token_belongs_to_its_exchange() {
    let file = HEADER.to_string()
        + "NSE,1008,1,ELECTCAST-EQ,ELECTROSTEEL,INE086A01029,0.01,100\n"
        + "NSE,26000,0,NIFTY,Nifty 50,,0,0\n";
    let mut rows = parse_file("NSE", &file);
    rows.extend(index_list());
    assert_eq!(
        typed(&once_each(rows)),
        [
            "ELECTCAST NSE EQ",
            "NIFTY NSE_INDEX EQ",
            "BSE200 BSE_INDEX EQ"
        ]
    );
}

/// web test_stored_indices_survive_a_failed_index_list: told by their exchange,
/// since a share is EQ too.
#[test]
fn stored_indices_are_told_by_their_exchange() {
    let mut stored = parse_file(
        "NSE",
        &(HEADER.to_string() + "NSE,7759,1,ABAN-BE,ABAN OFFSHORE,INE421A01028,0.01,100\n"),
    );
    stored.extend(index_list());
    assert_eq!(
        typed(&index_rows(&stored)),
        ["NIFTY NSE_INDEX EQ", "BSE200 BSE_INDEX EQ"]
    );
}
