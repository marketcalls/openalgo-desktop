//! AliceBlue's old names for BSE futures and options (#273).
//!
//! Until 1.0.15 a BFO symbol was the name AliceBlue prints without its
//! spaces, as on the web: SENSEX14thJAN2775800CE for SENSEX14JAN2775800CE.
//! AliceBlue leaves the year out of a contract that expires in the year the
//! list was downloaded (APLAPOLLO31stDEC1340CE), so a contract has two old
//! names, one from before its year began and one from within it. A row saved
//! under either would name nothing. The web moves nothing: a recorded
//! deviation, as for the series renames.
//!
//! A rename comes from the stored master, whichever broker wrote it: both old
//! names of every BFO contract are built again from its symbol, expiry and
//! strike, and kept where a row is saved under one. Without such a row, the
//! usual case for every broker, nothing is built.
//!
//! **A name without a year names another contract in another year.** A sandbox
//! position left under one after its expiry stays there (nothing settles a
//! name the master does not know), and BSE lists SENSEX options up to five
//! years ahead: SENSEX24thDEC75000CE of 2026 must not become a contract of
//! 24 December 2031. So such a name moves only where every row under it was
//! saved in the year the contract expires.

use super::{Claims, SymbolRename};
use crate::brokers::common::master_contract::{
    expiry_compact, format_expiry, format_strike, parse_oa_expiry,
};
use crate::error::Result;
use chrono::Datelike;
use rusqlite::Connection;
use std::collections::BTreeMap;

const EXCHANGE: &str = "BFO";

/// SQLite's pattern for a day with its ordinal before a month: no OpenAlgo
/// symbol has a lower-case letter there.
const DAY_AND_MONTH: &str = "*[0-9][a-z][a-z][A-Z][A-Z][A-Z]*";

/// The old names rows are saved under, each with the first year one was
/// (0 where the date cannot be read).
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct SavedNames(BTreeMap<String, i32>);

impl SavedNames {
    /// The old names in `tables`: the app's own tables with `symbol` and
    /// `exchange` columns, each with the column that says when a row was
    /// saved. Never input.
    pub fn read(
        conn: &Connection,
        tables: &[(&'static str, &'static str)],
    ) -> rusqlite::Result<Self> {
        let mut names = Self::default();
        for (table, saved_at) in tables {
            let mut stmt = conn.prepare(&format!(
                "SELECT symbol, MIN(CAST(COALESCE(substr({saved_at}, 1, 4), '') AS INTEGER))
                 FROM {table}
                 WHERE exchange = ?1 AND symbol GLOB ?2 GROUP BY symbol"
            ))?;
            let rows = stmt.query_map([EXCHANGE, DAY_AND_MONTH], |r| Ok((r.get(0)?, r.get(1)?)))?;
            for row in rows {
                let (name, year) = row?;
                names.add(name, year);
            }
        }
        Ok(names)
    }

    fn add(&mut self, name: String, year: i32) {
        self.0
            .entry(name)
            .and_modify(|first| *first = year.min(*first))
            .or_insert(year);
    }

    pub fn extend(&mut self, other: Self) {
        for (name, year) in other.0 {
            self.add(name, year);
        }
    }
}

/// The renames the stored master implies for the names in `saved` (see the
/// module doc), once each.
pub fn ordinal_date_renames(conn: &Connection, saved: &SavedNames) -> Result<Vec<SymbolRename>> {
    if saved.0.is_empty() {
        return Ok(Vec::new());
    }
    let mut stmt = conn.prepare(
        "SELECT symbol, expiry, strike FROM symtoken
         WHERE exchange = ?1 AND expiry <> '' AND strike IS NOT NULL",
    )?;
    let rows = stmt.query_map([EXCHANGE], |r| {
        Ok((
            r.get::<_, String>(0)?,
            r.get::<_, String>(1)?,
            r.get::<_, f64>(2)?,
        ))
    })?;
    let mut claims = Claims::default();
    for row in rows {
        let (symbol, expiry, strike) = row?;
        let Some(old) = OldNames::of(&symbol, &expiry, strike) else {
            continue;
        };
        if saved.0.contains_key(&old.with_year) {
            claims.add(EXCHANGE.into(), old.with_year, symbol.clone());
        }
        if saved.0.get(&old.without_year) == Some(&old.expires_in) {
            claims.add(EXCHANGE.into(), old.without_year, symbol);
        }
    }
    claims.renames(conn)
}

/// The two names AliceBlue's list gave one contract.
struct OldNames {
    with_year: String,
    /// Printed only during `expires_in`.
    without_year: String,
    expires_in: i32,
}

impl OldNames {
    /// `None` for a symbol not built of a base, `expiry`, and FUT or `strike`
    /// and CE or PE.
    fn of(symbol: &str, expiry: &str, strike: f64) -> Option<Self> {
        let side = match symbol.get(symbol.len().checked_sub(2)?..)? {
            kind @ ("CE" | "PE") => format!("{}{kind}", format_strike(strike)),
            _ => "FUT".to_string(),
        };
        let date = parse_oa_expiry(expiry)?;
        let printed = format_expiry(date);
        let base = symbol
            .strip_suffix(side.as_str())?
            .strip_suffix(expiry_compact(&printed).as_str())?;
        let (month, year) = printed.split_once('-')?.1.split_once('-')?;
        let day = format!("{}{}", date.day(), ordinal(date.day()));
        Some(Self {
            with_year: format!("{base}{day}{month}{year}{side}"),
            without_year: format!("{base}{day}{month}{side}"),
            expires_in: date.year(),
        })
    }
}

fn ordinal(day: u32) -> &'static str {
    match day {
        1 | 21 | 31 => "st",
        2 | 22 => "nd",
        3 | 23 => "rd",
        _ => "th",
    }
}
