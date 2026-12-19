//! CoinDCX funds in INR, like the other Indian brokers and Delta Exchange
//! (web `api/funds.py`): spot and futures, INR and USDT, added together,
//! the USDT valued at the `USDTINR` last price.
//!
//! * `GET /exchange/v1/derivatives/futures/wallets`: `balance` is free;
//!   `locked_balance`, `cross_order_margin` and `cross_user_margin` are
//!   locked;
//! * `POST /exchange/v1/users/balances`: spot `balance` free,
//!   `locked_balance` held by open orders.
//!
//! CoinDCX reports no realised P&L (0). Unrealised P&L is worked out from
//! the open futures positions against the live price. A wallet or the rate
//! that cannot be read is an error, so a failed read never shows as an
//! empty account; an account with no futures wallet is a real zero.

use super::mapping::{text, to_number, RawPosition};
use super::CoinDcxBroker;
use crate::brokers::types::{AuthToken, Funds};
use crate::error::{AppError, Result};
use reqwest::Method;
use serde_json::{json, Value};

const FUNDS_CURRENCY: &str = "INR";
const MARGIN_CURRENCY: &str = "USDT";
const RATE_MARKET: &str = "USDTINR";

/// Free and locked amounts, per currency (INR, USDT).
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Amounts {
    pub free: [f64; 2],
    pub locked: [f64; 2],
}

fn slot(currency: &str) -> Option<usize> {
    match currency {
        FUNDS_CURRENCY => Some(0),
        MARGIN_CURRENCY => Some(1),
        _ => None,
    }
}

/// Free and locked of the futures wallets (web `_wallet_amounts`).
pub fn wallet_amounts(wallets: &[Value]) -> Result<Amounts> {
    let mut a = Amounts::default();
    for w in wallets {
        let currency = text(w.get("currency_short_name"));
        let Some(i) = slot(&currency) else {
            continue;
        };
        let balance = to_number(w.get("balance")).ok_or_else(|| {
            AppError::Broker(format!("The {} wallet reply has no balance", currency))
        })?;
        a.free[i] += balance;
        a.locked[i] += ["locked_balance", "cross_order_margin", "cross_user_margin"]
            .iter()
            .map(|k| to_number(w.get(*k)).unwrap_or(0.0))
            .sum::<f64>();
    }
    Ok(a)
}

/// Add the spot INR and USDT balances (web `_spot_amounts`). An account
/// with no line holds none.
pub fn add_spot(a: &mut Amounts, balances: &[Value]) -> Result<()> {
    for (currency, i) in [(FUNDS_CURRENCY, 0), (MARGIN_CURRENCY, 1)] {
        let Some(b) = balances
            .iter()
            .find(|b| text(b.get("currency")).eq_ignore_ascii_case(currency))
        else {
            continue;
        };
        let free = to_number(b.get("balance")).ok_or_else(|| {
            AppError::Broker(format!("The spot {} balance reply has no amount", currency))
        })?;
        a.free[i] += free;
        a.locked[i] += to_number(b.get("locked_balance")).unwrap_or(0.0);
    }
    Ok(())
}

/// Unrealised P&L in USDT of the open futures positions with a last price.
pub fn unrealised(positions: &[RawPosition]) -> f64 {
    positions
        .iter()
        .filter_map(|p| {
            let qty = rust_decimal::prelude::ToPrimitive::to_f64(&p.size)?;
            let (ltp, avg) = (p.ltp?, p.avg_price?);
            (qty != 0.0).then_some(qty * (ltp - avg))
        })
        .sum()
}

fn round2(x: f64) -> f64 {
    (x * 100.0).round() / 100.0
}

/// The funds row, in INR at `rate` rupees a USDT.
pub fn funds_from(a: &Amounts, unrealised_usdt: f64, rate: f64) -> Funds {
    Funds {
        available_cash: round2(a.free[0] + a.free[1] * rate),
        utilised_debits: round2(a.locked[0] + a.locked[1] * rate),
        used_margin: round2(a.locked[0] + a.locked[1] * rate),
        m2m_unrealized: round2(unrealised_usdt * rate),
        m2m_realized: 0.0,
        collateral: 0.0,
        ..Default::default()
    }
}

pub async fn get_funds(b: &CoinDcxBroker, auth: &AuthToken) -> Result<Funds> {
    let r = b
        .signed(
            auth,
            Method::GET,
            "/exchange/v1/derivatives/futures/wallets",
            &json!({}),
            super::ratelimit::Clock::Private,
        )
        .await?;
    let wallets: Vec<Value> = match r.list() {
        Some(l) if r.ok() => l.iter().filter(|w| w.is_object()).cloned().collect(),
        _ => {
            return Err(AppError::Broker(format!(
                "Could not read wallets: {}",
                r.message()
            )))
        }
    };
    if wallets.is_empty() {
        tracing::info!("CoinDCX shows no futures wallet for this account");
    }
    let mut amounts = wallet_amounts(&wallets)?;
    let has_usdt_wallet = wallets
        .iter()
        .any(|w| text(w.get("currency_short_name")) == MARGIN_CURRENCY);
    let mut pnl = 0.0;
    if has_usdt_wallet {
        let mut positions: Vec<RawPosition> = b
            .futures_positions(auth)
            .await?
            .iter()
            .map(RawPosition::futures)
            .collect();
        b.attach_prices(&mut positions).await?;
        pnl = unrealised(&positions);
    }
    add_spot(&mut amounts, &b.spot_balances(auth).await?)?;
    let usdt_total = amounts.free[1] + amounts.locked[1] + pnl.abs();
    let rate = if usdt_total != 0.0 {
        b.market.spot_last_price(RATE_MARKET).await?
    } else {
        0.0
    };
    Ok(funds_from(&amounts, pnl, rate))
}

#[cfg(test)]
mod tests {
    use super::*;
    use rust_decimal::Decimal;

    const RATE: f64 = 100.0;

    #[test]
    fn inr_and_usdt_add_up_at_the_rate() {
        let wallets = vec![
            json!({"currency_short_name": "USDT", "balance": "10", "locked_balance": "1",
                   "cross_order_margin": "0.5", "cross_user_margin": "0.5"}),
            json!({"currency_short_name": "INR", "balance": "1000", "locked_balance": "0"}),
            json!({"currency_short_name": "BTC", "balance": "9"}),
        ];
        let mut a = wallet_amounts(&wallets).unwrap();
        add_spot(
            &mut a,
            &[
                json!({"currency": "INR", "balance": "500", "locked_balance": "50"}),
                json!({"currency": "USDT", "balance": "2", "locked_balance": null}),
            ],
        )
        .unwrap();
        let f = funds_from(&a, 0.5, RATE);
        assert_eq!(f.available_cash, 1500.0 + 12.0 * RATE);
        assert_eq!(f.utilised_debits, 50.0 + 2.0 * RATE);
        assert_eq!(f.m2m_unrealized, 50.0);
        assert_eq!(f.m2m_realized, 0.0);
    }

    #[test]
    fn a_wallet_without_a_balance_is_an_error_not_a_zero() {
        assert!(wallet_amounts(&[json!({"currency_short_name": "USDT"})]).is_err());
        let mut a = Amounts::default();
        assert!(add_spot(&mut a, &[json!({"currency": "INR", "balance": "-"})]).is_err());
    }

    #[test]
    fn unrealised_pnl_needs_a_price_and_an_entry() {
        let p = |size: i64, ltp: Option<f64>, avg: Option<f64>| RawPosition {
            kind: super::super::mapping::Kind::Futures,
            name: "B-BTC_USDT".into(),
            id: "x".into(),
            size: Decimal::from(size),
            avg_price: avg,
            ltp,
        };
        let ps = [
            p(2, Some(110.0), Some(100.0)),
            p(-1, Some(90.0), Some(100.0)),
            p(5, None, Some(100.0)),
            p(5, Some(1.0), None),
        ];
        assert_eq!(unrealised(&ps), 20.0 + 10.0);
    }
}
