//! Angel option symbols carry the strike as written, decimals included, and
//! CDS ticks are in rupees (web openalgo#2515, QA MC-10).
//!
//! The symbol text stripped every ".0" from the strike, which removed it
//! from the middle as well as the end: EURUSD 1.05 became "15"
//! (EURUSD29DEC2615CE) and a 100.05 stock strike "1005", so the symbol and
//! its own strike disagreed and an order for EURUSD29DEC261.05CE found
//! nothing. The rows follow the scrip master's shape: strikes in paise,
//! currency option strikes and every CDS tick a further 100000 up.

use crate::brokers::angel::master_contract::parse_master;
use crate::brokers::common::symbols::SymToken;
use serde_json::{json, Value};

fn row(token: &str, symbol: &str, name: &str, exch: &str, itype: &str, strike: &str) -> Value {
    json!({
        "token": token,
        "symbol": symbol,
        "name": name,
        "expiry": "29DEC2026",
        "strike": strike,
        "lotsize": "1",
        "instrumenttype": itype,
        "exch_seg": exch,
        "tick_size": "25.000000",
    })
}

fn parse(rows: &[Value]) -> Vec<SymToken> {
    parse_master(&serde_json::to_vec(rows).unwrap()).unwrap()
}

/// The web's rows, strike text as Python's `f"{strike_raw:.6f}"` writes it.
fn web_rows() -> Vec<Value> {
    vec![
        // currency options: strike / 100 / 100000
        row(
            "1",
            "EURUSD26DEC1.05CE",
            "EURUSD",
            "CDS",
            "OPTCUR",
            "10500000.000000",
        ),
        row(
            "2",
            "EURUSD26DEC1.075PE",
            "EURUSD",
            "CDS",
            "OPTCUR",
            "10750000.000000",
        ),
        row(
            "3",
            "USDINR26DEC89CE",
            "USDINR",
            "CDS",
            "OPTCUR",
            "890000000.000000",
        ),
        row(
            "4",
            "USDINR26DEC90.25PE",
            "USDINR",
            "CDS",
            "OPTCUR",
            "902500000.000000",
        ),
        // commodity, index and stock options: strike / 100
        row(
            "5",
            "GOLD26DEC168500CE",
            "GOLD",
            "MCX",
            "OPTFUT",
            "16850000.000000",
        ),
        row(
            "6",
            "SENSEX26DEC75000CE",
            "SENSEX",
            "BFO",
            "OPTIDX",
            "7500000.000000",
        ),
        row(
            "7",
            "SAIL26DEC100.05CE",
            "SAIL",
            "BFO",
            "OPTSTK",
            "10005.000000",
        ),
        row(
            "8",
            "RELIANCE26DEC1302.5PE",
            "RELIANCE",
            "BFO",
            "OPTSTK",
            "130250.000000",
        ),
    ]
}

const EXPECTED: [(&str, &str); 8] = [
    ("1", "EURUSD29DEC261.05CE"),
    ("2", "EURUSD29DEC261.075PE"),
    ("3", "USDINR29DEC2689CE"),
    ("4", "USDINR29DEC2690.25PE"),
    ("5", "GOLD29DEC26168500CE"),
    ("6", "SENSEX29DEC2675000CE"),
    ("7", "SAIL29DEC26100.05CE"),
    ("8", "RELIANCE29DEC261302.5PE"),
];

/// Web test/test_angel_strike_symbol_text.py::test_the_symbol_carries_the_strike_as_written
#[test]
fn the_symbol_carries_the_strike_as_written() {
    let rows = parse(&web_rows());
    for (token, want) in EXPECTED {
        let got = rows.iter().find(|r| r.token == token).unwrap();
        assert_eq!(got.symbol, want, "token {}", token);
    }
}

/// Desktop: the forms the old text already wrote are unchanged (a whole
/// strike loses its ".0", a half keeps its ".5").
#[test]
fn whole_and_half_strikes_keep_their_form() {
    let rows = parse(&[
        row(
            "21",
            "IDEA26DEC100CE",
            "IDEA",
            "BFO",
            "OPTSTK",
            "10000.000000",
        ),
        row(
            "22",
            "ITC26DEC82.5PE",
            "ITC",
            "BFO",
            "OPTSTK",
            "8250.000000",
        ),
        row(
            "23",
            "SENSEX26DEC25000PE",
            "SENSEX",
            "BFO",
            "OPTIDX",
            "2500000.000000",
        ),
    ]);
    let symbols: Vec<&str> = rows.iter().map(|r| r.symbol.as_str()).collect();
    assert_eq!(
        symbols,
        [
            "IDEA29DEC26100CE",
            "ITC29DEC2682.5PE",
            "SENSEX29DEC2625000PE"
        ]
    );
}

/// Web test/test_angel_strike_symbol_text.py::test_cds_ticks_are_in_rupees:
/// Angel's CDS ticks share the strike scale; divided by 100 alone USDINR
/// read 250.
#[test]
fn cds_ticks_are_in_rupees() {
    for (name, itype, raw_tick, want) in [
        ("USDINR", "OPTCUR", "25000.000000", 0.0025), // Kite lists 0.0025
        ("USDINR", "FUTCUR", "25000.000000", 0.0025),
        ("EURUSD", "OPTCUR", "1000.000000", 0.0001),
        ("USDJPY", "FUTCUR", "100000.000000", 0.01),
        ("633GS2035", "FUTIRC", "25000.000000", 0.0025),
    ] {
        let future = itype.starts_with("FUT");
        let (suffix, strike) = if future {
            ("FUT", "-100.000000")
        } else {
            ("CE", "900000000.000000")
        };
        let mut r = row(
            "9",
            &format!("{name}26DEC{suffix}"),
            name,
            "CDS",
            itype,
            strike,
        );
        r["tick_size"] = json!(raw_tick);
        let tick = parse(&[r])[0].tick_size;
        assert!(
            (tick - want).abs() < 1e-12,
            "{} {}: tick {} (want {})",
            name,
            itype,
            tick,
            want
        );
    }
}

/// Web test/test_angel_strike_symbol_text.py::test_ticks_outside_cds_are_unchanged
#[test]
fn ticks_outside_cds_are_unchanged() {
    let mut r = row(
        "10",
        "GOLD26DEC168500CE",
        "GOLD",
        "MCX",
        "OPTFUT",
        "16850000.000000",
    );
    r["tick_size"] = json!("100.000000");
    assert_eq!(parse(&[r])[0].tick_size, 1.0);
}

/// Web test/test_angel_strike_symbol_text.py::test_the_symbol_strike_agrees_with_the_strike_column
#[test]
fn the_symbol_strike_agrees_with_the_strike_column() {
    for r in parse(&web_rows()) {
        let fixed = format!("{:.6}", r.strike);
        let text = fixed.trim_end_matches('0').trim_end_matches('.');
        let kind = &r.symbol[r.symbol.len() - 2..];
        assert!(
            r.symbol.ends_with(&format!("{}{}", text, kind)),
            "{} does not carry strike {}",
            r.symbol,
            r.strike
        );
    }
}
