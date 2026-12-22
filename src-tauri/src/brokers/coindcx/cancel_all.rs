//! Cancel All (web `cancel_all_orders_api`): futures with one bulk call
//! after reading them, spot per market.
//!
//! The halves are apart: one that cannot be read or cancelled is listed as
//! failed and the other still runs. Spot orders can only be read in a
//! market somebody names (`markets.rs`), so after cancelling, the balances
//! are read again: INR, USDT or another quote currency still locked is a
//! resting buy this app cannot list, and Cancel All says so instead of
//! reporting that everything was cancelled.

use super::mapping::{text, to_decimal, MARGIN_CURRENCY};
use super::orders::acknowledged;
use super::ratelimit::Clock;
use super::CoinDcxBroker;
use crate::brokers::types::{AuthToken, CancelAllResult};
use crate::error::{AppError, Result};
use rust_decimal::Decimal;
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::time::Duration;

/// The currencies CoinDCX's spot markets are quoted in; a resting buy
/// locks one of them.
const QUOTE_CURRENCIES: [&str; 5] = ["INR", "USDT", "USDC", "BTC", "ETH"];
/// Reads of the balances after cancelling, and the pause between them: a
/// cancelled order's money is released a moment later.
const RELEASE_READS: u32 = 4;
const RELEASE_PAUSE: Duration = Duration::from_millis(500);

/// The quote currencies held by open orders, dust apart.
fn locked_quotes(balances: &[Value]) -> Vec<&'static str> {
    let held = |currency: &str| {
        balances.iter().any(|b| {
            text(b.get("currency")).eq_ignore_ascii_case(currency)
                && to_decimal(b.get("locked_balance")).is_some_and(|l| l > Decimal::new(1, 5))
        })
    };
    QUOTE_CURRENCIES.into_iter().filter(|c| held(c)).collect()
}

/// What Cancel All lists for resting buys it cannot name.
fn unlisted_entry(currencies: &[&str]) -> String {
    format!(
        "spot orders holding {} (OpenAlgo cannot list them; cancel them in the CoinDCX app)",
        currencies.join(", ")
    )
}

impl CoinDcxBroker {
    /// Cancel every open order.
    pub(crate) async fn cancel_all(&self, auth: &AuthToken) -> Result<CancelAllResult> {
        let mut out = CancelAllResult::default();
        match self.cancel_all_futures(auth, &mut out).await {
            Ok(()) => {}
            Err(e @ AppError::Busy(_)) => return Err(e),
            Err(e) => {
                tracing::error!("CoinDCX cancel all: futures read failed: {}", e.code());
                out.failed.push("futures orders (read failed)".into());
            }
        }
        match self.cancel_all_spot(auth, &mut out).await {
            Ok(()) => {}
            Err(e @ AppError::Busy(_)) if out.cancelled.is_empty() && out.failed.is_empty() => {
                return Err(e)
            }
            Err(e) => {
                tracing::error!("CoinDCX cancel all: spot read failed: {}", e.code());
                out.failed.push("spot orders (read failed)".into());
            }
        }
        Ok(out)
    }

    /// `Err` only when the open orders could not be read.
    async fn cancel_all_futures(&self, auth: &AuthToken, out: &mut CancelAllResult) -> Result<()> {
        let open = self.open_futures_order_ids(auth).await?;
        if open.is_empty() {
            return Ok(());
        }
        let path = "/exchange/v1/derivatives/futures/positions/cancel_all_open_orders";
        let body = json!({"margin_currency_short_name": [MARGIN_CURRENCY]});
        self.cancel_group(auth, (path, &body, Clock::Order), open, out)
            .await;
        Ok(())
    }

    /// `Err` only when the open orders could not be read.
    async fn cancel_all_spot(&self, auth: &AuthToken, out: &mut CancelAllResult) -> Result<()> {
        let balances = self.spot_balances(auth).await?;
        let mut by_market: BTreeMap<String, Vec<String>> = BTreeMap::new();
        for o in self.listed_spot_orders(auth, &balances).await? {
            by_market
                .entry(o.str("market"))
                .or_default()
                .push(o.str("id"));
        }
        let failed_before = out.failed.len();
        for (market, ids) in by_market {
            let body = json!({"market": market});
            let call = ("/exchange/v1/orders/cancel_all", &body, Clock::CancelAll);
            self.cancel_group(auth, call, ids, out).await;
        }
        // An order that failed to cancel explains what is still locked.
        if out.failed.len() == failed_before && !locked_quotes(&balances).is_empty() {
            self.report_unlisted(auth, out).await;
        }
        Ok(())
    }

    /// One bulk cancel; `ids` are what it should have cancelled.
    async fn cancel_group(
        &self,
        auth: &AuthToken,
        (path, body, clock): (&str, &Value, Clock),
        ids: Vec<String>,
        out: &mut CancelAllResult,
    ) {
        let done = match self.write(auth, path, body, clock).await {
            Ok(r) => r.ok() && acknowledged(r.data.as_ref()),
            Err(e) => {
                tracing::error!("CoinDCX cancel all failed: {}", e.code());
                false
            }
        };
        let list = if done {
            &mut out.cancelled
        } else {
            &mut out.failed
        };
        list.extend(ids);
    }

    /// Read the balances until nothing is locked in a quote currency, a
    /// few times; what stays locked is orders this app cannot list.
    async fn report_unlisted(&self, auth: &AuthToken, out: &mut CancelAllResult) {
        let mut locked = Vec::new();
        for read in 1..=RELEASE_READS {
            match self.spot_balances(auth).await {
                Ok(balances) => locked = locked_quotes(&balances),
                Err(e) => {
                    tracing::error!("CoinDCX balances after cancel all: {}", e.code());
                    out.failed
                        .push("spot orders (could not check that none is left)".into());
                    return;
                }
            }
            if locked.is_empty() {
                return;
            }
            if read < RELEASE_READS {
                tokio::time::sleep(RELEASE_PAUSE).await;
            }
        }
        tracing::warn!(
            "CoinDCX cancel all: {} still locked by orders that cannot be listed",
            locked.join(", ")
        );
        out.failed.push(unlisted_entry(&locked));
    }
}
