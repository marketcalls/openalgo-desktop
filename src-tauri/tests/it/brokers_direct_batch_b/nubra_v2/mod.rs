//! Nubra's Market Data V2 against a local fake (web openalgo#2928): `quotes`
//! for quotes, depth and open interest, `history` for candles. The answers are
//! the web's own (`test/test_nubra_market_data_v2.py`, `test_nubra_history.py`).

mod history;
mod quotes;

use crate::lost_answer::serve_or_drop;
use openalgo_desktop_lib::brokers::common::symbols::{SymToken, SymbolResolver};
use openalgo_desktop_lib::brokers::nubra::NubraBroker;
use openalgo_desktop_lib::brokers::types::{AuthToken, QuoteKey};
use parking_lot::Mutex;
use serde_json::Value;
use std::sync::Arc;

const QUOTES: &str = "/marketdata/v2/entity/quotes";
const CHAIN: &str = "/marketdata/v2/entity/optionchain";
const TIMESERIES: &str = "/marketdata/v2/charts/timeseries";

const CALL: &str = "NIFTY29DEC2625500CE";
const PUT: &str = "NIFTY29DEC2625500PE";
const FUTURE: &str = "NIFTY29DEC26FUT";
/// Quoted by Nubra and not in the chain it answers.
const UNLISTED: &str = "NIFTY29DEC2626200CE";

/// A status and a body, or `None` for an answer lost on the way back.
type Reply = Option<(u16, Value)>;

struct Nubra {
    broker: Arc<NubraBroker>,
    symbols: SymbolResolver,
    /// The path with its query and the body of every request, in order.
    requests: Arc<Mutex<Vec<(String, Value)>>>,
}

impl Nubra {
    fn requests(&self) -> Vec<(String, Value)> {
        self.requests.lock().clone()
    }

    fn times_asked(&self, path: &str) -> usize {
        let requests = self.requests.lock();
        requests.iter().filter(|(p, _)| p.starts_with(path)).count()
    }
}

/// The adapter over a fake that answers each POST with `respond`.
async fn nubra(respond: impl Fn(&str, &Value) -> Reply + Send + Sync + 'static) -> Nubra {
    let requests: Arc<Mutex<Vec<(String, Value)>>> = Arc::default();
    let seen = requests.clone();
    let base = serve_or_drop(move |line, body| {
        let path = line.split(' ').nth(1).unwrap_or_default();
        let body = serde_json::from_str(body).unwrap_or(Value::Null);
        seen.lock().push((path.to_string(), body.clone()));
        if !line.starts_with("POST ") {
            return Some((405, "{}".to_string()));
        }
        respond(path, &body).map(|(status, answer)| (status, answer.to_string()))
    })
    .await;
    let symbols = master();
    let broker = NubraBroker::with_base_url(symbols.clone(), base).with_fast_timings();
    Nubra {
        broker: Arc::new(broker),
        symbols,
        requests,
    }
}

fn auth() -> AuthToken {
    AuthToken::new("SESS1")
}

fn key(exchange: &str, symbol: &str) -> QuoteKey {
    QuoteKey::new(exchange, symbol)
}

fn master() -> SymbolResolver {
    let r = SymbolResolver::new();
    r.load(vec![
        listed("RELIANCE", "NSE", "71878"),
        listed("GONE", "NSE", "999"),
        listed(CALL, "NFO", "101"),
        listed(PUT, "NFO", "102"),
        listed(FUTURE, "NFO", "103"),
        listed("M&M29DEC263000CE", "NFO", "104"),
        listed(UNLISTED, "NFO", "105"),
        listed("NIFTY", "NSE_INDEX", "NIFTY"),
        listed("MCXBULLDEX", "MCX_INDEX", "MCXBULLDEX"),
        listed("NIFTYMIDCAP100", "NSE_INDEX", "NIFTYMIDCAP"),
        // Rows of a table downloaded by 1.0.14: the token is the feed name.
        listed("NIFTYMFG", "NSE_INDEX", "NIFTY INDIA MFG"),
        listed("NIFTYSMLCAP100", "NSE_INDEX", "NIFTY SMLCAP 100"),
    ]);
    r
}

fn listed(symbol: &str, exchange: &str, token: &str) -> SymToken {
    let contract = exchange == "NFO";
    let kind = match (contract, symbol) {
        (false, _) => "EQ",
        (_, s) if s.ends_with("CE") => "CE",
        (_, s) if s.ends_with("PE") => "PE",
        _ => "FUT",
    };
    SymToken {
        symbol: symbol.into(),
        brsymbol: symbol.into(),
        name: if symbol.starts_with("M&M") {
            "M&M"
        } else {
            "NIFTY"
        }
        .into(),
        exchange: exchange.into(),
        brexchange: "NSE".into(),
        token: token.into(),
        expiry: if contract { "29-DEC-26" } else { "" }.into(),
        strike: 0.0,
        lot_size: 1,
        instrument_type: kind.into(),
        tick_size: 0.05,
    }
}
