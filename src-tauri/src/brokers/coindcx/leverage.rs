//! The leverage of a futures order (web `_set_leverage`).
//!
//! CoinDCX keeps one leverage per pair, shared by the position and its
//! orders, and refuses an order that carries another. So the leverage the
//! trader chose is set and carried only by an order that opens a position
//! or adds to one:
//!
//! * an order against the position (a close, a reduction, a stop) neither
//!   changes the leverage nor carries one: a leverage saved since the entry
//!   must never get an exit refused, nor re-margin a position that is being
//!   closed;
//! * a change CoinDCX refused is not carried either: the order goes at the
//!   leverage the pair has.
//!
//! The web sets and carries the leverage on every order, a refused one
//! included, so the exit of a position whose leverage cannot change is
//! refused too.

use super::mapping::MARGIN_CURRENCY;
use super::orders::{acknowledged, pair_size};
use super::ratelimit::Clock;
use super::CoinDcxBroker;
use crate::brokers::common::mapping::Action;
use crate::brokers::common::outcome;
use crate::brokers::common::symbols::SymToken;
use crate::brokers::types::{AuthToken, ResolvedOrder};
use crate::error::{AppError, Result};
use rust_decimal::Decimal;
use serde_json::{json, Value};
use std::time::Duration;

/// The longest an order waits for its leverage: past it the order goes
/// without one rather than late.
const LEVERAGE_WAIT: Duration = Duration::from_secs(5);

impl CoinDcxBroker {
    /// Settle the leverage before `o` is sent: `wanted` once CoinDCX took
    /// it, else `None`, and the order carries none.
    pub(super) async fn leverage_before(
        &self,
        auth: &AuthToken,
        o: &ResolvedOrder,
        wanted: u32,
    ) -> Option<u32> {
        let settle = async {
            let done = tokio::time::timeout(LEVERAGE_WAIT, async {
                if self.goes_against_position(auth, o).await? {
                    return Ok(None);
                }
                self.update_leverage(auth, &o.instrument, wanted).await?;
                Ok::<_, AppError>(Some(wanted))
            });
            done.await
                .unwrap_or_else(|_| Err(AppError::Broker("no answer in time".into())))
        };
        // Nothing here says anything about the order itself.
        outcome::before_send(settle).await.unwrap_or_else(|e| {
            tracing::warn!(
                "Leverage {}x for {} was not set ({}); the order goes without one, at the leverage CoinDCX has for the contract",
                wanted,
                o.symbol,
                e.client_message()
            );
            None
        })
    }

    /// Whether `o` reduces, closes or reverses the position held in its
    /// pair.
    async fn goes_against_position(&self, auth: &AuthToken, o: &ResolvedOrder) -> Result<bool> {
        let pair = &o.instrument.brsymbol;
        let rows: Vec<Value> = self
            .paged(
                auth,
                "/exchange/v1/derivatives/futures/positions",
                &json!({
                    "pairs": pair,
                    "margin_currency_short_name": [MARGIN_CURRENCY],
                }),
            )
            .await?;
        let held = pair_size(&rows, pair)?;
        Ok(match o.action {
            Action::Buy => held < Decimal::ZERO,
            Action::Sell => held > Decimal::ZERO,
        })
    }

    /// Set a futures pair's leverage; an error is CoinDCX's refusal.
    pub(super) async fn update_leverage(
        &self,
        auth: &AuthToken,
        row: &SymToken,
        leverage: u32,
    ) -> Result<()> {
        if row.instrument_type != "PERPFUT" {
            return Ok(());
        }
        let body = json!({
            "leverage": leverage.to_string(),
            "pair": row.brsymbol,
            "margin_currency_short_name": MARGIN_CURRENCY,
        });
        let r = self
            .write(
                auth,
                "/exchange/v1/derivatives/futures/positions/update_leverage",
                &body,
                Clock::Private,
            )
            .await?;
        if r.ok() && acknowledged(r.data.as_ref()) {
            Ok(())
        } else {
            Err(AppError::Broker(r.message()))
        }
    }
}
