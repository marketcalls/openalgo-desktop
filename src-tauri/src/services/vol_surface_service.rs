//! The volatility surface (web `vol_surface_service.py`): implied
//! volatility of the OTM leg at each strike of a common grid, for each
//! asked expiry, from one batched quote per expiry.
//!
//! Each expiry is priced against its own reference (on a no-spot exchange
//! the future its options are written on, openalgo#2767) and solved off
//! its own checked forward, with its own ATM deciding which leg is OTM
//! (openalgo#2769). An expiry that cannot be priced is left out and named
//! in the answer's `message`, rather than failing the whole surface.

use super::core::{broker_handle, float, num, BrokerHandle, Reply};
use super::history_tools_service::{data, option_symbol, strikes_for};
use super::market_data_service;
use super::options_service::{
    contract_cutoff, forward_json, no_underlying_future_message, parse_option_symbol, years_left,
    GreeksInput, NO_SPOT,
};
use super::tools_service::{quote, resolve_reference, Reference};
use crate::analytics::parity_forward::{chain_forward, StrikePair, STRIKES_EACH_SIDE};
use crate::analytics::{py_round, surface};
use crate::state::AppState;
use chrono::{DateTime, Utc};
use serde_json::{json, Value};
use std::collections::HashMap;

/// The LTP of each symbol in a multiquotes answer (0 when it has none).
fn result_ltps(body: &Value) -> HashMap<String, f64> {
    body.get("results")
        .and_then(Value::as_array)
        .map(|rs| {
            rs.iter()
                .filter_map(|x| {
                    let s = x.get("symbol")?.as_str()?.to_string();
                    let d = x.get("data").unwrap_or(x);
                    Some((s, d.get("ltp").and_then(Value::as_f64).unwrap_or(0.0)))
                })
                .collect()
        })
        .unwrap_or_default()
}

/// One cell of the surface: the option's implied volatility, or null when
/// it has no price or no positive IV.
fn iv_cell(ctx: &AppState, sym: &str, exchange: &str, spot: f64, px: f64) -> Value {
    if px <= 0.0 {
        return Value::Null;
    }
    let Ok(c) = parse_option_symbol(sym) else {
        return Value::Null;
    };
    let g = GreeksInput::new(sym, exchange, &c, spot, px).calculate(ctx);
    g.body
        .get("implied_volatility")
        .and_then(Value::as_f64)
        .filter(|v| g.is_success() && *v > 0.0)
        .map(|v| float(py_round(v, 2)))
        .unwrap_or(Value::Null)
}

/// Days to an expiry, to one decimal (0 when it cannot be worked out).
fn expiry_dte(ctx: &AppState, r: &Reference, e: &str, grid: &[f64], now: DateTime<Utc>) -> Value {
    grid.first()
        .and_then(|k| parse_option_symbol(&option_symbol(&r.base, e, *k, "CE")).ok())
        .and_then(|c| contract_cutoff(ctx, &c.expiry, &r.options_exchange, "", None))
        .map(|x| {
            let d = ((x - now).num_milliseconds() as f64 / 86_400_000.0).max(0.0);
            float(py_round(d, 1))
        })
        .unwrap_or(json!(0))
}

/// The ATM strike and the listed strikes either side, whose calls and puts
/// imply the forward (web `_strikes_the_forward_reads`).
fn strikes_the_forward_reads(listed: &[f64], atm: f64) -> Vec<f64> {
    let Some(at) = listed.iter().position(|k| *k == atm) else {
        return Vec::new();
    };
    listed[at.saturating_sub(STRIKES_EACH_SIDE)..(at + STRIKES_EACH_SIDE + 1).min(listed.len())]
        .to_vec()
}

/// The sentence shown when the surface covers only some of the expiries
/// asked for (web `_left_out_note`).
fn left_out_note(left_out: &[(String, String)]) -> String {
    let expiries: Vec<String> = left_out
        .iter()
        .map(|(e, reason)| format!("{e} ({reason})"))
        .collect();
    format!("The surface leaves out {}.", expiries.join(", "))
}

/// Each asked expiry's reference. On a no-spot exchange an expiry no
/// future outlives is left out, and with none left the surface fails;
/// elsewhere the reference is the same for every expiry.
fn references(
    ctx: &AppState,
    underlying: &str,
    exchange: &str,
    expiries: &[String],
    left_out: &mut Vec<(String, String)>,
) -> Result<Vec<(String, Reference)>, Reply> {
    let no_spot = NO_SPOT.contains(&exchange.to_ascii_uppercase().as_str());
    let base = underlying.to_ascii_uppercase();
    let mut out = Vec::new();
    for e in expiries {
        match resolve_reference(ctx, underlying, exchange, e) {
            Ok(r) => out.push((e.clone(), r)),
            Err(_) if no_spot => left_out.push((
                e.clone(),
                format!("no {base} futures contract expires on or after it"),
            )),
            Err(r) => return Err(r),
        }
    }
    if out.is_empty() {
        return Err(Reply::error(
            404,
            no_underlying_future_message(&base, exchange, expiries.first().map(String::as_str)),
        ));
    }
    Ok(out)
}

/// The LTP of each distinct reference, quoted once. A reference that
/// fails or has no price is left unpriced; with none priced, the first
/// failure is the answer.
async fn reference_prices(
    ctx: &AppState,
    h: &BrokerHandle,
    refs: &[(String, Reference)],
) -> Result<HashMap<(String, String), f64>, Reply> {
    let mut prices = HashMap::new();
    let mut unpriced: Option<Reply> = None;
    for (_, r) in refs {
        let key = (r.quote_symbol.clone(), r.quote_exchange.clone());
        if prices.contains_key(&key) {
            continue;
        }
        match quote(ctx, h, &r.quote_symbol, &r.quote_exchange).await {
            Ok(q) if q.ltp != 0.0 && q.ltp.is_finite() => {
                prices.insert(key, q.ltp);
            }
            Ok(_) => {
                unpriced.get_or_insert_with(|| Reply::error(500, format!("No LTP for {}", r.base)));
            }
            Err(e) => {
                unpriced.get_or_insert_with(|| {
                    Reply::error(
                        e.status,
                        format!("Failed to fetch LTP for {}: {}", r.base, e.message()),
                    )
                });
            }
        }
    }
    match unpriced {
        Some(r) if prices.is_empty() => Err(r),
        _ => Ok(prices),
    }
}

/// One expiry the surface draws: its reference and price, ATM, strike
/// window and the strikes its forward reads.
struct ExpiryWindow {
    expiry: String,
    r: Reference,
    underlying_ltp: f64,
    atm: f64,
    strikes: Vec<f64>,
    parity_strikes: Vec<f64>,
}

fn expiry_windows(
    ctx: &AppState,
    refs: Vec<(String, Reference)>,
    prices: &HashMap<(String, String), f64>,
    strike_count: usize,
    left_out: &mut Vec<(String, String)>,
) -> Vec<ExpiryWindow> {
    let mut out = Vec::new();
    for (e, r) in refs {
        let Some(ltp) = prices
            .get(&(r.quote_symbol.clone(), r.quote_exchange.clone()))
            .copied()
        else {
            left_out.push((e, format!("{} returned no price", r.quote_symbol)));
            continue;
        };
        let listed = strikes_for(ctx, &r, &e);
        if listed.is_empty() {
            tracing::warn!("No strikes found for {} expiry {}, skipping", r.base, e);
            continue;
        }
        if let Some((atm, strikes)) = surface::strike_window(&listed, ltp, strike_count) {
            out.push(ExpiryWindow {
                parity_strikes: strikes_the_forward_reads(&listed, atm),
                expiry: e,
                r,
                underlying_ltp: ltp,
                atm,
                strikes,
            });
        }
    }
    out
}

/// One expiry's row of IVs and its `expiries` entry: the OTM leg at each
/// grid strike by the expiry's own ATM, solved off its checked forward,
/// with the forward's pairs in the same batched quote.
async fn expiry_row(
    ctx: &AppState,
    w: &ExpiryWindow,
    grid: &[f64],
    now: DateTime<Utc>,
) -> (Vec<Value>, Value) {
    let ox = &w.r.options_exchange;
    let sym = |k: f64, t: &str| option_symbol(&w.r.base, &w.expiry, k, t);
    let cells: Vec<String> = grid
        .iter()
        .map(|k| sym(*k, surface::otm_side(*k, w.atm)))
        .collect();
    let mut syms: Vec<(String, String)> = cells.iter().map(|s| (s.clone(), ox.clone())).collect();
    for k in &w.parity_strikes {
        for t in ["CE", "PE"] {
            let s = sym(*k, t);
            if !syms.iter().any(|(x, _)| *x == s) {
                syms.push((s, ox.clone()));
            }
        }
    }
    let mq = market_data_service::multiquotes(ctx, &syms).await;
    let ltps = result_ltps(&mq.body);
    let pairs: Vec<StrikePair> = w
        .parity_strikes
        .iter()
        .map(|k| {
            StrikePair::new(
                *k,
                ltps.get(&sym(*k, "CE")).copied(),
                ltps.get(&sym(*k, "PE")).copied(),
            )
        })
        .collect();
    let years = years_left(contract_cutoff(ctx, &w.expiry, ox, "", None), now);
    let forward = chain_forward(&pairs, w.atm, w.underlying_ltp, years);
    let row = cells
        .iter()
        .map(|s| {
            let px = ltps.get(s).copied().unwrap_or(0.0);
            iv_cell(ctx, s, ox, forward.price, px)
        })
        .collect();
    let info = json!({
        "date": w.expiry,
        "dte": expiry_dte(ctx, &w.r, &w.expiry, grid, now),
        "forward_price": forward_json(forward),
        "forward_source": forward.source,
    });
    (row, info)
}

/// `POST /volsurface/api/surface-data`.
pub async fn vol_surface(
    ctx: &AppState,
    underlying: &str,
    exchange: &str,
    expiries: &[String],
    strike_count: usize,
) -> Reply {
    if expiries.is_empty() {
        return Reply::error(400, "At least one expiry is required");
    }
    let h = match broker_handle(ctx) {
        Ok(h) => h,
        Err(r) => return r,
    };
    let mut left_out = Vec::new();
    let refs = match references(ctx, underlying, exchange, expiries, &mut left_out) {
        Ok(r) => r,
        Err(e) => return e,
    };
    let prices = match reference_prices(ctx, &h, &refs).await {
        Ok(p) => p,
        Err(e) => return e,
    };
    let windows = expiry_windows(ctx, refs, &prices, strike_count, &mut left_out);
    let Some(first) = windows.first() else {
        return Reply::error(404, "No valid expiry data found");
    };
    let grid = surface::common_grid(
        &windows
            .iter()
            .map(|w| w.strikes.clone())
            .collect::<Vec<_>>(),
    );
    let now = ctx.now();
    let mut grid_rows = Vec::new();
    let mut info = Vec::new();
    for w in &windows {
        let (row, entry) = expiry_row(ctx, w, &grid, now).await;
        grid_rows.push(row);
        info.push(entry);
    }
    let mut reply = data(json!({
        "underlying": first.r.base,
        "underlying_ltp": num(first.underlying_ltp),
        "atm_strike": float(first.atm),
        "strikes": grid,
        "expiries": info,
        "surface": grid_rows,
    }));
    if !left_out.is_empty() {
        if let Some(m) = reply.body.as_object_mut() {
            m.insert("message".into(), json!(left_out_note(&left_out)));
        }
    }
    reply
}
