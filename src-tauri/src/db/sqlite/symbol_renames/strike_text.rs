//! Option symbols whose strike text changed (web openalgo#2515, QA MC-10).
//!
//! Angel's master built CDS, MCX and BFO option symbols from Python's
//! `str(strike)` with every ".0" stripped, so a strike with a zero after its
//! decimal point lost it from the middle too: EURUSD 1.05 was stored as
//! EURUSD29DEC2615CE and a 100.05 stock strike as SAIL29DEC261005CE. The
//! master now carries the strike as written (`format_strike`), and a row
//! saved under the old text (a sandbox position, a strategy book leg) would
//! name nothing. The web moves nothing: a recorded deviation, as for the
//! series renames.
//!
//! A rename comes from the stored master alone, whichever broker wrote it,
//! because the OpenAlgo symbol is the same for every broker: an option row
//! on one of those exchanges whose symbol ends with its strike as written
//! and its CE or PE, where the old text differs, no row on that exchange
//! has the old text as its symbol, and no other row would have had the same
//! old text.

use super::SymbolRename;
use crate::brokers::common::master_contract::format_strike;
use crate::error::Result;
use rusqlite::Connection;
use std::collections::BTreeMap;

/// The strike text Angel's master wrote until openalgo#2515: Python's
/// `str(float)` (shortest round trip, a whole number as `N.0`, which Rust's
/// `Display` matches for any strike a contract has) with every ".0"
/// removed, wherever it stood.
pub(super) fn old_strike_text(strike: f64) -> String {
    let text = if strike.fract() == 0.0 {
        format!("{}.0", strike)
    } else {
        format!("{}", strike)
    };
    text.replace(".0", "")
}

/// The renames the stored master implies (see the module doc), once each,
/// by exchange and old symbol.
pub fn strike_text_renames(conn: &Connection) -> Result<Vec<SymbolRename>> {
    // The exchanges on which the old text was written: NFO and the cash
    // segments kept the broker's own symbol.
    let mut stmt = conn.prepare(
        "SELECT DISTINCT symbol, exchange, strike FROM symtoken
         WHERE exchange IN ('CDS', 'MCX', 'BFO') AND strike IS NOT NULL
           AND strike <> CAST(strike AS INTEGER)",
    )?;
    let rows = stmt.query_map([], |r| {
        Ok((
            r.get::<_, String>(0)?,
            r.get::<_, String>(1)?,
            r.get::<_, f64>(2)?,
        ))
    })?;
    // `None` marks an old text two current symbols would claim.
    let mut to_by_old: BTreeMap<(String, String), Option<String>> = BTreeMap::new();
    for row in rows {
        let (symbol, exchange, strike) = row?;
        let Some(old) = old_symbol(&symbol, strike) else {
            continue;
        };
        to_by_old
            .entry((exchange, old))
            .and_modify(|to| {
                if to.as_deref() != Some(symbol.as_str()) {
                    *to = None;
                }
            })
            .or_insert(Some(symbol));
    }
    let mut listed =
        conn.prepare("SELECT EXISTS (SELECT 1 FROM symtoken WHERE symbol = ?1 AND exchange = ?2)")?;
    let mut renames = Vec::new();
    for ((exchange, from), to) in to_by_old {
        let Some(to) = to else { continue };
        if !listed.query_row([&from, &exchange], |r| r.get::<_, bool>(0))? {
            renames.push(SymbolRename { exchange, from, to });
        }
    }
    Ok(renames)
}

/// The symbol the old text gave `symbol`, when it differs: `symbol` must
/// end with the strike as written and CE or PE.
fn old_symbol(symbol: &str, strike: f64) -> Option<String> {
    let kind = symbol.get(symbol.len().checked_sub(2)?..)?;
    if kind != "CE" && kind != "PE" {
        return None;
    }
    let written = format_strike(strike);
    let stem = symbol.strip_suffix(kind)?.strip_suffix(written.as_str())?;
    let old = old_strike_text(strike);
    (old != written).then(|| format!("{stem}{old}{kind}"))
}
