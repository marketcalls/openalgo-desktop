//! BSE futures and options whose underlying was cut at its first digit or
//! sign (web openalgo#3001).
//!
//! Shoonya's and Zebu's masters named a BFO contract by the leading letters
//! of its trading symbol: SENSEX50 options were stored under SENSEX, M&M
//! under M, BAJAJ-AUTO under BAJAJ, and 360ONE under nothing at all
//! (31DEC261000CE). The masters now keep the name whole, and a row saved
//! under the cut one (a sandbox position, a strategy book leg) would name
//! nothing. The web moves nothing: a recorded deviation, as for the series
//! renames.
//!
//! A rename comes from the stored master alone, whichever broker wrote it: a
//! BFO row whose symbol begins with its underlying, where that is more than
//! letters. A cut name the master lists as another contract's symbol never
//! moves. So a row saved as SENSEX28JAN27FUT stays, though these two brokers
//! had sent its order for the Sensex 50 future: the name is the Sensex
//! future's, and at every other broker it always was.

use super::{Claims, SymbolRename};
use crate::error::Result;
use rusqlite::Connection;

/// The renames the stored master implies (see the module doc), once each,
/// by old symbol.
pub fn cut_name_renames(conn: &Connection) -> Result<Vec<SymbolRename>> {
    let mut stmt = conn.prepare(
        "SELECT DISTINCT symbol, name FROM symtoken
         WHERE exchange = 'BFO' AND symbol IS NOT NULL AND name GLOB '*[^A-Za-z]*'",
    )?;
    let rows = stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?;
    let mut claims = Claims::default();
    for row in rows {
        let (symbol, name) = row?;
        if let Some(old) = old_symbol(&symbol, &name) {
            claims.add("BFO".into(), old, symbol);
        }
    }
    claims.renames(conn)
}

/// `symbol` with its underlying cut to the leading letters. `None` where the
/// master's name is not the underlying (Fyers stores a description there).
fn old_symbol(symbol: &str, name: &str) -> Option<String> {
    let contract = symbol.strip_prefix(name)?;
    let letters = name
        .find(|c: char| !c.is_ascii_alphabetic())
        .map(|at| &name[..at])?;
    Some(format!("{letters}{contract}"))
}
