//! The futures a no-spot exchange prices its options against (web
//! `resolve_underlying_quote`).

use super::{parse_compact_expiry, today_ist};
use crate::brokers::common::master_contract::parse_oa_expiry;
use crate::brokers::common::symbols::SymToken;
use crate::state::AppState;
use chrono::NaiveDate;

/// The near-month unexpired future of `base` on a no-spot exchange.
pub(super) fn near_future(
    rows: &[SymToken],
    base: &str,
    exchange: &str,
    today: NaiveDate,
) -> Option<String> {
    rows.iter()
        .filter(|r| r.exchange == exchange && r.instrument_type == "FUT" && !r.expiry.is_empty())
        .filter(|r| {
            r.symbol
                .strip_prefix(base)
                .and_then(|rest| rest.strip_suffix("FUT"))
                .map(|d| d.len() == 7 && parse_compact_expiry(d).is_some())
                .unwrap_or(false)
        })
        .filter_map(|r| parse_oa_expiry(&r.expiry).map(|d| (d, r.symbol.clone())))
        .filter(|(d, _)| *d >= today)
        .min()
        .map(|(_, s)| s)
}

/// The near-month unexpired future of `base` on `exchange` (web
/// `resolve_underlying_quote` for exchanges without a spot).
pub fn near_future_symbol(ctx: &AppState, base: &str, exchange: &str) -> Option<String> {
    let snap = ctx.symbols.snapshot();
    near_future(snap.rows(), base, exchange, today_ist(ctx))
}
