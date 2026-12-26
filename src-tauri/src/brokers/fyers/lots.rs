//! The quantities Fyers counts in lots.
//!
//! OpenAlgo counts every quantity in units: one lot of GOLD is 100, one of
//! USDINR 1000. Fyers takes and reports commodity (MCX) and currency (CDS)
//! quantities as a number of lots, and every other segment in units (its
//! order placement guide: "in multiples of 1" for both; web openalgo#2929).
//! Sent as it came, an order for 100 units of GOLD was 100 lots.
//!
//! Each quantity crosses here once in each direction: [`to_fyers`] for what
//! a request carries, [`units_each`] for what a book, a GTT or an order
//! update says. Prices and averages are per unit on both sides, and the
//! values and the P&L in Fyers' books already carry the multiplier, so none
//! of them is scaled.

use crate::brokers::common::symbols::{SymToken, SymbolResolver};
use crate::error::{AppError, Result};

/// Whether Fyers counts quantities on this OpenAlgo exchange in lots. BCD
/// (BSE currency) is not in the master OpenAlgo loads, but the order feed
/// names it.
fn counted_in_lots(exchange: &str) -> bool {
    matches!(exchange, "MCX" | "CDS" | "BCD")
}

/// `units` of `row` as Fyers counts them. A part of a lot, or a contract
/// whose lot size the master does not give, is refused: nothing is sent.
/// `field` starts the sentence the trader reads ("Quantity").
pub(super) fn to_fyers(units: i64, row: &SymToken, field: &str) -> Result<i64> {
    if !counted_in_lots(&row.exchange) {
        return Ok(units);
    }
    let lot = i64::from(row.lot_size);
    if lot <= 0 {
        return Err(AppError::Validation(format!(
            "The lot size of {} is not known, and Fyers counts {} orders in lots. This was not sent to Fyers. Download the master contract again from the broker page, then try again.",
            row.symbol, row.exchange
        )));
    }
    if units % lot != 0 {
        return Err(AppError::Validation(format!(
            "{} {} is not a whole number of lots of {}. One lot is {}, so send {} for one lot or {} for two. This was not sent to Fyers.",
            field,
            units,
            row.symbol,
            lot,
            lot,
            lot * 2
        )));
    }
    Ok(units / lot)
}

/// The units in one of Fyers' quantities for a contract the master lists;
/// `None` when they are counted in lots of a size OpenAlgo does not know.
pub(super) fn known_units_each(
    exchange: &str,
    brsymbol: &str,
    symbols: &SymbolResolver,
) -> Option<i64> {
    if !counted_in_lots(exchange) {
        return Some(1);
    }
    symbols
        .by_brsymbol(exchange, brsymbol)
        .map(|row| i64::from(row.lot_size))
        .filter(|lot| *lot > 0)
}

/// [`known_units_each`] for a row of a book. A contract whose lot size
/// Fyers' own master does not give keeps Fyers' number, as on the web.
/// `None` before that master is loaded (a start, a change of broker): one
/// lot would read as one unit, and an order's fill would be recorded wrong,
/// so the row waits.
pub(super) fn units_each(exchange: &str, brsymbol: &str, symbols: &SymbolResolver) -> Option<i64> {
    let known = known_units_each(exchange, brsymbol, symbols);
    if known.is_some() || !master_loaded(symbols) {
        return known;
    }
    tracing::warn!(
        "No lot size for {} on {}; its quantity is shown in lots, as Fyers sent it",
        brsymbol,
        exchange
    );
    Some(1)
}

/// Whether the symbols in memory are Fyers' own.
fn master_loaded(symbols: &SymbolResolver) -> bool {
    let master = symbols.snapshot();
    !master.is_empty() && master.broker().is_none_or(|b| b == "fyers")
}

/// What a trader reads when a book cannot be shown for want of the master.
pub(super) fn master_not_loaded() -> AppError {
    AppError::Broker(
        "OpenAlgo has not loaded Fyers' symbol list yet, so MCX and currency quantities cannot be shown. Try again in a moment. If it stays this way, download the master contract from the broker page."
            .into(),
    )
}

/// The refusal of an order sized from a position OpenAlgo cannot count.
pub(super) fn unknown_position(symbol: &str, exchange: &str) -> AppError {
    AppError::Broker(format!(
        "Fyers shows your {} position in {} in lots, and OpenAlgo does not know its lot size, so no order was sent. Download the master contract again from the broker page, then try again.",
        exchange, symbol
    ))
}
