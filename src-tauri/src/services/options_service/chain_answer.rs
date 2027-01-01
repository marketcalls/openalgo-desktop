//! The option chain with what the broker could not supply (TOOLS-04,
//! TOOLS-13): `/api/v1/optionchain` answers its body with the web's zeros
//! for a missing leg (contract), and the chain tools read which legs came
//! back without a quote or without open interest, so they never total a
//! gap as zero. The Agent's chain reads ask for null there ([`GapsAsNull`]).

use super::chain_greeks::{add_leg_greeks, ChainTime};
use super::expiry_cutoff::exercise_delivers_underlying;
use super::*;
use crate::analytics::parity_forward::{self as parity, CheckedForward, StrikePair};
use crate::brokers::common::sizes::{self, Sizes};
use crate::brokers::common::symbols::SymbolGeneration;
use crate::brokers::types::{ChainQuoteRequest, ChainQuotes};
use crate::error::AppError;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

/// An option chain with what the broker could not supply: legs that came
/// back without a quote, and legs whose open interest did not come back.
#[derive(Debug, Clone)]
pub struct ChainAnswer {
    pub body: Value,
    /// Symbols (OpenAlgo) with no quote.
    pub quote_missing: HashSet<String>,
    /// Symbols (OpenAlgo) quoted without their open interest.
    pub oi_missing: HashSet<String>,
}

/// Attached to an `optionchain` request made in this process by a reader that
/// must not take a gap for a zero (the Agent): its answer has null for what
/// the broker did not send ([`ChainAnswer::with_gaps`]). No client can set it,
/// so `/api/v1` keeps the web's zeros.
#[derive(Debug, Clone, Copy)]
pub(crate) struct GapsAsNull;

/// What a leg's quote fills in; a leg without a quote has none of them.
const QUOTED: [&str; 11] = [
    "ltp",
    "bid",
    "ask",
    "bid_qty",
    "ask_qty",
    "open",
    "high",
    "low",
    "prev_close",
    "volume",
    "oi",
];

impl ChainAnswer {
    /// The body with null for each figure the broker did not send: every
    /// quoted figure of a leg without a quote, the open interest of a leg
    /// quoted without it.
    pub(crate) fn with_gaps(mut self) -> Value {
        let rows = self.body.get_mut("chain").and_then(Value::as_array_mut);
        for row in rows.into_iter().flatten() {
            for side in ["ce", "pe"] {
                let Some(leg) = row.get_mut(side).and_then(Value::as_object_mut) else {
                    continue;
                };
                let symbol = leg.get("symbol").and_then(Value::as_str).unwrap_or("");
                let unread: &[&str] = if self.quote_missing.contains(symbol) {
                    &QUOTED
                } else if self.oi_missing.contains(symbol) {
                    &["oi"]
                } else {
                    &[]
                };
                for field in unread {
                    leg.insert((*field).into(), Value::Null);
                }
            }
        }
        self.body
    }

    /// Legs in the chain whose open interest is not a reading.
    pub fn oi_unknown(&self) -> HashSet<&str> {
        self.quote_missing
            .iter()
            .chain(self.oi_missing.iter())
            .map(String::as_str)
            .collect()
    }
}

/// One strike of the requested window with its two contracts, if listed.
struct WindowStrike {
    strike: f64,
    ce: Option<SymToken>,
    pe: Option<SymToken>,
    /// Position among all listed strikes (for the ITM/OTM label).
    index: usize,
}

/// A chain's strikes and contracts before any leg is quoted: the
/// underlying, its price, the listed strikes, ATM and the window.
struct Prepared {
    h: BrokerHandle,
    u: Underlying,
    uq: Quote,
    opt_ex: String,
    strikes: Vec<f64>,
    atm: usize,
    window: Vec<WindowStrike>,
    /// The master the window was read from; it holds the exact lot sizes.
    master: Arc<SymbolGeneration>,
}

async fn prepare(
    ctx: &AppState,
    underlying: &str,
    exchange: &str,
    expiry_date: &str,
    strike_count: Option<i64>,
) -> Result<Prepared, Reply> {
    let h = broker_handle(ctx)?;
    let u = resolve_underlying(ctx, underlying, exchange, Some(expiry_date), true)?;
    let uq = underlying_ltp(ctx, &h, &u, ":").await?;
    let opt_ex = option_exchange(&u.quote_exchange);
    let snap = ctx.symbols.snapshot();
    let strikes = available_strikes(snap.rows(), &u.base, &u.expiry, "CE", &opt_ex);
    if strikes.is_empty() {
        return Err(no_strikes(&u.base, &u.expiry));
    }
    let Some(atm) = atm_index(&strikes, uq.ltp) else {
        return Err(Reply::error(500, "Failed to determine ATM strike"));
    };
    let (start, end) = strike_window(&strikes, atm, strike_count);
    let window = window_strikes(&snap, &u, &opt_ex, &strikes[start..end], start);
    Ok(Prepared {
        h,
        u,
        uq,
        opt_ex,
        strikes,
        atm,
        window,
        master: snap,
    })
}

/// The chain's answer body from its rows.
fn chain_body(
    ctx: &AppState,
    p: &Prepared,
    rows: Vec<ChainRow>,
    with_quotes: bool,
    with_greeks: bool,
    forward: Option<CheckedForward>,
) -> Value {
    let chain: Vec<Value> = rows
        .into_iter()
        .map(|(k, c, p)| {
            json!({
                "strike": float(k),
                "ce": c.map(Value::Object).unwrap_or(Value::Null),
                "pe": p.map(Value::Object).unwrap_or(Value::Null),
            })
        })
        .collect();
    let expiry_dt = contract_cutoff(ctx, &p.u.expiry, &p.opt_ex, &p.u.base, None);
    json!({
        "status": "success",
        "underlying": p.u.base,
        "underlying_symbol": p.u.quote_symbol,
        "underlying_exchange": p.u.quote_exchange,
        "underlying_ltp": num(p.uq.ltp),
        "underlying_prev_close": num(p.uq.close),
        "expiry_date": p.u.expiry,
        "expiry_ts": expiry_dt.map(|e| json!(e.timestamp())).unwrap_or(Value::Null),
        "server_ts": ctx.now().timestamp(),
        "atm_strike": float(p.strikes[p.atm]),
        "quotes_included": with_quotes,
        "greeks_included": with_quotes && with_greeks,
        "forward_price": forward.map(forward_json).unwrap_or(Value::Null),
        "forward_source": forward.map(|f| json!(f.source)).unwrap_or(Value::Null),
        "chain": chain,
    })
}

/// The chain without quotes (the web's `get_option_chain(...,
/// with_quotes=False)`): strikes, contracts, labels, lot and tick sizes and
/// the underlying's price, every leg's price fields zero. One underlying
/// quote, no per-strike broker call (the Flow editor's strike picker).
pub async fn option_chain_structure(
    ctx: &AppState,
    underlying: &str,
    exchange: &str,
    expiry_date: &str,
    strike_count: Option<i64>,
) -> Result<Value, Reply> {
    let p = prepare(ctx, underlying, exchange, expiry_date, strike_count).await?;
    let rows = chain_rows(&p.window, &HashMap::new(), p.atm, &p.master);
    Ok(chain_body(ctx, &p, rows, false, false, None))
}

/// [`super::option_chain`] with the legs the broker could not supply.
pub async fn option_chain_answer(
    ctx: &AppState,
    underlying: &str,
    exchange: &str,
    expiry_date: &str,
    strike_count: Option<i64>,
    with_greeks: bool,
    interest_rate: Option<f64>,
) -> Result<ChainAnswer, Reply> {
    let p = prepare(ctx, underlying, exchange, expiry_date, strike_count).await?;
    let keys: Vec<QuoteKey> = p
        .window
        .iter()
        .flat_map(|w| [&w.ce, &w.pe])
        .flatten()
        .map(|r| QuoteKey::new(r.exchange.clone(), r.symbol.clone()))
        .collect();
    if keys.is_empty() {
        return Err(Reply::error(
            404,
            "No valid option symbols found for the given parameters",
        ));
    }
    let (fetched, sizes) = chain_quotes(&p.h, &p.u, &keys, strike_count).await?;
    let quotes: HashMap<String, Quote> = fetched
        .quotes
        .into_iter()
        .filter_map(|r| r.data.map(|q| (r.symbol, q)))
        .collect();
    let quote_missing: HashSet<String> = keys
        .iter()
        .filter(|k| !quotes.contains_key(&k.symbol))
        .map(|k| k.symbol.clone())
        .collect();
    let mut rows = chain_rows(&p.window, &quotes, p.atm, &p.master);
    for leg in rows.iter_mut().flat_map(|(_, ce, pe)| [ce, pe]).flatten() {
        let symbol = leg.get("symbol").and_then(Value::as_str);
        if let Some(exact) = symbol.and_then(|s| sizes.get(s)).copied() {
            exact.write(leg);
        }
    }
    let forward = if with_greeks {
        let r = interest_rate.unwrap_or(0.0) / 100.0;
        let time = chain_time(ctx, &p);
        Some(add_chain_greeks(
            &mut rows,
            p.strikes[p.atm],
            p.uq.ltp,
            time,
            r,
        ))
    } else {
        None
    };
    let body = chain_body(ctx, &p, rows, true, with_greeks, forward);
    Ok(ChainAnswer {
        body,
        quote_missing,
        oi_missing: fetched.oi_missing,
    })
}

/// What the chain's legs have left (web `_attach_chain_greeks`): time to
/// the cut-off; past it, until the session closes, the settled Greeks; after
/// that, or with no readable expiry, none (openalgo#2766).
fn chain_time(ctx: &AppState, p: &Prepared) -> ChainTime {
    let Some(cutoff) = contract_cutoff(ctx, &p.u.expiry, &p.opt_ex, &p.u.base, None) else {
        return ChainTime::None;
    };
    match time_to_expiry(cutoff, ctx.now()) {
        Some((_, years)) => ChainTime::Left(years),
        None if !expiry_session_is_over(ctx, &p.opt_ex, cutoff) => ChainTime::Settled {
            delivers: exercise_delivers_underlying(&p.u.base, &p.opt_ex),
        },
        None => ChainTime::None,
    }
}

/// The strikes `strike_count` each side of ATM, or all of them.
fn strike_window(strikes: &[f64], atm: usize, strike_count: Option<i64>) -> (usize, usize) {
    match strike_count {
        Some(sc) if sc > 0 => {
            let sc = sc as usize;
            (atm.saturating_sub(sc), (atm + sc + 1).min(strikes.len()))
        }
        _ => (0, strikes.len()),
    }
}

/// The window's strikes with their CE and PE contracts from the master.
fn window_strikes(
    snap: &SymbolGeneration,
    u: &Underlying,
    opt_ex: &str,
    window: &[f64],
    start: usize,
) -> Vec<WindowStrike> {
    window
        .iter()
        .enumerate()
        .map(|(off, k)| {
            let find = |t: &str| {
                let sym = format!("{}{}{}{}", u.base, u.expiry, format_strike(*k), t);
                snap.by_symbol(opt_ex, &sym).cloned()
            };
            WindowStrike {
                strike: *k,
                ce: find("CE"),
                pe: find("PE"),
                index: start + off,
            }
        })
        .collect()
}

/// The legs' exact sizes by symbol, where the broker counts coins
/// (`common::sizes`): an open interest of 0.4 BTC is not none.
type LegSizes = HashMap<String, Sizes>;

/// The legs' quotes: through the broker's chain quotes (which say which
/// legs came back without OI) when the expiry reads, else a batch quote.
async fn chain_quotes(
    h: &BrokerHandle,
    u: &Underlying,
    keys: &[QuoteKey],
    strike_count: Option<i64>,
) -> Result<(ChainQuotes, LegSizes), Reply> {
    let fetched = match parse_compact_expiry(&u.expiry) {
        _ if h.broker.exact_market_data().is_some() => {
            let rows = sizes::multiquotes(&*h.broker, &h.auth, keys).await;
            rows.map(|rows| {
                let exact = rows.iter().map(|(r, s)| (r.symbol.clone(), *s)).collect();
                let without_oi = rows
                    .iter()
                    .filter(|(r, s)| r.data.is_some() && s.oi.is_none());
                let quotes = ChainQuotes {
                    oi_missing: without_oi.map(|(r, _)| r.symbol.clone()).collect(),
                    quotes: rows.into_iter().map(|(r, _)| r).collect(),
                };
                (quotes, exact)
            })
        }
        Some(expiry) => {
            let req = ChainQuoteRequest {
                underlying: QuoteKey::new(u.quote_exchange.clone(), u.quote_symbol.clone()),
                expiry,
                keys: keys.to_vec(),
                strikes_each_side: strike_count.filter(|n| *n > 0).map(|n| n as usize),
            };
            let quotes = h.broker.get_chain_quotes(&h.auth, &req).await;
            quotes.map(|q| (q, LegSizes::new()))
        }
        None => h.broker.get_multiquotes(&h.auth, keys).await.map(|quotes| {
            let quotes = ChainQuotes {
                quotes,
                oi_missing: HashSet::new(),
            };
            (quotes, LegSizes::new())
        }),
    };
    fetched.map_err(|e| match e {
        // Not sent: the web answers its busy refusal as is (429), since a
        // chain of zero prices would look like a dead market.
        AppError::Busy(_) => Reply::broker_failure(&e, 500),
        _ => Reply::error(
            500,
            format!(
                "An error occurred while fetching option chain: {}",
                e.client_message()
            ),
        ),
    })
}

/// One row per strike with each listed leg's quote and label.
fn chain_rows(
    window: &[WindowStrike],
    quotes: &HashMap<String, Quote>,
    atm: usize,
    master: &SymbolGeneration,
) -> Vec<ChainRow> {
    window
        .iter()
        .map(|w| {
            let leg = |r: &Option<SymToken>, call: bool| {
                r.as_ref().map(|r| {
                    leg_json(
                        r,
                        master.lotsize_json(r),
                        &label(w.index, atm, call),
                        quotes.get(&r.symbol),
                    )
                })
            };
            (w.strike, leg(&w.ce, true), leg(&w.pe, false))
        })
        .collect()
}

/// Greeks on every leg, priced against the chain's checked forward (web
/// `_checked_forward_from_chain`, openalgo#2765): the ATM strike's call and
/// put unless the strikes around them show the pair is wrong, else the
/// underlying's LTP; returns that forward and where it came from. Without
/// a time to expiry no carry is allowed.
fn add_chain_greeks(
    rows: &mut [ChainRow],
    atm_strike: f64,
    underlying_ltp: f64,
    time: ChainTime,
    r: f64,
) -> CheckedForward {
    let leg_ltp = |l: &Option<Map<String, Value>>| {
        l.as_ref()
            .and_then(|m| m.get("ltp"))
            .and_then(Value::as_f64)
    };
    let pairs: Vec<StrikePair> = rows
        .iter()
        .map(|(k, c, p)| StrikePair::new(*k, leg_ltp(c), leg_ltp(p)))
        .collect();
    let years = match time {
        ChainTime::Left(t) => t,
        _ => 0.0,
    };
    let forward = parity::chain_forward(&pairs, atm_strike, underlying_ltp, years);
    for (k, c, p) in rows.iter_mut() {
        if let Some(c) = c.as_mut() {
            add_leg_greeks(c, true, forward.price, *k, time, r);
        }
        if let Some(p) = p.as_mut() {
            add_leg_greeks(p, false, forward.price, *k, time, r);
        }
    }
    forward
}
