//! When a contract's trading session ends on a given day (web
//! `services/contract_session.py`, openalgo#2727).
//!
//! The market calendar answers for an exchange: its hours, its holidays and
//! its special sessions. From 7 December 2026 one rule depends on the
//! contract as well (SEBI circular HO/47/11/11(3)2025-MRD-POD2/I/23843/2026
//! of 15 October 2026, NSE circular NSE/FAOP/77356 of 6 November 2026, BSE
//! notice 20261125-25 of 25 November 2026): an index future or option stops
//! trading at 15:30 on its own expiry day, while the same index's later
//! expiries, and stock futures and options on their expiry day too, trade to
//! the NFO or BFO close.
//!
//! What a contract is comes from the symbol master: its underlying, its
//! instrument type and its expiry. The underlying is read from the canonical
//! symbol (`brokers::common::underlying`), never from the `name` column the
//! web reads, which some brokers fill with a description. Elsewhere than NFO
//! and BFO, and for a contract whose terms are not known, the answer is the
//! exchange's own session, so it is never earlier than the calendar's.

use crate::brokers::common::master_contract::parse_oa_expiry;
use crate::brokers::common::symbols::SymToken;
use crate::brokers::common::underlying::row_underlying;
use crate::db::sqlite::market_calendar::{ist_midnight_ms, SessionWindow};
use chrono::NaiveDate;

/// Web `EXPIRY_DAY_RULE_EXCHANGES`: the exchanges whose index contracts close
/// early on their expiry day.
pub(crate) const EXPIRY_DAY_RULE_EXCHANGES: [&str; 2] = ["NFO", "BFO"];

/// Web `INDEX_DERIVATIVE_UNDERLYINGS` (`utils/constants.py`): the underlyings
/// of the index futures and options listed on NFO and BFO, as the master
/// contract names them. Every other contract there is a stock derivative.
pub(crate) const INDEX_DERIVATIVE_UNDERLYINGS: [&str; 9] = [
    "NIFTY",
    "BANKNIFTY",
    "FINNIFTY",
    "MIDCPNIFTY",
    "NIFTYNXT50",
    "NIFTYFPI",
    "SENSEX",
    "BANKEX",
    "SENSEX50",
];

/// Web `EXPIRING_INDEX_CLOSE`: when an index future or option stops trading
/// on its own expiry day, in ms from IST midnight (15:30).
pub(crate) const EXPIRING_INDEX_CLOSE_MS: i64 = 55_800_000;

/// What the symbol master says about a contract (web `ContractTerms`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct ContractTerms {
    /// The underlying, such as NIFTY or RELIANCE.
    pub underlying: String,
    /// The master's code: FUT, CE or PE, or a broker's own FUTIDX, OPTIDX,
    /// FUTSTK or OPTSTK. Empty when unstated.
    pub instrument_type: String,
    /// The expiry date, `None` when the master states none it can read.
    pub expiry: Option<NaiveDate>,
}

impl ContractTerms {
    /// The terms of one master row (web `ContractTerms.from_master`).
    pub(crate) fn from_row(row: &SymToken) -> Self {
        Self {
            underlying: row_underlying(row).unwrap_or_default(),
            instrument_type: row.instrument_type.clone(),
            expiry: parse_oa_expiry(&row.expiry),
        }
    }

    /// Whether this is an index future or option rather than a stock one. A
    /// broker that keeps the exchange's own codes says so in the code (FUTIDX
    /// and OPTIDX against FUTSTK and OPTSTK); the codes OpenAlgo normalises
    /// to (FUT, CE, PE) do not, and then the underlying decides.
    pub(crate) fn is_index_derivative(&self) -> bool {
        let code = self.instrument_type.trim().to_ascii_uppercase();
        if code.ends_with("IDX") {
            return true;
        }
        if code.ends_with("STK") {
            return false;
        }
        is_index_underlying(&self.underlying)
    }
}

/// Whether `underlying` is one of [`INDEX_DERIVATIVE_UNDERLYINGS`], in any
/// case and with surrounding spaces.
pub(crate) fn is_index_underlying(underlying: &str) -> bool {
    let underlying = underlying.trim().to_ascii_uppercase();
    INDEX_DERIVATIVE_UNDERLYINGS.contains(&underlying.as_str())
}

/// Web `terms_session_window`: the window a contract with these terms trades
/// in on `on_date`, given the calendar's window for its exchange that day.
/// An NFO or BFO index future or option ends at 15:30 on its own expiry day
/// and is then special; `None` when the contract does not trade that day
/// (the exchange is shut, or the session starts at or after that cut-off).
/// Unknown terms answer with the exchange's session.
pub(crate) fn terms_session_window(
    calendar: Option<SessionWindow>,
    exchange: &str,
    terms: Option<&ContractTerms>,
    on_date: NaiveDate,
) -> Option<SessionWindow> {
    let mut window = calendar?;
    let expiring_index = EXPIRY_DAY_RULE_EXCHANGES
        .contains(&exchange.to_ascii_uppercase().as_str())
        && terms.is_some_and(|t| t.expiry == Some(on_date) && t.is_index_derivative());
    if !expiring_index {
        return Some(window);
    }
    let cutoff = ist_midnight_ms(on_date) + EXPIRING_INDEX_CLOSE_MS;
    if cutoff <= window.start_ms {
        return None;
    }
    if cutoff < window.end_ms {
        window.end_ms = cutoff;
        window.is_special = true;
    }
    Some(window)
}

#[cfg(test)]
mod tests;
