//! The BFO stem of a trading symbol (web tradesmart and shoonya
//! `extract_name`, marketcalls/openalgo#2475, 9a12bd0f7, and #3001): the
//! pattern
//! `^(.+?){yy}(?:[A-Z]{3}|[1-9OND]\d{2})(?:\d+(?:\.\d+)?)?(?:CE|PE|FUT)$`,
//! case by case. TradeSmart's rows are pinned in `brokers::tradesmart`,
//! Shoonya's and Zebu's here.

use super::{bfo_stem, parse_file};
use crate::brokers::common::symbols::SymbolResolver;
use crate::brokers::{shoonya, zebu};

/// The commit's examples, monthly and weekly, with digits and punctuation
/// in the underlying; the weekly month is 1-9 or O, N, D.
#[test]
fn the_stem_is_the_symbol_less_its_expiry_strike_and_type() {
    for (tsym, expiry, stem) in [
        ("SENSEX5026NOVFUT", "26-NOV-26", "SENSEX50"),
        ("SENSEX5026NOV26500CE", "26-NOV-26", "SENSEX50"),
        ("SENSEX26NOVFUT", "26-NOV-26", "SENSEX"),
        ("SENSEX26D0389500PE", "03-DEC-26", "SENSEX"),
        ("SENSEX26O0882000CE", "08-OCT-26", "SENSEX"),
        ("SENSEX2610282000CE", "02-JAN-26", "SENSEX"),
        ("BANKEX26NOV26000CE", "26-NOV-26", "BANKEX"),
        ("M&M26NOVFUT", "26-NOV-26", "M&M"),
        ("BAJAJ-AUTO26NOV9000CE", "26-NOV-26", "BAJAJ-AUTO"),
        ("NAM-INDIA26NOVFUT", "26-NOV-26", "NAM-INDIA"),
        ("GVT&D26NOV2500PE", "26-NOV-26", "GVT&D"),
        ("360ONE26NOV1012.5CE", "26-NOV-26", "360ONE"),
    ] {
        assert_eq!(bfo_stem(tsym, expiry), stem, "{tsym}");
    }
}

/// The stem is anchored on the expiry's year: another year finds no
/// suffix. A blank expiry takes any two digits. A symbol without a
/// contract suffix, or with a malformed strike, is its own stem (the web's
/// `match.group(1) if match else ts`), and the stem is never empty.
#[test]
fn the_year_anchors_the_stem_and_a_symbol_without_a_suffix_is_kept() {
    assert_eq!(
        bfo_stem("SENSEX5026NOVFUT", "26-NOV-27"),
        "SENSEX5026NOVFUT"
    );
    assert_eq!(bfo_stem("SENSEX5026NOVFUT", ""), "SENSEX50");
    assert_eq!(bfo_stem("SENSEX", "26-NOV-26"), "SENSEX");
    assert_eq!(bfo_stem("SENSEX26NOVXX", "26-NOV-26"), "SENSEX26NOVXX");
    assert_eq!(
        bfo_stem("SENSEX26NOV1012.CE", "26-NOV-26"),
        "SENSEX26NOV1012.CE"
    );
    assert_eq!(
        bfo_stem("SENSEX26Nov85000CE", "26-NOV-26"),
        "SENSEX26Nov85000CE"
    );
    assert_eq!(bfo_stem("26NOVFUT", "26-NOV-26"), "26NOVFUT");
}

/// The web test's rows, in the order of the BFO files Shoonya and Zebu
/// published on 31-12-2026: the Sensex 50 futures come before the Sensex
/// ones. `strike` is the header each broker gives the strike column.
fn published_bfo(strike: &str) -> String {
    format!(
        "Exchange,Token,LotSize,Symbol,TradingSymbol,Expiry,Instrument,OptionType,{strike},TickSize,\n\
         BFO,1138868,75,SX50FUT,SENSEX5026DECFUT,31-DEC-2026,FUTIDX,XX,0,0.05,\n\
         BFO,1145756,20,BSXFUT,SENSEX26DECFUT,31-DEC-2026,FUTIDX,XX,0,0.05,\n\
         BFO,844501,75,SX50OPT,SENSEX5027JAN28400PE,28-JAN-2027,OPTIDX,PE,28400,0.05,\n\
         BFO,1,20,BSXOPT,SENSEX2710781500CE,07-JAN-2027,OPTIDX,CE,81500,0.05,\n\
         BFO,2,200,MNMLFUT,M&M26DECFUT,31-DEC-2026,FUTSTK,XX,0,0.05,\n\
         BFO,3,500,ONWLOPT,360ONE26DEC1000CE,31-DEC-2026,OPTSTK,CE,1000,0.05,\n"
    )
}

/// Web test/test_shoonya_master_contract_guard.py
/// `test_bfo_names_keep_their_digits_and_punctuation` (#3001). Zebu's file
/// has the same rows and had the same fault, which its web code still has.
#[test]
fn shoonya_and_zebu_bfo_names_keep_their_digits_and_punctuation() {
    for (cfg, strike) in [
        (shoonya::config(), "StrikePrice"),
        (zebu::config(), "Strike"),
    ] {
        let rows = parse_file(cfg, "BFO", &published_bfo(strike));
        let named: Vec<(&str, &str, i32)> = rows
            .iter()
            .map(|r| (r.symbol.as_str(), r.name.as_str(), r.lot_size))
            .collect();
        assert_eq!(
            named,
            [
                ("SENSEX5031DEC26FUT", "SENSEX50", 75),
                ("SENSEX31DEC26FUT", "SENSEX", 20),
                ("SENSEX5028JAN2728400PE", "SENSEX50", 75),
                ("SENSEX07JAN2781500CE", "SENSEX", 20),
                ("M&M31DEC26FUT", "M&M", 200),
                ("360ONE31DEC261000CE", "360ONE", 500),
            ],
            "{}",
            cfg.id
        );
    }
}

/// What the fault did to an order: the first of two rows with one symbol is
/// the one the symbol names, so a SENSEX future was sent as the Sensex 50
/// one. Each symbol names its own contract now.
#[test]
fn a_sensex_future_is_not_sent_as_a_sensex_50_one() {
    for (cfg, strike) in [
        (shoonya::config(), "StrikePrice"),
        (zebu::config(), "Strike"),
    ] {
        let master = SymbolResolver::new();
        master.load(parse_file(cfg, "BFO", &published_bfo(strike)));
        for (symbol, brsymbol, token) in [
            ("SENSEX31DEC26FUT", "SENSEX26DECFUT", "1145756"),
            ("SENSEX5031DEC26FUT", "SENSEX5026DECFUT", "1138868"),
        ] {
            let row = master.by_symbol("BFO", symbol).expect(symbol);
            assert_eq!(
                (row.brsymbol.as_str(), row.token.as_str()),
                (brsymbol, token),
                "{}",
                cfg.id
            );
        }
    }
}

/// Web test/test_shoonya_master_contract_guard.py
/// `test_cash_tick_sizes_are_already_in_rupees` (#3001): dividing by 100
/// stored RELIANCE on NSE at 0.001.
#[test]
fn shoonya_cash_tick_sizes_are_already_in_rupees() {
    let header = "Exchange,Token,LotSize,Symbol,TradingSymbol,Instrument,TickSize,\n";
    for (exchange, line, tick) in [
        ("NSE", "NSE,2885,1,RELIANCE,RELIANCE-EQ,EQ,0.1,\n", 0.1),
        ("BSE", "BSE,500325,1,RELIANCE,RELIANCE,A,0.05,\n", 0.05),
    ] {
        let rows = parse_file(shoonya::config(), exchange, &format!("{header}{line}"));
        assert_eq!(
            (rows[0].symbol.as_str(), rows[0].tick_size),
            ("RELIANCE", tick)
        );
    }
}

/// A multibyte character in a malformed row is stepped over, never split.
#[test]
fn a_multibyte_symbol_is_read_without_splitting_a_character() {
    assert_eq!(bfo_stem("\u{c9}26NOVFUT", "26-NOV-26"), "\u{c9}");
    assert_eq!(
        bfo_stem("S\u{c9}26NOV\u{c9}FUT", "26-NOV-26"),
        "S\u{c9}26NOV\u{c9}FUT"
    );
    assert_eq!(bfo_stem("SENSEX26NOVFUT", "\u{c9}\u{c9}"), "SENSEX26NOVFUT");
}
