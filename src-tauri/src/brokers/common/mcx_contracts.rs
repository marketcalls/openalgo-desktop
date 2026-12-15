//! MCX contract specifications (web `utils/mcx_contracts.py`): facts of the
//! exchange, the same on every broker.
//!
//! OpenAlgo's MCX lot size is the contract size in the unit the commodity
//! trades in: CRUDEOIL 100 (barrels), GOLDM 100 (grams), GOLD 1 (kilogram),
//! ZINC 5 (tonnes). A price is quoted per a unit that is not always the
//! trading unit (GOLD per 10 g, ZINC per kg), so a rupee figure for one
//! contract is its price times the price units in one lot
//! ([`price_units_per_lot`]), never its price times the lot size.
//!
//! Source (as the web's): the Zerodha margin calculator scraped 2026-09-02,
//! cross-checked against Angel One's scrip master; CARDAMOM from Angel One.

use chrono::NaiveDate;

/// Underlying root -> units of the commodity in one contract.
pub const MCX_CONTRACT_SIZES: &[(&str, i64)] = &[
    ("ALUMINI", 1),
    ("ALUMINIUM", 5),
    ("CARDAMOM", 100),
    ("COPPER", 2500),
    ("COTTON", 25),
    ("COTTONOIL", 5),
    ("CRUDEOIL", 100),
    ("CRUDEOILM", 10),
    ("ELECDMBL", 50),
    ("GOLD", 1),
    ("GOLDGUINEA", 8),
    ("GOLDM", 100),
    ("GOLDPETAL", 1),
    ("GOLDTEN", 10),
    ("KAPAS", 4),
    ("LEAD", 5),
    ("LEADMINI", 1),
    ("MCXBULLDEX", 30),
    ("MCXMETLDEX", 40),
    ("MENTHAOIL", 360),
    ("NATGASMINI", 250),
    ("NATURALGAS", 1250),
    ("NICKEL", 250),
    ("SILVER", 30),
    ("SILVER100", 100),
    ("SILVERM", 5),
    ("SILVERMIC", 1),
    ("STEELREBAR", 5),
    ("ZINC", 5),
    ("ZINCMINI", 1),
];

/// Roots whose size MCX revised: (first expiry on the new size, new size).
/// MCX halved MCXBULLDEX from the November 2026 contract, so the old and
/// the new size are live at once.
pub const MCX_SIZE_REVISIONS: &[(&str, (i32, u32, u32), i64)] =
    &[("MCXBULLDEX", (2026, 11, 1), 15)];

/// Root -> units of the quotation basis in one contract, where that differs
/// from the contract size (`contract size / quotation unit`). Valuation
/// only; it never sizes an order.
pub const MCX_QUOTATION_MULTIPLIERS: &[(&str, i64)] = &[
    ("GOLD", 100),       // 1 kg / 10 g
    ("GOLDM", 10),       // 100 g / 10 g
    ("GOLDGUINEA", 1),   // 8 g / 8 g
    ("GOLDTEN", 1),      // 10 g / 10 g
    ("SILVER100", 10),   // 100 g / 10 g
    ("ZINC", 5000),      // 5 MT / kg
    ("ZINCMINI", 1000),  // 1 MT / kg
    ("LEAD", 5000),      // 5 MT / kg
    ("LEADMINI", 1000),  // 1 MT / kg
    ("ALUMINIUM", 5000), // 5 MT / kg
    ("ALUMINI", 1000),   // 1 MT / kg
    ("KAPAS", 200),      // 4,000 kg / 20 kg
    ("COTTONOIL", 500),  // 5,000 kg / 10 kg
];

/// Whether MCX has revised this root's contract size.
pub fn size_revised(root: &str) -> bool {
    MCX_SIZE_REVISIONS.iter().any(|(r, _, _)| *r == root)
}

/// Contract size for an exact underlying root and expiry (web
/// `get_contract_size`). Without an expiry a revised root answers its
/// pre-revision size. `None` for a root not in the table: 1 is a real size.
pub fn contract_size(name: &str, expiry: Option<NaiveDate>) -> Option<i64> {
    let root = name.trim().to_ascii_uppercase();
    let mut size = MCX_CONTRACT_SIZES
        .iter()
        .find(|(r, _)| *r == root)
        .map(|(_, s)| *s)?;
    if let Some(exp) = expiry {
        for (r, (y, m, d), revised) in MCX_SIZE_REVISIONS {
            if *r == root && NaiveDate::from_ymd_opt(*y, *m, *d).is_some_and(|from| exp >= from) {
                size = *revised;
            }
        }
    }
    Some(size)
}

/// A root's quotation multiplier, when it differs from its contract size.
pub fn quotation_multiplier(root: &str) -> Option<i64> {
    let root = root.trim();
    MCX_QUOTATION_MULTIPLIERS
        .iter()
        .find(|(r, _)| r.eq_ignore_ascii_case(root))
        .map(|(_, m)| *m)
}

/// How many of the units an MCX contract's price is quoted in one lot holds
/// (web `price_units_per_lot`): GOLDM is 10 (100 g quoted per 10 g),
/// CRUDEOIL 100. `None` for a root in neither table, and for a revised root
/// when no expiry says which size applies.
pub fn price_units_per_lot(underlying: &str, expiry: Option<NaiveDate>) -> Option<i64> {
    let root = underlying.trim().to_ascii_uppercase();
    if let Some(m) = quotation_multiplier(&root) {
        return Some(m);
    }
    if expiry.is_none() && size_revised(&root) {
        return None;
    }
    contract_size(&root, expiry)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn contract_sizes_with_revisions() {
        let oct = NaiveDate::from_ymd_opt(2026, 10, 27);
        let nov = NaiveDate::from_ymd_opt(2026, 11, 24);
        assert_eq!(contract_size("CRUDEOIL", None), Some(100));
        assert_eq!(contract_size("MCXBULLDEX", oct), Some(30));
        assert_eq!(contract_size("MCXBULLDEX", nov), Some(15));
        assert_eq!(contract_size("PEPPER", None), None);
    }

    #[test]
    fn quotation_multipliers_are_found_by_root() {
        assert_eq!(quotation_multiplier("GOLDM"), Some(10));
        assert_eq!(quotation_multiplier(" zinc "), Some(5000));
        assert_eq!(quotation_multiplier("CRUDEOIL"), None);
    }
}
