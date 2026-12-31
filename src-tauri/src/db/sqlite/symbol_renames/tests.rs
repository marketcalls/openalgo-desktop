//! Which renames a stored master implies, and moving one store's rows.

use super::*;

fn master(rows: &[(&str, &str, &str)]) -> Connection {
    let conn = Connection::open_in_memory().unwrap();
    conn.execute_batch(crate::db::sqlite::symbol::CREATE_TABLE)
        .unwrap();
    for (symbol, brsymbol, exchange) in rows {
        conn.execute(
            "INSERT INTO symtoken (symbol, brsymbol, exchange, instrumenttype) VALUES (?1, ?2, ?3, 'EQ')",
            params![symbol, brsymbol, exchange],
        )
        .unwrap();
    }
    conn
}

fn rename(from: &str, to: &str) -> SymbolRename {
    SymbolRename {
        exchange: "NSE".into(),
        from: from.into(),
        to: to.into(),
    }
}

/// Only a series suffix the master stripped is a rename: not a symbol the
/// master still lists, not another broker's own suffix (Angel's -EQ), not
/// another exchange, not a suffix kept on its row.
#[test]
fn a_rename_is_a_series_suffix_the_master_stripped() {
    let conn = master(&[
        ("HFCL", "HFCL-BE", "NSE"),
        ("EMBASSY", "EMBASSY-RR", "NSE"),
        // Twice in the master, once as a rename.
        ("PGINVIT", "PGINVIT-IV", "NSE"),
        ("PGINVIT", "PGINVIT-IV", "NSE"),
        ("RELIANCE", "RELIANCE", "NSE"),
        ("DUAL", "DUAL", "NSE"),
        ("DUAL-BE", "DUAL-BE", "NSE"),
        ("656KA30-SG", "656KA30-SG", "NSE"),
        ("SBIN", "SBIN-EQ", "NSE"),
        ("XYZ", "XYZ-BE", "BSE"),
        // The old name is still another row's symbol: never moved off it.
        ("TWIN", "TWIN-BE", "NSE"),
        ("TWIN-BE", "TWIN-BZ", "NSE"),
    ]);
    assert_eq!(
        series_renames(&conn).unwrap(),
        [
            rename("EMBASSY-RR", "EMBASSY"),
            rename("HFCL-BE", "HFCL"),
            rename("PGINVIT-IV", "PGINVIT"),
        ]
    );
}

fn store() -> Connection {
    let conn = Connection::open_in_memory().unwrap();
    conn.execute_batch(
        "CREATE TABLE legs (id INTEGER PRIMARY KEY, symbol TEXT NOT NULL,
             exchange TEXT NOT NULL, product TEXT NOT NULL, quantity INTEGER NOT NULL,
             UNIQUE (symbol, exchange, product));
         INSERT INTO legs (symbol, exchange, product, quantity) VALUES
             ('HFCL-BE', 'NSE', 'CNC', 100),
             ('HFCL-BE', 'NSE', 'MIS', 5),
             ('HFCL', 'NSE', 'MIS', 7),
             ('HFCL-BE', 'BSE', 'CNC', 3),
             ('EMBASSY-RR', 'NSE', 'CNC', 40),
             ('RELIANCE', 'NSE', 'CNC', 1);",
    )
    .unwrap();
    conn
}

fn legs(conn: &Connection) -> Vec<(String, String, String, i64)> {
    let mut stmt = conn
        .prepare("SELECT symbol, exchange, product, quantity FROM legs ORDER BY id")
        .unwrap();
    let rows = stmt
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))
        .unwrap();
    rows.collect::<rusqlite::Result<_>>().unwrap()
}

/// Rows move on the rename's exchange only; a row whose move would put two
/// positions under one key stays and is named; a second pass moves nothing.
#[test]
fn rows_move_to_the_current_symbol_and_a_clash_stays() {
    let conn = store();
    let renames = [rename("HFCL-BE", "HFCL"), rename("EMBASSY-RR", "EMBASSY")];
    let tally = rename_rows(&conn, "legs", &renames).unwrap();
    assert_eq!(tally.moved, 2, "{tally:?}");
    assert_eq!(tally.kept, ["legs: HFCL-BE -> HFCL"]);
    let row = |s: &str, e: &str, p: &str, q: i64| (s.into(), e.into(), p.into(), q);
    assert_eq!(
        legs(&conn),
        [
            row("HFCL", "NSE", "CNC", 100),
            row("HFCL-BE", "NSE", "MIS", 5),
            row("HFCL", "NSE", "MIS", 7),
            row("HFCL-BE", "BSE", "CNC", 3),
            row("EMBASSY", "NSE", "CNC", 40),
            row("RELIANCE", "NSE", "CNC", 1),
        ]
    );
    let again = rename_rows(&conn, "legs", &renames).unwrap();
    assert_eq!(again.moved, 0);
    assert_eq!(
        rename_rows(&conn, "legs", &[]).unwrap(),
        RenameTally::default()
    );
}

/// The old strike text is Python's `str(float)` with every ".0" removed
/// (the text Angel's master wrote until web openalgo#2515).
#[test]
fn the_old_strike_text_lost_every_interior_zero() {
    use super::strike_text::old_strike_text;
    assert_eq!(old_strike_text(1.05), "15");
    assert_eq!(old_strike_text(1.075), "175");
    assert_eq!(old_strike_text(100.05), "1005");
    assert_eq!(old_strike_text(90.25), "90.25");
    assert_eq!(old_strike_text(1302.5), "1302.5");
    assert_eq!(old_strike_text(25000.0), "25000");
    assert_eq!(old_strike_text(83.0), "83");
}

fn options(rows: &[(&str, &str, f64)]) -> Connection {
    let conn = Connection::open_in_memory().unwrap();
    conn.execute_batch(crate::db::sqlite::symbol::CREATE_TABLE)
        .unwrap();
    for (symbol, exchange, strike) in rows {
        conn.execute(
            "INSERT INTO symtoken (symbol, brsymbol, exchange, strike, instrumenttype)
             VALUES (?1, ?1, ?2, ?3, 'CE')",
            params![symbol, exchange, strike],
        )
        .unwrap();
    }
    conn
}

fn renamed(exchange: &str, from: &str, to: &str) -> SymbolRename {
    SymbolRename {
        exchange: exchange.into(),
        from: from.into(),
        to: to.into(),
    }
}

/// An option whose strike text lost an interior ".0" is a rename on the
/// exchanges whose symbols were rebuilt (CDS, MCX, BFO), once, and only
/// where the old text names nothing now and only one symbol claims it.
#[test]
fn a_strike_text_rename_is_an_option_whose_old_text_lost_a_zero() {
    let conn = options(&[
        ("EURUSD29DEC261.05CE", "CDS", 1.05),
        ("EURUSD29DEC261.05CE", "CDS", 1.05),
        ("EURUSD29DEC261.075PE", "CDS", 1.075),
        ("SAIL29DEC26100.05CE", "BFO", 100.05),
        ("GOLDM29DEC26100.05PE", "MCX", 100.05),
        // The old text never differed.
        ("USDINR29DEC2690.25PE", "CDS", 90.25),
        ("RELIANCE29DEC261302.5PE", "BFO", 1302.5),
        ("SENSEX29DEC2675000CE", "BFO", 75000.0),
        // NFO kept the broker's own symbol.
        ("ABC29DEC26100.05CE", "NFO", 100.05),
        // The old text is another contract's symbol now: never moved off it.
        ("XYZ29DEC261.05CE", "CDS", 1.05),
        ("XYZ29DEC2615CE", "CDS", 15.0),
        // Two strikes that wrote the same old text: neither is taken.
        ("TWIN29DEC261.005CE", "CDS", 1.005),
        ("TWIN29DEC2610.05CE", "CDS", 10.05),
        // A symbol that does not end with its strike as written.
        ("ODD29DEC2610005CE", "BFO", 100.05),
    ]);
    assert_eq!(
        strike_text_renames(&conn).unwrap(),
        [
            renamed("BFO", "SAIL29DEC261005CE", "SAIL29DEC26100.05CE"),
            renamed("CDS", "EURUSD29DEC2615CE", "EURUSD29DEC261.05CE"),
            renamed("CDS", "EURUSD29DEC26175PE", "EURUSD29DEC261.075PE"),
            renamed("MCX", "GOLDM29DEC261005PE", "GOLDM29DEC26100.05PE"),
        ]
    );
}

/// BFO contracts as (symbol, expiry, strike).
fn bfo(rows: &[(&str, &str, f64)]) -> Connection {
    let conn = Connection::open_in_memory().unwrap();
    conn.execute_batch(crate::db::sqlite::symbol::CREATE_TABLE)
        .unwrap();
    for (symbol, expiry, strike) in rows {
        conn.execute(
            "INSERT INTO symtoken (symbol, brsymbol, exchange, expiry, strike)
             VALUES (?1, ?1, 'BFO', ?2, ?3)",
            params![symbol, expiry, strike],
        )
        .unwrap();
    }
    conn
}

/// Rows saved under each name on each date, read back as a store reads them.
fn saved(rows: &[(&str, &str)]) -> SavedNames {
    let conn = Connection::open_in_memory().unwrap();
    conn.execute_batch(
        "CREATE TABLE orders (symbol TEXT, exchange TEXT, at TEXT);
         CREATE TABLE trades (symbol TEXT, exchange TEXT, at TEXT);
         INSERT INTO orders VALUES ('SENSEX14JAN2775800CE', 'BFO', '2026-12-01');
         INSERT INTO orders VALUES ('NIFTY14thJAN2725000CE', 'NFO', '2026-12-01');",
    )
    .unwrap();
    for (i, (symbol, at)) in rows.iter().enumerate() {
        let table = ["orders", "trades"][i % 2];
        conn.execute(
            &format!("INSERT INTO {table} VALUES (?1, 'BFO', ?2)"),
            [symbol, at],
        )
        .unwrap();
    }
    SavedNames::read(&conn, &[("orders", "at"), ("trades", "at")]).unwrap()
}

fn moves(master: &Connection, rows: &[(&str, &str)]) -> Vec<(String, String)> {
    let renames = ordinal_date_renames(master, &saved(rows)).unwrap();
    assert!(renames.iter().all(|r| r.exchange == "BFO"));
    renames.into_iter().map(|r| (r.from, r.to)).collect()
}

fn pairs(moved: &[(&str, &str)]) -> Vec<(String, String)> {
    let own = |(from, to): &(&str, &str)| (from.to_string(), to.to_string());
    moved.iter().map(own).collect()
}

/// AliceBlue's old names (#273), the ones its list of 24 December 2026 gives
/// and the ones it gives the same contracts in January: each moves to the
/// contract it named, and only names a row is saved under are looked at.
#[test]
fn an_aliceblue_bse_name_moves_to_its_contract_with_and_without_the_year() {
    let master = bfo(&[
        ("SENSEX14JAN2775800CE", "14-JAN-27", 75800.0),
        ("SENSEX28JAN27FUT", "28-JAN-27", 0.0),
        ("SENSEX5021JAN2724000PE", "21-JAN-27", 24000.0),
        ("APLAPOLLO31DEC261340CE", "31-DEC-26", 1340.0),
        ("CANBK31DEC26112CE", "31-DEC-26", 112.0),
        ("CANBK31DEC26112.5CE", "31-DEC-26", 112.5),
        ("M&M23FEB273000PE", "23-FEB-27", 3000.0),
        ("RELIANCE22JUL27FUT", "22-JUL-27", 0.0),
    ]);
    assert!(moves(&master, &[]).is_empty());
    assert_eq!(
        moves(
            &master,
            &[
                ("SENSEX14thJAN2775800CE", "2026-12-24 10:00:00"),
                ("SENSEX14thJAN75800CE", "2027-01-04 10:00:00"),
                ("SENSEX28thJAN27FUT", "2026-12-24 10:00:00"),
                ("SENSEX5021stJAN24000PE", "2027-01-04T10:00:00"),
                ("APLAPOLLO31stDEC1340CE", "2026-12-24 10:00:00"),
                ("CANBK31stDEC112.5CE", "2026-12-24 10:00:00"),
                ("M&M23rdFEB273000PE", "2026-12-24 10:00:00"),
                ("RELIANCE22ndJULFUT", "2027-07-01 10:00:00"),
                // Not in the master: expired, or never one of AliceBlue's.
                ("SENSEX17thDEC75800CE", "2026-12-10 10:00:00"),
                ("SENSEX14ndJAN2775800CE", "2026-12-24 10:00:00"),
            ]
        ),
        pairs(&[
            ("APLAPOLLO31stDEC1340CE", "APLAPOLLO31DEC261340CE"),
            ("CANBK31stDEC112.5CE", "CANBK31DEC26112.5CE"),
            ("M&M23rdFEB273000PE", "M&M23FEB273000PE"),
            ("RELIANCE22ndJULFUT", "RELIANCE22JUL27FUT"),
            ("SENSEX14thJAN2775800CE", "SENSEX14JAN2775800CE"),
            ("SENSEX14thJAN75800CE", "SENSEX14JAN2775800CE"),
            ("SENSEX28thJAN27FUT", "SENSEX28JAN27FUT"),
            ("SENSEX5021stJAN24000PE", "SENSEX5021JAN2724000PE"),
        ])
    );
}

/// A name without a year named the contract of the year it was saved in. BSE
/// lists SENSEX options five years ahead, so the expired one's name fits a
/// contract that is listed now: moved there, the strategy book or the sandbox
/// would hold a contract nobody bought.
#[test]
fn an_expired_contracts_name_never_moves_to_another_years_contract() {
    let master = bfo(&[("SENSEX24DEC3175000CE", "24-DEC-31", 75000.0)]);
    let name = "SENSEX24thDEC75000CE";
    assert!(moves(&master, &[(name, "2026-12-22 10:00:00")]).is_empty());
    // One old row is enough to leave the name alone, in whichever table.
    let both = [(name, "2031-12-01 10:00:00"), (name, "2026-12-22 10:00:00")];
    assert!(moves(&master, &both).is_empty());
    assert!(moves(&master, &[(name, "unreadable")]).is_empty());
    assert_eq!(
        moves(&master, &[(name, "2031-12-01 10:00:00")]),
        pairs(&[(name, "SENSEX24DEC3175000CE")])
    );
}

/// Two contracts whose old names meet (a strike of 26100 without the year, one
/// of 100 with it), and an old name the master itself lists: neither moves.
#[test]
fn an_old_bse_name_two_contracts_had_is_left_alone() {
    let master = bfo(&[
        ("ABC31DEC26100CE", "31-DEC-26", 100.0),
        ("ABC31DEC2626100CE", "31-DEC-26", 26100.0),
    ]);
    let rows = [("ABC31stDEC26100CE", "2026-12-24 10:00:00")];
    assert!(moves(&master, &rows).is_empty());
    // The list 1.0.14 stored, loaded before the next download.
    let old_master = bfo(&[
        ("SENSEX14thJAN2775800CE", "14-JAN-27", 75800.0),
        ("SENSEX14JAN2775800CE", "14-JAN-27", 75800.0),
    ]);
    let rows = [("SENSEX14thJAN2775800CE", "2026-12-24 10:00:00")];
    assert!(moves(&old_master, &rows).is_empty());
}

/// A BFO contract follows the underlying Shoonya's and Zebu's masters cut
/// (web openalgo#3001). A Sensex future stays: the cut name of the Sensex 50
/// one is its own symbol.
#[test]
fn a_cut_bse_name_moves_to_its_contract_unless_another_has_the_name() {
    let conn = Connection::open_in_memory().unwrap();
    conn.execute_batch(crate::db::sqlite::symbol::CREATE_TABLE)
        .unwrap();
    for (symbol, name, exchange) in [
        ("SENSEX5028JAN2728400PE", "SENSEX50", "BFO"),
        ("SENSEX28JAN2781500CE", "SENSEX", "BFO"),
        ("SENSEX5028JAN27FUT", "SENSEX50", "BFO"),
        ("SENSEX28JAN27FUT", "SENSEX", "BFO"),
        ("M&M28JAN27FUT", "M&M", "BFO"),
        ("BAJAJ-AUTO28JAN279000CE", "BAJAJ-AUTO", "BFO"),
        ("360ONE28JAN271000CE", "360ONE", "BFO"),
        // Two names cut to the same letters: neither is taken.
        ("TWIN-A28JAN27FUT", "TWIN-A", "BFO"),
        ("TWIN-B28JAN27FUT", "TWIN-B", "BFO"),
        // A description, not the underlying.
        ("GVT&D28JAN27FUT", "GVT&D 28 Jan 27 FUT", "BFO"),
        // NFO names were never cut.
        ("M&M28JAN27FUT", "M&M", "NFO"),
    ] {
        conn.execute(
            "INSERT INTO symtoken (symbol, brsymbol, name, exchange) VALUES (?1, ?1, ?2, ?3)",
            params![symbol, name, exchange],
        )
        .unwrap();
    }
    assert_eq!(
        cut_name_renames(&conn).unwrap(),
        [
            renamed("BFO", "28JAN271000CE", "360ONE28JAN271000CE"),
            renamed("BFO", "BAJAJ28JAN279000CE", "BAJAJ-AUTO28JAN279000CE"),
            renamed("BFO", "M28JAN27FUT", "M&M28JAN27FUT"),
            renamed("BFO", "SENSEX28JAN2728400PE", "SENSEX5028JAN2728400PE"),
        ]
    );
}
