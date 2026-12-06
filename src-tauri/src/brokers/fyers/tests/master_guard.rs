//! A Fyers master with a segment that has no usable rows is refused before
//! anything is stored, and cash and index rows carry no expiry (web
//! openalgo#2516). Storing and keeping the existing symbols is the master
//! contract service's (`master_contract_service::refresh_tests`).

use super::*;

/// `include_str!` reads relative to this file, one folder below `fixture!`'s.
macro_rules! master_file {
    ($name:literal) => {
        include_str!(concat!("../../../../tests/fixtures/brokers/fyers/", $name)).to_string()
    };
}

fn files() -> HashMap<&'static str, String> {
    HashMap::from([
        ("NSE_CM", master_file!("NSE_CM.csv")),
        ("BSE_CM", master_file!("BSE_CM.csv")),
        ("NSE_FO", master_file!("NSE_FO.csv")),
        ("BSE_FO", master_file!("BSE_FO.csv")),
        ("NSE_CD", master_file!("NSE_CD_sym_master.json")),
        ("MCX_COM", master_file!("MCX_COM_sym_master.json")),
    ])
}

fn refusal(key: &'static str, body: &str) -> String {
    let mut f = files();
    f.insert(key, body.to_string());
    match parse_all(&f, &index_names()) {
        Ok(rows) => panic!("{} accepted with {} rows", key, rows.len()),
        Err(e) => e.client_message(),
    }
}

/// Web test/test_fyers_master_contract_guard.py::test_a_segment_with_no_rows_keeps_them_and_raises
#[test]
fn a_segment_with_no_rows_is_refused() {
    let m = refusal("NSE_CD", "{}");
    assert!(m.contains("CDS"), "{}", m);
    assert!(m.contains("existing symbols were kept"), "{}", m);
}

/// Web test/test_fyers_master_contract_guard.py::test_a_file_that_cannot_be_parsed_keeps_them_and_raises
#[test]
fn a_file_that_cannot_be_read_is_refused() {
    // No line of it reads as a row, so BFO has none.
    let m = refusal("BSE_FO", "unexpected,columns\nin,BSE_FO.csv\n");
    assert!(m.contains("BFO"), "{}", m);
    // A JSON master that does not parse.
    let m = refusal("MCX_COM", "<html>");
    assert!(m.contains("incomplete"), "{}", m);
}

/// Web `download_csv_fyers_data` (openalgo#2516): an empty download counts
/// as failed, whichever file it is.
#[test]
fn an_empty_file_is_refused() {
    for key in ["NSE_CM", "BSE_CM", "NSE_FO", "BSE_FO", "NSE_CD", "MCX_COM"] {
        refusal(key, "");
    }
}

/// Fyers' cash CSV layout, one row: token, details, type, ticker, underlying.
fn cash_line(token: &str, itype: u8, ticker: &str, underlying: &str) -> String {
    format!("{token},{underlying},{itype},1,0.05,,,,,{ticker},10,10,{token},{underlying},{token},-1.0,XX,{token},None,1,0")
}

/// Web test/test_fyers_master_contract_guard.py::test_a_token_already_taken_by_an_earlier_segment_is_dropped
/// (desktop: rows sharing a token within one segment are all kept, as the
/// web's swap keeps them).
#[test]
fn a_token_already_taken_by_an_earlier_segment_is_dropped() {
    let mut f = files();
    f.insert(
        "NSE_CM",
        [
            cash_line("7", 0, "NSE:FIRST-EQ", "FIRST"),
            cash_line("8", 0, "NSE:THIRD-EQ", "THIRD"),
            cash_line("8", 0, "NSE:FOURTH-EQ", "FOURTH"),
        ]
        .join("\n"),
    );
    f.insert("BSE_CM", cash_line("7", 0, "BSE:SECOND-A", "SECOND"));
    let rows = parse_all(&f, &index_names()).unwrap();
    let by_token = |t: &str| -> Vec<&str> {
        rows.iter()
            .filter(|r| r.token == t)
            .map(|r| r.symbol.as_str())
            .collect()
    };
    assert_eq!(by_token("7"), ["FIRST"]);
    assert_eq!(by_token("8"), ["THIRD", "FOURTH"]);
}

/// Web test/test_fyers_cash_expiry.py::test_cash_and_index_rows_have_no_expiry
/// (QA MC-05): NSE_CM leaves "Expiry date" empty for stocks and most
/// indices but holds a single space for some older ones (NIFTY200,
/// HANGSENG BEES-NAV, ...). The lines are Fyers' own.
#[test]
fn cash_and_index_rows_have_no_expiry() {
    let lines = [
        "10100000003045,STATE BANK OF INDIA,0,1,0.05,INE062A01020,0915-1530|1815-1915:,\
         2026-11-26,,NSE:SBIN-EQ,10,10,3045,SBIN,3045,-1.0,XX,10100000003045,None,1,3.7",
        "101000000026000,NIFTY50-INDEX,10,0,0.05,,0915-1530|1815-1915:,2026-11-26,,\
         NSE:NIFTY50-INDEX,10,10,26000,NIFTY,26000,-1.0,XX,101000000026000,None,0,0.0",
        "1010000000999002,NIFTY200-INDEX,10,1,0.05,,0915-1530|1815-1915:,2018-02-05, ,\
         NSE:NIFTY200-INDEX,10,10,999002,NIFTY 200,999002,-1.0,XX,1010000000999002,None,0,0.0",
    ]
    .join("\n");
    let rows = parse_cash_csv(&lines, "NSE", &HashMap::new());
    let mut seen: Vec<&str> = rows.iter().map(|r| r.brsymbol.as_str()).collect();
    seen.sort_unstable();
    assert_eq!(
        seen,
        ["NSE:NIFTY200-INDEX", "NSE:NIFTY50-INDEX", "NSE:SBIN-EQ"]
    );
    for r in &rows {
        assert_eq!(r.expiry, "", "{} expiry {:?}", r.brsymbol, r.expiry);
    }
}
