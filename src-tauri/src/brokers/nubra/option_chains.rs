//! What Nubra's `/optionchains` endpoints add to a quote (web
//! openalgo#2902). The market feed goes quiet at the close and the order
//! book carries no open interest, while these keep answering:
//!
//! * `GET /optionchains/{name}/price`: an index's last value and previous
//!   close. No open, high or low, which stay 0 after the close.
//! * `GET /optionchains/{name}?exchange=&expiry=`: every option of one
//!   expiry with its open interest, price (paise) and volume. Futures are
//!   not in it, so a future's open interest stays 0.
//!
//! Both only add to an answer already read: a request that fails is logged
//! and leaves the quote as it was, and a refused one (401, 403) too: the order
//! book has just answered with the same session. An expired session (440, as
//! on the web) is the exception. It is raised, or every figure would read 0 as
//! if the market were dead.

use super::data::{num, set_change};
use super::{mapping, refused, session_expired, NubraBroker};
use crate::brokers::common::book_read::whole;
use crate::brokers::common::master_contract::parse_oa_expiry;
use crate::brokers::types::*;
use crate::error::{AppError, Result};
use chrono::NaiveDate;
use reqwest::Method;
use serde_json::Value;
use std::collections::HashMap;

/// What an `/optionchains` request gave.
enum Answer {
    Body(Value),
    /// Refused to this account or session (401, 403).
    Forbidden,
    /// Nubra did not answer it, or has nothing there.
    Nothing,
}

/// One `/optionchains` answer; an error only for an expired session.
async fn read(b: &NubraBroker, auth: &AuthToken, path: &str) -> Result<Answer> {
    let failed = match b.call(Method::GET, path, auth, None).await {
        Ok((401 | 403, v)) => {
            tracing::warn!(
                "Nubra refused an option chain request: {}",
                refused(&v, 403).client_message()
            );
            return Ok(Answer::Forbidden);
        }
        Ok((status, v)) if status >= 400 => refused(&v, status),
        Ok((_, v)) => return Ok(Answer::Body(v)),
        Err(e @ AppError::Auth(_)) => return Err(e),
        Err(e) => e,
    };
    tracing::debug!(
        "Nubra did not answer an option chain request: {}",
        failed.code()
    );
    Ok(Answer::Nothing)
}

/// An index's last value and previous close. Nubra knows some indices by
/// their feed name (INDIA_VIX) and others only by their option underlying
/// (MIDCPNIFTY, whose feed name is NIFTY MID SELECT), so both are asked.
/// `None` when it serves no price for the index. A refusal is an error only
/// where the feed gave no price either (`fed` is false): the quote would be
/// all zeros.
pub(super) async fn index_price(
    b: &NubraBroker,
    auth: &AuthToken,
    key: &QuoteKey,
    feed_name: &str,
    fed: bool,
) -> Result<Option<Quote>> {
    let exchange = key.exchange.trim_end_matches("_INDEX");
    let mut names = vec![feed_name, key.symbol.as_str()];
    names.dedup();
    for name in names {
        let path = format!(
            "/optionchains/{}/price?exchange={}",
            urlencoding::encode(name),
            exchange
        );
        let v = match read(b, auth, &path).await? {
            Answer::Body(v) => v,
            Answer::Forbidden if !fed => return Err(session_expired()),
            Answer::Forbidden | Answer::Nothing => continue,
        };
        let ltp = num(&v, "price") / 100.0;
        if ltp > 0.0 {
            let mut q = Quote {
                ltp,
                close: num(&v, "prev_close") / 100.0,
                ..Default::default()
            };
            set_change(&mut q);
            return Ok(Some(q));
        }
    }
    tracing::warn!(
        "Nubra serves no price for {} on {} outside its feed",
        key.symbol,
        key.exchange
    );
    Ok(None)
}

/// One option's row in a chain.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct ChainLeg {
    ltp: f64,
    volume: i64,
    /// `None` when the row carries no readable open interest: never a
    /// known zero.
    oi: Option<i64>,
}

impl ChainLeg {
    /// Put the open interest into `q`, and the price and volume where the
    /// order book had none. A figure already read is kept.
    pub(super) fn fill_quote(&self, q: &mut Quote) {
        if q.oi == 0 {
            q.oi = self.oi.unwrap_or(0);
        }
        if q.volume == 0 {
            q.volume = self.volume;
        }
        if q.ltp == 0.0 {
            q.ltp = self.ltp;
            set_change(q);
        }
    }

    /// [`Self::fill_quote`] for a depth answer.
    pub(super) fn fill_depth(&self, d: &mut MarketDepth) {
        if d.oi == 0 {
            d.oi = self.oi.unwrap_or(0);
        }
        if d.volume == 0 {
            d.volume = self.volume;
        }
        if d.ltp == 0.0 {
            d.ltp = self.ltp;
        }
    }

    pub(super) fn has_oi(&self) -> bool {
        self.oi.is_some()
    }
}

/// The chain an option is listed in, as Nubra names it.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct ChainId {
    /// Nubra's own name for the underlying (refdata `asset`).
    underlying: String,
    exchange: String,
    expiry: NaiveDate,
}

/// Option chains read for one request, each expiry at most once (a failed
/// read included).
#[derive(Default)]
pub(super) struct OptionChains {
    read: HashMap<ChainId, HashMap<i64, ChainLeg>>,
}

impl OptionChains {
    /// `key`'s row. `None` when it is not an option, or Nubra's chain did
    /// not answer or does not list it.
    pub(super) async fn leg(
        &mut self,
        b: &NubraBroker,
        auth: &AuthToken,
        key: &QuoteKey,
    ) -> Result<Option<ChainLeg>> {
        let Some((id, ref_id)) = option_id(b, key) else {
            return Ok(None);
        };
        if let Some(legs) = self.read.get(&id) {
            return Ok(legs.get(&ref_id).copied());
        }
        let legs = chain_legs(b, auth, &id).await?;
        let leg = legs.get(&ref_id).copied();
        self.read.insert(id, legs);
        Ok(leg)
    }
}

/// The chain `key` is listed in and its Nubra instrument id; `None` for
/// anything but an option.
fn option_id(b: &NubraBroker, key: &QuoteKey) -> Option<(ChainId, i64)> {
    let row = b.resolver().by_symbol(&key.exchange, &key.symbol)?;
    if !matches!(row.instrument_type.as_str(), "CE" | "PE") || row.name.is_empty() {
        return None;
    }
    let id = ChainId {
        expiry: parse_oa_expiry(&row.expiry)?,
        exchange: row.br_exchange().to_string(),
        underlying: row.name.clone(),
    };
    Some((id, mapping::ref_id(&row.token)?))
}

/// One expiry's options by Nubra instrument id; empty when Nubra does not
/// answer or refuses.
async fn chain_legs(
    b: &NubraBroker,
    auth: &AuthToken,
    id: &ChainId,
) -> Result<HashMap<i64, ChainLeg>> {
    let path = format!(
        "/optionchains/{}?exchange={}&expiry={}",
        urlencoding::encode(&id.underlying),
        id.exchange,
        id.expiry.format("%Y%m%d")
    );
    let legs = match read(b, auth, &path).await? {
        Answer::Body(v) => parse_chain(&v),
        Answer::Forbidden | Answer::Nothing => HashMap::new(),
    };
    if legs.is_empty() {
        tracing::warn!(
            "Nubra sent no option chain for {} {}",
            id.underlying,
            id.expiry
        );
    }
    Ok(legs)
}

/// The rows of `chain.ce` and `chain.pe` by `ref_id`.
fn parse_chain(v: &Value) -> HashMap<i64, ChainLeg> {
    ["ce", "pe"]
        .iter()
        .filter_map(|side| v.get("chain")?.get(*side)?.as_array())
        .flatten()
        .filter_map(|row| {
            let leg = ChainLeg {
                ltp: num(row, "ltp") / 100.0,
                volume: num(row, "volume") as i64,
                oi: row.get("oi").and_then(whole),
            };
            Some((whole(row.get("ref_id")?)?, leg))
        })
        .collect()
}
