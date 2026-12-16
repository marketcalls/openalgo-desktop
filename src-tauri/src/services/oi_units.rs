//! Open interest in the units an option's price is quoted in, however the
//! exchange counts it (web `services/oi_units.py`, openalgo#2768, #2775).
//!
//! NSE and BSE publish F&O open interest in underlying units and MCX in
//! lots, and brokers pass the figure on as it comes: a chain reads NIFTY
//! open interest in lakhs of units and GOLDM at a few hundred. GEX, Strike
//! Profile, Gamma Density and Max Pain weigh open interest by price, so
//! they convert it here; the cells and walls keep it as published.

use super::options_service::parse_compact_expiry;
use crate::brokers::common::mcx_contracts::{price_units_per_lot, size_revised};
use chrono::NaiveDate;
use std::collections::HashSet;
use std::sync::{Mutex, OnceLock};

/// What an exchange's open interest figure counts (web `oi_unit`):
/// `"units"`, `"lots"`, or `None` where that has not been established (CDS,
/// BCD, NCDEX, CRYPTO). An index or stock asked for by its cash exchange
/// has its options on NFO or BFO.
pub fn oi_unit(exchange: &str) -> Option<&'static str> {
    match exchange.to_ascii_uppercase().as_str() {
        "NFO" | "BFO" | "NSE" | "NSE_INDEX" | "BSE" | "BSE_INDEX" => Some("units"),
        "MCX" => Some("lots"),
        _ => None,
    }
}

/// One count of an exchange's open interest in the units the price is
/// quoted in (web `units_per_oi`): 1 on NFO and BFO; on MCX the price units
/// one lot holds (GOLDM 10, not its lot size of 100), else the broker's lot
/// size; `if_unit_unknown` on an exchange whose unit is not known.
pub fn units_per_oi(
    exchange: &str,
    lot_size: f64,
    underlying: &str,
    expiry: Option<NaiveDate>,
    if_unit_unknown: f64,
) -> f64 {
    match oi_unit(exchange) {
        Some("units") => 1.0,
        Some(_) => match price_units_per_lot(underlying, expiry) {
            Some(per_lot) => per_lot as f64,
            None => {
                warn_counted_by_lot_size(underlying, expiry.is_some());
                lot_size
            }
        },
        None => if_unit_unknown,
    }
}

/// Web `oi_units`: open interest in price units; a count on an exchange
/// whose unit is not known is taken as a lot of `lot_size`.
pub fn oi_units(
    oi: f64,
    exchange: &str,
    lot_size: f64,
    underlying: &str,
    expiry: Option<NaiveDate>,
) -> f64 {
    oi * units_per_oi(exchange, lot_size, underlying, expiry, lot_size)
}

/// Web `contract_expiry`: the day a `DDMMMYY` expiry names.
pub fn contract_expiry(expiry_date: Option<&str>) -> Option<NaiveDate> {
    expiry_date.and_then(parse_compact_expiry)
}

/// Underlyings already warned about, so the log says it once a run (web
/// `functools.cache`); bounded, since an underlying comes from a request.
const WARNED_CAP: usize = 256;

fn warn_counted_by_lot_size(underlying: &str, expiry_known: bool) {
    static WARNED: OnceLock<Mutex<HashSet<(String, bool)>>> = OnceLock::new();
    let root = underlying.trim().to_ascii_uppercase();
    let first = WARNED
        .get_or_init(Default::default)
        .lock()
        .map(|mut seen| seen.len() < WARNED_CAP && seen.insert((root.clone(), expiry_known)))
        .unwrap_or(false);
    if !first {
        return;
    }
    if size_revised(&root) && !expiry_known {
        tracing::warn!(
            "{} changed its contract size, and its option chain gives no expiry that says which size applies, so its open interest is counted by the broker's lot size.",
            underlying
        );
    } else {
        tracing::warn!(
            "{} is not in the MCX contract table (brokers/common/mcx_contracts.rs), so its open interest is counted by the broker's lot size, which is right only when the contract is quoted in the unit it trades in. Add its contract size.",
            underlying
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Web `test_mcx_open_interest_in_lots.py`: NFO counts units, MCX lots
    /// worth each contract's price units, unknown exchanges as given.
    #[test]
    fn one_count_of_open_interest_in_price_units() {
        let dec = NaiveDate::from_ymd_opt(2026, 12, 24);
        assert_eq!(oi_unit("nse_index"), Some("units"));
        assert_eq!(oi_unit("MCX"), Some("lots"));
        assert_eq!(oi_unit("CDS"), None);
        assert_eq!(units_per_oi("NFO", 75.0, "NIFTY", dec, 1.0), 1.0);
        // GOLDM: 100 g quoted per 10 g, so 10 a lot, not its lot size of 100.
        assert_eq!(units_per_oi("MCX", 100.0, "GOLDM", dec, 1.0), 10.0);
        assert_eq!(units_per_oi("MCX", 100.0, "CRUDEOIL", dec, 1.0), 100.0);
        // Not in the table: the broker's lot size.
        assert_eq!(units_per_oi("MCX", 7.0, "NEWMETAL", dec, 1.0), 7.0);
        // A revised root with no expiry to say which size: the lot size.
        assert_eq!(units_per_oi("MCX", 30.0, "MCXBULLDEX", None, 1.0), 30.0);
        assert_eq!(units_per_oi("CDS", 1000.0, "USDINR", dec, 1.0), 1.0);
        assert_eq!(oi_units(391.0, "MCX", 100.0, "GOLDM", dec), 3910.0);
        assert_eq!(oi_units(3000.0, "NFO", 75.0, "NIFTY", dec), 3000.0);
        assert_eq!(oi_units(10.0, "CDS", 1000.0, "USDINR", dec), 10_000.0);
        assert_eq!(contract_expiry(Some("24DEC26")), dec);
        assert_eq!(contract_expiry(Some("bad")), None);
    }
}
