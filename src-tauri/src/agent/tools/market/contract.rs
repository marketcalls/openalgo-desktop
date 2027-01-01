//! The contract a market data read is made on, for the name the model gave
//! (the web's `Contract`, `normalise_contract` and `read_contract`,
//! openalgo#2746).
//!
//! A bare underlying on a derivatives exchange is read as its near-month
//! future and the answer says which ([`near_month`]); an index stays on its
//! index exchange; a listed symbol is never moved. A read of a name the
//! instrument list could not place, when it fails, says why and what is
//! listed near it.

use super::normalise::{checked_pair, resolve_exchange, symbol_pairs, Pair, PairList};
use super::{master, MAX_MULTIQUOTE_SYMBOLS};
use crate::agent::contract::tool::{ToolCtx, ToolOutcome};
use crate::agent::tools::near_month::{self, NearMonth, Unlisted};
use crate::state::AppState;
use serde_json::{Map, Value};

/// The instrument a market data tool reads for what it was given.
#[derive(Debug, Clone, PartialEq)]
pub struct Contract {
    pub symbol: String,
    pub exchange: String,
    /// What was corrected, for the answer.
    pub notices: Vec<String>,
    /// The near-month future a bare underlying was read as.
    pub near: Option<NearMonth>,
    unplaced: Option<Unplaced>,
}

/// Why the instrument list could not place a name.
#[derive(Debug, Clone, PartialEq)]
enum Unplaced {
    Unknown,
    NotLoaded(String),
}

impl Contract {
    /// The name as a card's heading: the near month is named, never just the
    /// underlying.
    pub fn heading(&self) -> String {
        match &self.near {
            Some(near) => near.title(),
            None => self.symbol.clone(),
        }
    }

    /// What a failed read of this contract adds: why the list could not
    /// place it, or the listed symbols near it. Nothing for one it placed.
    async fn failure_hint(&self, ctx: &ToolCtx) -> Option<String> {
        Some(match self.unplaced.as_ref()? {
            Unplaced::NotLoaded(why) => why.clone(),
            Unplaced::Unknown => near_month::unknown_name(ctx, &self.symbol, &self.exchange).await,
        })
    }

    /// The symbol and exchange, as a request carries them.
    pub fn request(&self) -> Map<String, Value> {
        super::pair_payload(&self.symbol, &self.exchange)
    }
}

/// The contract to read for `symbol` and `exchange`. The future is looked
/// for before the index exchanges, so NIFTY asked on NFO is the NIFTY future
/// while NIFTY on NSE_INDEX stays the index.
pub fn normalise_contract(
    app: &AppState,
    symbol: Option<&Value>,
    exchange: Option<&Value>,
) -> Result<Contract, ToolOutcome> {
    let (symbol, venue, mut notices) = checked_pair(symbol, exchange)?;
    let listed = master(app);
    let unlisted = match listed(&symbol, &venue) {
        true => None,
        false => near_month::resolve_unlisted(app, &symbol, &venue),
    };
    if let Some(Unlisted::Near(near)) = unlisted {
        notices.push(near.notice());
        return Ok(Contract {
            symbol: near.symbol.clone(),
            exchange: near.exchange.clone(),
            notices,
            near: Some(near),
            unplaced: None,
        });
    }
    let (exchange, notice) = resolve_exchange(&listed, &symbol, &venue);
    notices.extend(notice);
    let unplaced = match unlisted {
        Some(Unlisted::Unknown) if exchange == venue => Some(Unplaced::Unknown),
        Some(Unlisted::NotLoaded(why)) if exchange == venue => Some(Unplaced::NotLoaded(why)),
        _ => None,
    };
    Ok(Contract {
        symbol,
        exchange,
        notices,
        near: None,
        unplaced,
    })
}

/// A platform read about `contract`, saying why when a name the list could
/// not place fails.
pub async fn read_contract(
    ctx: &ToolCtx,
    contract: &Contract,
    label: &str,
    endpoint: &str,
    payload: Map<String, Value>,
) -> Result<Value, ToolOutcome> {
    match ctx.service_read(label, endpoint, payload).await {
        Ok(answer) => Ok(answer),
        Err(refused) => Err(match contract.failure_hint(ctx).await {
            Some(hint) => ToolOutcome::Retry(format!("{} {}", refused.text(), hint)),
            None => refused,
        }),
    }
}

/// The instruments of one `get_quotes` call.
pub struct QuoteList {
    pub pairs: Vec<Pair>,
    pub notices: Vec<String>,
    /// Each bare underlying read as its near-month future, once.
    pub resolved: Vec<NearMonth>,
}

/// A model's list of instruments for `get_quotes`, each read as
/// [`normalise_contract`] reads it. A name the list could not place is asked
/// for all the same, its row failing alone, with what is listed near it
/// among the notices.
pub async fn quote_list(ctx: &ToolCtx, symbols: Option<&Value>) -> Result<QuoteList, ToolOutcome> {
    let mut contracts: Vec<Contract> = Vec::new();
    let (pairs, mut notices): PairList = symbol_pairs(
        |symbol, exchange| {
            let contract = normalise_contract(&ctx.app, symbol, exchange)?;
            contracts.push(contract.clone());
            Ok((contract.symbol, contract.exchange, contract.notices))
        },
        symbols,
        "symbols",
        MAX_MULTIQUOTE_SYMBOLS,
        false,
    )?;
    let mut resolved: Vec<NearMonth> = Vec::new();
    for near in contracts.iter().filter_map(|c| c.near.as_ref()) {
        if !resolved.iter().any(|r| r.symbol == near.symbol) {
            resolved.push(near.clone());
        }
    }
    contracts.retain(|c| c.unplaced.is_some());
    contracts.sort_by(|a, b| (&a.symbol, &a.exchange).cmp(&(&b.symbol, &b.exchange)));
    contracts.dedup_by(|a, b| a.symbol == b.symbol && a.exchange == b.exchange);
    for contract in &contracts {
        if let Some(hint) = contract.failure_hint(ctx).await {
            if !notices.contains(&hint) {
                notices.push(hint);
            }
        }
    }
    Ok(QuoteList {
        pairs,
        notices,
        resolved,
    })
}
