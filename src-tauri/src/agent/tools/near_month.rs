//! A bare underlying on a derivatives exchange, read as its near-month
//! future (the web's `services/agent/tools/near_month.py`, openalgo#2746).
//!
//! `CRUDEOIL` on MCX names no contract: MCX lists `CRUDEOIL19DEC26FUT` and
//! the months after it, and no spot. The market data tools read such a name
//! as its nearest unexpired future, matched on the exact base so GOLD never
//! lands on GOLDM or GOLDPETAL, and say which contract they read, so the
//! figure is never taken for a spot price. On its expiry day a contract stays
//! the near month until it stops trading, by the market calendar, and the
//! next one is read after that.

use crate::agent::contract::tool::ToolCtx;
use crate::agent::tools::symbols::quiet_search;
use crate::services::options_service::{last_trade, upcoming_futures};
use crate::state::AppState;
use chrono::NaiveDate;
use serde_json::{json, Value};

/// The exchanges where a bare underlying names its near-month future.
pub const NEAR_MONTH_EXCHANGES: [&str; 4] = ["MCX", "NFO", "BFO", "CDS"];

/// Most listed symbols an unknown name's answer offers instead.
pub const MAX_NEAR_MATCHES: usize = 5;

/// How the trader loads the instrument list, in the app's own words.
const LOAD_MASTER_CONTRACTS: &str = "Master contracts download after login; to load them now, open the Master Contract page and choose Force Download.";

/// A bare underlying the model named, and the near-month future read for it.
#[derive(Debug, Clone, PartialEq)]
pub struct NearMonth {
    pub asked: String,
    pub symbol: String,
    pub exchange: String,
    /// `DD-MMM-YY`, as the instrument list spells it.
    pub expiry: String,
    pub expires_today: bool,
}

impl NearMonth {
    /// `CRUDEOIL, near month: CRUDEOIL19DEC26FUT`.
    pub fn title(&self) -> String {
        let due = if self.expires_today {
            " (expires today)"
        } else {
            ""
        };
        format!("{}, near month: {}{}", self.asked, self.symbol, due)
    }

    /// What the model is told, so it never calls the figure a spot price.
    pub fn notice(&self) -> String {
        let line = format!(
            "{} on {} is an underlying, not a contract: this is its near-month future {} (expiry {}), not a spot price.",
            self.asked, self.exchange, self.symbol, self.expiry
        );
        if self.expires_today {
            format!("{} It expires today.", line)
        } else {
            line
        }
    }

    /// The card's `resolved` entry.
    pub fn wire(&self) -> Value {
        json!({
            "from": self.asked,
            "symbol": self.symbol,
            "exchange": self.exchange,
            "expiry": self.expiry,
            "expires_today": self.expires_today,
        })
    }
}

/// What a name the instrument list does not hold on a derivatives exchange
/// turned out to be.
#[derive(Debug, Clone, PartialEq)]
pub enum Unlisted {
    /// An underlying: its near-month future.
    Near(NearMonth),
    /// Neither a listed symbol nor an underlying with a live future there.
    Unknown,
    /// The list holds nothing of that exchange, so it cannot say. The text
    /// tells the trader how to load it.
    NotLoaded(String),
}

/// Read `name`, which the instrument list does not hold on `exchange`:
/// `None` when the exchange is not one where a bare name means a future.
pub fn resolve_unlisted(app: &AppState, name: &str, exchange: &str) -> Option<Unlisted> {
    if !NEAR_MONTH_EXCHANGES.contains(&exchange) {
        return None;
    }
    let upcoming = upcoming_futures(app, name, exchange);
    if let Some(near) = still_trading(app, name, exchange, &upcoming) {
        return Some(Unlisted::Near(near));
    }
    let loaded = !upcoming.is_empty()
        || app
            .symbols
            .snapshot()
            .rows()
            .iter()
            .any(|r| r.exchange == exchange);
    Some(if loaded {
        Unlisted::Unknown
    } else {
        Unlisted::NotLoaded(format!(
            "Master contracts not ready: OpenAlgo holds no {exchange} instruments, so {name} cannot be looked up. {LOAD_MASTER_CONTRACTS} If {exchange} stays empty, this broker may not offer it."
        ))
    })
}

/// The first of `upcoming` (soonest first) that has not stopped trading.
fn still_trading(
    app: &AppState,
    name: &str,
    exchange: &str,
    upcoming: &[(NaiveDate, String)],
) -> Option<NearMonth> {
    let now = app.now();
    let today = now.with_timezone(&super::market::IST).date_naive();
    upcoming.iter().find_map(|(expiry, symbol)| {
        let due = *expiry == today;
        // A calendar that cannot be read is not a close: the contract stays
        // the near month, marked as expiring today.
        let closed =
            due && last_trade(app, symbol, exchange, today).is_some_and(|close| now > close);
        (!closed).then(|| NearMonth {
            asked: name.to_string(),
            symbol: symbol.clone(),
            exchange: exchange.to_string(),
            expiry: expiry.format("%d-%b-%y").to_string().to_uppercase(),
            expires_today: due,
        })
    })
}

/// What to tell the model about a name that is neither listed nor an
/// underlying: one sentence, with up to [`MAX_NEAR_MATCHES`] symbols listed
/// on `exchange` that start with it.
pub async fn unknown_name(ctx: &ToolCtx, name: &str, exchange: &str) -> String {
    let mut matches: Vec<String> = Vec::new();
    for row in quiet_search(ctx, name, exchange).await {
        let symbol = row.get("symbol").and_then(Value::as_str).unwrap_or("");
        if symbol.starts_with(name) && !matches.iter().any(|m| m == symbol) {
            matches.push(symbol.to_string());
        }
        if matches.len() == MAX_NEAR_MATCHES {
            break;
        }
    }
    let offered = if matches.is_empty() {
        format!("No symbol listed on {exchange} starts with {name}.")
    } else {
        format!("Near matches on {}: {}.", exchange, matches.join(", "))
    };
    format!(
        "{name} is neither a symbol listed on {exchange} nor an underlying with a live future there. {offered}"
    )
}

#[cfg(test)]
mod tests;
