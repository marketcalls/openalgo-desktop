//! Stops on contracts that have expired. Such a contract has no price any
//! more, so nothing else ever ends its stop, and the page, which lists the
//! broker's positions and the instrument list's contracts, shows neither:
//! the stop stayed for ever, was counted at every quit and update, and
//! refused a sign-in to another broker.

use super::monitor::session_start;
use super::store::{SlState, Store};
use crate::error::Result;
use crate::sandbox::expiry::parse_expiry_from_symbol;
use chrono::{DateTime, Utc};

/// Whether the contract's expiry day is over: from the 03:00 IST boundary
/// after it, when its trading, its settlement and every day order on it
/// have ended. The date is read from the symbol, because the instrument
/// list drops the contract; one without a readable date never expires here.
pub fn expired(symbol: &str, exchange: &str, now: DateTime<Utc>) -> bool {
    let day = session_start(now)
        .with_timezone(&chrono_tz::Asia::Kolkata)
        .date_naive();
    parse_expiry_from_symbol(symbol, exchange).is_some_and(|expiry| expiry < day)
}

impl Store {
    /// The legs of `mode` that can still have something to protect or an
    /// order to fill: none on an expired contract.
    pub fn open_legs(&self, mode: &str, now: DateTime<Utc>) -> Result<Vec<SlState>> {
        let mut rows = self.legs(Some(mode))?;
        rows.retain(|s| !expired(&s.symbol, &s.exchange, now));
        Ok(rows)
    }

    /// The active stops of `mode` that can still protect something.
    pub fn open_sl(&self, mode: &str, now: DateTime<Utc>) -> Result<Vec<SlState>> {
        let mut rows = self.open_legs(mode, now)?;
        rows.retain(|s| s.is_active);
        Ok(rows)
    }

    /// The legs of both modes, less those on expired contracts, which are
    /// removed with the exit orders on them: those are over as well. One
    /// that cannot be removed now is left out all the same and removed at a
    /// later read.
    pub(super) fn legs_less_expired(&self, now: DateTime<Utc>) -> Result<Vec<SlState>> {
        let (over, open): (Vec<SlState>, Vec<SlState>) = self
            .legs(None)?
            .into_iter()
            .partition(|s| expired(&s.symbol, &s.exchange, now));
        for s in over {
            match self.delete_sl_exact((s.id, s.version), false) {
                Ok(_) => tracing::info!(
                    "The scalping stop for {} {} ({}) was removed: the contract has expired",
                    s.symbol,
                    s.product,
                    s.mode
                ),
                Err(e) => tracing::warn!(
                    "The scalping stop for the expired contract {} could not be removed: {}",
                    s.symbol,
                    e
                ),
            }
        }
        Ok(open)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    fn ist(day: u32, h: u32, m: u32) -> DateTime<Utc> {
        chrono_tz::Asia::Kolkata
            .with_ymd_and_hms(2026, 10, day, h, m, 0)
            .unwrap()
            .with_timezone(&Utc)
    }

    #[test]
    fn a_contract_is_over_from_the_boundary_after_its_expiry_day() {
        let opt = |now| expired("NIFTY06OCT2622000CE", "NFO", now);
        assert!(!opt(ist(5, 10, 0)));
        assert!(!opt(ist(6, 9, 15)), "it trades today");
        assert!(!opt(ist(6, 23, 59)));
        assert!(!opt(ist(7, 2, 59)), "MCX trades into the night");
        assert!(opt(ist(7, 3, 0)));
        assert!(expired("CRUDEOIL19SEP26FUT", "MCX", ist(5, 10, 0)));
        assert!(!expired("CRUDEOIL19OCT26FUT", "MCX", ist(5, 10, 0)));
        // No date to read, or no such day: never taken as expired.
        for (symbol, exchange) in [
            ("BANKNIFTY26OCTFUT", "NFO"),
            ("NIFTY31SEP2622000CE", "NFO"),
            ("SBIN", "NSE"),
        ] {
            assert!(!expired(symbol, exchange, ist(30, 10, 0)), "{}", symbol);
        }
    }
}
