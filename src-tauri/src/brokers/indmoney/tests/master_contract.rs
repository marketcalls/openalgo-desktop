//! INDmoney master contract: unique NSE symbols, index rows as OpenAlgo
//! index symbols, MCX contracts and ticks in rupees (web openalgo#2529).
//!
//! Ports `test/test_indmoney_master_contract.py` (web c4d0642e3). The
//! `mcx.csv` fixture's `SEGMENT` code and `EXPIRY_DATE` format are not in
//! the web commit; they are assumed to be the fno file's, which the web
//! parses through the same path.

use super::super::master_contract::{canonical_index_symbol, parse_csv, suffix_shared_nse_series};
use super::rows;
use crate::brokers::types::SymbolData;

fn cash(symbol: &str, token: &str, exchange: &str) -> SymbolData {
    SymbolData {
        symbol: symbol.into(),
        brsymbol: symbol.into(),
        name: symbol.into(),
        exchange: exchange.into(),
        brexchange: exchange.into(),
        token: token.into(),
        expiry: String::new(),
        strike: 0.0,
        lot_size: 1,
        instrument_type: "EQ".into(),
        tick_size: 0.05,
    }
}

/// `(symbol, token, SERIES, exchange)` rows, as the web test's `_rows`.
fn table(rows: &[(&str, &str, &str, &str)]) -> (Vec<SymbolData>, Vec<String>) {
    rows.iter()
        .map(|(s, t, ser, ex)| (cash(s, t, ex), ser.to_string()))
        .unzip()
}

fn by_token(rows: &[SymbolData]) -> Vec<(String, String)> {
    rows.iter()
        .map(|r| (r.token.clone(), r.symbol.clone()))
        .collect()
}

/// Web test/test_indmoney_master_contract.py::test_share_keeps_symbol_debt_rows_get_series_suffix
#[test]
fn share_keeps_symbol_debt_rows_get_series_suffix() {
    let (mut rows, series) = table(&[
        ("MOTHERSON", "4204", "EQ", "NSE"),
        ("MOTHERSON", "25510", "D1", "NSE"),
        ("ELECTCAST", "928", "EQ", "NSE"),
        ("ELECTCAST", "18116", "W1", "NSE"),
    ]);
    assert_eq!(suffix_shared_nse_series(&mut rows, &series), 2);
    let want: Vec<(String, String)> = [
        ("4204", "MOTHERSON"),
        ("25510", "MOTHERSON-D1"),
        ("928", "ELECTCAST"),
        ("18116", "ELECTCAST-W1"),
    ]
    .iter()
    .map(|(t, s)| (t.to_string(), s.to_string()))
    .collect();
    assert_eq!(by_token(&rows), want);
    // `name` keeps the bare company symbol.
    assert!(rows.iter().all(|r| !r.name.contains('-')));
}

/// Web test/test_indmoney_master_contract.py::test_rows_with_no_share_each_get_their_series
#[test]
fn rows_with_no_share_each_get_their_series() {
    let (mut rows, series) = table(&[
        ("IMC1", "14219", "N1", "NSE"),
        ("IMC1", "14224", "N2", "NSE"),
    ]);
    suffix_shared_nse_series(&mut rows, &series);
    let mut symbols: Vec<&str> = rows.iter().map(|r| r.symbol.as_str()).collect();
    symbols.sort_unstable();
    assert_eq!(symbols, ["IMC1-N1", "IMC1-N2"]);
}

/// Web test/test_indmoney_master_contract.py::test_unshared_symbols_and_twice_listed_tokens_are_left_alone
#[test]
fn unshared_symbols_and_twice_listed_tokens_are_left_alone() {
    let (mut rows, series) = table(&[
        ("79TS44", "1", "SG", "NSE"),     // debt row with a name of its own
        ("703RJ36", "2248", "SG", "NSE"), // one instrument listed twice
        ("703RJ36", "2248", "SG", "NSE"),
        ("HFCL", "21951", "BE", "NSE"),
        ("MOTHERSON", "517334", "A", "BSE"), // BSE groups are not NSE series
        ("MOTHERSON", "999", "B", "BSE"),
    ]);
    assert_eq!(suffix_shared_nse_series(&mut rows, &series), 0);
    let symbols: Vec<&str> = rows.iter().map(|r| r.symbol.as_str()).collect();
    assert_eq!(
        symbols,
        [
            "79TS44",
            "703RJ36",
            "703RJ36",
            "HFCL",
            "MOTHERSON",
            "MOTHERSON"
        ]
    );
}

/// Web test/test_indmoney_master_contract.py::test_index_rows_are_eq_on_the_index_exchanges
#[test]
fn index_rows_are_eq_on_the_index_exchanges() {
    use super::super::master_contract::assign;
    assert_eq!(
        assign("NSE", "NIFTY 50", "INDEX", "", "index").unwrap(),
        ("NSE_INDEX", "NSE", "EQ".to_string())
    );
    assert_eq!(
        assign("BSE", "SENSEX", "INDEX", "", "index").unwrap(),
        ("BSE_INDEX", "BSE", "EQ".to_string())
    );
}

/// Web test/test_indmoney_master_contract.py::test_index_display_names_become_openalgo_symbols
#[test]
fn index_display_names_become_openalgo_symbols() {
    for (name, symbol) in [
        ("NIFTY 50", "NIFTY"),
        ("Nifty Auto", "NIFTYAUTO"), // folded
        ("Nifty Midcap 150", "NIFTYMIDCAP150"),
        ("Nifty Private Bank", "NIFTYPVTBANK"), // renamed
        ("S&P BSE 500", "BSE500"),
        ("BSE Mid-Cap", "BSEMIDCAP"),
        ("S&P BSE OIL & GAS", "BSEOIL&GAS"),
        ("S&P BSE SENSEX 50", "SENSEX50"),
        ("SENSEX", "SENSEX"),
    ] {
        assert_eq!(canonical_index_symbol(name), symbol, "{name}");
    }
}

/// The equity file through the parser: the share keeps MOTHERSON and
/// ELECTCAST, the debenture and the warrant take their series.
#[test]
fn equity_file_resolves_the_share() {
    let r = super::master();
    assert_eq!(r.by_symbol("NSE", "MOTHERSON").unwrap().token, "4204");
    let debt = r.by_symbol("NSE", "MOTHERSON-D1").unwrap();
    assert_eq!(
        (
            debt.token.as_str(),
            debt.brsymbol.as_str(),
            debt.name.as_str()
        ),
        ("25510", "MOTHERSON", "MOTHERSON")
    );
    assert_eq!(r.by_symbol("NSE", "ELECTCAST").unwrap().token, "928");
    assert_eq!(r.by_symbol("NSE", "ELECTCAST-W1").unwrap().token, "18116");
    assert!(r.by_symbol("NSE", "IMC1-N1").is_some());
    assert!(r.by_symbol("NSE", "IMC1-N2").is_some());
    // BSE is untouched.
    assert_eq!(r.by_symbol("BSE", "SBIN").unwrap().token, "500112");
}

/// The mcx file (web "MCX symbols in OpenAlgo format"): the root from
/// SYMBOL_NAME, futures and options in the OpenAlgo format, the tick in
/// rupees.
#[test]
fn mcx_contracts_take_their_root_from_symbol_name() {
    let rows = parse_csv(
        "mcx",
        include_str!("../../../../tests/fixtures/brokers/indmoney/mcx.csv"),
    );
    let fut = rows.iter().find(|r| r.token == "447552").unwrap();
    assert_eq!(
        (
            fut.symbol.as_str(),
            fut.name.as_str(),
            fut.exchange.as_str(),
            fut.brexchange.as_str(),
            fut.instrument_type.as_str()
        ),
        ("CRUDEOIL18DEC26FUT", "CRUDEOIL", "MCX", "MCX", "FUT")
    );
    assert_eq!(
        (
            fut.brsymbol.as_str(),
            fut.expiry.as_str(),
            fut.lot_size,
            fut.tick_size
        ),
        ("CRUDEOIL 18 Dec Fut", "18-DEC-26", 100, 1.0)
    );
    let pe = rows.iter().find(|r| r.token == "488390").unwrap();
    assert_eq!(
        (
            pe.symbol.as_str(),
            pe.name.as_str(),
            pe.strike,
            pe.instrument_type.as_str()
        ),
        ("CRUDEOIL15JAN2711850PE", "CRUDEOIL", 11850.0, "PE")
    );
    assert_eq!(pe.tick_size, 0.1);
}

/// TICK_SIZE is in paise in every file: SBIN 5 -> 0.05, NIFTY futures 10
/// -> 0.1, CRUDEOIL 100 -> 1.0.
#[test]
fn ticks_are_stored_in_rupees() {
    let all = rows();
    let tick = |exchange: &str, symbol: &str| {
        all.iter()
            .find(|r| r.exchange == exchange && r.symbol == symbol)
            .unwrap()
            .tick_size
    };
    assert_eq!(tick("NSE", "SBIN"), 0.05);
    assert_eq!(tick("NFO", "NIFTY27OCT26FUT"), 0.1);
    assert_eq!(tick("MCX", "CRUDEOIL18DEC26FUT"), 1.0);
    assert_eq!(tick("NSE_INDEX", "NIFTY"), 0.05);
    // An unreadable tick keeps the web's 0.05.
    let text =
        "EXCH,SEGMENT,SECURITY_ID,INSTRUMENT_NAME,TRADING_SYMBOL,TICK_SIZE\nNSE,E,1,EQUITY,ABC,x\n";
    assert_eq!(parse_csv("equity", text)[0].tick_size, 0.05);
}

/// The desktop keeps a security id repeated across files (the web drops it,
/// first file wins): ids are unique per exchange only.
#[test]
fn a_token_repeated_across_files_is_kept() {
    let all = rows();
    let both: Vec<&str> = all
        .iter()
        .filter(|r| r.token == "2885")
        .map(|r| r.exchange.as_str())
        .collect();
    assert_eq!(both, ["NSE", "NFO"]);
}
