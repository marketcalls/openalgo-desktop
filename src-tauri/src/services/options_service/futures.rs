//! The futures a no-spot exchange prices its options against (web
//! `resolve_underlying_quote`, `find_near_month_futures`,
//! `find_option_contract_futures`).
//!
//! An MCX option is an option on a future, and its future is rarely the
//! soonest one. A CRUDEOIL option expires two business days before the
//! contract it devolves into, so 17NOV26 options belong to
//! CRUDEOIL19NOV26FUT while CRUDEOIL19OCT26FUT is still trading; a GOLD
//! option is listed every month on a future listed every other month. In
//! each case it is the first future that expires on or after the option
//! (openalgo#2767). On the currency segments futures and monthly options
//! expire together, and that same contract is the forward for the expiry.

use super::{parse_compact_expiry, today_ist};
use crate::brokers::common::master_contract::parse_oa_expiry;
use crate::brokers::common::symbols::SymToken;
use crate::brokers::common::underlying::{is_derivative_of, type_matches};
use crate::state::AppState;
use chrono::NaiveDate;

/// Unexpired futures of `base` on `exchange`, soonest first. Keyed on the
/// canonical symbol (`brokers::common::underlying`), never on the
/// broker-specific `instrumenttype` column (`FUTCOM`, `FUTCUR`).
fn unexpired_futures(
    rows: &[SymToken],
    base: &str,
    exchange: &str,
    today: NaiveDate,
) -> Vec<(NaiveDate, String)> {
    let mut listed: Vec<(NaiveDate, String)> = rows
        .iter()
        .filter(|r| r.exchange == exchange && is_derivative_of(r, base) && type_matches(r, "FUT"))
        .filter_map(|r| parse_oa_expiry(&r.expiry).map(|d| (d, r.symbol.clone())))
        .filter(|(d, _)| *d >= today)
        .collect();
    listed.sort();
    listed
}

/// Every future of `base` on `exchange` expiring today or later, soonest
/// first, with its expiry date (web `upcoming_futures`).
pub(crate) fn upcoming_futures(
    ctx: &AppState,
    base: &str,
    exchange: &str,
) -> Vec<(NaiveDate, String)> {
    let snap = ctx.symbols.snapshot();
    unexpired_futures(snap.rows(), base, exchange, today_ist(ctx))
}

/// The near-month unexpired future of `base` on a no-spot exchange.
pub(super) fn near_future(
    rows: &[SymToken],
    base: &str,
    exchange: &str,
    today: NaiveDate,
) -> Option<String> {
    unexpired_futures(rows, base, exchange, today)
        .into_iter()
        .next()
        .map(|(_, s)| s)
}

/// The future an option of `base` expiring on `option_expiry` (`DDMMMYY`)
/// is written on: the first unexpired one expiring on or after it. `None`
/// when the expiry is not a `DDMMMYY` date or no future outlives it: a
/// future that expires before the option is another month's price and is
/// never offered in its place.
pub(crate) fn option_contract_future(
    rows: &[SymToken],
    base: &str,
    exchange: &str,
    option_expiry: &str,
    today: NaiveDate,
) -> Option<String> {
    let option_expiry = parse_compact_expiry(option_expiry.trim())?;
    unexpired_futures(rows, base, exchange, today)
        .into_iter()
        .find(|(d, _)| *d >= option_expiry)
        .map(|(_, s)| s)
}

/// The near-month unexpired future of `base` on `exchange` (web
/// `resolve_underlying_quote` with no expiry). A bare product with no
/// option expiry in view reads the near month; anything priced for an
/// option reads [`option_future_symbol`].
pub fn near_future_symbol(ctx: &AppState, base: &str, exchange: &str) -> Option<String> {
    let snap = ctx.symbols.snapshot();
    near_future(snap.rows(), base, exchange, today_ist(ctx))
}

/// The future options of `base` on `exchange` expiring on `expiry`
/// (`DDMMMYY`) are priced against (web `resolve_underlying_quote` with an
/// expiry). `None` is answered with [`no_underlying_future_message`].
pub fn option_future_symbol(
    ctx: &AppState,
    base: &str,
    exchange: &str,
    expiry: &str,
) -> Option<String> {
    let snap = ctx.symbols.snapshot();
    option_contract_future(
        snap.rows(),
        base,
        &exchange.to_ascii_uppercase(),
        expiry,
        today_ist(ctx),
    )
}

/// Why no future could be offered, for the trader (web
/// `no_underlying_future_message`, one message for every caller).
pub fn no_underlying_future_message(base: &str, exchange: &str, expiry: Option<&str>) -> String {
    let venue = exchange.to_ascii_uppercase();
    match expiry.filter(|e| !e.is_empty()) {
        Some(e) => {
            let e = e.to_ascii_uppercase();
            format!(
                "No {base} futures contract on {venue} expires on or after {e}, so there is no contract to price a {e} option against. Check the expiry, or re-download the master contract."
            )
        }
        None => format!(
            "No unexpired {base} futures contract on {venue}, so there is no reference price. Check the symbol, or re-download the master contract."
        ),
    }
}
